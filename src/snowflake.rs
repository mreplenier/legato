//! Reading from Snowflake directly, over its SQL API.
//!
//! The SQL API (POST /api/v2/statements) is plain HTTPS and JSON: no driver,
//! and the same client shape as the DSS one beside it. A statement that
//! finishes within the request comes back with its first partition of rows;
//! one that does not is polled by its handle until it does.
//!
//! Nothing here decides what may be sent: the caller has read the statements
//! and, when they can change more than the session, has asked first. A text of
//! several statements is one request and so one session.

use crate::i18n::tr;
use std::time::Duration;

use anyhow::{Result, bail};
use chrono::{DateTime, FixedOffset, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

/// How to reach one Snowflake account.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// The account identifier (xy12345.eu-west-1, orgname-account) or the whole
    /// URL, for a proxy or a private link.
    pub account: String,
    pub warehouse: String,
    pub role: String,
    pub database: String,
    pub schema: String,
    /// How Snowflake reads the bearer token: PROGRAMMATIC_ACCESS_TOKEN (the
    /// default) or OAUTH.
    pub token_type: String,
}

/// One column of a result, typed in DSS's words so that the rows read the same
/// as when DSS read them.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub r#type: String,
}

/// What a query answers: the last statement's first rows.
#[derive(Clone, Debug, Default)]
pub struct QueryResult {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub more: bool,
    pub columns: Vec<Column>,
}

/// Sends statements to one account.
pub struct Client {
    cfg: Config,
    base: String,
    token: String,
    http: reqwest::Client,
    /// How long to wait between two asks about a running statement.
    pub poll: Duration,
}

// Every field reads `null` as its default, as Go's decoder did: Snowflake
// sends `"scale": null` for a column of text, and a field refusing it lost
// the whole answer — rows shown as none.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StatementResponse {
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    code: String,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    message: String,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    statement_handle: String,
    /// Set once a multi-statement request has finished: one handle per
    /// statement, in the order they were sent.
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    statement_handles: Vec<String>,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    result_set_meta_data: Option<Meta>,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    data: Vec<Vec<Option<String>>>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct Meta {
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    num_rows: i64,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    row_type: Option<Vec<RowType>>,
    /// The result's partitions; the response carries the first one's rows, the
    /// others are asked for by number.
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    partition_info: Vec<Value>,
}

#[derive(Deserialize, Default, Clone)]
struct RowType {
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    name: String,
    #[serde(default, rename = "type", deserialize_with = "crate::dss::nullable")]
    ty: String,
    #[serde(default, deserialize_with = "crate::dss::nullable")]
    scale: i64,
}

/// What Snowflake said about a statement it refused or failed.
#[derive(Debug)]
pub struct Error {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.code.is_empty() {
            write!(f, "Snowflake (HTTP {}) : {}", self.status, self.message)
        } else {
            write!(f, "Snowflake {} : {}", self.code, self.message)
        }
    }
}

impl std::error::Error for Error {}

/// Precedes every statement sent: see `Client::query`.
const IGNORE_CASE: &str = "ALTER SESSION SET QUOTED_IDENTIFIERS_IGNORE_CASE = TRUE; ";

/// Asks Snowflake to stop a statement nobody waits for any more when the query
/// future is dropped while polling. Left running, a statement keeps its
/// warehouse busy until its own timeout. Dropping is how a caller gives up in
/// async Rust, so the cancel rides on `Drop` rather than on a select.
struct CancelOnDrop {
    http: reqwest::Client,
    url: String,
    token: String,
    token_type: String,
    armed: bool,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        let req = self
            .http
            .post(&self.url)
            .bearer_auth(&self.token)
            .header("X-Snowflake-Authorization-Token-Type", &self.token_type)
            .timeout(Duration::from_secs(5))
            .json(&json!({}));
        rt.spawn(async move {
            let _ = req.send().await;
        });
    }
}

