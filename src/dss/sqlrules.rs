//! What the person can switch off in the SQL editor: each remark of the linter
//! and each thing « Format » does. The lists live here, next to the code that
//! raises the remarks and does the changes, and the settings panel is drawn
//! from them — a rule added to the linter without an entry here would be one
//! nobody could turn off, so a test reads the two against each other.

use std::collections::HashSet;

use serde::Serialize;

use super::sqlformat::KeywordCase;

/// One remark of the linter, as the person is told about it.
#[derive(Clone, Debug, Serialize)]
pub struct SqlRule {
    pub id: &'static str,
    /// "warn" or "info", as a lint note.
    pub level: &'static str,
    /// In English and in French, as `detail`.
    #[serde(serialize_with = "crate::i18n::said")]
    pub title: [&'static str; 2],
    /// What the rule reads, in a sentence.
    #[serde(serialize_with = "crate::i18n::said")]
    pub detail: [&'static str; 2],
    /// The rule is for the output of a recipe and is not raised in the
    /// console, where a query is read once on screen.
    pub recipe: bool,
}

/// The linter's rules, in the order the settings list them: what looks like an
/// error first.
pub const LINT_RULES: &[SqlRule] = &[
    SqlRule { id: "join-without-on", level: "warn", title: ["JOIN without a condition", "JOIN sans condition"], recipe: false, detail: ["A JOIN with neither ON nor USING pairs every row of one side with every row of the other.", "Un JOIN sans ON ni USING associe chaque ligne d'un côté à chaque ligne de l'autre."] },
    SqlRule { id: "comma-join", level: "warn", title: ["FROM a, b without WHERE", "FROM a, b sans WHERE"], recipe: false, detail: ["A comma join without WHERE has no condition at all.", "Une jointure par virgule sans WHERE n'a aucune condition."] },
    SqlRule { id: "null-comparison", level: "warn", title: ["= NULL", "= NULL"], recipe: false, detail: ["A comparison with NULL is never true: IS NULL / IS NOT NULL.", "Une comparaison à NULL n'est jamais vraie : IS NULL / IS NOT NULL."] },
    SqlRule { id: "write-without-where", level: "warn", title: ["DELETE / UPDATE without WHERE", "DELETE / UPDATE sans WHERE"], recipe: false, detail: ["Every row of the table is affected.", "Toutes les lignes de la table sont concernées."] },
    SqlRule { id: "missing-comma", level: "warn", title: ["Missing comma", "Virgule oubliée"], recipe: false, detail: ["Two columns follow each other in the SELECT without a comma, the second being read as an alias.", "Deux colonnes se suivent dans le SELECT sans virgule, la seconde étant lue comme un alias."] },
    SqlRule { id: "trailing-comma", level: "warn", title: ["Extra comma", "Virgule en trop"], recipe: false, detail: ["A comma is left before the FROM, or two follow each other.", "Une virgule reste avant le FROM, ou deux se suivent."] },
    SqlRule { id: "double-comma", level: "warn", title: ["Two commas in a row", "Deux virgules de suite"], recipe: false, detail: ["A column is missing between the two.", "Il manque une colonne entre les deux."] },
    SqlRule { id: "unknown-column", level: "warn", title: ["Unknown column", "Colonne inconnue"], recipe: false, detail: ["A column the tables read do not have, with « maybe … ? » one typo away. Only when the schema of every table in the FROM is read.", "Une colonne que les tables lues n'ont pas, avec « peut-être … ? » à une faute près. Seulement quand le schéma de toutes les tables du FROM est lu."] },
    SqlRule { id: "not-in-null", level: "info", title: ["NOT IN on a subquery", "NOT IN sur une sous-requête"], recipe: false, detail: ["Returns no row as soon as the subquery holds a NULL; NOT EXISTS has no such trap.", "Ne rend aucune ligne dès que la sous-requête contient un NULL ; NOT EXISTS n'a pas ce piège."] },
    SqlRule { id: "union-distinct", level: "info", title: ["UNION without ALL or DISTINCT", "UNION sans ALL ni DISTINCT"], recipe: false, detail: ["UNION removes duplicates, which costs a sort: to be chosen on purpose.", "UNION retire les doublons, ce qui coûte un tri : à choisir exprès."] },
    SqlRule { id: "select-star", level: "info", title: ["SELECT * in an output", "SELECT * en sortie"], recipe: true, detail: ["The output's schema follows the inputs' without anyone seeing it.", "Le schéma de la sortie suit celui des entrées sans qu'on le voie."] },
    SqlRule { id: "distinct-join", level: "info", title: ["DISTINCT with JOIN", "DISTINCT avec JOIN"], recipe: true, detail: ["The DISTINCT also removes the duplicates the join created.", "Le DISTINCT retire aussi les doublons que la jointure a créés."] },
    SqlRule { id: "limit-without-order", level: "info", title: ["LIMIT without ORDER BY", "LIMIT sans ORDER BY"], recipe: true, detail: ["The rows kept are not always the same from one run to the next.", "Les lignes gardées ne sont pas toujours les mêmes d'une exécution à l'autre."] },
    SqlRule { id: "order-in-output", level: "info", title: ["Final ORDER BY without LIMIT", "ORDER BY final sans LIMIT"], recipe: true, detail: ["A table has no order: the database may not keep it.", "Une table n'a pas d'ordre : la base peut ne pas le garder."] },
    SqlRule { id: "whitespace", level: "info", title: ["Whitespace « Format » would remove", "Blancs que « Formater » retirerait"], recipe: true, detail: ["Trailing spaces and tabs — only those the « Format » steps above would change.", "Espaces en fin de ligne et tabulations — seulement ceux que les étapes de « Formater » ci-dessus changeraient."] },
];

/// One thing « Format » does besides the case of the words, which has its
/// own setting.
#[derive(Clone, Debug, Serialize)]
pub struct FormatStep {
    pub id: &'static str,
    #[serde(serialize_with = "crate::i18n::said")]
    pub title: [&'static str; 2],
    #[serde(serialize_with = "crate::i18n::said")]
    pub detail: [&'static str; 2],
}

impl SqlRule {
    pub fn title(&self) -> &'static str {
        crate::i18n::tr(self.title[0], self.title[1])
    }

    pub fn detail(&self) -> &'static str {
        crate::i18n::tr(self.detail[0], self.detail[1])
    }
}

impl FormatStep {
    pub fn title(&self) -> &'static str {
        crate::i18n::tr(self.title[0], self.title[1])
    }

    pub fn detail(&self) -> &'static str {
        crate::i18n::tr(self.detail[0], self.detail[1])
    }
}

