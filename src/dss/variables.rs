//! Project variables: reading them, writing them back, and saying what a
//! `${name}` in a recipe will be replaced with.
//!
//! DSS has three places a variable can come from and one rule for which wins: a
//! project's local variables over its standard ones, and both over the
//! instance's. Standard variables travel with a bundle and local ones do not,
//! which is the whole point of the split. So "what does ${date_arrete} mean
//! here" is a lookup across three maps, one of which is usually unreadable (the
//! instance's are an admin endpoint), and the answer is only worth giving if it
//! says which map it came from and which one it hid.
//!
//! Writes follow the round-trip rule: the object read is kept whole, and a save
//! replaces only the scope that was edited.

use crate::i18n::tr;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use super::{Client, Obj, escape};

impl Client {
    /// A project's variables as DSS returns them: an object with at least
    /// `standard` and `local`, kept whole so a save can put back the rest.
    pub async fn project_variables(&self, project_key: &str) -> Result<Obj> {
        let path = format!("/projects/{}/variables/", escape(project_key));
        let v: Value = self.get(&path, &[]).await?;
        Ok(match v {
            Value::Object(m) => m,
            _ => Obj::new(),
        })
    }

    /// Writes a variables object back. It must be one `project_variables`
    /// returned, with only the edited scope replaced.
    pub async fn save_project_variables(&self, project_key: &str, vars: &Obj) -> Result<()> {
        let path = format!("/projects/{}/variables/", escape(project_key));
        self.put::<Value>(&path, &[], vars).await.map(|_| ())
    }

    /// The instance-wide variables. An admin endpoint: most keys get a 403,
    /// which callers report as "could not be read" rather than "there are none".
    pub async fn instance_variables(&self) -> Result<Obj> {
        let v: Value = self.get("/admin/variables/", &[]).await?;
        Ok(match v {
            Value::Object(m) => m,
            _ => Obj::new(),
        })
    }
}

pub const SCOPE_LOCAL: &str = "local";
pub const SCOPE_STANDARD: &str = "standard";
pub const SCOPE_INSTANCE: &str = "instance";
pub const SCOPE_DECLARED: &str = "declared";
pub const SCOPE_BUILTIN: &str = "builtin";
pub const SCOPE_PARTITION: &str = "partition";

/// Everything a lookup can consult.
#[derive(Clone, Debug, Default)]
pub struct VarSources {
    pub project: String,
    pub local: Obj,
    pub standard: Obj,
    pub instance: Obj,
    /// Instance variables the person typed in because the key cannot read the
    /// real ones. They rank last: a value DSS gave wins.
    pub declared: BTreeMap<String, String>,
    /// Why the instance's variables are not in `instance` — a 403 on a key that
    /// is not an admin's, usually. Empty when they were read.
    pub instance_unread: String,
}

/// Lifts the two project scopes out of a `project_variables` read.
pub fn sources_of(project: &str, raw: &Obj) -> VarSources {
    let scope = |k: &str| raw.get(k).and_then(Value::as_object).cloned().unwrap_or_default();
    VarSources { project: project.into(), standard: scope("standard"), local: scope("local"), ..Default::default() }
}

