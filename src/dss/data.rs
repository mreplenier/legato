//! Looking at rows: the first lines of a dataset, and the first lines a
//! recipe's query returns.
//!
//! Both come back from DSS as a stream, not as JSON, and both can be enormous —
//! a dataset is read whole unless the reader stops, and a query computes
//! whatever it computes. So this module reads a bounded number of rows and then
//! hangs up, and it is careful to say what that means: rows shown in the order
//! DSS streams them are the *first* rows, not a sample, and a query that could
//! not be bounded on the database side ran whole even if only a hundred of its
//! rows were read.
//!
//! The TSV is parsed as the bytes arrive (csv-core, no allocation per byte),
//! and dropping the response is hanging up: a stream of a million rows is left
//! after a hundred without reading the rest.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Instant;

use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::rowfilter::{FilterOp, FilterTerm, filter_formula, filter_operators, unfiltered};
use super::sampleprofile::{ColumnOrder, ColumnProfile, at, profile_column};
use super::sqltext::{Scanner, has_word_prefix, first_top_level, last_top_level, split_top_level, strip_comments};
use super::tablesql::{ReadSpec, SortKey, TablePlan};
use super::{ApiError, Client, Column, Obj, Query, Rows, arr_of, error_message, escape, obj_of, str_of};

/// How many rows a preview shows. Enough to see what the data looks like, few
/// enough that a panel of them stays a panel.
pub const SAMPLE_LIMIT: usize = 100;

/// Where a value is cut. A free-text column of a real instance can hold a whole
/// document per row, and a preview is for recognising values.
pub const CELL_LIMIT: usize = 400;

/// What is read from a stream at most, rows or no rows.
const MAX_STREAM: usize = 16 << 20;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One column of a preview.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SampleColumn {
    pub name: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    /// Aligns the column right. Decided here from the declared type, so that
    /// the page does not have to know DSS's type names.
    #[serde(skip_serializing_if = "is_false")]
    pub numeric: bool,
}

/// A bounded read of rows, with what it covers.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DataSample {
    pub columns: Vec<SampleColumn>,
    pub rows: Vec<Vec<String>>,
    /// There were rows past the last one shown. False means every row is on
    /// screen, a statement about the data made only when the stream ended.
    pub more: bool,
    pub limit: usize,
    /// What the reader should know to read the rows right: that they are the
    /// first ones and not a sample, that an empty cell may be a NULL, that a
    /// long value was cut.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// One per column: what the rows read show of each, and its two orders.
    pub profiles: Vec<ColumnProfile>,
    pub orders: Vec<ColumnOrder>,
    /// The cells, as [row, column], whose value was cut. Filtering on what such
    /// a cell shows would be filtering on another value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<[usize; 2]>,
    /// What the rows were read through, when they were; `operators` is set only
    /// where a filter can be sent — a dataset, not a query's result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<SampleFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operators: Option<BTreeMap<&'static str, &'static [FilterOp]>>,
}

/// A filter as it was sent, and what came of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SampleFilter {
    pub terms: Vec<FilterTerm>,
    /// The rows returned that do not pass the filter: an instance that did not
    /// apply it. The rows are then shown for what they are — unfiltered.
    #[serde(skip_serializing_if = "is_zero")]
    pub ignored: usize,
}

/// Where the rows were read, and exactly what was sent there.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ReadSource {
    /// "dss" — the dataset's data endpoint — or "sql", a query on the dataset's
    /// table through DSS's query API.
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub connection: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub r#type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sql: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub formula: String,
    /// What answered the query instead of DSS, when it was not DSS.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub direct: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sampling: String,
    /// Why a read that could have gone to the database did not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fallback: String,
    /// Said of every read that went through DSS although a direct connection is
    /// set up: the person expects these reads to bypass DSS.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// A read of a dataset, as the panel shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetRead {
    #[serde(flatten)]
    pub sample: DataSample,
    pub source: ReadSource,
    /// The whole schema, for choosing the columns to show: `columns` holds only
    /// the ones read.
    #[serde(serialize_with = "super::null_empty")]
    pub all_columns: Vec<SampleColumn>,
    /// The order the database applied to the whole dataset; `random` says the
    /// rows were drawn at random. Neither is set when not applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sorted: Option<SortKey>,
    #[serde(skip_serializing_if = "is_false")]
    pub random: bool,
    /// The table can be asked directly — sorted, counted, sampled by the
    /// database; `query_note` is why not, when it cannot.
    pub queryable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub query_note: String,
}

/// DSS's sampling method for "n rows at random", in the shape its own Python
/// client sends.
const SAMPLING_RANDOM: &str = "RANDOM_FIXED_NB";

