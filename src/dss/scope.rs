//! What a query can name at the caret: the tables, the CTEs, the columns.
//!
//! With a FROM already written, offering every column of every input is noise,
//! and with a WITH in front of it it is wrong: the final SELECT reads `base`,
//! whose columns are whatever `base` selects. So the scope is worked out from
//! the text — which relations the enclosing SELECT reads, and for a CTE or a
//! subquery what its own SELECT puts out, followed down to the inputs' declared
//! schemas.
//!
//! The rule of `sqlcols` holds: what could not be read is said (notes), never
//! filled in with a guess.
//!
//! Everything works on positions in one text, comments blanked, so the span of
//! a CTE's body and the span of the caret's SELECT are comparable.

use crate::i18n::tr;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

use serde::Serialize;

use super::completion::InputSchema;
use super::sqlcols::{ColumnRef, read_item, split_alias};
use super::sqlformat::KeywordCase;
use super::sqltext::*;

/// A question about the caret: the text as it is being typed.
#[derive(Clone, Debug, Default)]
pub struct ScopeAsk {
    pub text: String,
    /// A UTF-16 offset, which is what the browser's selectionStart is.
    pub caret: usize,
    /// "columns" or "tables" when the person said which; empty leaves it to the
    /// clause the caret is in.
    pub ask: String,
    /// The text is a query. Python and R get every input and no CTE.
    pub sql: bool,
    pub inputs: Vec<InputSchema>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What can be completed at the caret.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Scope {
    /// "columns", "tables", "any" (no clause to decide by), or "none" (an alias
    /// is being typed, where neither is meant).
    pub want: String,
    /// The enclosing SELECT has no FROM yet, so the columns are those of
    /// everything in reach rather than of what it reads.
    #[serde(skip_serializing_if = "is_false")]
    pub open: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<ScopeTable>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<ScopeRelation>,
    /// The names the FROM gives what it reads, offered with the tables when they
    /// are asked for by `::`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<ScopeAlias>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Something a FROM or a JOIN can name: an input, or a CTE declared above.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ScopeTable {
    /// "input" or "cte".
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dataset: String,
    /// Set when the input's table name is readable: `name` is then that.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub table: String,
}

/// One thing the query reads and the columns it hands over.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ScopeRelation {
    pub label: String,
    /// "input", "cte" or "subquery".
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dataset: String,
    /// What a column must be written after, when several relations are read and
    /// the name alone would not say which.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    pub columns: Vec<ScopeColumn>,
}

/// A name a FROM gives to a table or a subquery.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ScopeAlias {
    /// As written in the FROM, quotes included.
    pub name: String,
    pub label: String,
    /// The real name behind the alias: the table, the CTE.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
}

/// One column in scope. Type and comment are carried through every hop that
/// only renames the column; a column computed on the way is marked, and says
/// what it reads.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ScopeColumn {
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(skip_serializing_if = "is_false")]
    pub derived: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub via: String,
}

impl Scope {
    /// Writes the columns and the tables an input provides in the case asked
    /// for. A name in quotes keeps its case, since to the database `"Client"`
    /// and `client` are two names; a CTE or an alias is the person's own
    /// spelling and is left as written.
    pub fn recase(&mut self, c: KeywordCase) {
        let one = |name: &str| -> String {
            if name.contains(['"', '`', '[']) {
                return name.to_string();
            }
            match c {
                KeywordCase::Upper => name.to_uppercase(),
                _ => name.to_lowercase(),
            }
        };
        if c == KeywordCase::Keep {
            return;
        }
        for t in &mut self.tables {
            if t.kind == "input" {
                t.name = one(&t.name);
            }
        }
        for rel in &mut self.relations {
            for col in &mut rel.columns {
                col.name = one(&col.name);
            }
        }
    }
}

