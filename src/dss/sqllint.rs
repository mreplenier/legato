//! Reading SQL for the mistakes that do not fail.
//!
//! The linter works on tokens and on the shape the parentheses give them, never
//! on the raw text: a JOIN inside a string or a comment is not a join, and the
//! ON of a subquery is not the ON of the join beside it. It does not parse. Each
//! rule is a reading, says so, and points at the words it read — a range of the
//! text, so that the page can underline it. What it cannot decide it stays
//! quiet about: a rule that guessed would be believed.

use crate::i18n::tr;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

use serde::Serialize;

use super::completion::InputSchema;
use super::scope::{Env, MAX_SCOPE_DEPTH, Relation, Resolver, Span, Tk, list_aliases, mask_sql, sp};
use super::sqlformat::{TokKind, lex_sql, lex_sql_opts};
use super::sqlrules::{FormatOptions, LintOptions};
use super::sqltext::{is_ident_byte, unquote_ident, word_set};

/// Where the text will run, because the same query is not worth the same
/// remark in both: a recipe writes its output somewhere, a console query is
/// read once on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LintContext {
    Recipe,
    Console,
}

/// One remark about a query: the words it is about, what is worth a look, and
/// how sure the reading is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LintNote {
    pub line: usize,
    /// The words, in UTF-16 units of the text that was read: the page indexes
    /// its strings that way, and a byte offset would drift from the first
    /// accented comment on.
    pub from: usize,
    pub to: usize,
    pub rule: String,
    /// "warn" or "info".
    pub level: String,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LKind {
    Word,
    Str,
    Quoted,
    Var,
    Op,
    Other,
}

/// A token that means something to SQL, with where it stands: its parentheses
/// depth, which is what tells a join's ON from a subquery's.
#[derive(Clone, Debug)]
struct LintTok {
    kind: LKind,
    text: String,
    /// Words only.
    lower: String,
    at: usize,
    end: usize,
    depth: usize,
}

/// Cuts the text on ";" and drops blanks and comments. The depth starts again at
/// each statement, so that an unclosed parenthesis does not move the ones after.
fn lint_statements(s: &str) -> Vec<Vec<LintTok>> {
    let mut out = Vec::new();
    let mut cur: Vec<LintTok> = Vec::new();
    let mut depth = 0usize;
    let mut at = 0;
    for t in lex_sql_opts(s, true) {
        let start = at;
        at += t.text.len();
        let kind = match t.kind {
            TokKind::Space | TokKind::Newline | TokKind::Comment => continue,
            TokKind::Word => LKind::Word,
            TokKind::Str => LKind::Str,
            TokKind::Quoted => LKind::Quoted,
            TokKind::Var => LKind::Var,
            TokKind::Other => LKind::Other,
        };
        if kind == LKind::Other && t.text == ";" {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            depth = 0;
            continue;
        }
        let lower = if kind == LKind::Word { t.text.to_lowercase() } else { String::new() };
        let mut lt = LintTok { kind, text: t.text, lower, at: start, end: at, depth };
        if kind == LKind::Other && lt.text == "(" {
            lt.depth = depth;
            depth += 1;
        } else if kind == LKind::Other && lt.text == ")" {
            depth = depth.saturating_sub(1);
            lt.depth = depth;
        } else if kind == LKind::Other && "<>=!".contains(lt.text.as_str()) {
            // An operator is a run of these: "<>" and "!=" are one token, so
            // that a rule about "=" does not read half of one.
            lt.kind = LKind::Op;
            if let Some(last) = cur.last_mut() {
                if last.kind == LKind::Op && last.end == start {
                    last.text.push_str(&lt.text);
                    last.end = at;
                    continue;
                }
            }
        }
        cur.push(lt);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Turns byte offsets into what the page wants: lines, and UTF-16 units.
pub(crate) struct LintText<'a> {
    pub s: &'a str,
    line_starts: Vec<usize>,
    /// Per byte offset; `None` when the text is ASCII.
    u16: Option<Vec<usize>>,
}

impl<'a> LintText<'a> {
    pub fn new(s: &'a str) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(s.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        let u16 = (!s.is_ascii()).then(|| {
            let mut v = vec![0; s.len() + 1];
            let mut n = 0;
            for (i, ch) in s.char_indices() {
                for k in 0..ch.len_utf8() {
                    v[i + k] = n;
                }
                n += ch.len_utf16();
            }
            v[s.len()] = n;
            v
        });
        LintText { s, line_starts, u16 }
    }

    pub fn off(&self, at: usize) -> usize {
        match &self.u16 {
            Some(v) => v[at.min(v.len() - 1)],
            None => at,
        }
    }

    pub fn line(&self, at: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= at)
    }
}