impl Client {
    /// The token is a programmatic access token or an OAuth access token, as
    /// `token_type` says.
    pub fn new(mut cfg: Config, token: &str) -> Result<Client> {
        if cfg.account.trim().is_empty() {
            bail!("{}", tr("Snowflake account not filled in", "compte Snowflake non renseigné"));
        }
        if token.is_empty() {
            bail!("{}", tr("no Snowflake token", "aucun jeton Snowflake"));
        }
        let mut base = cfg.account.trim().trim_end_matches('/').to_string();
        if !base.contains("://") {
            base = format!("https://{base}.snowflakecomputing.com");
        }
        if cfg.token_type.is_empty() {
            cfg.token_type = "PROGRAMMATIC_ACCESS_TOKEN".into();
        }
        let http = reqwest::Client::builder().timeout(Duration::from_secs(120)).build()?;
        Ok(Client { cfg, base, token: token.to_string(), http, poll: Duration::from_millis(500) })
    }

    /// The account this client reads, as configured.
    pub fn account(&self) -> &str {
        &self.cfg.account
    }

    /// Runs one statement, or a script sent in one request and so run in one
    /// session, and returns the first rows of the last statement: at most
    /// `limit` (negative for all), and whether there were more. Values are
    /// written as DSS writes them: dates as dates, timestamps in ISO, NULL as
    /// an empty cell. `timeout` is how long the caller waits, when it says.
    pub async fn query(&self, sql: &str, limit: i64, timeout: Option<Duration>) -> Result<QueryResult> {
        // DSS writes table names between double quotes, and a connection set up
        // not to be case sensitive resolves them as Snowflake does unquoted
        // ones. Quoted names must resolve the same way here, or "dev_DB" is
        // looked up as exactly that and is not DEV_DB.
        //
        // The SQL API refuses this parameter in the payload (error 391917), so
        // it is set by a first statement of the same request, which shares the
        // session with the query. MULTI_STATEMENT_COUNT 0 leaves the number of
        // statements free, so a SQL text that holds several still runs.
        let mut body = json!({
            "statement": format!("{IGNORE_CASE}{sql}"),
            "timeout": statement_timeout(timeout),
            "parameters": {"MULTI_STATEMENT_COUNT": 0},
        });
        for (k, v) in [
            ("warehouse", &self.cfg.warehouse),
            ("role", &self.cfg.role),
            ("database", &self.cfg.database),
            ("schema", &self.cfg.schema),
        ] {
            if !v.is_empty() {
                body[k] = json!(v);
            }
        }
        let mut resp = self.send(reqwest::Method::POST, "/api/v2/statements", Some(&body)).await?;

        // Still running: asked again by its handle until it is not.
        let mut guard = None;
        while resp.result_set_meta_data.as_ref().and_then(|m| m.row_type.as_ref()).is_none()
            && resp.statement_handles.is_empty()
            && !resp.statement_handle.is_empty()
        {
            let handle = resp.statement_handle.clone();
            guard.get_or_insert_with(|| CancelOnDrop {
                http: self.http.clone(),
                url: format!("{}/api/v2/statements/{handle}/cancel", self.base),
                token: self.token.clone(),
                token_type: self.cfg.token_type.clone(),
                armed: true,
            });
            tokio::time::sleep(self.poll).await;
            resp = self.send(reqwest::Method::GET, &format!("/api/v2/statements/{handle}"), None).await?;
        }
        if let Some(g) = guard.as_mut() {
            g.armed = false;
        }

        // The rows are the last statement's: the session setting comes first.
        let mut handle = resp.statement_handle.clone();
        if let Some(last) = resp.statement_handles.last().cloned() {
            handle = last;
            resp = self.send(reqwest::Method::GET, &format!("/api/v2/statements/{handle}"), None).await?;
        }

        let meta = resp.result_set_meta_data.clone().unwrap_or_default();
        let row_type = meta.row_type.clone().unwrap_or_default();
        let mut out = QueryResult::default();
        for rt in &row_type {
            out.header.push(rt.name.clone());
            out.columns.push(Column { name: rt.name.clone(), r#type: dss_type(&rt.ty, rt.scale).into() });
        }
        let mut data = std::mem::take(&mut resp.data);
        let mut part = 1;
        loop {
            for raw in data {
                if limit >= 0 && out.rows.len() as i64 == limit {
                    out.more = true;
                    break;
                }
                let row = raw
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| match (v, row_type.get(i)) {
                        (Some(v), Some(rt)) => display(&v, &rt.ty),
                        _ => String::new(),
                    })
                    .collect();
                out.rows.push(row);
            }
            // A large result comes in partitions, and only the first is in the
            // answer: the others are read while rows are still wanted, so that a
            // long answer is never taken for a short one.
            if out.more || part >= meta.partition_info.len() || handle.is_empty() {
                break;
            }
            data = self
                .send(reqwest::Method::GET, &format!("/api/v2/statements/{handle}?partition={part}"), None)
                .await?
                .data;
            part += 1;
        }
        if meta.num_rows > out.rows.len() as i64 {
            out.more = true;
        }
        Ok(out)
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<StatementResponse> {
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
            .header("X-Snowflake-Authorization-Token-Type", &self.cfg.token_type)
            .header("Accept", "application/json")
            .header("User-Agent", "legato");
        if let Some(b) = body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|e| anyhow::anyhow!("{} {}", tr("Snowflake unreachable:", "Snowflake injoignable :"), crate::dss::with_cause(&e)))?;
        let status = res.status().as_u16();
        let raw = crate::dss::read_capped(res, 64 << 20).await?;
        let read = serde_json::from_slice::<StatementResponse>(&raw);
        // An answer that does not read is said, never taken for no rows.
        if matches!(status, 200 | 202) {
            return read.map_err(|e| anyhow::anyhow!("{}", tr(format!("unreadable answer from Snowflake: {e}"), format!("réponse de Snowflake illisible : {e}"))));
        }
        let out = read.unwrap_or_default();
        match status {
            401 | 403 => Err(Error {
                status,
                code: out.code,
                message: non_empty(out.message, tr("token refused or without rights — Settings → Snowflake direct", "jeton refusé ou sans droit — Réglages → Snowflake direct")),
            }
            .into()),
            _ => Err(Error {
                status,
                code: out.code,
                message: non_empty(out.message, String::from_utf8_lossy(&raw).trim()),
            }
            .into()),
        }
    }
}

/// How long Snowflake may run a statement: as long as the caller waits, when it
/// says, and otherwise under the two minutes a preview is given.
fn statement_timeout(timeout: Option<Duration>) -> i64 {
    match timeout {
        Some(d) => (d.as_secs() as i64 - 5).max(1),
        None => 110,
    }
}

fn non_empty(a: String, b: impl Into<String>) -> String {
    if a.is_empty() { b.into() } else { a }
}

/// Names a Snowflake column type the way DSS would show it.
pub fn dss_type(t: &str, scale: i64) -> &'static str {
    match t.to_lowercase().as_str() {
        "fixed" if scale > 0 => "double",
        "fixed" => "bigint",
        "real" => "double",
        "boolean" => "boolean",
        "date" | "timestamp_ntz" | "timestamp_ltz" | "timestamp_tz" => "date",
        _ => "string",
    }
}