/// What can be completed at the caret.
pub fn scope_at(a: &ScopeAsk) -> Scope {
    if !a.sql {
        return plain_scope(a);
    }
    let pos = byte_offset(&a.text, a.caret);
    let (clean, mask) = mask_sql(&a.text);
    let r = Resolver { clean: &clean, mask: &mask, inputs: &a.inputs, caret: Some(pos) };

    let stmt = r.statement_at(pos);
    let blocks = r.blocks_at(stmt, pos);

    // Walk from the outermost query in, carrying the CTEs each level declares.
    // `visible` marks whether the level above can be read from the one below:
    // a subquery in a WHERE sees the outer FROM, a derived table or a CTE's body
    // does not.
    struct Level {
        br: Branch,
        env: Env,
        visible: bool,
    }
    let mut levels: Vec<Level> = Vec::new();
    let mut env: Env = None;
    for (bi, blk) in blocks.iter().enumerate() {
        let sh = r.shape_of(*blk);
        let in_cte = sh.ctes.iter().rposition(|d| pos as i64 >= d.body.s && pos as i64 <= d.body.e);
        for (k, d) in sh.ctes.iter().enumerate() {
            let node = CteNode::new(d, env.clone(), sh.recursive);
            if let Some(ic) = in_cte {
                if k >= ic {
                    // The CTE the caret is in sees the ones above it, and itself
                    // only when the WITH is recursive.
                    if k == ic && sh.recursive {
                        env = Some(node);
                    }
                    break;
                }
            }
            env = Some(node);
        }
        let br = sh.branch_at(pos);
        let mut correlated = false;
        if bi + 1 < blocks.len() && in_cte.is_none() {
            let open = blocks[bi + 1].s as i64 - 1;
            correlated = !(br.from.s >= 0 && open >= br.from.s && open < br.from.e);
        }
        levels.push(Level { br, env: env.clone(), visible: correlated });
    }
    let inner = levels.last().unwrap();

    let mut scope = Scope::default();
    let clause = r.clause_at(&inner.br, pos);
    scope.want = if a.ask == "columns" || a.ask == "tables" {
        a.ask.clone()
    } else if !inner.br.has_select {
        "any".into()
    } else {
        match clause {
            "table" => "tables",
            "after" => "none",
            "pre" => "any",
            _ => "columns",
        }
        .into()
    };
    let qualifier = qualifier_at(&clean, pos);
    if scope.want == "tables" && !qualifier.is_empty() {
        scope.want = "none".into();
    }
    if scope.want == "none" {
        return scope;
    }
    if scope.want == "tables" || scope.want == "any" {
        scope.tables = r.tables_in(&inner.env);
    }

    // The relations the caret can read, innermost first.
    let mut rels: Vec<Rc<Relation>> = Vec::new();
    let (mut no_from, mut joined) = (false, false);
    for i in (0..levels.len()).rev() {
        let lv = &levels[i];
        if i < levels.len() - 1 && !lv.visible {
            break;
        }
        if lv.br.from.s >= 0 && lv.br.has_select {
            let own = r.relations_of(&lv.br, &lv.env, 0);
            joined = joined || own.len() > 1;
            rels.extend(own);
        } else if i == levels.len() - 1 {
            no_from = true;
        }
    }
    if no_from && rels.is_empty() {
        scope.open = true;
        rels = r.reach(&inner.env);
    }
    if scope.want == "tables" {
        // Only the names the FROM gave: what it reads is not asked about here.
        for rel in &rels {
            if !rel.alias.is_empty() {
                scope.aliases.push(ScopeAlias {
                    name: rel.written.clone(),
                    label: rel.label.clone(),
                    target: rel.target.clone(),
                });
            }
        }
        return scope;
    }
    if scope.open && scope.want == "columns" {
        scope.notes.push(tr("No FROM here: the columns of every input and CTE in scope.", "Pas de FROM ici : les colonnes de toutes les entrées et CTE à portée.").into());
    }
    if !qualifier.is_empty() {
        let named: Vec<Rc<Relation>> = rels.iter().filter(|r| r.answers_to(&qualifier)).cloned().collect();
        if !named.is_empty() {
            rels = named;
        } else {
            scope.notes.push(tr(
                format!("« {qualifier} » is neither an alias nor a table of this query: every column in scope."),
                format!("« {qualifier} » n'est ni un alias ni une table de cette requête : toutes les colonnes à portée."),
            ));
        }
    }
    // Qualified only once a FROM joins several relations: a correlated subquery
    // reading one table resolves a bare name to its own.
    let qualify = joined && rels.len() > 1 && !scope.open && qualifier.is_empty();
    for rel in &rels {
        scope.notes.extend(rel.notes.iter().cloned());
        if !rel.cols.is_empty() {
            scope.relations.push(ScopeRelation {
                label: rel.label.clone(),
                kind: rel.kind.clone(),
                dataset: rel.dataset.clone(),
                prefix: if qualify { rel.written.clone() } else { String::new() },
                columns: rel.cols.clone(),
            });
        }
    }
    scope.notes = unique_strings(std::mem::take(&mut scope.notes));
    scope
}

/// The answer for code that is not a query: every input's columns and tables.
fn plain_scope(a: &ScopeAsk) -> Scope {
    let mut s = Scope { want: "any".into(), ..Default::default() };
    if a.ask == "columns" || a.ask == "tables" {
        s.want = a.ask.clone();
    }
    for input in &a.inputs {
        let name = if input.table.is_empty() { &input.dataset } else { &input.table };
        s.tables.push(ScopeTable {
            kind: "input".into(),
            name: name.clone(),
            dataset: input.dataset.clone(),
            table: input.table.clone(),
        });
        let cols = input_columns(input);
        if !cols.is_empty() {
            s.relations.push(ScopeRelation {
                label: input.dataset.clone(),
                kind: "input".into(),
                dataset: input.dataset.clone(),
                prefix: String::new(),
                columns: cols,
            });
        }
    }
    if s.want == "tables" {
        s.relations.clear();
    }
    if s.want == "columns" {
        s.tables.clear();
    }
    s
}

// ---- reading the text ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub s: i64,
    pub e: i64,
}

pub(crate) fn sp(s: usize, e: usize) -> Span {
    Span { s: s as i64, e: e as i64 }
}