/// One SELECT: the tokens from its keyword up to the parenthesis that closes
/// it, a set operator at its own depth, or the end of the statement. Its own
/// words are those at its own depth.
#[derive(Clone, Copy)]
struct LintBlock<'t> {
    toks: &'t [LintTok],
    from: usize,
    to: usize,
    depth: usize,
}

static SET_OPERATORS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| word_set("union intersect except minus"));

/// The words that close the FROM clause, and the joins before them.
static FROM_ENDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set("where group having qualify order limit window fetch offset union intersect except minus")
});

fn select_blocks(toks: &[LintTok]) -> Vec<LintBlock<'_>> {
    let mut out: Vec<LintBlock> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (j, t) in toks.iter().enumerate() {
        while let Some(&top) = open.last() {
            let b = &mut out[top];
            // SELECT * EXCEPT (…) is a column list, not a set operator.
            if t.depth < b.depth
                || (t.depth == b.depth && SET_OPERATORS.contains(t.lower.as_str()) && toks[j - 1].text != "*")
            {
                b.to = j;
                open.pop();
                continue;
            }
            break;
        }
        if t.lower == "select" {
            out.push(LintBlock { toks, from: j, to: toks.len(), depth: t.depth });
            open.push(out.len() - 1);
        }
    }
    out
}

impl LintBlock<'_> {
    /// The first of its own words that is `word`.
    fn find(&self, word: &str) -> Option<usize> {
        (self.from + 1..self.to).find(|&i| self.toks[i].depth == self.depth && self.toks[i].lower == word)
    }

    /// The first token of the select list: past DISTINCT, ALL and TOP n.
    fn head(&self) -> usize {
        let mut i = self.from + 1;
        while i < self.to {
            match self.toks[i].lower.as_str() {
                "distinct" | "all" => i += 1,
                "top" => i += 2,
                _ => break,
            }
        }
        i
    }
}

pub(crate) struct LintOut<'a> {
    pub x: LintText<'a>,
    pub notes: Vec<LintNote>,
}

impl LintOut<'_> {
    /// Adds a note over the bytes from `at` to `end`.
    pub fn add(&mut self, rule: &str, level: &str, msg: String, at: usize, end: usize) {
        self.notes.push(LintNote {
            line: self.x.line(at),
            from: self.x.off(at),
            to: self.x.off(end),
            rule: rule.into(),
            level: level.into(),
            message: msg,
        });
    }

    fn add_toks(&mut self, rule: &str, level: &str, msg: impl Into<String>, first: &LintTok, last: &LintTok) {
        self.add(rule, level, msg.into(), first.at, last.end);
    }
}

/// Reads SQL for what runs and is probably not what was meant. The notes are in
/// the order of the text. The inputs are the tables the query can read, for the
/// rule that checks column names; without them that rule is silent.
pub fn lint_sql(s: &str, ctx: LintContext, inputs: &[InputSchema], opts: &LintOptions) -> Vec<LintNote> {
    let mut o = LintOut { x: LintText::new(s), notes: Vec::new() };
    for toks in lint_statements(s) {
        lint_statement(&mut o, &toks, ctx);
    }
    if opts.on("unknown-column") {
        lint_columns(&mut o, s, inputs);
    }
    if ctx == LintContext::Recipe && opts.on("whitespace") {
        lint_blanks(&mut o, s, &opts.format);
    }
    if !opts.off.is_empty() {
        o.notes.retain(|n| opts.on(&n.rule));
    }
    o.notes.sort_by_key(|n| n.from);
    o.notes
}

fn lint_statement(o: &mut LintOut, toks: &[LintTok], ctx: LintContext) {
    let recipe = ctx == LintContext::Recipe;
    let blocks = select_blocks(toks);
    let mut last_top = None;
    for b in &blocks {
        if b.depth == 0 {
            last_top = Some(*b);
            if recipe {
                lint_select_star(o, b);
            }
        }
        lint_joins(o, b);
        lint_comma_join(o, b);
        lint_select_list(o, b);
        if recipe {
            lint_distinct_join(o, b);
            lint_limit_without_order(o, b);
        }
    }
    if recipe {
        if let Some(b) = last_top {
            lint_order_in_output(o, &b);
        }
    }
    for (i, t) in toks.iter().enumerate() {
        if t.lower == "not"
            && i + 3 < toks.len()
            && toks[i + 1].lower == "in"
            && toks[i + 2].text == "("
            && toks[i + 3].lower == "select"
        {
            o.add_toks(
                "not-in-null",
                "info",
                tr(
                    "NOT IN (SELECT …) returns no row as soon as the subquery holds a NULL; NOT EXISTS has no such trap.",
                    "NOT IN (SELECT …) ne rend aucune ligne dès que la sous-requête contient un NULL ; NOT EXISTS n'a pas ce piège.",
                ),
                t,
                &toks[i + 1],
            );
        } else if t.lower == "union"
            && !(i + 1 < toks.len() && (toks[i + 1].lower == "all" || toks[i + 1].lower == "distinct"))
        {
            o.add_toks(
                "union-distinct",
                "info",
                tr(
                    "UNION removes duplicates, which costs a sort; UNION ALL keeps them. To be chosen on purpose (UNION DISTINCT says so).",
                    "UNION retire les doublons, ce qui coûte un tri ; UNION ALL les garde. À choisir exprès (UNION DISTINCT le dit).",
                ),
                t,
                t,
            );
        }
    }
    lint_null_comparison(o, toks);
    lint_write_without_where(o, toks);
}