/// The formatter's steps, all on unless the person says otherwise.
pub const FORMAT_STEPS: &[FormatStep] = &[
    FormatStep { id: "trailing-space", title: ["Remove trailing spaces", "Retirer les espaces en fin de ligne"], detail: ["In the code as in the comments.", "Dans le code comme dans les commentaires."] },
    FormatStep { id: "tabs", title: ["Replace tabs with spaces", "Remplacer les tabulations par des espaces"], detail: ["Four spaces per tab, outside strings.", "Quatre espaces par tabulation, hors des chaînes."] },
    FormatStep { id: "final-newline", title: ["End with a single newline", "Terminer par une seule fin de ligne"], detail: ["Empty lines at the end go, and a newline is added.", "Les lignes vides à la fin disparaissent, et une fin de ligne est ajoutée."] },
    FormatStep { id: "lowercase-names", title: ["Write column and table names in lowercase", "Écrire les noms de colonnes et de tables en minuscules"], detail: ["Outside quotes, JSON paths (col:Key) and stage paths, where case matters.", "Hors guillemets, chemins JSON (col:Cle) et chemins de stage, où la casse compte."] },
    FormatStep { id: "wrap-args", title: ["One argument per line in a function call", "Un argument par ligne dans un appel de fonction"], detail: ["From two arguments on, the closing parenthesis on its own line; IN, VALUES, OVER and types are not touched.", "Dès deux arguments, la parenthèse fermante sur sa ligne ; IN, VALUES, OVER et les types ne sont pas touchés."] },
    FormatStep { id: "indent", title: ["Indent what parentheses hold", "Indenter le contenu des parenthèses"], detail: ["What a parenthesis opens at the end of a line goes four spaces under its line, and the closing parenthesis comes back to its level; the rest keeps its indentation.", "Ce qu'une parenthèse ouvre en fin de ligne passe quatre espaces sous sa ligne, et la parenthèse fermante revient à son niveau ; le reste garde son indentation."] },
    FormatStep { id: "leading-commas", title: ["Leading commas", "Virgules en début de ligne"], detail: ["A comma at the end of a line moves to the front of the next line, without changing anything else.", "Une virgule en fin de ligne passe devant la ligne suivante, sans rien changer d'autre."] },
];

pub fn known_lint_rule(id: &str) -> bool {
    LINT_RULES.iter().any(|r| r.id == id)
}

pub fn known_format_step(id: &str) -> bool {
    FORMAT_STEPS.iter().any(|s| s.id == id)
}

/// How « Format » is asked to work. The default is every step on, the words
/// left as written.
#[derive(Clone, Debug, Default)]
pub struct FormatOptions {
    pub keywords: KeywordCase,
    /// The steps switched off, by id.
    pub off: HashSet<String>,
}

impl FormatOptions {
    pub fn on(&self, step: &str) -> bool {
        !self.off.contains(step)
    }
}

/// What the linter is asked to read. The default is every rule on.
#[derive(Clone, Debug, Default)]
pub struct LintOptions {
    /// The rules switched off, by id.
    pub off: HashSet<String>,
    /// The "whitespace" rule marks what the formatter would change: a tab it
    /// has been told to keep is not a remark.
    pub format: FormatOptions,
}

impl LintOptions {
    pub fn on(&self, rule: &str) -> bool {
        !self.off.contains(rule)
    }
}

#[cfg(test)]
mod tests;