impl Client {
    /// Reads a dataset through DSS's data endpoint: the first rows, those that
    /// pass the filter — evaluated by DSS on the whole dataset — or rows drawn
    /// at random. Only the columns asked for are streamed, plus those the filter
    /// needs to be checked.
    pub async fn dataset_sample(
        &self,
        project_key: &str,
        name: &str,
        schema: &[Column],
        limit: usize,
        spec: &ReadSpec,
    ) -> Result<DatasetRead> {
        let limit = if limit == 0 { SAMPLE_LIMIT } else { limit };
        if spec.sort.is_some() {
            bail!("{}", tr("DSS's data endpoint does not sort", "l'endpoint de données de DSS ne trie pas"));
        }
        let formula = if spec.filter.is_empty() { String::new() } else { filter_formula(&spec.filter, schema)? };
        let mut src = ReadSource { kind: "dss".into(), formula: formula.clone(), ..Default::default() };
        let mut q: Vec<(&str, String)> = vec![("format", "tsv-excel-header".into())];
        if !formula.is_empty() {
            q.push(("filter", formula));
        }
        let read = read_columns(spec, schema);
        if !spec.columns.is_empty() {
            q.push(("columns", read.join(",")));
        }
        if spec.random {
            src.sampling = format!(r#"{{"samplingMethod":"{}","maxRecords":{}}}"#, SAMPLING_RANDOM, limit + 1);
            q.push(("sampling", src.sampling.clone()));
        }
        let got = self.data_rows(project_key, name, &q, limit).await?;
        let mut out = finish_read(got.clone(), limit, schema, spec, src);
        if spec.random {
            // A sampling parameter an instance ignored gives the first rows,
            // which would then be shown as drawn at random. The first rows are
            // read again — a hundred, cheap — and compared.
            q.retain(|(k, _)| *k != "sampling");
            let note = match self.data_rows(project_key, name, &q, limit).await {
                Err(_) => {
                    out.random = true;
                    tr("Drawn at random by DSS (not checked: reading the first rows again failed).", "Tirées au hasard par DSS (non vérifié : la relecture des premières lignes a échoué).")
                }
                Ok(head) if !head.more => {
                    tr("The dataset holds fewer rows than the preview: the sample is the whole dataset.", "Le dataset tient en moins de lignes que l'aperçu : l'échantillon est le dataset entier.")
                }
                Ok(head) if same_rows(&head, &got) => {
                    tr("DSS returned the first rows: this instance did not apply the sampling asked for.", "DSS a rendu les premières lignes : cette instance n'a pas appliqué l'échantillonnage demandé.")
                }
                Ok(_) => {
                    out.random = true;
                    tr("Drawn at random by DSS from the whole dataset: another draw will give other rows.", "Tirées au hasard par DSS parmi tout le dataset : un autre tirage donnera d'autres lignes.")
                }
            };
            out.sample.notes.insert(0, note.into());
        }
        Ok(out)
    }

    /// Streams the data endpoint and hangs up after limit+1 rows.
    async fn data_rows(&self, project_key: &str, name: &str, q: &[(&str, String)], limit: usize) -> Result<Rows> {
        let path = format!("/projects/{}/datasets/{}/data/", escape(project_key), escape(name));
        let query: Vec<(&str, &str)> = q.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let resp = self.stream(reqwest::Method::GET, &path, &query, None).await?;
        read_tsv_stream(resp, true, limit).await
    }

    /// Reads a dataset by querying its table. It refuses, with the reason, what
    /// the plan cannot write — the caller then reads through DSS.
    pub async fn dataset_table_sample(
        &self,
        project_key: &str,
        p: &TablePlan,
        limit: usize,
        spec: &ReadSpec,
    ) -> Result<DatasetRead> {
        let limit = if limit == 0 { SAMPLE_LIMIT } else { limit };
        let read = if spec.columns.is_empty() { Vec::new() } else { read_columns(spec, p.schema()) };
        let sql = p.select(spec, &read, limit)?;
        let got = self.query_rows(project_key, &p.target, &sql, limit as i64).await?;
        let src = ReadSource {
            kind: "sql".into(),
            connection: p.target.connection.clone(),
            r#type: p.target.r#type.clone(),
            sql,
            direct: self.direct_name(&p.target),
            ..Default::default()
        };
        let mut out = finish_read(got, limit, p.schema(), spec, src);
        out.queryable = true;
        out.sorted = spec.sort.clone();
        out.random = spec.random;
        if spec.random {
            out.sample.notes.insert(
                0,
                tr(
                    "Drawn at random by the database from the rows that pass the filter: another draw will give other rows.",
                    "Tirées au hasard par la base parmi les lignes qui passent le filtre : un autre tirage donnera d'autres lignes.",
                )
                .into(),
            );
        }
        Ok(out)
    }

    /// Sends a request and hands back the response for its body to be read as
    /// a stream. Same concurrency lanes as every request; no retries, since a
    /// stream half-read cannot be resumed. The slot is held by the returned
    /// value, so that a stream nobody reads any more frees it when dropped.
    pub(crate) async fn stream(
        &self,
        method: reqwest::Method,
        path: &str,
        query: Query<'_>,
        body: Option<&Value>,
    ) -> Result<Streamed> {
        let permits = self.owned_slot().await;
        let mut req = self.authed(method.clone(), &self.url(path, query));
        if let Some(b) = body {
            req = req.json(b);
        }
        let resp = req.send().await.map_err(|e| anyhow!("dss: {method} {path}: {e}"))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let payload = super::read_capped(resp, 64 << 10).await.unwrap_or_default();
            return Err(ApiError { status, method: method.to_string(), path: path.into(), message: error_message(&payload) }
                .into());
        }
        Ok(Streamed { resp, _permits: permits })
    }
}