/// The output of a recipe takes its schema from what it selects.
fn lint_select_star(o: &mut LintOut, b: &LintBlock) {
    let h = b.head();
    if h < b.to && b.toks[h].text == "*" && b.toks[h].depth == b.depth {
        o.add_toks(
            "select-star",
            "info",
            tr(
                "SELECT * in an output: the output's schema follows the inputs' without anyone seeing it, and a column added upstream arrives without warning.",
                "SELECT * en sortie : le schéma de la sortie suit celui des entrées sans qu'on le voie, et une colonne ajoutée en amont arrive sans prévenir.",
            ),
            &b.toks[h],
            &b.toks[h],
        );
    }
}

static JOIN_MODIFIERS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| word_set("natural inner left right full outer cross asof semi anti"));

fn unnests(lower: &str) -> bool {
    matches!(lower, "lateral" | "table" | "flatten" | "unnest")
}

/// Pairs each JOIN with the ON, USING or MATCH_CONDITION that gives it a
/// condition, last in first out: that is how a join nested in another reads.
/// The joins left without one pair every row with every row. A CROSS or NATURAL
/// join says what it is, and a join to a LATERAL or a table function is
/// correlated by its own arguments: neither is reported.
fn lint_joins(o: &mut LintOut, b: &LintBlock) {
    let mut pending: Vec<usize> = Vec::new();
    let report = |o: &mut LintOut, pending: &mut Vec<usize>| {
        for &p in pending.iter() {
            let mut first = p;
            while first > b.from + 1
                && b.toks[first - 1].depth == b.depth
                && JOIN_MODIFIERS.contains(b.toks[first - 1].lower.as_str())
            {
                first -= 1;
            }
            o.add_toks(
                "join-without-on",
                "warn",
                tr("JOIN with neither ON nor USING: every row of one side is paired with every row of the other.", "JOIN sans ON ni USING : chaque ligne d'un côté est associée à chaque ligne de l'autre."),
                &b.toks[first],
                &b.toks[p],
            );
        }
        pending.clear();
    };
    for i in b.from + 1..b.to {
        let t = &b.toks[i];
        if t.depth != b.depth || t.kind != LKind::Word {
            continue;
        }
        match t.lower.as_str() {
            "join" => {
                let mut exempt = false;
                let mut k = i - 1;
                while k > b.from && b.toks[k].depth == b.depth && JOIN_MODIFIERS.contains(b.toks[k].lower.as_str()) {
                    if matches!(b.toks[k].lower.as_str(), "cross" | "natural") {
                        exempt = true;
                    }
                    k -= 1;
                }
                if i + 1 < b.to && unnests(&b.toks[i + 1].lower) {
                    exempt = true;
                }
                if !exempt {
                    pending.push(i);
                }
            }
            "on" | "using" | "match_condition" => {
                pending.pop();
            }
            l if FROM_ENDS.contains(l) => report(o, &mut pending),
            _ => {}
        }
    }
    report(o, &mut pending);
}

/// FROM a, b is a cross join whose condition, if any, is in the WHERE. Without a
/// WHERE there is none. A comma before LATERAL or a table function is the idiom
/// for unnesting, not a join of two tables.
fn lint_comma_join(o: &mut LintOut, b: &LintBlock) {
    if b.find("where").is_some() {
        return;
    }
    let Some(from) = (b.from + 1..b.to)
        .find(|&i| b.toks[i].depth == b.depth && b.toks[i].lower == "from" && b.toks[i - 1].lower != "distinct")
    else {
        return;
    };
    for i in from + 1..b.to {
        let t = &b.toks[i];
        if t.depth != b.depth {
            continue;
        }
        if FROM_ENDS.contains(t.lower.as_str()) {
            return;
        }
        if t.text != "," || i + 1 >= b.to || unnests(&b.toks[i + 1].lower) {
            continue;
        }
        o.add_toks(
            "comma-join",
            "warn",
            tr("FROM a, b without WHERE: every row of one table is paired with every row of the other.", "FROM a, b sans WHERE : chaque ligne d'une table est associée à chaque ligne de l'autre."),
            t,
            t,
        );
    }
}

