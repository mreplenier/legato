//! sqlrules_test.go, ported: every lint rule and format step can be switched
//! off, and only them.

use std::collections::HashSet;

use super::*;
use crate::dss::Column;
use crate::dss::completion::InputSchema;
use crate::dss::sqlformat::format_sql;
use crate::dss::sqllint::{LintContext, LintNote, lint_sql};

/// One query that raises every rule. The list a person switches rules off from
/// is LINT_RULES: a rule the linter raises that is not in it could not be
/// turned off, and an entry the linter never raises is a switch connected to
/// nothing.
const EVERY_RULE: &str = "SELECT DISTINCT *, a b c,, FROM clients JOIN orders\n\
                          LEFT JOIN u, v\n\
                          WHERE x = NULL AND y NOT IN (SELECT z FROM w) \t\n\
                          UNION SELECT 1\n\
                          ORDER BY a;\n\
                          SELECT a FROM t LIMIT 1;\n\
                          SELECT a FROM t1, t2;\n\
                          SELECT nme FROM clients;\n\
                          DELETE FROM t";

/// sqllintcols_test.go's `lintInputs`.
fn lint_inputs() -> Vec<InputSchema> {
    let cols = |names: &[&str]| names.iter().map(|n| Column::new(*n, "string")).collect();
    vec![
        InputSchema { dataset: "clients".into(), columns: cols(&["ID", "NAME", "CITY", "CREATED_AT"]), ..Default::default() },
        InputSchema { dataset: "orders".into(), columns: cols(&["ID", "CLIENT_ID", "AMOUNT"]), ..Default::default() },
    ]
}

fn set(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn lint(ctx: LintContext, off: &[&str]) -> Vec<LintNote> {
    lint_sql(EVERY_RULE, ctx, &lint_inputs(), &LintOptions { off: set(off), ..Default::default() })
}

#[test]
fn every_rule_the_linter_raises_can_be_switched_off() {
    let notes = lint(LintContext::Recipe, &[]);
    let seen: HashSet<&str> = notes.iter().map(|n| n.rule.as_str()).collect();
    for r in &seen {
        assert!(known_lint_rule(r), "la règle {r:?} n'est pas dans LINT_RULES");
    }
    for r in LINT_RULES {
        assert!(seen.contains(r.id), "la règle {:?} de LINT_RULES n'est levée par rien", r.id);
    }
}

#[test]
fn a_switched_off_rule_is_not_raised() {
    let all = lint(LintContext::Recipe, &[]).len();
    for r in LINT_RULES {
        let got = lint(LintContext::Recipe, &[r.id]);
        if let Some(n) = got.iter().find(|n| n.rule == r.id) {
            panic!("{} coupée, et pourtant levée : {n:?}", r.id);
        }
        assert!(got.len() < all, "{} coupée : {} remarques, autant qu'avec toutes ({all})", r.id, got.len());
    }
}

#[test]
fn only_the_rules_of_the_console_are_raised_there() {
    for n in lint(LintContext::Console, &[]) {
        assert!(!LINT_RULES.iter().any(|r| r.id == n.rule && r.recipe), "{} est une règle de recette, levée dans la console", n.rule);
    }
}

fn off(steps: &[&str]) -> FormatOptions {
    FormatOptions { off: set(steps), ..Default::default() }
}

#[test]
fn format_steps_are_switched_off_one_by_one() {
    let input = "select a  \n\tfrom t -- c  \n\n\n";
    for (o, want) in [
        (off(&[]), "select a\n    from t -- c\n"),
        (off(&["trailing-space"]), "select a  \n    from t -- c  \n"),
        (off(&["tabs"]), "select a\n\tfrom t -- c\n"),
        (off(&["final-newline"]), "select a\n    from t -- c\n\n\n"),
        (off(&["trailing-space", "tabs", "final-newline"]), input),
    ] {
        assert_eq!(format_sql(input, &o).0, want, "sans {:?}", o.off);
    }
    for s in FORMAT_STEPS {
        assert!(known_format_step(s.id), "{} inconnue", s.id);
    }
    // Nothing to keep, nothing to add: an empty text stays empty either way.
    let (got, n) = format_sql("  \n", &FormatOptions::default());
    assert!(got.is_empty() && n > 0, "texte vide : {got:?} ({n})");
}

/// What « Format » would not change is not a remark: a person who keeps their
/// tabs is not told, on every indent, that the formatter would replace them.
#[test]
fn the_blanks_rule_follows_the_formatter() {
    let sql = "SELECT a  \nFROM t\n\tWHERE b = 1\n";
    let count = |format: FormatOptions| {
        lint_sql(sql, LintContext::Recipe, &[], &LintOptions { format, ..Default::default() }).iter().filter(|n| n.rule == "whitespace").count()
    };
    assert_eq!(count(FormatOptions::default()), 2, "par défaut");
    assert_eq!(count(off(&["tabs"])), 1, "tabulations gardées");
    assert_eq!(count(off(&["tabs", "trailing-space"])), 0, "tout gardé");
    assert!(EVERY_RULE.contains('\t'), "le texte de référence n'a plus de tabulation");
}
