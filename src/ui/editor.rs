//! What the editor asks about the text in its field: tidied, linted, and what
//! can be completed at the caret. Nothing here reads from or writes to DSS:
//! the answers follow the keystrokes.


use super::Server;
use crate::dss::sqlformat::KeywordCase;
use crate::dss::sqlrules::{FormatOptions, LintOptions};

/// Whether a recipe's code is SQL, by the name of its type, as the editor's
/// colouring does.
pub(crate) fn is_sql_type(recipe_type: &str) -> bool {
    let t = recipe_type.to_lowercase();
    t.contains("sql") || t == "hive" || t == "impala"
}

impl Server {
    /// The settings as the readers take them. Read at each request, so that a
    /// save is in force for the next keystroke.
    pub(crate) fn format_options(&self) -> FormatOptions {
        let cfg = self.config();
        FormatOptions { keywords: KeywordCase::parse(&cfg.sql_keywords), off: cfg.sql_format_off.into_iter().collect() }
    }

    pub(crate) fn lint_options(&self) -> LintOptions {
        LintOptions { off: self.config().sql_lint_off.into_iter().collect(), format: self.format_options() }
    }
}