impl Span {
    pub fn su(&self) -> usize {
        self.s.max(0) as usize
    }
    pub fn eu(&self) -> usize {
        self.e.max(0) as usize
    }
}

/// Reads one text. `clean` has the comments blanked; `mask` has the contents of
/// strings and quoted names blanked as well, so that what looks like syntax in
/// it is syntax — and both are the length of the original, so a position in
/// one is a position in the other.
pub(crate) struct Resolver<'a> {
    pub clean: &'a str,
    pub mask: &'a str,
    pub inputs: &'a [InputSchema],
    /// The byte offset being completed: the table name under it is being typed,
    /// not read, and would only be reported as unknown.
    pub caret: Option<usize>,
}

/// Blanks what is not code, keeping every offset where it was. Blanked bytes
/// are ASCII, so a multi-byte character inside a string or a comment becomes
/// as many blanks as it had bytes and every position stays put.
pub(crate) fn mask_sql(text: &str) -> (String, String) {
    let t = text.as_bytes();
    let mut c = t.to_vec();
    let mut m = t.to_vec();
    let blank = |b: &mut Vec<u8>, from: usize, to: usize, with: u8| {
        for x in &mut b[from..to.min(t.len())] {
            if *x != b'\n' {
                *x = with;
            }
        }
    };
    let mut i = 0;
    while i < t.len() {
        if t[i] == b'\'' || t[i] == b'"' {
            let q = t[i];
            let fill = if q == b'"' { b'_' } else { b'x' };
            let mut j = i + 1;
            while j < t.len() {
                if t[j] == q {
                    if j + 1 < t.len() && t[j + 1] == q {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            blank(&mut m, i + 1, j, fill);
            i = j + 1;
        } else if t[i..].starts_with(b"--") {
            let mut j = i;
            while j < t.len() && t[j] != b'\n' {
                j += 1;
            }
            blank(&mut c, i, j, b' ');
            blank(&mut m, i, j, b' ');
            i = j;
        } else if t[i..].starts_with(b"/*") {
            let end = find_bytes(&t[i + 2..], b"*/").map(|j| i + 2 + j + 2).unwrap_or(t.len());
            blank(&mut c, i, end, b' ');
            blank(&mut m, i, end, b' ');
            i = end;
        } else {
            i += 1;
        }
    }
    // A comment or a string can cut a character only at its own quote or dash,
    // which are ASCII; what is left of a split character is never produced.
    (String::from_utf8_lossy(&c).into_owned(), String::from_utf8_lossy(&m).into_owned())
}

/// Turns the browser's UTF-16 offset into a byte offset.
pub fn byte_offset(s: &str, u16: usize) -> usize {
    let mut n = 0;
    for (i, ch) in s.char_indices() {
        if n >= u16 {
            return i;
        }
        n += ch.len_utf16();
    }
    s.len()
}

/// A piece of the top level of a span: a word, a comma, or a whole bracket
/// (kind '(') taken as one piece.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tk {
    pub s: usize,
    pub e: usize,
    pub kind: u8,
    pub closed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CteDef {
    pub name: String,
    pub cols: Vec<String>,
    pub body: Span,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Branch {
    pub span: Span,
    pub has_select: bool,
    /// The select list, and `items` the part of it after DISTINCT or TOP n.
    pub list: Span,
    pub items: Span,
    /// The FROM clause's content; `from.s` is -1 when there is none.
    pub from: Span,
    /// Set for a branch that is only a bracketed query.
    pub paren: Option<Span>,
}

pub(crate) struct QueryShape {
    pub ctes: Vec<CteDef>,
    pub recursive: bool,
    pub branches: Vec<Branch>,
}

impl QueryShape {
    /// The branch of a set operation the caret is in.
    pub(crate) fn branch_at(&self, pos: usize) -> Branch {
        let mut got = &self.branches[0];
        for b in &self.branches {
            if b.span.s <= pos as i64 {
                got = b;
            }
        }
        got.clone()
    }
}

static CLAUSE_ENDS: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| word_set("where group having order limit window qualify fetch offset returning"));

static AFTER_TABLE: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    word_set("on using join left right inner outer full cross natural lateral tablesample pivot unpivot window")
});

pub(crate) const MAX_SCOPE_DEPTH: usize = 8;

impl<'a> Resolver<'a> {
    fn mb(&self) -> &[u8] {
        self.mask.as_bytes()
    }

    /// The statement the caret is in: a script's statements are cut on the
    /// semicolons at the top level.
    pub(crate) fn statement_at(&self, pos: usize) -> Span {
        let m = self.mb();
        let mut st = sp(0, m.len());
        let mut depth = 0;
        for (i, &c) in m.iter().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' if depth > 0 => depth -= 1,
                b';' if depth == 0 => {
                    if i < pos {
                        st.s = i as i64 + 1;
                    } else {
                        st.e = i as i64;
                        return st;
                    }
                }
                _ => {}
            }
        }
        st
    }

    /// The text cut on the semicolons that are not inside brackets.
    pub(crate) fn statements(&self) -> Vec<Span> {
        let mut out = Vec::new();
        let (mut depth, mut start) = (0, 0);
        for (i, &c) in self.mb().iter().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' if depth > 0 => depth -= 1,
                b';' if depth == 0 => {
                    out.push(sp(start, i));
                    start = i + 1;
                }
                _ => {}
            }
        }
        out.push(sp(start, self.mask.len()));
        out
    }

    /// The queries the caret is inside, outermost first: the statement, then
    /// every bracket opening a SELECT or a WITH still open at the caret.
    pub(crate) fn blocks_at(&self, stmt: Span, pos: usize) -> Vec<Span> {
        let m = self.mb();
        let mut blocks = vec![stmt];
        let mut stack = Vec::new();
        let mut i = stmt.su();
        while i < pos && i < m.len() {
            match m[i] {
                b'(' => stack.push(i),
                b')' => {
                    stack.pop();
                }
                _ => {}
            }
            i += 1;
        }
        for open in stack {
            let inner = sp(open + 1, self.close_of(open, stmt.eu()));
            if self.starts_query(inner) {
                blocks.push(inner);
            }
        }
        blocks
    }

    /// Where the bracket at `open` closes, or `limit` when it never does.
    pub fn close_of(&self, open: usize, limit: usize) -> usize {
        let m = self.mb();
        let mut depth = 0;
        let mut i = open;
        while i < limit && i < m.len() {
            match m[i] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return i;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        limit
    }

    /// The span opens with SELECT or WITH.
    pub fn starts_query(&self, s: Span) -> bool {
        let m = self.mb();
        let mut i = s.su();
        let e = s.eu().min(m.len());
        while i < e && matches!(m[i], b' ' | b'\t' | b'\n' | b'\r' | b'(') {
            i += 1;
        }
        if i >= e {
            return false;
        }
        let rest = &self.mask[i..e];
        has_word_prefix(rest, "select") || has_word_prefix(rest, "with")
    }

    pub fn tokens(&self, s: Span) -> Vec<Tk> {
        let m = self.mb();
        let mut out = Vec::new();
        let e = s.eu();
        let mut i = s.su();
        while i < e && i < m.len() {
            let c = m[i];
            match c {
                b' ' | b'\t' | b'\n' | b'\r' | b';' | b')' => i += 1,
                b',' => {
                    out.push(Tk { s: i, e: i + 1, kind: b',', closed: false });
                    i += 1;
                }
                b'(' => {
                    let end = self.close_of(i, e);
                    let closed = end < e && m[end] == b')';
                    let stop = if closed { end + 1 } else { end };
                    out.push(Tk { s: i, e: stop, kind: b'(', closed });
                    i = stop;
                }
                _ => {
                    let mut j = i;
                    while j < e && !b" \t\n\r(),;".contains(&m[j]) {
                        j += 1;
                    }
                    out.push(Tk { s: i, e: j, kind: b'w', closed: false });
                    i = j;
                }
            }
        }
        out
    }

    pub fn is(&self, t: &Tk, word: &str) -> bool {
        t.kind == b'w' && self.mask[t.s..t.e].eq_ignore_ascii_case(word)
    }

    pub fn lower(&self, t: &Tk) -> String {
        self.mask[t.s..t.e].to_ascii_lowercase()
    }

    /// What is inside a bracket token.
    pub(crate) fn inner(&self, t: &Tk) -> Span {
        if t.closed { sp(t.s + 1, t.e - 1) } else { sp(t.s + 1, t.e) }
    }

    pub fn shape_of(&self, s: Span) -> QueryShape {
        let toks = self.tokens(s);
        let mut sh = QueryShape { ctes: Vec::new(), recursive: false, branches: Vec::new() };
        let mut main_s = s.su();
        if !toks.is_empty() && self.is(&toks[0], "with") {
            let mut i = 1;
            if i < toks.len() && self.is(&toks[i], "recursive") {
                sh.recursive = true;
                i += 1;
            }
            while i < toks.len() {
                let start = i;
                if toks[i].kind != b'w' {
                    break;
                }
                let mut def =
                    CteDef { name: unquote_ident(&self.clean[toks[i].s..toks[i].e]), cols: Vec::new(), body: Span::default() };
                i += 1;
                if i < toks.len() && toks[i].kind == b'(' {
                    let inn = self.inner(&toks[i]);
                    for c in split_top_level(&self.clean[inn.su()..inn.eu()], b',') {
                        def.cols.push(unquote_ident(c.trim()));
                    }
                    i += 1;
                }
                if i >= toks.len() || !self.is(&toks[i], "as") {
                    i = start;
                    break;
                }
                i += 1;
                while i < toks.len() && (self.is(&toks[i], "not") || self.is(&toks[i], "materialized")) {
                    i += 1;
                }
                if i >= toks.len() || toks[i].kind != b'(' {
                    i = start;
                    break;
                }
                def.body = self.inner(&toks[i]);
                sh.ctes.push(def);
                i += 1;
                if i < toks.len() && toks[i].kind == b',' {
                    i += 1;
                    continue;
                }
                break;
            }
            main_s = if i < toks.len() { toks[i].s } else { s.eu() };
        }
        let main = sp(main_s, s.eu());
        let mut cut = main.su();
        for t in self.tokens(main) {
            if t.kind == b'w'
                && (self.is(&t, "union") || self.is(&t, "intersect") || self.is(&t, "except") || self.is(&t, "minus"))
            {
                sh.branches.push(self.branch_of(sp(cut, t.s)));
                cut = t.e;
            }
        }
        sh.branches.push(self.branch_of(sp(cut, main.eu())));
        sh
    }

    pub(crate) fn branch_of(&self, s: Span) -> Branch {
        let mut b = Branch { span: s, from: Span { s: -1, e: -1 }, ..Default::default() };
        let toks = self.tokens(s);
        let Some(si) = toks.iter().position(|t| self.is(t, "select")) else {
            if toks.len() == 1 && toks[0].kind == b'(' {
                b.paren = Some(self.inner(&toks[0]));
            }
            return b;
        };
        b.has_select = true;
        b.list.s = toks[si].e as i64;
        let mut k = si + 1;
        while k < toks.len() {
            if self.is(&toks[k], "distinct") || self.is(&toks[k], "all") {
                k += 1;
                if k + 1 < toks.len() && self.is(&toks[k], "on") && toks[k + 1].kind == b'(' {
                    k += 2;
                }
                continue;
            }
            if self.is(&toks[k], "top") && k + 1 < toks.len() {
                k += 2;
                continue;
            }
            break;
        }
        b.items.s = if k > si + 1 { toks[k - 1].e as i64 } else { toks[si].e as i64 };
        b.list.e = s.e;
        b.items.e = s.e;
        for f in si + 1..toks.len() {
            if !self.is(&toks[f], "from") || (f > 0 && self.is(&toks[f - 1], "distinct")) {
                continue;
            }
            b.list.e = toks[f].s as i64;
            b.items.e = toks[f].s as i64;
            b.from = Span { s: toks[f].e as i64, e: s.e };
            for g in &toks[f + 1..] {
                if g.kind == b'w' && CLAUSE_ENDS.contains(self.lower(g).as_str()) {
                    b.from.e = g.s as i64;
                    break;
                }
            }
            break;
        }
        b
    }

    /// What the caret is positioned to write in a SELECT: "pre" before the
    /// select list, "select" in it, "table" where a FROM or a JOIN wants a
    /// name, "after" where an alias or the next keyword goes, "cond" elsewhere.
    pub(crate) fn clause_at(&self, b: &Branch, pos: usize) -> &'static str {
        let pos = pos as i64;
        if !b.has_select || pos < b.list.s {
            return "pre";
        }
        if b.from.s < 0 || pos <= b.list.e || pos < b.from.s {
            return "select";
        }
        if pos > b.from.e {
            return "cond";
        }
        let (mut state, mut count) = ("table", 0);
        for t in self.tokens(b.from) {
            if t.s as i64 >= pos {
                break;
            }
            // The word being typed is not yet a table name or an alias.
            if t.kind == b'w' && t.e as i64 >= pos {
                break;
            }
            if t.kind == b',' || self.is(&t, "join") {
                state = "table";
                count = 0;
            } else if self.is(&t, "on") || self.is(&t, "using") {
                state = "cond";
            } else if state == "table" {
                count += 1;
            }
        }
        if state == "cond" {
            "cond"
        } else if count == 0 {
            "table"
        } else {
            "after"
        }
    }

    /// The tables, subqueries and brackets a FROM names.
    pub fn rel_refs(&self, b: &Branch) -> Vec<RelRef> {
        if b.from.s < 0 {
            return Vec::new();
        }
        let toks = self.tokens(b.from);
        let mut out = Vec::new();
        let mut expect = true;
        let mut i = 0;
        while i < toks.len() {
            let t = toks[i];
            if t.kind == b',' || self.is(&t, "join") {
                expect = true;
                i += 1;
                continue;
            }
            if !expect || self.is(&t, "lateral") {
                i += 1;
                continue;
            }
            expect = false;
            let mut r = RelRef::default();
            let text = &self.clean[t.s..t.e];
            if t.kind == b'(' {
                let inn = self.inner(&t);
                if self.starts_query(inn) {
                    r.sub = Some(inn);
                } else {
                    r.unread = tr("a parenthesis in the FROM that is not a subquery", "une parenthèse du FROM qui n'est pas une sous-requête").into();
                }
            } else {
                r.table = last_segment(text);
                r.written = last_written(text).to_string();
                if r.table.is_empty() {
                    r.unread = tr("an unreadable table name", "un nom de table illisible").into();
                }
                if let Some(c) = self.caret {
                    if t.s < c && c <= t.e {
                        // Still being typed; the alias is read, the name not yet.
                        r.typing = true;
                    }
                }
            }
            let mut j = i + 1;
            let has_as = j < toks.len() && self.is(&toks[j], "as");
            if has_as {
                j += 1;
            }
            if j < toks.len() && toks[j].kind == b'w' && (has_as || !AFTER_TABLE.contains(self.lower(&toks[j]).as_str())) {
                let word = &self.clean[toks[j].s..toks[j].e];
                r.alias = unquote_ident(word);
                r.written = word.to_string();
                i = j;
            }
            out.push(r);
            i += 1;
        }
        out
    }

    fn input_named(&self, name: &str) -> Option<&InputSchema> {
        self.inputs.iter().find(|i| input_names(i).iter().any(|n| eq_fold(n, name)))
    }

    /// Resolves what a SELECT reads.
    pub fn relations_of(&self, b: &Branch, env: &Env, depth: usize) -> Vec<Rc<Relation>> {
        let mut out = Vec::new();
        for r in self.rel_refs(b) {
            if r.typing {
                continue;
            }
            let mut rel = Relation { written: r.written.clone(), alias: r.alias.clone(), ..Default::default() };
            if !r.unread.is_empty() {
                rel.label = "?".into();
                rel.kind = "unknown".into();
                rel.notes.push(tr(format!("The FROM holds {}: its columns are not read.", r.unread), format!("Le FROM contient {} : ses colonnes ne sont pas lues.", r.unread)));
            } else if let Some(sub) = r.sub {
                rel.kind = "subquery".into();
                rel.label = tr("subquery", "sous-requête").into();
                if !r.alias.is_empty() {
                    rel.label += &format!(" {}", r.alias);
                    rel.names = vec![r.alias.clone()];
                }
                let (cols, notes) = self.output_of(sub, env.clone(), depth + 1);
                rel.cols = cols;
                rel.notes.extend(notes.into_iter().map(|n| format!("{} : {}", rel.label, n)));
            } else {
                rel.names = vec![non_empty(&r.alias, &r.table)];
                rel.target = r.table.clone();
                if let Some(node) = lookup(env, &r.table) {
                    rel.kind = "cte".into();
                    rel.label = format!("CTE {}", node.name);
                    let (c, n) = self.cte_output(&node, depth + 1);
                    rel.cols = c;
                    rel.notes = n;
                } else if let Some(input) = self.input_named(&r.table) {
                    rel.kind = "input".into();
                    rel.label = input.dataset.clone();
                    rel.dataset = input.dataset.clone();
                    rel.cols = input_columns(input);
                    if rel.cols.is_empty() {
                        rel.notes
                            .push(format!("{}{} {}.", input.dataset, tr(":", " :"), non_empty(&input.note, tr("no known column", "aucune colonne connue"))));
                    }
                } else {
                    rel.kind = "unknown".into();
                    rel.label = r.table.clone();
                    rel.notes.push(tr(
                        format!("« {} » is neither an input of the recipe nor a CTE: its columns are unknown.", r.table),
                        format!("« {} » n'est ni une entrée de la recipe ni une CTE : ses colonnes sont inconnues.", r.table),
                    ));
                }
                if !r.alias.is_empty() {
                    rel.label += &format!(" ({})", r.alias);
                }
            }
            out.push(Rc::new(rel));
        }
        out
    }

    /// Everything a SELECT without a FROM could end up reading: the CTEs above
    /// the caret, then the inputs.
    fn reach(&self, env: &Env) -> Vec<Rc<Relation>> {
        let mut out = Vec::new();
        for node in chain(env) {
            let (cols, notes) = self.cte_output(&node, 0);
            out.push(Rc::new(Relation {
                kind: "cte".into(),
                label: format!("CTE {}", node.name),
                names: vec![node.name.clone()],
                cols,
                notes,
                ..Default::default()
            }));
        }
        for input in self.inputs {
            let mut rel = Relation {
                kind: "input".into(),
                label: input.dataset.clone(),
                dataset: input.dataset.clone(),
                cols: input_columns(input),
                names: input_names(input),
                ..Default::default()
            };
            if rel.cols.is_empty() {
                rel.notes.push(format!("{}{} {}.", input.dataset, tr(":", " :"), non_empty(&input.note, tr("no known column", "aucune colonne connue"))));
            }
            out.push(Rc::new(rel));
        }
        out
    }

    fn tables_in(&self, env: &Env) -> Vec<ScopeTable> {
        let mut out: Vec<ScopeTable> = chain(env)
            .into_iter()
            .map(|n| ScopeTable { kind: "cte".into(), name: n.name.clone(), ..Default::default() })
            .collect();
        for input in self.inputs {
            out.push(ScopeTable {
                kind: "input".into(),
                name: non_empty(&input.table, &input.dataset),
                dataset: input.dataset.clone(),
                table: input.table.clone(),
            });
        }
        out
    }

    /// What a CTE puts out, worked out once.
    fn cte_output(&self, n: &Rc<CteNode>, depth: usize) -> (Vec<ScopeColumn>, Vec<String>) {
        {
            let st = n.state.borrow();
            match &*st {
                CteState::Done(cols, notes) => return (cols.clone(), notes.clone()),
                CteState::Reading => {
                    return (
                        Vec::new(),
                        vec![tr(format!("CTE {}: it reads itself, its columns are not followed.", n.name), format!("CTE {} : elle se lit elle-même, ses colonnes ne sont pas suivies.", n.name))],
                    );
                }
                CteState::Unread => {}
            }
        }
        *n.state.borrow_mut() = CteState::Reading;
        let env = if n.recursive { Some(n.clone()) } else { n.up.clone() };
        let (mut cols, mut notes) = self.output_of(n.body, env, depth);
        if !n.cols.is_empty() {
            if n.cols.len() != cols.len() {
                let (listed, queried) = (n.cols.len(), cols.len());
                notes.push(tr(
                    format!("the CTE's column list gives {listed} and its query {queried}."),
                    format!("la liste de colonnes de la CTE en donne {listed} et sa requête {queried}."),
                ));
            }
            for (c, name) in cols.iter_mut().zip(&n.cols) {
                c.name = name.clone();
                c.via.clear();
            }
        }
        for note in &mut notes {
            *note = format!("CTE {} : {}", n.name, note);
        }
        *n.state.borrow_mut() = CteState::Done(cols.clone(), notes.clone());
        (cols, notes)
    }

    /// The columns a query puts out, by the names it gives them — the first
    /// branch's, as SQL does for a UNION. A star is followed into what it
    /// reads, so a CTE written `SELECT * FROM clients` hands over the columns of
    /// `clients`.
    fn output_of(&self, body: Span, mut env: Env, depth: usize) -> (Vec<ScopeColumn>, Vec<String>) {
        if depth > MAX_SCOPE_DEPTH {
            return (Vec::new(), vec![tr("queries too deeply nested to be followed.", "requêtes trop imbriquées pour être suivies.").into()]);
        }
        let sh = self.shape_of(body);
        for d in &sh.ctes {
            env = Some(CteNode::new(d, env, sh.recursive));
        }
        let b = &sh.branches[0];
        if let Some(p) = b.paren {
            return self.output_of(p, env, depth + 1);
        }
        if !b.has_select {
            return (Vec::new(), vec![tr("no readable SELECT.", "aucun SELECT lisible.").into()]);
        }
        let rels = self.relations_of(b, &env, depth);
        let mut cols = Vec::new();
        let mut notes: Vec<String> = rels.iter().flat_map(|r| r.notes.iter().cloned()).collect();

        for raw in split_top_level(&self.clean[b.items.su()..b.items.eu()], b',') {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let it = read_item(raw);
            if it.star {
                let mut matched = 0;
                for rel in &rels {
                    if !it.star_qualifier.is_empty() && !rel.answers_to(&it.star_qualifier) {
                        continue;
                    }
                    matched += 1;
                    cols.extend(rel.cols.iter().cloned());
                }
                if !it.star_qualifier.is_empty() && matched == 0 {
                    notes.push(tr(format!("« {}.* » matches no table of the FROM.", it.star_qualifier), format!("« {}.* » ne correspond à aucune table du FROM.", it.star_qualifier)));
                }
                continue;
            }
            let o = it.origin;
            if o.name.is_empty() {
                let expr = shorten(&o.expr);
                notes.push(tr(
                    format!("an expression without an alias (« {expr} »): only the database knows its name."),
                    format!("une expression sans alias (« {expr} ») : son nom n'est connu que de la base."),
                ));
                continue;
            }
            let mut col = ScopeColumn { name: o.name.clone(), ..Default::default() };
            if o.derived {
                col.derived = true;
                col.via = tr("computed", "calculée").into();
                let names = source_names(&o.sources);
                if !names.is_empty() {
                    col.via += &tr(format!(" from {names}"), format!(" à partir de {names}"));
                }
            } else if o.sources.len() == 1 {
                let r = &o.sources[0];
                if let Some(src) = find_in(&rels, r) {
                    col.r#type = src.r#type.clone();
                    col.comment = src.comment.clone();
                    col.derived = src.derived;
                    col.via = src.via.clone();
                }
                if !eq_fold(&r.column, &o.name) {
                    col.via = tr(format!("renamed from {}", join_ref(r)), format!("renommée de {}", join_ref(r)));
                }
            }
            cols.push(col);
        }
        (cols, notes)
    }
}