/// DISTINCT over a join is most often there to take back the duplicates the
/// join made.
fn lint_distinct_join(o: &mut LintOut, b: &LintBlock) {
    if b.from + 1 >= b.to || b.toks[b.from + 1].lower != "distinct" || b.find("join").is_none() {
        return;
    }
    o.add_toks(
        "distinct-join",
        "info",
        tr(
            "SELECT DISTINCT with JOIN: the DISTINCT also removes the duplicates the join created, which hides a non-unique key on one side.",
            "SELECT DISTINCT avec JOIN : le DISTINCT retire aussi les doublons que la jointure a créés, ce qui cache une clé non unique d'un côté.",
        ),
        &b.toks[b.from + 1],
        &b.toks[b.from + 1],
    );
}

/// Which rows a LIMIT keeps is up to the database.
fn lint_limit_without_order(o: &mut LintOut, b: &LintBlock) {
    if let Some(l) = b.find("limit") {
        if b.find("order").is_none() {
            o.add_toks(
                "limit-without-order",
                "info",
                tr("LIMIT without ORDER BY: the rows kept are not always the same from one run to the next.", "LIMIT sans ORDER BY : les lignes gardées ne sont pas toujours les mêmes d'une exécution à l'autre."),
                &b.toks[l],
                &b.toks[l],
            );
        }
    }
}

/// The last SELECT is what the recipe writes, and a table has no order.
fn lint_order_in_output(o: &mut LintOut, b: &LintBlock) {
    let Some(at) = b.find("order") else { return };
    if at + 1 >= b.to || b.toks[at + 1].lower != "by" {
        return;
    }
    if b.find("limit").is_some() || b.find("fetch").is_some() {
        return;
    }
    if (b.from + 1..b.head()).any(|i| b.toks[i].lower == "top") {
        return;
    }
    o.add_toks(
        "order-in-output",
        "info",
        tr("Final ORDER BY without LIMIT: a table has no order, and the database may not keep it when writing it.", "ORDER BY final sans LIMIT : une table n'a pas d'ordre, et la base peut ne pas le garder en l'écrivant."),
        &b.toks[at],
        &b.toks[at + 1],
    );
}

/// = NULL is unknown whatever the other side is, and a row whose condition is
/// unknown is not kept. Only in a statement that reads: in an UPDATE or a SET,
/// "x = NULL" is an assignment.
fn lint_null_comparison(o: &mut LintOut, toks: &[LintTok]) {
    if !matches!(toks[0].lower.as_str(), "select" | "with" | "delete") && toks[0].text != "(" {
        return;
    }
    for (i, t) in toks.iter().enumerate() {
        if t.kind != LKind::Op || !matches!(t.text.as_str(), "=" | "==" | "<>" | "!=") {
            continue;
        }
        let (first, last) = if i + 1 < toks.len() && toks[i + 1].lower == "null" {
            (t, &toks[i + 1])
        } else if i > 0 && toks[i - 1].lower == "null" {
            (&toks[i - 1], t)
        } else {
            continue;
        };
        o.add_toks(
            "null-comparison",
            "warn",
            tr(
                format!("{} NULL is neither true nor false, whatever the other side: the row is never kept. IS NULL / IS NOT NULL make the comparison.", t.text),
                format!("{} NULL n'est ni vrai ni faux, quel que soit l'autre côté : la ligne n'est jamais gardée. IS NULL / IS NOT NULL font la comparaison.", t.text),
            ),
            first,
            last,
        );
    }
}

/// A DELETE or UPDATE with no condition touches every row. A WHERE inside a
/// subquery does not count.
fn lint_write_without_where(o: &mut LintOut, toks: &[LintTok]) {
    let verb = &toks[0].lower;
    if verb != "delete" && verb != "update" {
        return;
    }
    if toks.iter().any(|t| t.depth == 0 && t.lower == "where") {
        return;
    }
    o.add_toks(
        "write-without-where",
        "warn",
        tr(format!("{} without WHERE: every row of the table is affected.", verb.to_uppercase()), format!("{} sans WHERE : toutes les lignes de la table sont concernées.", verb.to_uppercase())),
        &toks[0],
        &toks[0],
    );
}

/// Marks what the formatter would take away: the blanks at the end of a line,
/// and a tab — each only while the formatter is set to do it.
fn lint_blanks(o: &mut LintOut, s: &str, f: &FormatOptions) {
    let toks = lex_sql(s);
    let mut at = 0;
    for (i, t) in toks.iter().enumerate() {
        let start = at;
        at += t.text.len();
        if t.kind != TokKind::Space {
            continue;
        }
        if i + 1 == toks.len() || toks[i + 1].kind == TokKind::Newline {
            if f.on("trailing-space") {
                o.add("whitespace", "info", tr("Trailing spaces: « Format » removes them.", "Espaces en fin de ligne : « Formater » les retire.").into(), start, at);
            }
        } else if t.text.contains('\t') && f.on("tabs") {
            o.add("whitespace", "info", tr("Tab: « Format » replaces it with spaces.", "Tabulation : « Formater » la remplace par des espaces.").into(), start, at);
        }
    }
}