/// A response being streamed, and the ceiling's slot it holds.
pub(crate) struct Streamed {
    pub resp: reqwest::Response,
    _permits: super::OwnedSlot,
}

/// What a read must stream: the columns shown, plus those the filter names — a
/// filter is checked on the rows that come back, and cannot be checked on a
/// column that did not.
pub fn read_columns(spec: &ReadSpec, schema: &[Column]) -> Vec<String> {
    if spec.columns.is_empty() {
        return schema.iter().map(|c| c.name.clone()).collect();
    }
    let mut want: HashSet<&str> = spec.columns.iter().map(String::as_str).collect();
    for t in &spec.filter {
        if t.op == "search" {
            want.extend(schema.iter().filter(|c| c.r#type.eq_ignore_ascii_case("string")).map(|c| c.name.as_str()));
            continue;
        }
        want.insert(&t.column);
    }
    schema.iter().filter(|c| want.contains(c.name.as_str())).map(|c| c.name.clone()).collect()
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

/// Checks the rows against the filter, drops the columns read only for that
/// check, and says what the rows are.
pub fn finish_read(got: Rows, limit: usize, schema: &[Column], spec: &ReadSpec, src: ReadSource) -> DatasetRead {
    let Rows { mut header, mut rows, more, .. } = got;
    // Checked before `build_sample` cuts the long values: a « contains » can
    // match past the cut.
    let ignored = if spec.filter.is_empty() { 0 } else { unfiltered(&header, schema, &rows, &spec.filter) };
    if !spec.columns.is_empty() {
        (header, rows) = project(&header, &rows, &spec.columns);
    }
    let mut sample = build_sample(&header, schema, rows, more, limit);
    sample.operators = Some(filter_operators());
    let nrows = sample.rows.len();
    let mut out = DatasetRead {
        sample,
        all_columns: schema
            .iter()
            .map(|c| SampleColumn { name: c.name.clone(), r#type: c.r#type.clone(), numeric: numeric_type(&c.r#type) })
            .collect(),
        ..Default::default()
    };
    let sql = src.kind == "sql";
    let wh = if sql { tr("evaluated by the database", "évalué par la base") } else { tr("evaluated by DSS", "évalué par DSS") };
    let mut first = String::new();
    if !spec.random && spec.filter.is_empty() {
        first = match (spec.sort.is_none(), sql) {
            (true, true) => tr("The first rows, in the order the database returns them: this is not a sample.", "Les premières lignes, dans l'ordre où la base les rend : ce n'est pas un échantillon."),
            (true, false) => tr("The first rows, in the order DSS reads them: this is not a sample.", "Les premières lignes, dans l'ordre où DSS les lit : ce n'est pas un échantillon."),
            (false, _) => tr("The first rows of the whole dataset in this order, sorted by the database.", "Les premières lignes de tout le dataset dans cet ordre, triées par la base."),
        }
        .into();
    }
    if !spec.filter.is_empty() {
        out.sample.filter = Some(SampleFilter { terms: spec.filter.clone(), ignored });
        if ignored > 0 {
            let verb = if ignored > 1 { "ne le passent pas" } else { "ne le passe pas" };
            let s = plural(ignored);
            first = tr(
                format!("The filter was not applied: {ignored} row{s} of {nrows} {}. These rows are not filtered.", if ignored > 1 { "do not pass it" } else { "does not pass it" }),
                format!("Le filtre n'a pas été appliqué : {ignored} ligne{s} sur {nrows} {verb}. Ces lignes ne sont pas filtrées."),
            );
        } else if spec.random {
        } else if nrows == 0 {
            first = tr(format!("No row of the dataset passes this filter, {wh} on all of them."), format!("Aucune ligne du dataset ne passe ce filtre, {wh} sur toutes."));
        } else if more {
            first = tr(format!("The first rows that pass the filter, {wh} on the whole dataset."), format!("Les premières lignes qui passent le filtre, {wh} sur tout le dataset."));
            if src.kind == "dss" {
                first += tr(" To find a hundred, DSS may have read many more.", " Pour en trouver cent, DSS a pu en lire beaucoup plus.");
            }
        } else {
            first = tr(format!("Every row of the dataset that passes the filter, {wh}."), format!("Toutes les lignes du dataset qui passent le filtre, {wh}."));
        }
    }
    if !first.is_empty() {
        out.sample.notes.insert(0, first);
    }
    out.source = src;
    out
}

/// Keeps the named columns, in the header's order.
fn project(header: &[String], rows: &[Vec<String>], keep: &[String]) -> (Vec<String>, Vec<Vec<String>>) {
    let want: HashSet<&str> = keep.iter().map(String::as_str).collect();
    let idx: Vec<usize> = header.iter().enumerate().filter(|(_, n)| want.contains(n.as_str())).map(|(i, _)| i).collect();
    let h = idx.iter().map(|&i| header[i].clone()).collect();
    let out = rows.iter().map(|row| idx.iter().map(|&i| at(row, i).to_string()).collect()).collect();
    (h, out)
}

/// Two reads returned the same rows in the same order.
fn same_rows(a: &Rows, b: &Rows) -> bool {
    a.header == b.header && a.rows == b.rows
}

/// Puts the header, the declared types and the rows together.
pub fn build_sample(header: &[String], schema: &[Column], rows: Vec<Vec<String>>, more: bool, limit: usize) -> DataSample {
    let types: HashMap<&str, &str> = schema.iter().map(|c| (c.name.as_str(), c.r#type.as_str())).collect();
    let columns: Vec<SampleColumn> = header
        .iter()
        .map(|h| {
            let t = types.get(h.as_str()).copied().unwrap_or("");
            SampleColumn { name: h.clone(), r#type: t.into(), numeric: numeric_type(t) }
        })
        .collect();
    let (profiles, orders): (Vec<_>, Vec<_>) =
        columns.iter().enumerate().map(|(j, c)| profile_column(&rows, j, c.numeric)).unzip();
    let mut out = DataSample { columns, rows, more, limit, profiles, orders, ..Default::default() };
    let (mut cut, mut empty) = (false, false);
    for (r, row) in out.rows.iter_mut().enumerate() {
        for (i, v) in row.iter_mut().enumerate() {
            if v.len() > CELL_LIMIT {
                *v = format!("{}…", super::sqltext::cut_bytes(v, CELL_LIMIT));
                out.cut.push([r, i]);
                cut = true;
            }
            if v.is_empty() {
                empty = true;
            }
        }
    }
    if empty {
        out.notes.push(tr("An empty cell may be an empty string or a NULL: DSS's export does not tell them apart.", "Une cellule vide peut être une chaîne vide ou un NULL : l'export de DSS ne les distingue pas.").into());
    }
    if cut {
        out.notes.push(tr(format!("Values longer than {CELL_LIMIT} characters are cut."), format!("Les valeurs de plus de {CELL_LIMIT} caractères sont coupées.")));
    }
    out
}

pub fn numeric_type(t: &str) -> bool {
    matches!(
        t.to_lowercase().as_str(),
        "tinyint" | "smallint" | "int" | "bigint" | "float" | "double" | "decimal" | "number" | "numeric" | "integer" | "real"
    )
}

/// Reads DSS's "tsv-excel" export as it arrives: tab-separated, quoted like
/// Excel does when a value holds a tab, a newline or a quote. It reads at most
/// `limit` rows and reports whether another one followed, then drops the
/// response — which is hanging up.
pub(crate) async fn read_tsv_stream(s: Streamed, with_header: bool, limit: usize) -> Result<Rows> {
    let mut resp = s.resp;
    let mut tsv = Tsv::new(with_header, limit);
    let mut read = 0usize;
    while let Some(chunk) = resp.chunk().await? {
        let room = MAX_STREAM - read;
        let chunk = &chunk[..chunk.len().min(room)];
        read += chunk.len();
        if tsv.feed(chunk)? || read >= MAX_STREAM {
            return Ok(tsv.finish());
        }
    }
    tsv.feed_end()?;
    Ok(tsv.finish())
}

/// `read_tsv_stream` over bytes already read.
pub fn read_tsv(input: &[u8], with_header: bool, limit: usize) -> Result<Rows> {
    let mut tsv = Tsv::new(with_header, limit);
    if !tsv.feed(&input[..input.len().min(MAX_STREAM)])? {
        tsv.feed_end()?;
    }
    Ok(tsv.finish())
}

/// An incremental TSV reader: records are complete only once their line ends,
/// whatever the chunks the network cut the stream into.
struct Tsv {
    rdr: csv_core::Reader,
    field: Vec<u8>,
    ends: Vec<usize>,
    out_len: usize,
    ends_len: usize,
    with_header: bool,
    header_done: bool,
    limit: usize,
    rows: Rows,
    done: bool,
}

impl Tsv {
    fn new(with_header: bool, limit: usize) -> Tsv {
        Tsv {
            rdr: csv_core::ReaderBuilder::new().delimiter(b'\t').build(),
            field: vec![0; 4096],
            ends: vec![0; 64],
            out_len: 0,
            ends_len: 0,
            with_header,
            header_done: !with_header,
            limit,
            rows: Rows::default(),
            done: false,
        }
    }

    /// Feeds bytes; true once enough rows were read to stop.
    fn feed(&mut self, input: &[u8]) -> Result<bool> {
        self.feed_inner(input, false)
    }

    /// Empty input is the end of the stream to csv-core, so it is only ever
    /// handed one when the stream did end.
    fn feed_inner(&mut self, mut input: &[u8], eof: bool) -> Result<bool> {
        while !self.done {
            if input.is_empty() && !eof {
                return Ok(false);
            }
            let (res, nin, nout, nend) =
                self.rdr.read_record(input, &mut self.field[self.out_len..], &mut self.ends[self.ends_len..]);
            input = &input[nin..];
            self.out_len += nout;
            // csv-core counts the field ends from the start of the record,
            // across calls, which is the buffer's start here.
            self.ends_len += nend;
            match res {
                csv_core::ReadRecordResult::InputEmpty => return Ok(false),
                csv_core::ReadRecordResult::OutputFull => self.field.resize(self.field.len() * 2, 0),
                csv_core::ReadRecordResult::OutputEndsFull => self.ends.resize(self.ends.len() * 2, 0),
                csv_core::ReadRecordResult::Record => self.record()?,
                csv_core::ReadRecordResult::End => {
                    self.done = true;
                }
            }
        }
        Ok(self.done)
    }

    fn feed_end(&mut self) -> Result<()> {
        self.feed_inner(&[], true).map(|_| ())
    }

    fn record(&mut self) -> Result<()> {
        let mut rec = Vec::with_capacity(self.ends_len);
        let mut start = 0;
        for &end in &self.ends[..self.ends_len] {
            let raw = &self.field[start..end];
            rec.push(String::from_utf8(raw.to_vec()).unwrap_or_else(|_| String::from_utf8_lossy(raw).into_owned()));
            start = end;
        }
        self.out_len = 0;
        self.ends_len = 0;
        if !self.header_done {
            self.header_done = true;
            self.rows.header = rec;
            return Ok(());
        }
        if self.rows.rows.len() == self.limit {
            self.rows.more = true;
            self.done = true;
            return Ok(());
        }
        self.rows.rows.push(rec);
        Ok(())
    }

    fn finish(self) -> Rows {
        let _ = self.with_header;
        self.rows
    }
}

// ---- running a recipe's query ----

/// Where a SQL recipe runs: the connection its inputs share, and what kind of
/// database that is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QueryTarget {
    #[serde(default)]
    pub connection: String,
    #[serde(rename = "type", default)]
    pub r#type: String,
    /// What answered instead of DSS, when the connection's queries are sent
    /// straight to its database. Empty through DSS.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub direct: String,
}

/// The datasets a recipe definition names in a role block, every role
/// included: a join's second input is in "main" on some versions and in a role
/// of its own on others.
fn recipe_refs(recipe: &Obj, block: &str) -> Vec<String> {
    let Some(roles) = obj_of(recipe, block) else { return Vec::new() };
    roles
        .values()
        .filter_map(Value::as_object)
        .flat_map(|r| arr_of(r, "items").iter())
        .filter_map(Value::as_object)
        .map(|m| str_of(m, "ref"))
        .filter(|r| !r.is_empty())
        .map(String::from)
        .collect()
}

pub fn recipe_inputs(recipe: &Obj) -> Vec<String> {
    recipe_refs(recipe, "inputs")
}

pub fn recipe_outputs(recipe: &Obj) -> Vec<String> {
    recipe_refs(recipe, "outputs")
}

/// Where a recipe's query runs, from the definitions of its inputs — or of its
/// output, for a query that reads no dataset DSS knows. It refuses rather than
/// picks: inputs on two connections, or on one that is not a database, have no
/// single place to run.
pub fn query_target_of(inputs: &[String], outputs: &[String], defs: &HashMap<String, Obj>) -> Result<QueryTarget> {
    let names = if inputs.is_empty() { outputs } else { inputs };
    if names.is_empty() {
        bail!("{}", tr("the script declares neither input nor output: no connection to run it on", "le script ne déclare ni entrée ni sortie : aucune connexion où l'exécuter"));
    }
    let mut target: Option<(String, QueryTarget)> = None;
    let empty = Obj::new();
    for name in names {
        let Some(def) = defs.get(name) else {
            bail!("{}", tr(format!("unreadable definition of {name}: its connection is unknown"), format!("définition de {name} illisible : sa connexion est inconnue")));
        };
        let params = obj_of(def, "params").unwrap_or(&empty);
        let (conn, typ) = (str_of(params, "connection"), str_of(def, "type"));
        if conn.is_empty() || str_of(params, "table").is_empty() {
            let t = if typ.is_empty() { tr("unknown", "inconnue") } else { typ };
            bail!(
                "{}",
                tr(
                    format!("{name} is on a {t} connection, not in a database: the query cannot run as is"),
                    format!("{name} est sur une connexion {t}, pas dans une base : la requête ne peut pas s'exécuter telle quelle")
                )
            );
        }
        match &target {
            None => {
                target = Some((
                    name.clone(),
                    QueryTarget { connection: conn.into(), r#type: typ.into(), direct: String::new() },
                ))
            }
            Some((first, t)) if t.connection != conn => {
                let other = &t.connection;
                bail!(
                    "{}",
                    tr(
                        format!("{first} is on {other} and {name} on {conn}: no single connection to run the query on"),
                        format!("{first} est sur {other} et {name} sur {conn} : pas de connexion unique où exécuter la requête")
                    )
                )
            }
            _ => {}
        }
    }
    Ok(target.unwrap().1)
}

/// What a query that only reads never says. A sql_query recipe is a SELECT by
/// contract, and this client runs nothing else: a preview that could delete
/// rows is not a preview.
pub(crate) static WRITE_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(insert|update|delete|merge|drop|create|alter|truncate|grant|revoke|call|exec|execute|copy|unload|put)\b")
        .unwrap()
});

/// A recipe's query as it will be sent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PreparedQuery {
    pub sql: String,
    /// The database is told to stop at the limit. When it is not, the query
    /// runs whole and only its first rows are read — which on a large join is
    /// the whole cost for a hundred rows, and is asked about first.
    #[serde(default)]
    pub bounded: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// One of the several statements a recipe's text holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Statement {
    /// 1-based, what a request names.
    pub index: usize,
    pub preview: String,
    /// It starts as a read; the others (SET, CREATE TEMP TABLE…) are never run
    /// here, and the one that follows them may depend on what they did.
    pub read: bool,
    #[serde(skip)]
    pub sql: String,
}

/// Cuts a recipe's text at its top-level semicolons, comments and empty parts
/// out. A single statement comes back as a list of one.
pub fn split_statements(sql: &str) -> Vec<Statement> {
    let clean = strip_comments(sql);
    let mut out: Vec<Statement> = Vec::new();
    for part in split_top_level(clean.trim(), b';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut preview = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if preview.chars().count() > 140 {
            preview = format!("{}…", preview.chars().take(140).collect::<String>());
        }
        out.push(Statement {
            index: out.len() + 1,
            preview,
            sql: part.to_string(),
            read: has_word_prefix(part, "select") || has_word_prefix(part, "with"),
        });
    }
    out
}

/// Makes a recipe's (substituted) SQL into what is sent: comments out, the
/// trailing semicolon out, refused if it is not a single read, and wrapped in
/// the dialect's way of saying "at most n rows" when there is one.
pub fn prepare_query(sql: &str, db_type: &str, limit: usize) -> Result<PreparedQuery> {
    let stripped = strip_comments(sql);
    let mut clean = stripped.trim();
    while let Some(c) = clean.strip_suffix(';') {
        clean = c.trim();
    }
    if clean.is_empty() {
        bail!("{}", tr("the query is empty", "la requête est vide"));
    }
    if split_top_level(clean, b';').iter().filter(|p| !p.trim().is_empty()).count() > 1 {
        bail!("{}", tr("several statements separated by « ; »: only one reading query runs here", "plusieurs instructions séparées par « ; » : seule une requête de lecture s'exécute ici"));
    }
    if !has_word_prefix(clean, "select") && !has_word_prefix(clean, "with") {
        bail!("{}", tr("the query starts with neither SELECT nor WITH: only a read runs here", "la requête ne commence ni par SELECT ni par WITH : seule une lecture s'exécute ici"));
    }
    if let Some(m) = WRITE_WORDS.find(&blank_literals(clean)) {
        let word = m.as_str().to_uppercase();
        bail!("{}", tr(format!("the query contains {word}: only a read runs here"), format!("la requête contient {word} : seule une lecture s'exécute ici")));
    }

    let n = limit + 1; // one more than shown, to know whether there are more
    let body = format!("SELECT * FROM (\n{clean}\n) app_apercu");
    let order_by = first_top_level(clean, "order by").is_some();
    let with = has_word_prefix(clean, "with");
    let dialect = dialect_of(db_type);
    let bounded = |sql: String| PreparedQuery { sql, bounded: true, why: String::new() };
    // A derived table has no order: SQL lets the database drop an ORDER BY
    // inside one, and Snowflake does. An ordered query is bounded in place
    // instead, the limit after its ORDER BY; one that already says how many
    // rows it wants is sent as it is, its own limit standing.
    if order_by && (dialect == "limit" || dialect == "fetch") {
        if ["limit", "fetch", "offset"].iter().any(|w| last_top_level(clean, w).is_some()) {
            return Ok(bounded(clean.to_string()));
        }
        if dialect == "fetch" {
            return Ok(bounded(format!("{clean}\nFETCH FIRST {n} ROWS ONLY")));
        }
        return Ok(bounded(format!("{clean}\nLIMIT {n}")));
    }
    Ok(match dialect {
        "limit" => bounded(format!("{body} LIMIT {n}")),
        "fetch" => bounded(format!("{body} FETCH FIRST {n} ROWS ONLY")),
        "rownum" => bounded(format!("SELECT * FROM (\n{clean}\n) WHERE ROWNUM <= {n}")),
        // SQL Server takes neither a WITH nor an ORDER BY inside a derived
        // table. Rewriting either is rewriting the query, so it is sent as it
        // is, and said.
        "top" if with || order_by => PreparedQuery {
            sql: clean.into(),
            bounded: false,
            why: tr(format!("on {db_type}, a query with WITH or ORDER BY is not limited without being rewritten"), format!("sur {db_type}, une requête avec WITH ou ORDER BY ne se limite pas sans être réécrite")),
        },
        "top" => bounded(format!("SELECT TOP {n} * FROM (\n{clean}\n) app_apercu")),
        _ => PreparedQuery {
            sql: clean.into(),
            bounded: false,
            why: if db_type.is_empty() {
                tr("how to limit a query on this database is not known here", "la façon de limiter une requête sur cette base n'est pas connue ici").into()
            } else {
                tr(format!("how to limit a query on {db_type} is not known here"), format!("la façon de limiter une requête sur {db_type} n'est pas connue ici"))
            },
        },
    })
}

/// How a database says "the first n rows", by DSS dataset type.
fn dialect_of(db_type: &str) -> &'static str {
    match db_type.to_lowercase().as_str() {
        "postgresql" | "snowflake" | "redshift" | "greenplum" | "mysql" | "vertica" | "bigquery" | "athena"
        | "databricks" | "trino" | "presto" | "sparksql" | "saphana" | "exasol" | "netezza" | "singlestore" => "limit",
        "db2" => "fetch",
        "oracle" => "rownum",
        "sqlserver" | "synapse" | "teradata" => "top",
        _ => "",
    }
}

/// Replaces what is inside strings and quoted names with spaces, so that a word
/// search sees only the query's own words: a status called 'DELETE' is data.
pub fn blank_literals(sql: &str) -> String {
    let mut b = sql.as_bytes().to_vec();
    let mut sc = Scanner::new(sql);
    while !sc.done() {
        let at = sc.i;
        let was_in = sc.in_string || sc.in_quoted;
        sc.step();
        if was_in || sc.in_string || sc.in_quoted {
            b[at] = b' ';
        }
    }
    // Every byte of a quoted run is blanked, whole characters included.
    String::from_utf8(b).unwrap_or_default()
}

/// A recipe's query, run.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    #[serde(flatten)]
    pub sample: DataSample,
    pub sent: PreparedQuery,
    pub target: QueryTarget,
    #[serde(rename = "elapsedMs")]
    pub elapsed_ms: i64,
}

impl Client {
    /// Sends a prepared query to a connection and reads its first rows.
    pub async fn run_query(&self, project_key: &str, mut target: QueryTarget, q: PreparedQuery, limit: usize) -> Result<QueryResult> {
        let start = Instant::now();
        let got = self.query_rows(project_key, &target, &q.sql, limit as i64).await?;
        let sample = build_sample(&got.header, &got.schema, got.rows, got.more, limit);
        target.direct = self.direct_name(&target);
        Ok(QueryResult { sample, sent: q, target, elapsed_ms: start.elapsed().as_millis() as i64 })
    }

    /// The three calls of a query, and its first rows as read.
    ///
    /// DSS's query API is: start, stream, and a last call that reports a
    /// failure that happened after the first rows were sent. When the stream was
    /// left early the last call is asked anyway, and a complaint from it about
    /// the stream being cut is not a failure of the query.
    pub async fn query_rows(&self, project_key: &str, target: &QueryTarget, sql: &str, limit: i64) -> Result<Rows> {
        if let Some(r) = self.direct_for(target) {
            return r.rows(sql, limit).await;
        }
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase")]
        struct Started {
            #[serde(default, deserialize_with = "super::nullable")]
            query_id: String,
            #[serde(default, deserialize_with = "super::nullable")]
            schema: Vec<Column>,
        }
        let body = json!({"query": sql, "connection": target.connection, "type": "sql", "projectKey": project_key});
        let started: Started = self.post("/sql/queries/", &[], Some(&body)).await?;
        if started.query_id.is_empty() {
            bail!("{}", tr("DSS returned no id for the query", "DSS n'a pas rendu d'identifiant pour la requête"));
        }
        let id = escape(&started.query_id);
        let limit = limit.max(0) as usize;
        let resp = self
            .stream(reqwest::Method::GET, &format!("/sql/queries/{id}/stream"), &[("format", "tsv-excel-header")], None)
            .await?;
        let mut rows = read_tsv_stream(resp, true, limit).await?;
        let finish: Result<Value> = self.get(&format!("/sql/queries/{id}/finish-streaming"), &[("type", "sql")]).await;
        if let Err(e) = finish {
            if !rows.more {
                return Err(e);
            }
        }
        if rows.header.is_empty() {
            rows.header = started.schema.iter().map(|c| c.name.clone()).collect();
        }
        rows.schema = started.schema;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_reads_quoted_values_and_stops_at_the_limit() {
        let input = b"a\tb\n1\t\"x\ty\"\n\n2\t\"multi\nline \"\"q\"\"\"\n3\t\n";
        let r = read_tsv(input, true, 2).unwrap();
        assert_eq!(r.header, vec!["a", "b"]);
        assert_eq!(r.rows, vec![vec!["1", "x\ty"], vec!["2", "multi\nline \"q\""]]);
        assert!(r.more);
        let all = read_tsv(input, true, 10).unwrap();
        assert_eq!(all.rows.len(), 3);
        assert!(!all.more);
        assert!(read_tsv(b"", true, 5).unwrap().header.is_empty());
    }

    #[test]
    fn a_chunked_stream_reads_as_a_whole_one() {
        let input = "é\tb\n1\t\"x\ty\"\n2\tz\n".as_bytes();
        let whole = read_tsv(input, true, 10).unwrap();
        for cut in 1..input.len() {
            let mut t = Tsv::new(true, 10);
            assert!(!t.feed(&input[..cut]).unwrap());
            t.feed(&input[cut..]).unwrap();
            t.feed_end().unwrap();
            let got = t.finish();
            assert_eq!((got.header, got.rows), (whole.header.clone(), whole.rows.clone()), "cut at {cut}");
        }
    }

    #[test]
    fn queries_are_bounded_by_dialect_and_writes_refused() {
        let q = prepare_query("select a from t -- x\n;", "Snowflake", 100).unwrap();
        assert_eq!(q.sql, "SELECT * FROM (\nselect a from t\n) app_apercu LIMIT 101");
        let q = prepare_query("select a from t order by a", "PostgreSQL", 9).unwrap();
        assert_eq!(q.sql, "select a from t order by a\nLIMIT 10");
        let q = prepare_query("with x as (select 1) select * from x", "SQLServer", 9).unwrap();
        assert!(!q.bounded && q.why.contains("SQLServer"));
        assert!(prepare_query("select 'delete' from t", "Snowflake", 1).is_ok());
        assert!(prepare_query("select 1; delete from t", "Snowflake", 1).is_err());
        assert!(prepare_query("delete from t", "Snowflake", 1).is_err());
        assert!(prepare_query("select * from t where x in (select 1) and drop = 1", "Snowflake", 1).is_err());
    }

    #[test]
    fn statements_split_at_the_top_level() {
        let s = split_statements("set x = 1; select ';' from t; -- c\n");
        assert_eq!(s.len(), 2);
        assert!(!s[0].read && s[1].read);
        assert_eq!(s[1].index, 2);
    }
}