/// The name written before the dot the caret follows, unquoted.
fn qualifier_at(text: &str, pos: usize) -> String {
    let t = text.as_bytes();
    let mut i = pos.min(t.len());
    while i > 0 && is_ident_byte(t[i - 1]) {
        i -= 1;
    }
    if i < 2 || t[i - 1] != b'.' {
        return String::new();
    }
    let end = i - 1;
    if t[end - 1] == b'"' {
        return match text[..end - 1].rfind('"') {
            Some(start) => text[start + 1..end - 1].to_string(),
            None => String::new(),
        };
    }
    let mut start = end;
    while start > 0 && is_ident_byte(t[start - 1]) {
        start -= 1;
    }
    text[start..end].to_string()
}

// ---- relations ----

pub(crate) enum CteState {
    Unread,
    Reading,
    Done(Vec<ScopeColumn>, Vec<String>),
}

/// A CTE as the caret sees it: the ones declared before it are further up the
/// chain, which is what lets `WITH clients AS (SELECT * FROM clients)` read the
/// input and not itself.
pub(crate) struct CteNode {
    pub name: String,
    pub cols: Vec<String>,
    pub body: Span,
    pub up: Env,
    pub recursive: bool,
    pub state: RefCell<CteState>,
}

pub(crate) type Env = Option<Rc<CteNode>>;