// ---- the commas of a select list --------------------------------------------
//
// `SELECT a b` is valid SQL — b is a's alias — so a forgotten comma is a mistake
// the database often accepts. The rule reads each item of the list as a run of
// operands and says "comma?" where two of them touch. It is sure of it when the
// alias reading cannot hold (a third operand, a word followed by an argument
// list, something after `AS name`), and only suggests it when the two are on
// different lines, which is where a comma is forgotten and an alias is not.

/// Words that never stand for a column or an alias in a select item.
static OPERAND_STOPS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "and or not in is like ilike rlike regexp similar between exists any all some case when then else over \
         partition by order filter within group distinct interval date time timestamp timestamp_ntz timestamp_ltz \
         timestamp_tz at zone collate escape asc desc nulls first last rows range groups unbounded preceding \
         following current row ignore respect except exclude rename replace",
    )
});

fn lint_select_list(o: &mut LintOut, b: &LintBlock) {
    let start = b.head();
    let end = (start..b.to)
        .find(|&i| {
            let t = &b.toks[i];
            t.depth == b.depth && (t.lower == "from" || (t.kind == LKind::Word && FROM_ENDS.contains(t.lower.as_str())))
        })
        .unwrap_or(b.to);
    if start >= end {
        return;
    }
    // A comma left before the FROM, or two in a row.
    for i in start..end {
        let t = &b.toks[i];
        if t.depth != b.depth || t.text != "," {
            continue;
        }
        if i + 1 == end && end < b.to {
            o.add_toks(
                "trailing-comma",
                "warn",
                {
                    let next = b.toks[end].text.to_uppercase();
                    tr(
                        format!("Extra comma: it expects one more column, and the {next} that follows is not one."),
                        format!("Virgule en trop : elle attend une colonne de plus, et le {next} qui suit ne l'est pas."),
                    )
                },
                t,
                t,
            );
        } else if i + 1 < end && b.toks[i + 1].depth == b.depth && b.toks[i + 1].text == "," {
            o.add_toks("double-comma", "warn", tr("Two commas in a row: a column is missing between the two.", "Deux virgules de suite : il manque une colonne entre les deux."), t, &b.toks[i + 1]);
        }
    }
    let mut item_start = start;
    for i in start..=end {
        if i < end && !(b.toks[i].depth == b.depth && b.toks[i].text == ",") {
            continue;
        }
        lint_item_operands(o, b, item_start, i);
        item_start = i + 1;
    }
}

/// One thing an item says: a name, a literal or a bracket.
#[derive(Clone, Copy, Default)]
struct Operand {
    last: usize,
    /// A bare name or literal: the only operand a newline says anything about.
    plain: bool,
    call: bool,
}

fn lint_item_operands(o: &mut LintOut, b: &LintBlock, from: usize, to: usize) {
    let mut prev: Option<Operand> = None;
    // The token before was a `.` or a `:`, so this one belongs to the operand.
    let mut attach = false;
    let (mut as_seen, mut aliased) = (false, false);
    let mut events = 0;

    let report = |o: &mut LintOut, a: Operand, at: usize, call: bool, aliased: bool, events: usize| {
        let (first, z) = (&b.toks[a.last], &b.toks[at]);
        let sure = call || aliased || events >= 2;
        if !sure && !(a.plain && o.x.s[first.end..z.at].contains('\n')) {
            return; // `a b` on one line: an alias, and a fine one
        }
        let (level, msg) = if sure {
            (
                "warn",
                tr(
                    format!("Missing comma? Two columns follow each other without a comma, and « {} » cannot be an alias.", z.text),
                    format!("Virgule oubliée ? Deux colonnes se suivent sans virgule, et « {} » ne peut pas être un alias.", z.text),
                ),
            )
        } else {
            ("info", tr(format!("Missing comma? « {} » is read as the alias of « {} ».", z.text, first.text), format!("Virgule oubliée ? « {} » est lu comme l'alias de « {} ».", z.text, first.text)))
        };
        o.add_toks("missing-comma", level, msg, first, z);
    };

    let mut i = from;
    while i < to {
        let t = &b.toks[i];
        if t.depth != b.depth {
            i += 1;
            continue;
        }
        let word = t.kind == LKind::Word;
        if attach {
            // `a.b`, `x::int`, `v:path`: the same operand goes on.
            if t.text == ":" {
                i += 1;
                continue;
            }
            attach = false;
            let p = prev.get_or_insert_with(Operand::default);
            p.last = i;
            p.call = false;
            if t.text == "(" {
                p.last = skip_group(b, i);
                p.plain = false;
                i = p.last;
            }
        } else if t.text == "." || t.text == ":" {
            attach = true;
        } else if word && t.lower == "as" {
            as_seen = true;
            prev = None;
        } else if word && matches!(t.lower.as_str(), "end" | "null" | "true" | "false") {
            prev = Some(Operand { last: i, ..Default::default() });
        } else if word && OPERAND_STOPS.contains(t.lower.as_str()) {
            prev = None;
        } else if t.text == "(" {
            // Arguments right after a name are a call, one operand with it.
            match prev.as_mut() {
                Some(p) if p.last + 1 == i && !p.call && is_name_tok(&b.toks[i - 1]) => {
                    p.call = true;
                    p.plain = false;
                    p.last = skip_group(b, i);
                }
                _ => prev = Some(Operand { last: skip_group(b, i), ..Default::default() }),
            }
            i = prev.unwrap().last;
        } else if is_name_tok(t) || t.kind == LKind::Str || is_number_tok(t) {
            if as_seen && !aliased {
                aliased = true;
                prev = Some(Operand { last: i, ..Default::default() });
                i += 1;
                continue;
            }
            if let Some(p) = prev {
                events += 1;
                let call = i + 1 < to && b.toks[i + 1].text == "(" && b.toks[i + 1].depth == b.depth && is_name_tok(t);
                report(o, p, i, call, aliased, events);
            }
            prev = Some(Operand { last: i, plain: true, call: false });
        } else {
            // An operator, a star: what comes after is not an operand touching one.
            prev = None;
        }
        i += 1;
    }
}