/// Writes a value as text. The SQL API sends dates as a count of days and
/// timestamps as seconds since the epoch, which is not what anyone reading a
/// table expects; everything else is already text.
pub fn display(v: &str, t: &str) -> String {
    match t.to_lowercase().as_str() {
        "date" => {
            if let Some(d) = v.parse::<i64>().ok().and_then(|days| DateTime::from_timestamp(days * 86400, 0)) {
                return d.format("%Y-%m-%d").to_string();
            }
        }
        "timestamp_ntz" | "timestamp_ltz" => {
            if let Some(ts) = epoch(v) {
                return ts.format("%Y-%m-%d %H:%M:%S").to_string();
            }
        }
        "timestamp_tz" => {
            // "seconds.fraction offset", the offset in minutes plus 1440.
            let parts: Vec<&str> = v.split_whitespace().collect();
            if let Some(ts) = parts.first().and_then(|p| epoch(p)) {
                if let Some(zone) = parts
                    .get(1)
                    .and_then(|o| o.parse::<i32>().ok())
                    .and_then(|off| FixedOffset::east_opt((off - 1440) * 60))
                {
                    if parts.len() == 2 {
                        return ts.with_timezone(&zone).format("%Y-%m-%d %H:%M:%S %:z").to_string();
                    }
                }
                return ts.format("%Y-%m-%d %H:%M:%S").to_string();
            }
        }
        _ => {}
    }
    v.to_string()
}

