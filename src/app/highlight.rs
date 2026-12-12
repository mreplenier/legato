//! The tokens of a recipe's code, coloured by kind, and the
//! brackets by depth. Hand-written matchers,
//! each anchored where the scan stands.

/// A token's class; `Plain` is uncoloured text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class {
    Plain,
    Comment,
    String,
    Ident,
    Keyword,
    Number,
    Func,
    Decorator,
    Var,
    /// A bracket: its depth mod 3, or `None` when it pairs with nothing.
    Bracket(Option<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Grammar {
    Sql,
    Python,
    Json,
}

const PYTHON_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from",
    "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
    "True", "False", "None", "self", "print", "len", "range", "int", "str", "float", "list", "dict", "set",
];

const SQL_KEYWORDS: &[&str] = &[
    "select", "from", "where", "group", "by", "order", "having", "join", "inner", "left", "right", "full", "outer", "cross", "on", "as",
    "and", "or", "not", "in", "exists", "between", "like", "ilike", "is", "null", "case", "when", "then", "else", "end", "union", "all",
    "distinct", "limit", "offset", "with", "insert", "into", "values", "update", "coalesce", "cast", "count", "sum", "avg", "min", "max",
    "over", "partition", "row_number", "rank", "asc", "desc", "create", "table", "view", "drop", "alter", "primary", "key", "using",
];

/// What the code is: by the recipe's type, or for a type that does not say,
/// SQL when it starts like SQL.
fn grammar_for(recipe_type: &str, code: &str) -> Grammar {
    let t = recipe_type.to_lowercase();
    if t == "json" {
        return Grammar::Json;
    }
    if t.contains("sql") || t.contains("hive") || t.contains("impala") {
        return Grammar::Sql;
    }
    if t.is_empty() && starts_like_sql(&code[..floor_boundary(code, 400)]) {
        return Grammar::Sql;
    }
    Grammar::Python
}

fn floor_boundary(s: &str, at: usize) -> usize {
    let mut i = at.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// `SQL_START`: comments and blanks, then a statement's first word.
fn starts_like_sql(head: &str) -> bool {
    let b = head.as_bytes();
    let mut i = 0;
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if head[i..].starts_with("--") {
            match head[i..].find('\n') {
                Some(n) => i += n + 1,
                None => return false,
            }
        } else if head[i..].starts_with("/*") {
            match head[i + 2..].find("*/") {
                Some(n) => i += 2 + n + 2,
                None => return false,
            }
        } else {
            break;
        }
    }
    let word: String = head[i..].chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    matches!(word.as_str(), "select" | "with" | "insert" | "update" | "delete" | "create")
}

/// Code past this is shown uncoloured.
const MAX_CHARS: usize = 120_000;