/// The index of the parenthesis that closes the one at i.
fn skip_group(b: &LintBlock, i: usize) -> usize {
    (i + 1..b.to).find(|&j| b.toks[j].depth == b.depth && b.toks[j].text == ")").unwrap_or(b.to - 1)
}

fn is_name_tok(t: &LintTok) -> bool {
    match t.kind {
        LKind::Quoted | LKind::Var => true,
        LKind::Word => !is_number_tok(t) && !OPERAND_STOPS.contains(t.lower.as_str()),
        _ => false,
    }
}

fn is_number_tok(t: &LintTok) -> bool {
    t.kind == LKind::Word && t.text.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

// ---- columns the tables do not have ------------------------------------------
//
// This rests on the scope, which follows a column from an input's schema
// through CTEs and subqueries, and keeps its rule: only what could be read is
// judged. A SELECT whose FROM holds anything the scope could not follow is not
// checked at all, because a column missing from a list that is itself
// incomplete is not a finding. And a word is reported only when it can be
// nothing else.

/// The words that sit where a column could, and are not one.
static NOT_COLUMNS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set(
        "and or not in is like ilike rlike regexp similar between exists any all some case when then else end over \
         partition by order group having where qualify filter within distinct on using as asc desc nulls first last \
         rows range groups unbounded preceding following current row ignore respect except exclude rename replace \
         limit offset fetch next only top with recursive union intersect minus null true false default escape \
         collate to for from both leading trailing interval date time timestamp timestamp_ntz timestamp_ltz \
         timestamp_tz at zone year quarter month week day hour minute second millisecond microsecond nanosecond \
         dayofweek dayofyear dow doy epoch epoch_second epoch_millisecond yy yyyy mm dd hh mi ss current_date \
         current_time current_timestamp current_user current_role current_database current_schema \
         current_warehouse localtime localtimestamp sysdate systimestamp array object map struct variant cast",
    )
});

/// What a FROM may hold that adds, removes or renames columns in a way the
/// scope does not read.
static BLOCKS_WE_CANNOT_FOLLOW: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set("pivot unpivot match_recognize tablesample sample changes before lateral flatten table unnest window")
});

static JOIN_STARTS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| word_set("join left right inner outer full cross natural lateral"));

/// Checks the column names of every query in the text against the inputs'
/// schemas.
fn lint_columns(o: &mut LintOut, s: &str, inputs: &[InputSchema]) {
    if inputs.is_empty() {
        return;
    }
    let (clean, mask) = mask_sql(s);
    let r = Resolver { clean: &clean, mask: &mask, inputs, caret: None };
    for st in r.statements() {
        if r.starts_query(st) {
            check_query(&r, o, st, None, &ScopeKnown::default(), 0);
        }
    }
}

/// What a nested query may reach in the one around it, and whether that is all
/// of it.
#[derive(Clone, Default)]
struct ScopeKnown {
    rels: Vec<Rc<Relation>>,
    ok: bool,
}

fn check_query(r: &Resolver, o: &mut LintOut, body: Span, mut env: Env, outer: &ScopeKnown, depth: usize) {
    if depth > MAX_SCOPE_DEPTH {
        return;
    }
    let sh = r.shape_of(body);
    for d in &sh.ctes {
        let node = super::scope::CteNode::new(d, env.clone(), sh.recursive);
        let inner = if sh.recursive { Some(node.clone()) } else { env.clone() };
        check_query(r, o, d.body, inner, &ScopeKnown::default(), depth + 1);
        env = Some(node);
    }
    for b in &sh.branches {
        if let Some(p) = b.paren {
            check_query(r, o, p, env.clone(), outer, depth + 1);
            continue;
        }
        if b.has_select {
            check_branch(r, o, b, &env, outer, depth);
        }
    }
}

