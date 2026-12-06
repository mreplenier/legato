//! Reading a dataset's table in its own database.
//!
//! DSS's data endpoint streams a dataset through DSS: a filter is evaluated as
//! the rows go by, so a rare value makes the whole table cross the wire before a
//! hundred rows are found, and nothing can be sorted or counted without reading
//! everything. When the dataset is a table on a database DSS can query, the
//! same questions are asked of the database instead, through DSS's own query
//! API on the dataset's connection — the database prunes, sorts and counts, and
//! DSS's rights on the connection still apply.
//!
//! The SQL is written here, from terms, in the few dialects this module knows
//! how to quote and limit. Anything outside them is not guessed at: the plan
//! says why it cannot be made, and the read goes through DSS's endpoint.

use crate::i18n::tr;
use std::collections::HashMap;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use super::data::{PreparedQuery, QueryTarget, numeric_type};
use super::rowfilter::{FilterTerm, format_number, op_of, parse_number};
use super::variables::{VarSources, substitute};
use super::{Client, Column, Obj, obj_of, str_of};

/// A server-side order: one column, either way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SortKey {
    pub column: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub desc: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a read of a dataset asks for beyond its first rows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "super::nullable")]
    pub filter: Vec<FilterTerm>,
    /// The ones to show, in the schema's order; empty is all.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "super::nullable")]
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SortKey>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub random: bool,
}

/// Where a dataset's table is and how its database is spoken to.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TablePlan {
    pub target: QueryTarget,
    /// The quoted, qualified name, variables substituted.
    pub table: String,
    #[serde(skip)]
    pub(crate) dialect: String,
    #[serde(skip)]
    pub(crate) schema: Vec<Column>,
}

/// The databases whose quoting, limit, null ordering and random order this
/// module writes. Kept short on purpose: each is a promise that the query sent
/// is the query meant.
fn sql_dialect(t: &str) -> Option<&'static str> {
    match t {
        "snowflake" | "postgresql" | "redshift" | "greenplum" => Some("limit"),
        "oracle" => Some("rownum"),
        "sqlserver" => Some("top"),
        _ => None,
    }
}