fn epoch(v: &str) -> Option<DateTime<Utc>> {
    let (sec, frac) = v.split_once('.').unwrap_or((v, ""));
    let s: i64 = sec.parse().ok()?;
    let ns = if frac.is_empty() { 0 } else { format!("{frac}000000000")[..9].parse().unwrap_or(0) };
    DateTime::from_timestamp(s, ns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_dss_writes_them() {
        assert_eq!(display("19000", "DATE"), "2022-01-08");
        assert_eq!(display("1700000000.123", "timestamp_ntz"), "2023-11-14 22:13:20");
        assert_eq!(display("1700000000.000 1500", "timestamp_tz"), "2023-11-14 23:13:20 +01:00");
        assert_eq!(display("abc", "text"), "abc");
        assert_eq!(dss_type("FIXED", 2), "double");
        assert_eq!(dss_type("fixed", 0), "bigint");
    }

    /// An answer as Snowflake writes it: a column of text has no scale, and
    /// says so with `null`.
    #[test]
    fn nulls_in_an_answer_are_read_as_go_read_them() {
        let raw = r#"{"resultSetMetaData":{"numRows":2,"format":"jsonv2","partitionInfo":[{"rowCount":2,"uncompressedSize":40}],
            "rowType":[{"name":"ID","database":"DB","schema":"S","table":"T","precision":38,"scale":0,"type":"fixed","nullable":true,"byteLength":null,"length":null,"collation":null},
                       {"name":"NOM","database":"DB","schema":"S","table":"T","precision":null,"scale":null,"type":"text","nullable":true,"byteLength":64,"length":16,"collation":null}]},
            "data":[["1","a"],["2",null]],"code":"090001","statementStatusUrl":"/api/v2/statements/x","sqlState":"00000",
            "statementHandle":"x","message":"Statement executed successfully.","createdOn":1700000000000}"#;
        let r: StatementResponse = serde_json::from_str(raw).unwrap();
        let rt = r.result_set_meta_data.unwrap().row_type.unwrap();
        assert_eq!((rt[1].name.as_str(), rt[1].scale), ("NOM", 0));
        assert_eq!(r.data[1], vec![Some("2".to_string()), None]);
        let r: StatementResponse = serde_json::from_str(r#"{"code":null,"message":null,"statementHandle":null,"data":null}"#).unwrap();
        assert!(r.code.is_empty() && r.data.is_empty());
    }

    #[test]
    fn the_account_becomes_a_url() {
        let c = Client::new(Config { account: "xy12345.eu-west-1".into(), ..Default::default() }, "t").unwrap();
        assert_eq!(c.base, "https://xy12345.eu-west-1.snowflakecomputing.com");
        let c = Client::new(Config { account: "http://127.0.0.1:9/".into(), ..Default::default() }, "t").unwrap();
        assert_eq!(c.base, "http://127.0.0.1:9");
        assert!(Client::new(Config::default(), "t").is_err());
    }
}