fn check_branch(r: &Resolver, o: &mut LintOut, b: &super::scope::Branch, env: &Env, outer: &ScopeKnown, depth: usize) {
    let rels = r.relations_of(b, env, 0);
    let mut ok = !rels.is_empty() || !outer.rels.is_empty();
    if rels.iter().any(|rel| !rel.notes.is_empty() || rel.cols.is_empty() || rel.kind == "unknown") {
        ok = false;
    }
    ok = ok && (outer.rels.is_empty() || outer.ok);
    for rf in r.rel_refs(b) {
        if let Some(sub) = rf.sub {
            check_query(r, o, sub, env.clone(), &ScopeKnown::default(), depth + 1);
        }
    }
    if b.from.s >= 0 {
        if r.tokens(b.from).iter().any(|t| t.kind == b'w' && BLOCKS_WE_CANNOT_FOLLOW.contains(r.lower(t).as_str())) {
            ok = false;
        }
        if r.tokens(Span { s: b.from.e, e: b.span.e }).iter().any(|t| r.is(t, "window")) {
            ok = false;
        }
    }
    let mut all = rels.clone();
    all.extend(outer.rels.iter().cloned());
    let mut scope = ColumnScope {
        r,
        env: env.clone(),
        depth,
        rels: all,
        known: ok,
        aliases: list_aliases(&r.clean[b.items.su()..b.items.eu()]),
    };
    scope.scan(o, b.items);
    if b.from.s >= 0 {
        // The conditions of the joins are in the FROM, among the table names.
        let toks: Vec<Tk> = r.tokens(b.from);
        for (k, t) in toks.iter().enumerate() {
            if !r.is(t, "on") {
                continue;
            }
            let end = toks[k + 1..]
                .iter()
                .find(|n| n.kind == b',' || (n.kind == b'w' && JOIN_STARTS.contains(r.lower(n).as_str())))
                .map(|n| n.s as i64)
                .unwrap_or(b.from.e);
            scope.scan(o, Span { s: t.e as i64, e: end });
        }
        scope.scan(o, Span { s: b.from.e, e: b.span.e });
    }
}

struct ColumnScope<'r, 'a> {
    r: &'r Resolver<'a>,
    env: Env,
    depth: usize,
    rels: Vec<Rc<Relation>>,
    known: bool,
    aliases: HashSet<String>,
}