/// A dataset definition's declared columns.
pub fn schema_of(def: &Obj) -> Vec<Column> {
    super::datasets::read_dataset_settings("", def)
        .columns
        .into_iter()
        .map(|c| Column::new(c.name, c.r#type))
        .collect()
}

/// The part of `plan_table` that needs no variables.
pub fn reads_table(def: &Obj) -> bool {
    if sql_dialect(&str_of(def, "type").to_lowercase()).is_none() {
        return false;
    }
    let empty = Obj::new();
    let params = obj_of(def, "params").unwrap_or(&empty);
    let mode = str_of(params, "mode");
    if !mode.is_empty() && mode != "table" {
        return false;
    }
    !str_of(params, "connection").is_empty() && !str_of(params, "table").is_empty()
}

pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// How to query a dataset's table directly, or why it cannot be done. The
/// reason is meant to be shown: it is why the read went through DSS instead.
pub fn plan_table(def: &Obj, src: &VarSources) -> std::result::Result<TablePlan, String> {
    let typ = str_of(def, "type");
    let dialect = typ.to_lowercase();
    if sql_dialect(&dialect).is_none() {
        let t = if typ.is_empty() { "de type inconnu" } else { typ };
        return Err(tr(format!("a {t} dataset is not queried directly here"), format!("un dataset {t} ne s'interroge pas directement ici")));
    }
    let empty = Obj::new();
    let params = obj_of(def, "params").unwrap_or(&empty);
    let mode = str_of(params, "mode");
    if !mode.is_empty() && mode != "table" {
        return Err(tr("this dataset is defined by a query, not by a table", "ce dataset est défini par une requête, pas par une table").into());
    }
    let conn = str_of(params, "connection");
    if conn.is_empty() || str_of(params, "table").is_empty() {
        return Err(tr("the definition names no table", "la définition ne nomme pas de table").into());
    }
    let mut parts = Vec::new();
    for key in ["catalog", "schema", "table"] {
        let v = str_of(params, key);
        if v.is_empty() {
            continue;
        }
        let (text, _, missing) = substitute(v, src);
        if !missing.is_empty() {
            let vars = missing.join("}, ${");
            let mut why = tr(format!("the table's {key} uses ${{{vars}}}, with no value here"), format!("le {key} de la table utilise ${{{vars}}}, sans valeur ici"));
            if !src.instance_unread.is_empty() {
                let unread = &src.instance_unread;
                why += &tr(format!(" (the instance variables could not be read: {unread})"), format!(" (les variables d'instance n'ont pas pu être lues : {unread})"));
            }
            return Err(why);
        }
        if dialect == "oracle" && key == "catalog" {
            continue;
        }
        parts.push(quote_ident(&text));
    }
    Ok(TablePlan {
        target: QueryTarget { connection: conn.into(), r#type: typ.into(), direct: String::new() },
        table: parts.join("."),
        dialect,
        schema: schema_of(def),
    })
}

/// A string literal. A backslash is refused rather than written: Snowflake and
/// Redshift read it as an escape and PostgreSQL does not, and a literal that
/// means two things is not sent.
fn quote_sql(s: &str) -> Result<String> {
    if s.contains('\\') {
        bail!("{}", tr("a value holds a backslash, which databases do not all read the same way", "une valeur contient une barre oblique inverse, que les bases ne lisent pas toutes de la même façon"));
    }
    Ok(format!("'{}'", s.replace('\'', "''")))
}

/// Escapes LIKE's wildcards with '!', which no dialect here treats specially
/// inside a literal.
fn like_escape(s: &str) -> String {
    s.replace('!', "!!").replace('%', "!%").replace('_', "!_")
}

/// A declared type whose comparisons read the same in every dialect here. A
/// date compared to a string literal, or a boolean, does not.
fn text_type(t: &str) -> bool {
    t.eq_ignore_ascii_case("string") || t.is_empty()
}

fn sql_symbol(op: &str) -> &'static str {
    match op {
        "eq" => "=",
        "gt" => ">",
        "ge" => ">=",
        "lt" => "<",
        "le" => "<=",
        _ => "",
    }
}

impl TablePlan {
    pub fn schema(&self) -> &[Column] {
        &self.schema
    }

    /// The terms as a WHERE condition, or why it cannot be written.
    pub fn where_clause(&self, terms: &[FilterTerm]) -> Result<String> {
        let types: HashMap<&str, &str> = self.schema.iter().map(|c| (c.name.as_str(), c.r#type.as_str())).collect();
        let mut parts = Vec::new();
        for t in terms {
            if t.op == "search" {
                parts.push(self.search_sql(&t.value)?);
                continue;
            }
            let Some(&typ) = types.get(t.column.as_str()) else {
                bail!("{}", tr(format!("column {} is not in the dataset's schema", t.column), format!("la colonne {} n'est pas dans le schéma du dataset", t.column)));
            };
            let numeric = numeric_type(typ);
            let not_comparable = || {
                anyhow!("{}", tr(format!("{} is of type {typ}, which databases do not all compare the same way", t.column), format!("{} est de type {typ}, que les bases ne comparent pas toutes de la même façon", t.column)))
            };
            let not_number = |v: &str| anyhow!("{}", tr(format!("{} is numeric: « {v} » is not a number", t.column), format!("{} est numérique : « {v} » n'est pas un nombre", t.column)));
            if t.op == "in" {
                let mut lits = Vec::with_capacity(t.values.len());
                for v in &t.values {
                    if numeric {
                        lits.push(format_number(parse_number(v).map_err(|_| not_number(v))?));
                    } else {
                        lits.push(quote_sql(v)?);
                    }
                }
                if lits.is_empty() {
                    bail!("{}", tr(format!("no value to search for in {}", t.column), format!("aucune valeur à chercher dans {}", t.column)));
                }
                if !numeric && !text_type(typ) {
                    return Err(not_comparable());
                }
                parts.push(format!("{} IN ({})", quote_ident(&t.column), lits.join(", ")));
                continue;
            }
            if !numeric && !text_type(typ) {
                return Err(not_comparable());
            }
            if op_of(&t.op, numeric).is_none() {
                bail!("{}", tr(format!("operator {:?} does not apply to column {}", t.op, t.column), format!("l'opérateur {:?} ne s'applique pas à la colonne {}", t.op, t.column)));
            }
            let col = quote_ident(&t.column);
            match t.op.as_str() {
                // Oracle stores '' as NULL: the second half would be a
                // comparison with NULL, which is never true.
                "empty" if numeric || self.dialect == "oracle" => parts.push(format!("{col} IS NULL")),
                "empty" => parts.push(format!("({col} IS NULL OR {col} = '')")),
                "nonempty" if numeric || self.dialect == "oracle" => parts.push(format!("{col} IS NOT NULL")),
                "nonempty" => parts.push(format!("({col} IS NOT NULL AND {col} <> '')")),
                op if numeric => {
                    let lit = format_number(parse_number(&t.value).map_err(|_| not_number(&t.value))?);
                    if op == "ne" {
                        parts.push(format!("({col} <> {lit} OR {col} IS NULL)"));
                    } else {
                        parts.push(format!("{col} {} {lit}", sql_symbol(op)));
                    }
                }
                "eq" => parts.push(format!("{col} = {}", quote_sql(&t.value)?)),
                "ne" => parts.push(format!("({col} <> {} OR {col} IS NULL)", quote_sql(&t.value)?)),
                "contains" => parts.push(format!(
                    "LOWER({col}) LIKE {} ESCAPE '!'",
                    quote_sql(&format!("%{}%", like_escape(&t.value.to_lowercase())))?
                )),
                "starts" => {
                    parts.push(format!("{col} LIKE {} ESCAPE '!'", quote_sql(&format!("{}%", like_escape(&t.value)))?))
                }
                _ => {}
            }
        }
        Ok(parts.join(" AND "))
    }

    fn search_sql(&self, value: &str) -> Result<String> {
        let lit = quote_sql(&format!("%{}%", like_escape(&value.to_lowercase())))?;
        let ors: Vec<String> = self
            .schema
            .iter()
            .filter(|c| c.r#type.eq_ignore_ascii_case("string"))
            .map(|c| format!("LOWER({}) LIKE {} ESCAPE '!'", quote_ident(&c.name), lit))
            .collect();
        if ors.is_empty() {
            bail!("{}", tr("no text column to search in", "aucune colonne texte où chercher"));
        }
        Ok(format!("({})", ors.join(" OR ")))
    }

    /// The read: the columns asked for, the filter, the order, and at most
    /// limit+1 rows — one more than shown, to know whether there are more.
    pub fn select(&self, spec: &ReadSpec, columns: &[String], limit: usize) -> Result<String> {
        let wh = self.where_clause(&spec.filter)?;
        let list =
            if columns.is_empty() { "*".to_string() } else { columns.iter().map(|c| quote_ident(c)).collect::<Vec<_>>().join(", ") };
        let mut body = format!("FROM {}", self.table);
        if !wh.is_empty() {
            body += &format!("\nWHERE {wh}");
        }
        if spec.random {
            body += &format!("\nORDER BY {}", self.random());
        } else if let Some(sort) = &spec.sort {
            let col = quote_ident(&sort.column);
            let dir = if sort.desc { "DESC" } else { "ASC" };
            // Empty cells last both ways, as on screen; NULLS LAST is not SQL
            // Server's, a CASE is everyone's.
            body += &format!("\nORDER BY CASE WHEN {col} IS NULL THEN 1 ELSE 0 END, {col} {dir}");
        }
        let n = limit + 1;
        Ok(match sql_dialect(&self.dialect) {
            Some("top") => format!("SELECT TOP {n} {list}\n{body}"),
            Some("rownum") => format!("SELECT * FROM (\nSELECT {list}\n{body}\n) WHERE ROWNUM <= {n}"),
            _ => format!("SELECT {list}\n{body}\nLIMIT {n}"),
        })
    }

    /// The number of rows that pass the filter.
    pub fn count(&self, filter: &[FilterTerm]) -> Result<String> {
        let wh = self.where_clause(filter)?;
        let mut sql = format!("SELECT COUNT(*) AS app_lignes FROM {}", self.table);
        if !wh.is_empty() {
            sql += &format!("\nWHERE {wh}");
        }
        Ok(sql)
    }

    fn random(&self) -> &'static str {
        match self.dialect.as_str() {
            "oracle" => "DBMS_RANDOM.VALUE",
            "sqlserver" => "NEWID()",
            _ => "RANDOM()",
        }
    }
}

impl Client {
    /// Asks the table itself what columns it has, for a dataset whose definition
    /// declares none — a table pointed at and never read by DSS. One query that
    /// reads a single row; the columns come from the query's own schema, or
    /// from the header typed as nothing rather than as a guess. The plan takes
    /// the answer as its schema.
    pub async fn table_columns(&self, project_key: &str, p: &mut TablePlan) -> Result<Vec<Column>> {
        let sql = p.select(&ReadSpec::default(), &[], 0)?;
        let rows = self.query_rows(project_key, &p.target, &sql, 0).await?;
        let mut schema = rows.schema;
        if schema.is_empty() {
            schema = rows.header.into_iter().map(|h| Column::new(h, "")).collect();
        }
        if schema.is_empty() {
            bail!("{}", tr(format!("table {} returned no column", p.table), format!("la table {} n'a rendu aucune colonne", p.table)));
        }
        p.schema = schema.clone();
        Ok(schema)
    }

    /// Runs the plan's count and reads its one value; the SQL sent comes back
    /// with it, so the panel can show what was asked.
    pub async fn table_count(&self, project_key: &str, p: &TablePlan, filter: &[FilterTerm]) -> (Result<i64>, String) {
        let sql = match p.count(filter) {
            Ok(s) => s,
            Err(e) => return (Err(e), String::new()),
        };
        let q = PreparedQuery { sql: sql.clone(), bounded: true, why: String::new() };
        let res = match self.run_query(project_key, p.target.clone(), q, 1).await {
            Ok(r) => r,
            Err(e) => return (Err(e), sql),
        };
        let got = match res.sample.rows.first().and_then(|r| r.first()) {
            Some(v) if res.sample.rows.len() == 1 => v.trim().parse::<i64>().map_err(|_| {
                anyhow!("{}", tr(format!("the count returned « {v} », which is not a number"), format!("le comptage a rendu « {v} », qui n'est pas un nombre")))
            }),
            _ => Err(anyhow!("{}", tr("the count did not return a single value", "le comptage n'a pas rendu une seule valeur"))),
        };
        (got, sql)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan(t: &str) -> TablePlan {
        let def = json!({"type": t, "params": {"connection": "c", "catalog": "DB", "schema": "${s}", "table": "T"},
            "schema": {"columns": [{"name": "a", "type": "string"}, {"name": "n", "type": "bigint"}, {"name": "d", "type": "date"}]}});
        let src = VarSources { local: json!({"s": "S"}).as_object().unwrap().clone(), ..Default::default() };
        plan_table(def.as_object().unwrap(), &src).unwrap()
    }

    fn term(c: &str, op: &str, v: &str) -> FilterTerm {
        FilterTerm { column: c.into(), op: op.into(), value: v.into(), values: vec![] }
    }

    #[test]
    fn a_plan_quotes_and_limits_by_dialect() {
        let p = plan("Snowflake");
        assert_eq!(p.table, r#""DB"."S"."T""#);
        let spec = ReadSpec { filter: vec![term("a", "contains", "50%"), term("n", "ne", "3")], ..Default::default() };
        assert_eq!(
            p.select(&spec, &["a".into()], 100).unwrap(),
            "SELECT \"a\"\nFROM \"DB\".\"S\".\"T\"\nWHERE LOWER(\"a\") LIKE '%50!%%' ESCAPE '!' AND (\"n\" <> 3 OR \"n\" IS NULL)\nLIMIT 101"
        );
        let o = plan("Oracle");
        assert_eq!(o.table, r#""S"."T""#);
        assert!(o.select(&ReadSpec::default(), &[], 9).unwrap().ends_with("WHERE ROWNUM <= 10"));
        assert!(p.where_clause(&[term("d", "eq", "2024")]).is_err());
        assert!(p.where_clause(&[term("a", "eq", "a\\b")]).is_err());
    }

    #[test]
    fn a_missing_variable_is_said() {
        let def = json!({"type": "PostgreSQL", "params": {"connection": "c", "table": "${t}"}});
        let why = plan_table(def.as_object().unwrap(), &VarSources::default()).unwrap_err();
        assert_eq!(why, "le table de la table utilise ${t}, sans valeur ici");
    }
}