/// A value a winning scope hid.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VarShadow {
    pub scope: String,
    pub value: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One variable a text uses, resolved.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct VarRef {
    pub name: String,
    /// What DSS will put in place of `${name}`. Meaningless when unknown or for
    /// a partition variable.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scope: String,
    /// The scopes that also define it and lost. A local variable hiding a
    /// standard one is the case worth seeing: it is how an automation node ends
    /// up running on a date nobody on the design node sees.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<VarShadow>,
    /// Where the text uses it, 1-based.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<usize>,
    #[serde(skip_serializing_if = "is_false")]
    pub unknown: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// DSS's substitution syntax. No nesting and no newline: a `${` that runs to the
/// next line is not a variable anybody wrote.
pub static VAR_PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{([^{}\n]+)\}").unwrap());

/// The variables a text refers to, in order of first use, each resolved.
pub fn used_variables(text: &str, src: &VarSources) -> Vec<VarRef> {
    let mut out: Vec<VarRef> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (line_no, line) in text.split('\n').enumerate() {
        for m in VAR_PATTERN.captures_iter(line) {
            let name = m[1].trim().to_string();
            let i = *index.entry(name.clone()).or_insert_with(|| {
                out.push(src.lookup(&name));
                out.len() - 1
            });
            if out[i].lines.last() != Some(&(line_no + 1)) {
                out[i].lines.push(line_no + 1);
            }
        }
    }
    out
}

impl VarSources {
    /// Resolves one name.
    pub fn lookup(&self, name: &str) -> VarRef {
        let mut r = VarRef { name: name.into(), ..Default::default() };
        // Partition variables are filled by the build, for the partition it is
        // building. There is no value to give before that.
        if name.starts_with("DKU_DST_") || name.starts_with("DKU_SRC_") {
            r.scope = SCOPE_PARTITION.into();
            r.note = tr("partition variable: its value depends on the partition being built", "variable de partition : sa valeur dépend de la partition construite").into();
            return r;
        }
        let declared: Obj = self.declared.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        for (scope, vars) in
            [(SCOPE_LOCAL, &self.local), (SCOPE_STANDARD, &self.standard), (SCOPE_INSTANCE, &self.instance), (SCOPE_DECLARED, &declared)]
        {
            let Some(v) = vars.get(name) else { continue };
            let (text, note) = render(v);
            if r.scope.is_empty() {
                r.scope = scope.into();
                r.value = text;
                r.note = note.into();
                continue;
            }
            r.shadows.push(VarShadow { scope: scope.into(), value: text });
        }
        if !r.scope.is_empty() {
            return r;
        }
        if name == "projectKey" && !self.project.is_empty() {
            r.scope = SCOPE_BUILTIN.into();
            r.value = self.project.clone();
            return r;
        }
        r.unknown = true;
        r.note = if self.instance_unread.is_empty() {
            tr("defined nowhere: neither in the project nor in the instance", "définie nulle part : ni dans le projet, ni dans l'instance").into()
        } else {
            let unread = &self.instance_unread;
            tr(
                format!("neither local nor standard; the instance variables could not be read ({unread}): it may be one, to declare in the instance's settings"),
                format!("ni locale ni standard ; les variables d'instance n'ont pas pu être lues ({unread}) : elle peut en être une, à déclarer dans les réglages de l'instance"),
            )
        };
        r
    }
}

/// What a value becomes once substituted into text. A string is itself;
/// anything else is its JSON, which is what DSS writes — and it is said,
/// because a list pasted into a WHERE clause is rarely what was meant.
fn render(v: &Value) -> (String, &'static str) {
    match v {
        Value::String(s) => (s.clone(), ""),
        Value::Number(n) => (n.as_f64().map(go_format_float).unwrap_or_else(|| n.to_string()), ""),
        Value::Bool(b) => (b.to_string(), ""),
        Value::Null => (String::new(), tr("null value: replaced by nothing", "valeur nulle : remplacée par du vide")),
        _ => (crate::gojson::to_string(v), tr("non-text value, written as JSON", "valeur non textuelle, écrite en JSON")),
    }
}

/// strconv.FormatFloat(f, 'f', -1, 64): the shortest digits, never an exponent.
fn go_format_float(f: f64) -> String {
    format!("{f}")
}

/// Replaces every variable of a text with its value, the way DSS does before
/// running a SQL recipe. What it cannot resolve is returned instead of
/// substituted: running a query with a `${…}` left in it, or with a value made
/// up for it, would be running a different query from the one DSS runs.
pub fn substitute(text: &str, src: &VarSources) -> (String, Vec<VarRef>, Vec<String>) {
    let mut refs = used_variables(text, src);
    let mut known: HashSet<String> = refs.iter().map(|r| r.name.clone()).collect();
    let mut out = text.to_string();
    // A value may itself use variables ("db": "${snowflake_env}"), and DSS
    // expands those too. The depth bound is what stops a variable that refers
    // to itself: what is still unexpanded then is reported, not run.
    for depth in 0.. {
        let used = used_variables(&out, src);
        if used.is_empty() {
            return (out, refs, Vec::new());
        }
        if depth == MAX_VAR_DEPTH {
            return (String::new(), refs, used.into_iter().map(|r| r.name).collect());
        }
        let mut values = HashMap::new();
        let mut missing = Vec::new();
        for r in used {
            if known.insert(r.name.clone()) {
                refs.push(r.clone());
            }
            if r.unknown || r.scope == SCOPE_PARTITION {
                missing.push(r.name);
                continue;
            }
            values.insert(r.name, r.value);
        }
        if !missing.is_empty() {
            return (String::new(), refs, missing);
        }
        out = VAR_PATTERN
            .replace_all(&out, |m: &regex::Captures| values.get(m[1].trim()).cloned().unwrap_or_default())
            .into_owned();
    }
    unreachable!()
}

/// How many times a value may refer to another variable.
const MAX_VAR_DEPTH: usize = 10;

/// One variable of the project as the variables panel lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VarRow {
    pub name: String,
    pub value: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadows: Vec<VarShadow>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Every variable the project and the instance define, each resolved: the table
/// that answers "what will a recipe see".
pub fn resolved_rows(src: &VarSources) -> Vec<VarRow> {
    let mut names: BTreeSet<&String> = BTreeSet::new();
    for m in [&src.local, &src.standard, &src.instance] {
        names.extend(m.keys());
    }
    names.extend(src.declared.keys());
    names
        .into_iter()
        .map(|name| {
            let r = src.lookup(name);
            VarRow { name: name.clone(), value: r.value, scope: r.scope, shadows: r.shadows, note: r.note }
        })
        .collect()
}

/// One scope as it is edited: indented JSON, keys sorted, so that two reads of
/// the same scope give the same text and comparing texts compares values.
pub fn scope_text(raw: &Obj, scope: &str) -> String {
    let v = match raw.get(scope) {
        None | Some(Value::Null) => Value::Object(Obj::new()),
        Some(v) => v.clone(),
    };
    crate::gojson::to_string_indent(&v, "  ")
}

/// Reads what someone typed for a scope. It has to be a JSON object, and when
/// it is not, the error says where it stopped — a line and a column.
pub fn parse_scope(text: &str) -> Result<Obj> {
    let mut de = serde_json::Deserializer::from_str(text);
    let v: Value = match serde::Deserialize::deserialize(&mut de) {
        Ok(v) => v,
        // serde points at the byte it stopped on; the Go client counted that
        // byte as read and said the column after it, and the panel has always
        // shown its number.
        Err(e) if e.is_eof() => bail!("{} unexpected EOF", tr("unreadable JSON:", "JSON illisible :")),
        Err(e) if e.line() > 0 => bail!("{}", tr(format!("unreadable JSON line {}, column {}", e.line(), e.column() + 1), format!("JSON illisible ligne {}, colonne {}", e.line(), e.column() + 1))),
        Err(e) => bail!("{} {e}", tr("unreadable JSON:", "JSON illisible :")),
    };
    if de.end().is_err() {
        bail!("{}", tr("unreadable JSON: text after the end of the object", "JSON illisible : du texte après la fin de l'objet"));
    }
    match normalise(v) {
        Value::Object(m) => Ok(m),
        _ => bail!("{}", tr("a variables scope is a JSON object { … }, not a single value", "une portée de variables est un objet JSON { … }, pas une valeur seule")),
    }
}

/// Writes a number typed as 12.0 as the 12 a read returns, as Go's float64
/// decode did, so that two texts holding the same values compare equal.
fn normalise(v: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, x)| (k, normalise(x))).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(normalise).collect()),
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap();
            if f == f.trunc() && f.abs() < 9.007_199_254_740_992e15 {
                Value::from(f as i64)
            } else {
                Value::Number(n)
            }
        }
        v => v,
    }
}

/// Whether two texts hold the same values. Formatting and key order do not
/// count.
pub fn same_scope(a: &str, b: &str) -> bool {
    match (parse_scope(a), parse_scope(b)) {
        (Ok(pa), Ok(pb)) => {
            crate::gojson::to_string(&Value::Object(pa)) == crate::gojson::to_string(&Value::Object(pb))
        }
        _ => a.trim() == b.trim(),
    }
}

#[cfg(test)]
mod tests;