impl CteNode {
    pub fn new(d: &CteDef, up: Env, recursive: bool) -> Rc<CteNode> {
        Rc::new(CteNode {
            name: d.name.clone(),
            cols: d.cols.clone(),
            body: d.body,
            up,
            recursive,
            state: RefCell::new(CteState::Unread),
        })
    }
}

fn lookup(env: &Env, name: &str) -> Option<Rc<CteNode>> {
    let mut n = env.clone();
    while let Some(node) = n {
        if eq_fold(&node.name, name) {
            return Some(node);
        }
        n = node.up.clone();
    }
    None
}

/// Something a query reads, with the columns it hands over.
#[derive(Clone, Debug, Default)]
pub(crate) struct Relation {
    pub label: String,
    pub kind: String,
    pub dataset: String,
    /// As unquoted, empty when the FROM gives none.
    pub alias: String,
    pub target: String,
    /// What a qualifier may call it.
    pub names: Vec<String>,
    /// How it is written in front of a column.
    pub written: String,
    pub cols: Vec<ScopeColumn>,
    pub notes: Vec<String>,
}

impl Relation {
    pub fn answers_to(&self, name: &str) -> bool {
        self.names.iter().any(|n| !n.is_empty() && eq_fold(n, name))
    }

    pub fn find(&self, column: &str) -> Option<&ScopeColumn> {
        self.cols.iter().find(|c| eq_fold(&c.name, column))
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RelRef {
    pub table: String,
    pub written: String,
    pub alias: String,
    pub sub: Option<Span>,
    pub unread: String,
    pub typing: bool,
}

/// The last dotted segment, as it was written. A dot inside quotes or inside
/// `${…}` is not a separator.
pub fn last_written(w: &str) -> &str {
    let (mut quoted, mut braces, mut cut) = (false, 0, None);
    for (i, c) in w.bytes().enumerate() {
        match c {
            b'"' => quoted = !quoted,
            b'{' => braces += 1,
            b'}' if braces > 0 => braces -= 1,
            b'.' if !quoted && braces == 0 => cut = Some(i),
            _ => {}
        }
    }
    match cut {
        Some(i) => &w[i + 1..],
        None => w,
    }
}

/// The names a FROM can read an input by: the dataset, its table substituted,
/// and its table as the definition writes it.
fn input_names(input: &InputSchema) -> Vec<String> {
    let mut names = vec![input.dataset.clone()];
    if !input.table.is_empty() {
        names.push(last_segment(&input.table));
    }
    if !input.written.is_empty() {
        names.push(last_segment(&input.written));
    }
    names
}

fn input_columns(input: &InputSchema) -> Vec<ScopeColumn> {
    input
        .columns
        .iter()
        .map(|c| ScopeColumn {
            name: c.name.clone(),
            r#type: c.r#type.clone(),
            comment: c.comment.clone(),
            ..Default::default()
        })
        .collect()
}

/// The CTEs an environment can see, the first declared first, the ones a
/// nearer declaration shadows left out.
fn chain(env: &Env) -> Vec<Rc<CteNode>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut n = env.clone();
    while let Some(node) = n {
        if seen.insert(node.name.to_ascii_lowercase()) {
            out.insert(0, node.clone());
        }
        n = node.up.clone();
    }
    out
}

/// A column looked up in the relations a SELECT reads: in the one the
/// qualifier names, or, with none, in the only one that has it.
fn find_in<'r>(rels: &'r [Rc<Relation>], r: &ColumnRef) -> Option<&'r ScopeColumn> {
    let mut found = None;
    for rel in rels {
        if !r.qualifier.is_empty() && !rel.answers_to(&r.qualifier) {
            continue;
        }
        if let Some(c) = rel.find(&r.column) {
            if found.is_some() {
                return None;
            }
            found = Some(c);
        }
    }
    found
}

fn join_ref(r: &ColumnRef) -> String {
    if r.qualifier.is_empty() { r.column.clone() } else { format!("{}.{}", r.qualifier, r.column) }
}

fn source_names(refs: &[ColumnRef]) -> String {
    let mut names: Vec<&str> = refs.iter().take(4).map(|r| r.column.as_str()).collect();
    if refs.len() > 4 {
        names.push("…");
    }
    names.join(", ")
}

pub fn unique_strings(input: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    input.into_iter().filter(|s| seen.insert(s.clone())).collect()
}

/// The aliases a select list gives, lowercased: they are names the rest of the
/// query may use as if they were columns.
pub(crate) fn list_aliases(list: &str) -> HashSet<String> {
    split_top_level(list, b',')
        .into_iter()
        .map(|raw| split_alias(raw).1)
        .filter(|a| !a.is_empty())
        .map(|a| a.to_lowercase())
        .collect()
}

#[cfg(test)]
mod tests;
