//! Differential tests: the Go client's answers on a corpus, recorded as JSON,
//! and this port's answers on the same inputs. The corpus is every query of the
//! Go repository's tests and demo, so a divergence here is a divergence a user
//! of either client would see.

use serde_json::Value;

/// A recorded file, gzipped in testdata/golden.
pub(crate) fn golden_path(name: &str) -> String {
    golden(name)
}

pub(crate) fn golden(name: &str) -> String {
    use std::io::Read;
    let path = format!("{}/testdata/golden/{name}.json.gz", env!("CARGO_MANIFEST_DIR"));
    let mut out = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&path).expect(&path)).read_to_string(&mut out).unwrap();
    // Recorded when the app was called dku: what it writes under its own name
    // reads as legato, and its SQL aliases are app_ (as long, so the columns
    // recorded still fall right). The demo's data (schema dku, dku-datalake)
    // stays.
    let out = [
        ("dku_apercu", "app_apercu"),
        ("DKU_APERCU", "APP_APERCU"),
        ("dku_lignes", "app_lignes"),
        ("DKU_LIGNES", "APP_LIGNES"),
        ("dku-doc-theme", "legato-doc-theme"),
        ("que dku ajoute", "que legato ajoute"),
        ("Écrit par dku", "Écrit par legato"),
        ("Écrit par \\u003cb\\u003edku", "Écrit par \\u003cb\\u003elegato"),
        ("content=\\\"dku\\\"", "content=\\\"legato\\\""),
    ]
    .iter()
    .fold(out, |out, (old, new)| out.replace(old, new));
    // The interface has called DSS's recipes scripts since December 2026: the
    // word changes in what this port writes, never in the inputs recorded.
    let words: &[(&str, &str)] = match name {
        "doc" => &[
            (r"(\d+ datasets? · \d+ )recipe(s?)\b", "${1}script$2"),
            (r"(\d+ datasets? · \d+ )rec…", "${1}scr…"),
            (r#"(\\u003e|\\u003cth\\u003e|## |\[|\| |\\")Recipe(s?)\b"#, "${1}Script$2"),
            (r"(\\u003e|\| )recipes( \||\\u003c)", "${1}scripts$2"),
            ("colonne, recipe…", "colonne, script…"),
        ],
        "scope" => &[(r#"(« [^»%"\\]+ » n'est ni une entrée )de la recipe"#, "${1}du script")],
        "traces" => &[
            (r"recipe (\w+) : ", "script $1 : "),
            ("cette recipe", "ce script"),
            ("à moins de quatre recipes", "à moins de quatre scripts"),
            ("recipe illisible", "script illisible"),
        ],
        _ => &[],
    };
    words.iter().fold(out, |out, (old, new)| regex::Regex::new(old).unwrap().replace_all(&out, *new).into_owned())
}

fn records(raw: &str) -> Vec<Value> {
    serde_json::from_str(raw).expect("golden file parses")
}

/// Compares and reports every divergence at once, with its input.
fn check(name: &str, raw: &str, input: &str, run: impl Fn(&Value) -> Value) {
    let mut bad = Vec::new();
    let recs = records(raw);
    for rec in &recs {
        let got = run(&rec[input]);
        if got != rec["out"] {
            bad.push(format!(
                "--- input:\n{}\n--- want:\n{}\n--- got:\n{}",
                rec[input],
                serde_json::to_string_pretty(&rec["out"]).unwrap(),
                serde_json::to_string_pretty(&got).unwrap()
            ));
        }
    }
    assert!(bad.is_empty(), "{name}: {} of {} differ\n{}", bad.len(), recs.len(), bad[..bad.len().min(3)].join("\n\n"));
}

#[test]
fn query_columns_read_as_the_go_client_reads_them() {
    check("sqlcols", &golden("sqlcols"), "sql", |sql| {
        serde_json::to_value(super::sqlcols::read_query_columns(sql.as_str().unwrap())).unwrap()
    });
}

fn format_options(o: &Value) -> super::sqlrules::FormatOptions {
    super::sqlrules::FormatOptions {
        keywords: super::sqlformat::KeywordCase::parse(o["keywords"].as_str().unwrap_or("")),
        off: o["off"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect(),
    }
}

#[test]
fn queries_format_as_the_go_client_formats_them() {
    let recs = records(&golden("format"));
    let mut bad = 0;
    for rec in &recs {
        let (text, n) = super::sqlformat::format_sql(rec["sql"].as_str().unwrap(), &format_options(&rec["opts"]));
        let got = serde_json::json!([text, n]);
        if got != rec["out"] {
            if bad < 3 {
                eprintln!("--- {:?} {}\nwant {}\ngot  {}", rec["sql"], rec["opts"], rec["out"], got);
            }
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "{bad} of {} differ", recs.len());
}

fn inputs_of(v: &Value) -> Vec<super::completion::InputSchema> {
    serde_json::from_value(if v.is_null() { Value::Array(vec![]) } else { v.clone() }).unwrap()
}

#[test]
fn queries_lint_as_the_go_client_lints_them() {
    use super::sqllint::{LintContext, lint_sql};
    use super::sqlrules::LintOptions;
    let recs = records(&golden("lint"));
    let mut bad = Vec::new();
    for rec in &recs {
        let sql = rec["sql"].as_str().unwrap();
        let ins = inputs_of(&rec["inputs"]);
        let (ctx, opts) = match rec["ctx"].as_str().unwrap() {
            "recipe" => (LintContext::Recipe, LintOptions::default()),
            "console" => (LintContext::Console, LintOptions::default()),
            _ => (
                LintContext::Recipe,
                LintOptions { off: ["select-star", "whitespace"].map(String::from).into(), ..Default::default() },
            ),
        };
        let got = serde_json::to_value(lint_sql(sql, ctx, &ins, &opts)).unwrap();
        if got != rec["out"] {
            bad.push(format!("{sql:?} {}\nwant {}\ngot  {}", rec["ctx"], rec["out"], got));
        }
    }
    assert!(bad.is_empty(), "{} of {} differ\n{}", bad.len(), recs.len(), bad[..bad.len().min(3)].join("\n"));
}

#[test]
fn scopes_read_as_the_go_client_reads_them() {
    use super::scope::{ScopeAsk, scope_at};
    let recs = records(&golden("scope"));
    let mut bad = Vec::new();
    for rec in &recs {
        let ask = ScopeAsk {
            text: rec["sql"].as_str().unwrap().into(),
            caret: rec["caret"].as_u64().unwrap() as usize,
            ask: rec["ask"].as_str().unwrap().into(),
            sql: rec["isSql"].as_bool().unwrap(),
            inputs: inputs_of(&rec["inputs"]),
        };
        let mut sc = scope_at(&ask);
        if ask.sql && ask.caret % 2 == 0 {
            sc.recase(super::sqlformat::KeywordCase::Upper);
        }
        let got = serde_json::to_value(sc).unwrap();
        if got != rec["out"] {
            bad.push(format!("{:?} caret {} ask {:?}\nwant {}\ngot  {}", ask.text, ask.caret, ask.ask, rec["out"], got));
        }
    }
    assert!(bad.is_empty(), "{} of {} differ\n{}", bad.len(), recs.len(), bad[..bad.len().min(3)].join("\n"));
}

/// Null as an empty list, on both sides: Go writes a list it never appended to
/// as null, and where that difference reaches nobody it is not a divergence.
fn loose(v: &Value) -> Value {
    match v {
        Value::Null => Value::Array(vec![]),
        Value::Array(a) => Value::Array(a.iter().map(loose).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), loose(v))).collect()),
        v => v.clone(),
    }
}

fn err_of<T>(r: &anyhow::Result<T>) -> Value {
    match r {
        Ok(_) => Value::Null,
        Err(e) => Value::String(e.to_string()),
    }
}

fn report(name: &str, bad: Vec<String>, total: usize) {
    assert!(bad.is_empty(), "{name}: {} of {total} differ\n{}", bad.len(), bad[..bad.len().min(3)].join("\n\n"));
}

#[test]
fn queries_prepare_as_the_go_client_prepares_them() {
    use super::data::{prepare_query, split_statements, blank_literals};
    use super::script::prepare_script;
    let recs = records(&golden("queries"));
    let mut bad = Vec::new();
    for rec in &recs {
        let s = rec["sql"].as_str().unwrap();
        let prepare: Vec<Value> = ["Snowflake", "PostgreSQL", "Oracle", "SQLServer", "DB2", "Hive", ""]
            .iter()
            .map(|db| {
                let r = prepare_query(s, db, 100);
                let p = r.as_ref().map(|p| serde_json::to_value(p).unwrap()).unwrap_or(serde_json::json!({"sql": "", "bounded": false}));
                serde_json::json!([p, err_of(&r)])
            })
            .collect();
        let stmts = split_statements(s);
        let script = if stmts.is_empty() {
            Value::Null
        } else {
            let r = prepare_script(&stmts, "Snowflake", 50);
            match &r {
                Ok((p, w)) => serde_json::json!([p, w, Value::Null]),
                Err(e) => serde_json::json!([{"sql": "", "bounded": false}, Value::Null, e.to_string()]),
            }
        };
        let got = serde_json::json!({"prepare": prepare, "split": stmts, "script": script, "blank": blank_literals(s)});
        if loose(&got) != loose(&rec["out"]) {
            bad.push(format!("{s:?}\nwant {}\ngot  {}", rec["out"], got));
        }
    }
    report("queries", bad, recs.len());
}

#[test]
fn errors_are_located_as_the_go_client_locates_them() {
    use super::sqlerror::{RunText, locate_error};
    use super::variables::VarSources;
    let recs = records(&golden("locate"));
    let mut bad = Vec::new();
    for rec in &recs {
        let rt = RunText {
            typed: rec["typed"].as_str().unwrap().into(),
            vars: VarSources {
                project: "P".into(),
                local: rec["vars"].as_object().unwrap().clone(),
                ..Default::default()
            },
            substituted: rec["rt"]["substituted"].as_str().unwrap().into(),
            sql: rec["rt"]["sql"].as_str().unwrap().into(),
            sent: rec["rt"]["sent"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect(),
        };
        let msg = rec["msg"].as_str().unwrap();
        let got = serde_json::to_value(locate_error(&rt, msg)).unwrap();
        if got != rec["out"] {
            bad.push(format!("{:?} / {msg:?}\nwant {}\ngot  {}", rt.typed, rec["out"], got));
        }
    }
    report("locate", bad, recs.len());
}

#[test]
fn tables_plan_as_the_go_client_plans_them() {
    use super::data::read_columns;
    use super::rowfilter::filter_formula;
    use super::tablesql::{ReadSpec, plan_table, reads_table, schema_of};
    use super::variables::VarSources;
    let recs = records(&golden("tables"));
    let mut bad = Vec::new();
    for rec in &recs {
        let def = rec["def"].as_object().unwrap();
        let src = VarSources {
            project: "P".into(),
            local: rec["vars"].as_object().unwrap().clone(),
            instance_unread: "403".into(),
            ..Default::default()
        };
        let spec: ReadSpec = serde_json::from_value(rec["spec"].clone()).unwrap();
        let schema = schema_of(def);
        let f = filter_formula(&spec.filter, &schema);
        let plan = plan_table(def, &src);
        let mut got = serde_json::json!({
            "why": plan.as_ref().err().cloned().unwrap_or_default(),
            "reads": reads_table(def),
            "formula": [f.as_ref().cloned().unwrap_or_default(), err_of(&f)],
            "readColumns": read_columns(&spec, &schema),
        });
        if let Ok(p) = &plan {
            let sel = p.select(&spec, &spec.columns, 100);
            let cnt = p.count(&spec.filter);
            got["plan"] = serde_json::to_value(p).unwrap();
            got["select"] = serde_json::json!([sel.as_ref().cloned().unwrap_or_default(), err_of(&sel)]);
            got["count"] = serde_json::json!([cnt.as_ref().cloned().unwrap_or_default(), err_of(&cnt)]);
        }
        if loose(&got) != loose(&rec["out"]) {
            bad.push(format!("{} {}\nwant {}\ngot  {}", rec["def"], rec["spec"], rec["out"], got));
        }
    }
    report("tables", bad, recs.len());
}

#[test]
fn samples_read_as_the_go_client_reads_them() {
    use super::data::{ReadSource, finish_read, read_tsv};
    use super::tablesql::ReadSpec;
    let recs = records(&golden("samples"));
    let mut bad = Vec::new();
    for rec in &recs {
        let schema: Vec<super::Column> = serde_json::from_value(rec["schema"].clone()).unwrap();
        let spec: ReadSpec = serde_json::from_value(rec["spec"].clone()).unwrap();
        let limit = rec["limit"].as_u64().unwrap() as usize;
        let rows = read_tsv(rec["tsv"].as_str().unwrap().as_bytes(), true, limit).unwrap();
        let src = ReadSource { kind: rec["kind"].as_str().unwrap().into(), ..Default::default() };
        let read = finish_read(rows.clone(), limit, &schema, &spec, src);
        let got = serde_json::json!({"header": rows.header, "rows": rows.rows, "more": rows.more, "err": Value::Null, "read": read});
        if loose(&got) != loose(&rec["out"]) {
            bad.push(format!("{:?} {}\nwant {}\ngot  {}", rec["tsv"], rec["spec"], rec["out"], got));
        }
    }
    report("samples", bad, recs.len());
}