/// Every token, the plain runs included, and the brackets' depths.
pub fn tokens(code: &str, recipe_type: &str) -> Vec<Token> {
    if code.len() > MAX_CHARS {
        return vec![Token { class: Class::Plain, start: 0, end: code.len() }];
    }
    let g = grammar_for(recipe_type, code);
    let b = code.as_bytes();
    let mut out: Vec<Token> = vec![];
    let mut plain: Option<usize> = None;
    let mut i = 0;
    let flush = |out: &mut Vec<Token>, plain: &mut Option<usize>, end: usize| {
        if let Some(s) = plain.take() {
            out.push(Token { class: Class::Plain, start: s, end });
        }
    };
    while i < b.len() {
        if let Some((class, len)) = rule_at(g, code, i) {
            if class == Class::Plain {
                // A word that is neither a keyword nor a call: plain text.
                plain.get_or_insert(i);
            } else {
                flush(&mut out, &mut plain, i);
                out.push(Token { class, start: i, end: i + len });
            }
            i += len;
            continue;
        }
        let c = b[i];
        if b"([{)]}".contains(&c) {
            flush(&mut out, &mut plain, i);
            out.push(Token { class: Class::Bracket(None), start: i, end: i + 1 });
            i += 1;
        } else {
            plain.get_or_insert(i);
            i += code[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    flush(&mut out, &mut plain, b.len());
    pair_brackets(code, &mut out);
    out
}

/// The grammar's rules in order, matched at `i`: the class and the length.
fn rule_at(g: Grammar, code: &str, i: usize) -> Option<(Class, usize)> {
    let rest = &code[i..];
    let b = rest.as_bytes();
    let line_end = |from: usize| rest[from..].find('\n').map_or(rest.len(), |n| from + n);
    match g {
        Grammar::Sql => {
            if rest.starts_with("${")
                && let Some(n) = rest[2..].find(['}', '{', '\n'])
                && rest.as_bytes()[2 + n] == b'}'
            {
                return Some((Class::Var, 2 + n + 1));
            }
            if rest.starts_with("--") {
                return Some((Class::Comment, line_end(0)));
            }
            if rest.starts_with("/*") {
                return Some((Class::Comment, rest[2..].find("*/").map_or(rest.len(), |n| 2 + n + 2)));
            }
            if b[0] == b'\'' {
                // '' is a quote inside the string.
                let mut j = 1;
                while j < b.len() && b[j] != b'\n' {
                    if b[j] == b'\'' {
                        if b.get(j + 1) == Some(&b'\'') {
                            j += 2;
                            continue;
                        }
                        return Some((Class::String, j + 1));
                    }
                    j += 1;
                }
                return Some((Class::String, j));
            }
            if b[0] == b'"' {
                let n = rest[1..].find(['"', '\n']);
                return Some((Class::Ident, match n {
                    Some(n) if b[1 + n] == b'"' => 1 + n + 1,
                    Some(n) => 1 + n,
                    None => rest.len(),
                }));
            }
            if b[0].is_ascii_digit() {
                return Some((Class::Number, number(b, false)));
            }
            word(g, code, i)
        }
        Grammar::Python => {
            if b[0] == b'#' {
                return Some((Class::Comment, line_end(0)));
            }
            // String prefixes: up to two of r, b, f, u.
            let pre = b.iter().take(2).take_while(|c| b"rbfu".contains(c)).count();
            let after = &rest[pre..];
            for q in ["\"\"\"", "'''"] {
                if after.starts_with(q) {
                    return Some((Class::String, pre + 3 + after[3..].find(q).map_or(after.len() - 3, |n| n + 3)));
                }
            }
            if let Some(&q) = after.as_bytes().first().filter(|c| **c == b'"' || **c == b'\'') {
                let a = after.as_bytes();
                let mut j = 1;
                while j < a.len() && a[j] != b'\n' {
                    if a[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if a[j] == q {
                        return Some((Class::String, pre + j + 1));
                    }
                    j += 1;
                }
                return Some((Class::String, pre + j.min(a.len())));
            }
            if b[0] == b'@' && b.get(1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') {
                let n = 1 + b[1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_' || **c == b'.').count();
                return Some((Class::Decorator, n));
            }
            if b[0].is_ascii_digit() {
                return Some((Class::Number, number(b, true)));
            }
            word(g, code, i)
        }
        Grammar::Json => {
            if b[0] == b'"' {
                let mut j = 1;
                while j < b.len() && b[j] != b'\n' {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'"' {
                        return Some((Class::String, j + 1));
                    }
                    j += 1;
                }
                return Some((Class::String, j.min(b.len())));
            }
            if b[0].is_ascii_digit() || (b[0] == b'-' && b.get(1).is_some_and(u8::is_ascii_digit)) {
                let sign = usize::from(b[0] == b'-');
                return Some((Class::Number, sign + number(&b[sign..], true)));
            }
            word(g, code, i)
        }
    }
}

/// Digits and underscores, a fraction, and with `exp` an exponent.
fn number(b: &[u8], exp: bool) -> usize {
    let mut j = b.iter().take_while(|c| c.is_ascii_digit() || **c == b'_').count();
    if b.get(j) == Some(&b'.') && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
        j += 1 + b[j + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
    }
    if exp && matches!(b.get(j), Some(b'e' | b'E')) {
        let s = j + 1 + usize::from(matches!(b.get(j + 1), Some(b'+' | b'-')));
        let d = b[s.min(b.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
        if d > 0 {
            j = s + d;
        }
    }
    j
}

/// A word: a keyword, a call when a parenthesis follows, plain otherwise.
fn word(g: Grammar, code: &str, i: usize) -> Option<(Class, usize)> {
    let b = &code.as_bytes()[i..];
    if !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return None;
    }
    let n = b.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
    let w = &code[i..i + n];
    let keyword = match g {
        Grammar::Sql => SQL_KEYWORDS.contains(&w.to_lowercase().as_str()),
        Grammar::Python => PYTHON_KEYWORDS.contains(&w),
        Grammar::Json => matches!(w, "true" | "false" | "null"),
    };
    if keyword {
        return Some((Class::Keyword, n));
    }
    if b.get(n) == Some(&b'(') {
        return Some((Class::Func, n));
    }
    Some((Class::Plain, n))
}

/// Each bracket's depth, or none when it pairs with nothing.
fn pair_brackets(code: &str, tokens: &mut [Token]) {
    let b = code.as_bytes();
    let mut stack: Vec<usize> = vec![];
    let close_of = |c: u8| match c {
        b'(' => b')',
        b'[' => b']',
        _ => b'}',
    };
    for k in 0..tokens.len() {
        let Class::Bracket(_) = tokens[k].class else { continue };
        let c = b[tokens[k].start];
        if b"([{".contains(&c) {
            tokens[k].class = Class::Bracket(Some((stack.len() % 3) as u8));
            stack.push(k);
            continue;
        }
        match stack.last() {
            Some(&top) if close_of(b[tokens[top].start]) == c => {
                stack.pop();
                tokens[k].class = Class::Bracket(Some((stack.len() % 3) as u8));
            }
            _ => tokens[k].class = Class::Bracket(None),
        }
    }
    for k in stack {
        tokens[k].class = Class::Bracket(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classes<'a>(code: &'a str, t: &str) -> Vec<(Class, &'a str)> {
        tokens(code, t).into_iter().map(|k| (k.class, &code[k.start..k.end])).collect()
    }

    #[test]
    fn sql_is_coloured_as_the_page_colours_it() {
        let got = classes("SELECT \"a\", '${x}' -- c\nFROM t WHERE n = 1.5", "sql_query");
        assert_eq!(
            got,
            vec![
                (Class::Keyword, "SELECT"),
                (Class::Plain, " "),
                (Class::Ident, "\"a\""),
                (Class::Plain, ", "),
                (Class::String, "'${x}'"),
                (Class::Plain, " "),
                (Class::Comment, "-- c"),
                (Class::Plain, "\n"),
                (Class::Keyword, "FROM"),
                (Class::Plain, " t "),
                (Class::Keyword, "WHERE"),
                (Class::Plain, " n = "),
                (Class::Number, "1.5"),
            ]
        );
    }

    #[test]
    fn brackets_are_coloured_by_depth_and_strays_marked() {
        let got: Vec<_> = classes("f((x)])", "python").into_iter().filter(|(c, _)| matches!(c, Class::Bracket(_))).map(|(c, _)| c).collect();
        assert_eq!(got, vec![Class::Bracket(Some(0)), Class::Bracket(Some(1)), Class::Bracket(Some(1)), Class::Bracket(None), Class::Bracket(Some(0))]);
    }

    #[test]
    fn python_strings_comments_and_calls() {
        let got = classes("x = f'a' # n\ndef g(): return None", "python");
        assert!(got.contains(&(Class::String, "f'a'")));
        assert!(got.contains(&(Class::Comment, "# n")));
        assert!(got.contains(&(Class::Keyword, "def")));
        assert!(got.contains(&(Class::Func, "g")));
        assert!(got.contains(&(Class::Keyword, "None")));
    }
}