impl ColumnScope<'_, '_> {
    /// Reads the words of a span for column names. A query in brackets is
    /// checked as a query of its own, with this one's tables in reach.
    fn scan(&mut self, o: &mut LintOut, s: Span) {
        let m = self.r.mask.as_bytes();
        let e = s.eu();
        let mut i = s.su();
        while i < e && i < m.len() {
            let ch = m[i];
            if ch == b'\'' {
                // A string: its content is blanked to x, so the next quote ends it.
                match m[i + 1..].iter().position(|&c| c == b'\'') {
                    Some(j) => i += j + 2,
                    None => return,
                }
            } else if ch == b'(' {
                let end = self.r.close_of(i, e);
                let inner = sp(i + 1, end);
                if self.r.starts_query(inner) {
                    let known = ScopeKnown { rels: self.rels.clone(), ok: self.known };
                    check_query(self.r, o, inner, self.env.clone(), &known, self.depth + 1);
                    i = end + 1;
                } else {
                    i += 1;
                }
            } else if ch == b'"' || is_ident_byte(ch) || ch >= 0x80 {
                let start = i;
                let mut segs: Option<Vec<(usize, usize)>> = Some(Vec::new());
                loop {
                    let seg_start = i;
                    if m[i] == b'"' {
                        match m[i + 1..].iter().position(|&c| c == b'"') {
                            Some(j) => i += j + 2,
                            None => return,
                        }
                    } else {
                        while i < e && (is_ident_byte(m[i]) || m[i] == b'{' || m[i] == b'}' || m[i] >= 0x80) {
                            i += 1;
                        }
                    }
                    segs.as_mut().unwrap().push((seg_start, i));
                    if i + 1 < e
                        && m[i] == b'.'
                        && (m[i + 1] == b'"' || is_ident_byte(m[i + 1]) || m[i + 1] == b'*' || m[i + 1] >= 0x80)
                    {
                        i += 1;
                        if m[i] == b'*' {
                            i += 1;
                            segs = None;
                            break;
                        }
                        continue;
                    }
                    break;
                }
                if let Some(segs) = segs {
                    self.word(o, start, i, &segs, s);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Judges one name, written as a chain of segments.
    fn word(&self, o: &mut LintOut, start: usize, end: usize, segs: &[(usize, usize)], s: Span) {
        if !self.known {
            return;
        }
        let clean = self.r.clean;
        let m = self.r.mask;
        let first = &clean[segs[0].0..segs[0].1];
        if first.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return;
        }
        if segs.iter().any(|&(a, b)| clean[a..b].contains(['$', '{', '}'])) {
            return;
        }
        // What is around it says it is not a column: a call, a named argument,
        // an index, the type after `::`, the path after `:`, the name after AS.
        let after = next_significant(m, end, s.eu());
        if after == b'(' || after == b'[' || m[end..s.eu().min(m.len())].trim_start().starts_with("=>") {
            return;
        }
        let before = previous_significant(m, start, s.su());
        if before == b':' || before == b'.' {
            return;
        }
        if matches!(previous_word(m, start, s.su()).as_str(), "as" | "over" | "interval") {
            return;
        }
        let (name, q) = if segs.len() == 1 {
            (unquote_ident(first), None)
        } else {
            let qual = unquote_ident(first);
            match self.rels.iter().find(|rel| rel.answers_to(&qual)) {
                // A schema, a struct, a function's namespace: not judged.
                None => return,
                Some(q) => (unquote_ident(&clean[segs[1].0..segs[1].1]), Some(q.clone())),
            }
        };
        match &q {
            Some(q) => {
                if q.find(&name).is_some() {
                    return;
                }
            }
            None => {
                if self.aliases.contains(&name.to_lowercase())
                    || self.rels.iter().any(|rel| rel.find(&name).is_some())
                    || NOT_COLUMNS.contains(name.to_lowercase().as_str())
                {
                    return;
                }
            }
        }
        let cols: Vec<Rc<Relation>> = match &q {
            Some(q) => vec![q.clone()],
            None => self.rels.clone(),
        };
        let rels = describe_rels(&cols);
        let mut msg = tr(format!("« {name} » is not a column of {rels}."), format!("« {name} » n'est pas une colonne de {rels}."));
        if q.is_none() && cols.len() > 1 {
            msg = tr(format!("« {name} » is a column of none of the tables read here ({rels})."), format!("« {name} » n'est une colonne d'aucune des tables lues ici ({rels})."));
        }
        let near = nearest_column(&name, &cols);
        if !near.is_empty() {
            msg += &tr(format!(" Maybe « {near} »?"), format!(" Peut-être « {near} » ?"));
        }
        // The mark is on the column's own name, not on its qualifier.
        let (at, to) = if segs.len() > 1 { segs[1] } else { (start, end) };
        o.add("unknown-column", "warn", msg, at, to);
    }
}

fn describe_rels(rels: &[Rc<Relation>]) -> String {
    let mut seen = HashSet::new();
    rels.iter()
        .map(|r| r.label.as_str())
        .filter(|n| !n.is_empty() && seen.insert(*n))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The column a name is most likely a slip of: one or two letters off, or the
/// same letters in another case.
fn nearest_column(name: &str, rels: &[Rc<Relation>]) -> String {
    let (mut best, mut best_d) = (String::new(), 3);
    let low = name.to_lowercase();
    let limit = (low.chars().count() / 4).max(1);
    for rel in rels {
        for col in &rel.cols {
            let d = edit_distance(&low, &col.name.to_lowercase());
            // Short names are one letter from everything.
            if d < best_d && d <= limit {
                best = col.name.clone();
                best_d = d;
            }
        }
    }
    best
}

pub fn edit_distance(a: &str, b: &str) -> usize {
    let x: Vec<char> = a.chars().collect();
    let y: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=y.len()).collect();
    for i in 1..=x.len() {
        let mut cur = vec![i; y.len() + 1];
        for j in 1..=y.len() {
            let cost = usize::from(x[i - 1] != y[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[y.len()]
}

fn is_blank_byte(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn next_significant(m: &str, at: usize, limit: usize) -> u8 {
    m.as_bytes()[at.min(m.len())..limit.min(m.len())].iter().copied().find(|&c| !is_blank_byte(c)).unwrap_or(0)
}

fn previous_significant(m: &str, at: usize, floor: usize) -> u8 {
    let b = m.as_bytes();
    (floor..at.min(b.len())).rev().map(|i| b[i]).find(|&c| !is_blank_byte(c)).unwrap_or(0)
}

/// The word that ends right before `at`, lower-cased.
fn previous_word(m: &str, at: usize, floor: usize) -> String {
    let b = m.as_bytes();
    let mut end = at;
    while end > floor && is_blank_byte(b[end - 1]) {
        end -= 1;
    }
    let mut start = end;
    while start > floor && is_ident_byte(b[start - 1]) {
        start -= 1;
    }
    m[start..end].to_ascii_lowercase()
}

#[cfg(test)]
mod tests;
