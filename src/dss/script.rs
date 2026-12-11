//! A recipe's text with several statements is a script, and DSS runs it in one
//! session: the SET, the USE, the temporary table an early statement builds are
//! what the last one reads. Running only the chosen statement answers a
//! different question than the recipe does, so a script is sent whole.
//!
//! What a script may do is its author's to say, so nothing is refused. What is
//! not a read, a setting of the session or a temporary table is *named*
//! instead, and the caller asks before sending it: it can change data that
//! outlives the session.

use std::collections::HashSet;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;

use super::data::{PreparedQuery, Statement, WRITE_WORDS, blank_literals, prepare_query};
use super::sqltext::{has_word_prefix, unquote_ident};

// `\w` is ASCII here as in Go's regexp: a table name is not a Unicode word.
static CREATE_TEMP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)^create\s+(?:or\s+replace\s+)?(?:(?:local|global|volatile)\s+)?temp(?:orary)?\s+table\s+(?:if\s+not\s+exists\s+)?("(?:[^"]|"")+"|[A-Za-z0-9_$.]+)(.*)$"#).unwrap()
});
static DROP_TABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)^drop\s+table\s+(?:if\s+exists\s+)?("(?:[^"]|"")+"|[A-Za-z0-9_$.]+)\s*(?:cascade|restrict)?\s*$"#).unwrap()
});

/// How a table name is compared: unquoted, in lower case, since a script that
/// creates "Tmp" and drops tmp is talking of one table on the engines that fold
/// case, and the other engines refuse the DROP themselves.
fn temp_name(s: &str) -> String {
    unquote_ident(s).to_lowercase()
}

/// Whether a statement cannot change anything beyond the session: a read, a
/// setting of the session, a temporary table, or the drop of a temporary table
/// this same script created. `temps` is the set of those, and grows here.
fn session_statement(stmt: &str, temps: &mut HashSet<String>) -> bool {
    let blank = blank_literals(stmt);
    let blank = blank.trim();
    let hit = |text: &str| WRITE_WORDS.is_match(text);
    let starts = |w: &str| has_word_prefix(stmt, w);
    if ["select", "with", "set", "use", "show", "describe", "desc", "explain", "list"].iter().any(|w| starts(w)) {
        return !hit(blank);
    }
    if starts("alter") {
        let rest = blank.get("alter".len()..).unwrap_or("").trim();
        return has_word_prefix(rest, "session") && !hit(rest);
    }
    if starts("create") {
        let Some(m) = CREATE_TEMP.captures(stmt.trim()) else { return false };
        if hit(&blank_literals(&m[2])) {
            return false;
        }
        temps.insert(temp_name(&m[1]));
        return true;
    }
    if starts("drop") {
        return DROP_TABLE.captures(stmt.trim()).is_some_and(|m| temps.contains(&temp_name(&m[1])));
    }
    false
}

/// Makes a recipe's text into what is sent in one go: the statements as they
/// are, the last — which is what the recipe returns — limited as
/// `prepare_query` does when it is a read. The writes are the statements that
/// do more than touch the session, in order; the caller says so before sending.
pub fn prepare_script(steps: &[Statement], db_type: &str, limit: usize) -> Result<(PreparedQuery, Vec<Statement>)> {
    let mut temps = HashSet::new();
    let mut writes = Vec::new();
    let (last, init) = steps.split_last().expect("a script has a statement");
    let mut parts: Vec<String> = Vec::new();
    for st in init {
        if !session_statement(&st.sql, &mut temps) {
            writes.push(st.clone());
        }
        parts.push(st.sql.clone());
    }
    let mut prepared = if session_statement(&last.sql, &mut temps) && last.read {
        prepare_query(&last.sql, db_type, limit)?
    } else {
        // Nothing to bound: what it returns, if anything, is a count.
        if !session_statement(&last.sql, &mut temps) {
            writes.push(last.clone());
        }
        PreparedQuery { sql: last.sql.clone(), bounded: true, why: String::new() }
    };
    parts.push(prepared.sql);
    prepared.sql = parts.join(";\n");
    Ok((prepared, writes))
}

#[cfg(test)]
mod tests;
