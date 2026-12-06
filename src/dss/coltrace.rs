//! Following one column across a whole flow.
//!
//! The parser next door answers the question for one query. This answers it
//! for a project: given a dataset and a column, where did that column come
//! from, and what does it end up in — reading each recipe on the way to learn
//! what it renamed.
//!
//! The hard part is not the walk, it is the join between two vocabularies. A
//! query names *tables* (`"ANALYTICS"."DKU"."CLIENTS"`); a flow names
//! *datasets* (`clients`). Nothing in either says they are the same thing
//! except the dataset's own address, which is why this needs the dataset
//! listing as well as the recipes. Where the join cannot be made the trail stops
//! and says so: a link that was guessed would be believed.
//!
//! The walk itself is synchronous and reads only what has been fetched. A
//! recipe it reaches that is not there yet stops that branch and is noted; the
//! notes are then all fetched at once and the walk run again from the start.
//! The last run, with every recipe it needs in hand, is the walk the Go client
//! made one round trip at a time — and each ring of recipes beyond the first
//! wave costs one round trip in all rather than one per recipe.

use crate::i18n::tr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use futures::future::join_all;
use serde::Serialize;

use super::coltracesite::{ColumnSite, locate_column};
use super::datasets::{DatasetColumn, DatasetSettings, read_dataset_settings};
use super::projects::is_code_recipe;
use super::recipememo::MemoRecipe;
use super::sqlcols::{ColumnOrigin, ColumnRef, QueryColumns, read_query_columns};
use super::sqltext::{eq_fold, shorten};
use super::{Client, str_of};
use crate::model::{Graph, NodeKind};

fn is_false(b: &bool) -> bool {
    !*b
}

/// Where a column comes from and what it feeds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColumnTrail {
    pub project: String,
    pub dataset: String,
    pub column: String,
    /// Every hop the trail made, upstream and down.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<TrailStep>,
    /// What to light on the flow: every dataset the column passes through and
    /// every recipe that carries it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<String>,
    /// Where it stopped, and why. The most important field: a trail that ends
    /// without saying where would be read as one that ended for lack of more.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<LostEnd>,
}

/// One hop: a column of one dataset becoming a column of another.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailStep {
    pub recipe: String,
    pub from_dataset: String,
    pub from_column: String,
    pub to_dataset: String,
    pub to_column: String,
    /// The column was computed rather than copied. "it comes from amount, aggregated"
    /// is a different fact from "id vient de client_id".
    #[serde(skip_serializing_if = "is_false")]
    pub derived: bool,
    /// The expression a derived column came out of.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expr: String,
    /// The sort of computation: "agg", "window", "case", "cast", "func", "expr".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// The expression that computed the column further down, when the recipe's
    /// own expression only wraps or recopies it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub inner: String,
    /// Where the recipe's code writes the column this hop produced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<ColumnSite>,
    /// How the hop was read, when the query did not name the column: settled by
    /// the schemas rather than by the query. Shown, never folded away.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The hop was not read at all: the recipe in between could not be, and the
    /// two ends are joined because they carry a column of the same name. A lead,
    /// not a lineage, and drawn as one.
    #[serde(skip_serializing_if = "is_false")]
    pub by_name: bool,
}

impl TrailStep {
    /// The hop without where its code is, which is what makes two hops the
    /// same hop.
    fn key(&self) -> (String, String, String, String, String, bool, String, String, String, String, bool) {
        (
            self.recipe.clone(),
            self.from_dataset.clone(),
            self.from_column.clone(),
            self.to_dataset.clone(),
            self.to_column.clone(),
            self.derived,
            self.expr.clone(),
            self.kind.clone(),
            self.inner.clone(),
            self.note.clone(),
            self.by_name,
        )
    }
}

/// A place the trail could not go further.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LostEnd {
    pub dataset: String,
    pub column: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub recipe: String,
    pub reason: String,
    /// The column is *born* here — a literal, a COUNT(*), a date from the clock
    /// — and not a reading that failed. It stops the trail all the same, but
    /// nothing was missed.
    #[serde(skip_serializing_if = "is_false")]
    pub origin: bool,
}

impl ColumnTrail {
    /// Records a dead end once: the same recipe failing to read the same column
    /// for the same reason is one remark, however many outputs asked.
    fn lose(&mut self, end: LostEnd) {
        if !self.lost.contains(&end) {
            self.lost.push(end);
        }
    }
}

/// Stops a flow with a cycle, or one big enough that the answer would be the
/// whole project, from becoming an unbounded walk.
pub const MAX_TRAIL_STEPS: usize = 400;

/// How many recipes are read up front: the whole neighbourhood of a column on
/// any project anyone has opened this on, a burst the client's own ceiling
/// already holds down to a trickle.
const MAX_PREFETCH: usize = 64;

/// How many rounds of fetching a walk may need before it is cut: one per ring
/// of recipes beyond the first wave.
const MAX_ROUNDS: usize = 200;

impl Client {
    /// Follows a column up and down a project's flow. The recipes are read only
    /// along the path: a trail through six steps reads six recipes, not the four
    /// hundred a project holds.
    pub async fn trace_column(&self, project_key: &str, graph: &Graph, dataset: &str, column: &str) -> Result<ColumnTrail> {
        let mut t = self.new_tracer(project_key, graph, dataset, MAX_TRAIL_STEPS).await;
        let mut trail = self
            .walk(&mut t, |t, trail| {
                t.walk_up(trail, dataset, column, 0);
                t.walk_down(trail, dataset, column, 0);
            }, ColumnTrail { project: project_key.into(), dataset: dataset.into(), column: column.into(), ..Default::default() })
            .await;
        trail.objects = graph.nodes.iter().filter(|n| t.objects.contains(&n.id)).map(|n| n.id.clone()).collect();
        t.locate(&mut trail);
        Ok(trail)
    }

    /// Readies a walk from one dataset: the graph indexed, the recipes around
    /// it read in one wave, and the listing that joins tables to datasets —
    /// fetched alongside the wave rather than before it.
    pub(crate) async fn new_tracer(&self, project_key: &str, graph: &Graph, dataset: &str, limit: usize) -> Tracer {
        let (up, down) = adjacency(graph);
        let mut t = Tracer {
            project: project_key.into(),
            start: dataset.into(),
            kinds: graph.nodes.iter().map(|n| (n.id.clone(), n.kind)).collect(),
            subtypes: graph.nodes.iter().map(|n| (n.id.clone(), n.sub_type.clone())).collect(),
            up,
            down,
            limit,
            ..Default::default()
        };
        let wave = t.nearby(dataset, MAX_PREFETCH);
        let (tables, ()) = tokio::join!(self.datasets_by_name(project_key), self.read_recipes(&mut t, wave));
        t.tables = tables;
        t
    }

    /// Runs a walk until every recipe it reaches has been read, and returns its
    /// last run.
    pub(crate) async fn walk(
        &self,
        t: &mut Tracer,
        run: impl Fn(&mut Tracer, &mut ColumnTrail),
        empty: ColumnTrail,
    ) -> ColumnTrail {
        for _ in 0..MAX_ROUNDS {
            t.reset();
            let mut trail = empty.clone();
            run(t, &mut trail);
            if t.missing.is_empty() {
                return trail;
            }
            let missing: Vec<String> = std::mem::take(&mut t.missing).into_iter().collect();
            self.read_recipes(t, missing).await;
        }
        t.reset();
        let mut trail = empty;
        run(t, &mut trail);
        trail
    }

    /// Reads and parses recipes, at once — and keeps them for the next trail,
    /// when nothing has written to the project since.
    async fn read_recipes(&self, t: &mut Tracer, names: Vec<String>) {
        let project = t.project.clone();
        let reads = names.into_iter().filter(|n| !t.queries.contains_key(n)).map(|name| {
            let project = project.clone();
            async move {
                if let Some(kept) = self.recipes.get(&project, &name) {
                    return (name, kept.q.unwrap_or_default(), kept.code);
                }
                let (q, code, ok) = match self.recipe(&project, &name).await {
                    Err(e) => (QueryColumns { reason: tr(format!("unreadable recipe: {e:#}"), format!("recipe illisible : {e:#}")), ..Default::default() }, String::new(), false),
                    Ok(rp) => {
                        let (q, code) = query_of(rp.r#type(), &rp.payload);
                        (q, code, true)
                    }
                };
                let q = Arc::new(q);
                // A recipe that could not be read is read again next time: the
                // failure may have been a moment's.
                if ok {
                    self.recipes.put(&project, &name, MemoRecipe::new(Some(q.clone()), code.clone()));
                }
                (name, q, code)
            }
        });
        for (name, q, code) in join_all(reads).await {
            t.queries.insert(name.clone(), q);
            t.code.insert(name, code);
        }
    }

    pub(crate) async fn datasets_by_name(&self, project_key: &str) -> HashMap<String, DatasetSettings> {
        let Ok(defs) = self.list_datasets(project_key).await else { return HashMap::new() };
        defs.iter()
            .filter(|d| !str_of(d, "name").is_empty())
            .map(|d| {
                let name = str_of(d, "name");
                (name.to_string(), read_dataset_settings(name, d))
            })
            .collect()
    }
}

/// What a trail can read of a recipe: its query when it is SQL, and why not
/// otherwise; with the code the sites are located in.
pub(crate) fn query_of(ty: &str, payload: &str) -> (QueryColumns, String) {
    if !is_code_recipe(ty) {
        let reason = tr(format!("{ty} recipe: its settings are not a query"), format!("recipe {ty} : son paramétrage n'est pas une requête"));
        return (QueryColumns { reason, ..Default::default() }, String::new());
    }
    if !ty.to_lowercase().contains("sql") {
        return (QueryColumns { reason: tr(format!("{ty} recipe: it is not SQL"), format!("recipe {ty} : ce n'est pas du SQL")), ..Default::default() }, String::new());
    }
    (read_query_columns(payload), payload.to_string())
}

/// The flow's edges, both ways, by ID.
pub fn adjacency(g: &Graph) -> (HashMap<String, Vec<String>>, HashMap<String, Vec<String>>) {
    let (mut up, mut down): (HashMap<String, Vec<String>>, HashMap<String, Vec<String>>) = Default::default();
    for e in &g.edges {
        down.entry(e.from.clone()).or_default().push(e.to.clone());
        up.entry(e.to.clone()).or_default().push(e.from.clone());
    }
    (up, down)
}

#[derive(Clone, Default)]
pub(crate) struct Tracer {
    pub project: String,
    /// The dataset the walk starts from, lit whatever the walk finds.
    pub start: String,
    pub kinds: HashMap<String, NodeKind>,
    pub subtypes: HashMap<String, String>,
    pub up: HashMap<String, Vec<String>>,
    pub down: HashMap<String, Vec<String>>,
    pub tables: HashMap<String, DatasetSettings>,
    /// How many hops the walk makes before it gives up on the rest.
    pub limit: usize,
    pub seen: HashSet<String>,
    pub objects: HashSet<String>,
    pub steps: usize,
    pub queries: HashMap<String, Arc<QueryColumns>>,
    /// The text of each SQL recipe read, which is what the sites are located in.
    pub code: HashMap<String, String>,
    /// The recipes this run reached and did not have.
    pub missing: HashSet<String>,
}

const NONE: &[String] = &[];

fn contains(list: &[String], want: &str) -> bool {
    list.iter().any(|g| g == want)
}

impl Tracer {
    fn reset(&mut self) {
        self.seen.clear();
        self.objects.clear();
        self.objects.insert(self.start.clone());
        self.steps = 0;
        self.missing.clear();
    }

    fn up_of(&self, id: &str) -> &[String] {
        self.up.get(id).map(Vec::as_slice).unwrap_or(NONE)
    }

    fn down_of(&self, id: &str) -> &[String] {
        self.down.get(id).map(Vec::as_slice).unwrap_or(NONE)
    }

    fn kind(&self, id: &str) -> NodeKind {
        self.kinds.get(id).copied().unwrap_or_default()
    }

    /// The parsed recipe, or `None` when it has not been read yet — noted, and
    /// the branch waits for the next run.
    fn query(&mut self, recipe: &str) -> Option<Arc<QueryColumns>> {
        let q = self.queries.get(recipe).cloned();
        if q.is_none() {
            self.missing.insert(recipe.to_string());
        }
        q
    }

    /// Says, for every hop, where its recipe's code writes the column.
    fn locate(&self, trail: &mut ColumnTrail) {
        let mut sites: HashMap<(String, String), Option<ColumnSite>> = HashMap::new();
        for step in &mut trail.steps {
            let k = (step.recipe.clone(), step.to_column.to_lowercase());
            let site = sites
                .entry(k)
                .or_insert_with(|| {
                    self.code.get(&step.recipe).filter(|c| !c.is_empty()).and_then(|c| locate_column(c, &step.to_column))
                })
                .clone();
            step.site = site;
        }
    }

    /// The recipes around a dataset, nearest first, in both directions.
    fn nearby(&self, dataset: &str, limit: usize) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::from([dataset]);
        let mut out = Vec::with_capacity(limit);
        let mut frontier = vec![dataset];
        while !frontier.is_empty() && out.len() < limit {
            let mut next = Vec::new();
            for r in frontier {
                for n in self.up_of(r).iter().chain(self.down_of(r)) {
                    if !seen.insert(n) {
                        continue;
                    }
                    next.push(n.as_str());
                    if self.kind(n) == NodeKind::Recipe {
                        out.push(n.clone());
                        if out.len() == limit {
                            return out;
                        }
                    }
                }
            }
            frontier = next;
        }
        out
    }

    /// "Where does this column come from".
    pub(crate) fn walk_up(&mut self, trail: &mut ColumnTrail, dataset: &str, column: &str, depth: usize) {
        let key = format!("up|{dataset}|{}", column.to_lowercase());
        if self.seen.contains(&key) || self.steps > self.limit {
            return;
        }
        self.seen.insert(key);
        for recipe in self.up_of(dataset).to_vec() {
            if self.kind(&recipe) != NodeKind::Recipe {
                continue;
            }
            let Some(q) = self.query(&recipe) else { continue };
            let inputs = self.dataset_inputs(&recipe);
            if !q.parsed {
                self.cross_up(trail, &recipe, dataset, column, column, &inputs, &q.reason, depth);
                continue;
            }
            let Some(origin) = find_origin(&q, column) else {
                if !q.star_carries(column) {
                    trail.lose(LostEnd {
                        dataset: dataset.into(),
                        column: column.into(),
                        recipe: recipe.clone(),
                        reason: tr("this query produces no column of this name", "cette requête ne produit pas de colonne de ce nom").into(),
                        origin: false,
                    });
                    continue;
                }
                // A `*` carries the column without naming it, and a query that
                // does not name its columns is not one that lost them.
                self.objects.insert(recipe.clone());
                self.walk_up_star(trail, &q, &inputs, &recipe, dataset, column, depth);
                continue;
            };
            self.objects.insert(recipe.clone());
            if !origin.unread.is_empty() {
                trail.lose(LostEnd {
                    dataset: dataset.into(),
                    column: column.into(),
                    recipe: recipe.clone(),
                    reason: origin.unread.clone(),
                    origin: false,
                });
            }
            if origin.sources.is_empty() {
                if origin.unread.is_empty() {
                    trail.lose(LostEnd {
                        dataset: dataset.into(),
                        column: column.into(),
                        recipe: recipe.clone(),
                        reason: tr(format!("born here, computed without reading a column: {}", shorten(&origin.expr)), format!("née ici, calculée sans lire de colonne : {}", shorten(&origin.expr))),
                        origin: true,
                    });
                }
                continue;
            }
            for src in &origin.sources {
                let (froms, note, why) = self.resolve(&q, &inputs, src);
                if froms.is_empty() {
                    self.cross_up(trail, &recipe, dataset, column, &src.column, &inputs, &why, depth);
                    continue;
                }
                for from in froms {
                    if self.lacks(&from, &src.column) {
                        let why = tr(
                            format!("the query reads « {} » in {from}, whose declared schema does not have this column", src.column),
                            format!("la requête lit « {} » dans {from}, dont le schéma déclaré n'a pas cette colonne", src.column),
                        );
                        self.cross_up(trail, &recipe, dataset, column, &src.column, std::slice::from_ref(&from), &why, depth);
                        continue;
                    }
                    self.steps += 1;
                    self.objects.insert(from.clone());
                    trail.steps.push(TrailStep {
                        recipe: recipe.clone(),
                        from_dataset: from.clone(),
                        from_column: src.column.clone(),
                        to_dataset: dataset.into(),
                        to_column: column.into(),
                        derived: origin.derived,
                        expr: derived_expr(Some(&origin)),
                        kind: origin.kind.clone(),
                        inner: shorten(&origin.inner),
                        note: note.clone(),
                        ..Default::default()
                    });
                    self.walk_up(trail, &from, &src.column, depth + 1);
                }
            }
        }
    }

    /// Follows a column back through a `SELECT *`. The star does not say from
    /// which of the tables read; the declared schema of each does — a star emits
    /// the columns of what it reads. Where more than one input stands, the trail
    /// goes through all of them and says so; where none does, it stops.
    #[allow(clippy::too_many_arguments)]
    fn walk_up_star(
        &mut self,
        trail: &mut ColumnTrail,
        q: &QueryColumns,
        inputs: &[String],
        recipe: &str,
        dataset: &str,
        column: &str,
        depth: usize,
    ) {
        let (covered, why) = self.star_covers(q, inputs);
        if covered.is_empty() {
            self.cross_up(trail, recipe, dataset, column, column, inputs, &why, depth);
            return;
        }
        let (from, note) = self.narrow_to_schema(&covered, column);
        if from.is_empty() {
            self.cross_up(trail, recipe, dataset, column, column, &covered, &note, depth);
            return;
        }
        for src in from {
            self.steps += 1;
            self.objects.insert(src.clone());
            trail.steps.push(TrailStep {
                recipe: recipe.into(),
                from_dataset: src.clone(),
                from_column: column.into(),
                to_dataset: dataset.into(),
                to_column: column.into(),
                note: note.clone(),
                ..Default::default()
            });
            self.walk_up(trail, &src, column, depth + 1);
        }
    }

    /// The datasets a query's stars pass through: every input under a bare `*`
    /// and only the named ones under `a.*`.
    fn star_covers(&self, q: &QueryColumns, inputs: &[String]) -> (Vec<String>, String) {
        if inputs.is_empty() {
            return (Vec::new(), tr("this recipe reads no dataset of this project", "cette recipe ne lit aucun dataset de ce projet").into());
        }
        if q.star_bare || q.star_qualifiers.is_empty() {
            return (inputs.to_vec(), String::new());
        }
        let (mut out, mut missed) = (Vec::new(), Vec::new());
        for qual in &q.star_qualifiers {
            let (name, table) = self.dataset_for(q, inputs, qual);
            if name.is_empty() {
                missed.push(table);
            } else if !contains(&out, &name) {
                out.push(name);
            }
        }
        if out.is_empty() {
            return (
                Vec::new(),
                {
                    let missed = missed.join(", ");
                    tr(format!("« {missed}.* » matches none of the datasets this recipe reads"), format!("« {missed}.* » ne correspond à aucun des datasets que cette recipe lit"))
                },
            );
        }
        (out, String::new())
    }

    /// Of the datasets a star covers, those whose declared schema carries the
    /// column — and what could not be settled. Nothing kept means nothing could
    /// be read, and the string is then why.
    fn narrow_to_schema(&self, covered: &[String], column: &str) -> (Vec<String>, String) {
        if covered.len() == 1 {
            if self.lacks(&covered[0], column) {
                return (
                    Vec::new(),
                    tr(
                        format!("column carried by « * »: the declared schema of {} does not have this column", covered[0]),
                        format!("colonne portée par « * » : le schéma déclaré de {} n'a pas cette colonne", covered[0]),
                    ),
                );
            }
            return (covered.to_vec(), String::new());
        }
        let declared: Vec<String> = covered
            .iter()
            .filter(|n| self.tables.get(*n).is_some_and(|s| s.columns.iter().any(|c| eq_fold(&c.name, column))))
            .cloned()
            .collect();
        let all = covered.join(", ");
        match declared.len() {
            1 => {
                let note = tr(format!("column carried by « * »: of {all}, only {} declares it", declared[0]), format!("colonne portée par « * » : de {all}, seul {} la déclare", declared[0]));
                (declared, note)
            }
            n if n > 1 => {
                let note = tr(
                    format!("column carried by « * »: {} declare it, both paths are shown", declared.join(" and ")),
                    format!("colonne portée par « * » : {} la déclarent, les deux chemins sont montrés", declared.join(" et ")),
                );
                (declared, note)
            }
            // No schema says anything: a link to each input would put the
            // column in tables that do not have it.
            _ => (
                Vec::new(),
                tr(format!("column carried by « * »: no declared schema says which of {all} carries it"), format!("colonne portée par « * » : aucun schéma déclaré ne dit laquelle de {all} la porte")),
            ),
        }
    }

    /// "What does this column end up in".
    pub(crate) fn walk_down(&mut self, trail: &mut ColumnTrail, dataset: &str, column: &str, depth: usize) {
        let key = format!("down|{dataset}|{}", column.to_lowercase());
        if self.seen.contains(&key) || self.steps > self.limit {
            return;
        }
        self.seen.insert(key);
        for recipe in self.down_of(dataset).to_vec() {
            if self.kind(&recipe) != NodeKind::Recipe {
                continue;
            }
            let Some(q) = self.query(&recipe) else { continue };
            if !q.parsed {
                self.cross_down(trail, &recipe, dataset, column, &q.reason, depth);
                continue;
            }
            let inputs = self.dataset_inputs(&recipe);
            // Which of this recipe's outputs carry the column, under what name,
            // and whether a `*` carried it rather than the query naming it.
            let mut carried: Vec<(ColumnOrigin, String, bool)> = Vec::new();
            for col in &q.columns {
                for src in &col.sources {
                    if !eq_fold(&src.column, column) {
                        continue;
                    }
                    let (froms, note, why) = self.resolve(&q, &inputs, src);
                    if froms.is_empty() {
                        // Which table it belongs to cannot be said: it may well
                        // be this one, so the trail stops and says so.
                        if contains(&inputs, dataset) {
                            trail.lose(LostEnd {
                                dataset: dataset.into(),
                                column: column.into(),
                                recipe: recipe.clone(),
                                reason: why,
                                origin: false,
                            });
                        }
                        continue;
                    }
                    if contains(&froms, dataset) {
                        carried.push((col.clone(), note, false));
                        break;
                    }
                }
            }
            // The star, if this dataset is under it: a `*` over what it reads
            // emits this column, under this name. `a.*` is the one case that
            // needs asking, because it carries a and not what is joined to it.
            if q.star_carries(column) && contains(&self.star_covers(&q, &inputs).0, dataset) {
                let col = ColumnOrigin { name: column.into(), sources: vec![ColumnRef::new("", column)], ..Default::default() };
                carried.push((col, String::new(), true));
            }
            if carried.is_empty() {
                continue;
            }
            self.objects.insert(recipe.clone());
            for out in self.down_of(&recipe).to_vec() {
                if self.kind(&out) != NodeKind::Dataset {
                    continue;
                }
                self.objects.insert(out.clone());
                for (col, note, star) in &carried {
                    let name = &col.name;
                    if name.is_empty() {
                        continue;
                    }
                    // What lands in a table is what its schema declares. A `*`
                    // emits every column of what it reads, and the ones the
                    // output does not declare did not land there — the usual
                    // case. A column the query names and the schema does not is
                    // a disagreement between the two, and is said.
                    if self.lacks(&out, name) {
                        if !star {
                            trail.lose(LostEnd {
                                dataset: dataset.into(),
                                column: column.into(),
                                recipe: recipe.clone(),
                                reason: tr(format!("the query produces « {name} », which the declared schema of {out} does not have"), format!("la requête produit « {name} », que le schéma déclaré de {out} n'a pas")),
                                origin: false,
                            });
                        }
                        continue;
                    }
                    self.steps += 1;
                    trail.steps.push(TrailStep {
                        recipe: recipe.clone(),
                        from_dataset: dataset.into(),
                        from_column: column.into(),
                        to_dataset: out.clone(),
                        to_column: name.clone(),
                        derived: col.derived,
                        expr: derived_expr(Some(col)),
                        kind: col.kind.clone(),
                        inner: shorten(&col.inner),
                        note: note.clone(),
                        ..Default::default()
                    });
                    self.walk_down(trail, &out, name, depth + 1);
                }
            }
        }
    }

    /// From the datasets given, the nearest that declare a column of this name
    /// in their schema — upstream or down. The search stops at the first ring
    /// where anything answers, and does not look past a dataset that declares
    /// the column. Only declared schemas answer.
    fn same_name(&self, start: &[String], column: &str, up: bool) -> Vec<NameMatch> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut front: Vec<(String, Vec<String>)> = Vec::new();
        for name in start {
            if seen.insert(name.clone()) {
                front.push((name.clone(), Vec::new()));
            }
        }
        for _ in 0..MAX_BY_NAME_HOPS {
            if front.is_empty() {
                break;
            }
            let mut found = Vec::new();
            let mut next = Vec::new();
            for (ds, through) in &front {
                if let Some(name) = self.declares(ds, column) {
                    found.push(NameMatch { dataset: ds.clone(), column: name, through: through.clone() });
                    continue;
                }
                let step = |id: &str| if up { self.up_of(id) } else { self.down_of(id) };
                for recipe in step(ds) {
                    if self.kind(recipe) != NodeKind::Recipe {
                        continue;
                    }
                    for far in step(recipe) {
                        if self.kind(far) != NodeKind::Dataset || !seen.insert(far.clone()) {
                            continue;
                        }
                        let mut t = through.clone();
                        t.push(recipe.clone());
                        next.push((far.clone(), t));
                    }
                }
            }
            if !found.is_empty() {
                return found;
            }
            front = next;
        }
        Vec::new()
    }

    /// The column of a dataset's declared schema that has this name, as the
    /// schema spells it.
    fn declares(&self, dataset: &str, column: &str) -> Option<String> {
        self.tables.get(dataset)?.columns.iter().find(|c| eq_fold(&c.name, column)).map(|c| c.name.clone())
    }

    /// Where the upstream walk goes when a recipe does not say where a column
    /// comes from: to the nearest datasets above it that declare a column of the
    /// name looked for, as a hop marked as such. With nothing there, the impasse
    /// is recorded as it was.
    #[allow(clippy::too_many_arguments)]
    fn cross_up(
        &mut self,
        trail: &mut ColumnTrail,
        recipe: &str,
        dataset: &str,
        column: &str,
        look_for: &str,
        from: &[String],
        why: &str,
        depth: usize,
    ) {
        let matches = self.same_name(from, look_for, true);
        if matches.is_empty() {
            trail.lose(LostEnd {
                dataset: dataset.into(),
                column: column.into(),
                recipe: recipe.into(),
                reason: format!("{why}{}", no_name_note()),
                origin: false,
            });
            return;
        }
        self.objects.insert(recipe.into());
        let n = matches.len();
        for m in matches {
            self.steps += 1;
            self.objects.insert(m.dataset.clone());
            self.objects.extend(m.through.iter().cloned());
            trail.steps.push(TrailStep {
                recipe: recipe.into(),
                from_dataset: m.dataset.clone(),
                from_column: m.column.clone(),
                to_dataset: dataset.into(),
                to_column: column.into(),
                note: by_name_note(why, &m, n),
                by_name: true,
                ..Default::default()
            });
            self.walk_up(trail, &m.dataset, &m.column, depth + 1);
        }
    }

    /// `cross_up`'s other half: a recipe that could not be read, and the
    /// nearest datasets below it that declare a column of this name.
    fn cross_down(&mut self, trail: &mut ColumnTrail, recipe: &str, dataset: &str, column: &str, why: &str, depth: usize) {
        let outs: Vec<String> =
            self.down_of(recipe).iter().filter(|o| self.kind(o) == NodeKind::Dataset).cloned().collect();
        let matches = self.same_name(&outs, column, false);
        if matches.is_empty() {
            trail.lose(LostEnd {
                dataset: dataset.into(),
                column: column.into(),
                recipe: recipe.into(),
                reason: format!("{why}{}", no_name_note()),
                origin: false,
            });
            return;
        }
        self.objects.insert(recipe.into());
        let n = matches.len();
        for m in matches {
            self.steps += 1;
            self.objects.insert(m.dataset.clone());
            self.objects.extend(m.through.iter().cloned());
            trail.steps.push(TrailStep {
                recipe: recipe.into(),
                from_dataset: dataset.into(),
                from_column: column.into(),
                to_dataset: m.dataset.clone(),
                to_column: m.column.clone(),
                note: by_name_note(why, &m, n),
                by_name: true,
                ..Default::default()
            });
            self.walk_down(trail, &m.dataset, &m.column, depth + 1);
        }
    }

    /// The datasets a recipe reads, by name.
    fn dataset_inputs(&self, recipe: &str) -> Vec<String> {
        self.up_of(recipe).iter().filter(|r| self.kind(r) == NodeKind::Dataset).cloned().collect()
    }

    /// The join between the two vocabularies: a column reference in a query,
    /// and the dataset it belongs to.
    ///
    /// Four ways, in order of certainty. The qualifier names an alias in the
    /// FROM whose table is a dataset's table. The reference is unqualified and
    /// the recipe reads exactly one dataset. The reference is unqualified in a
    /// join and the declared schemas settle it — a database refuses a bare name
    /// two of its tables have. Anything else is refused.
    fn resolve(&self, q: &QueryColumns, inputs: &[String], r: &ColumnRef) -> (Vec<String>, String, String) {
        if inputs.len() == 1 && r.qualifier.is_empty() {
            return (inputs[..1].to_vec(), String::new(), String::new());
        }
        if r.qualifier.is_empty() {
            if inputs.is_empty() {
                return (Vec::new(), String::new(), tr("this recipe reads no dataset of this project", "cette recipe ne lit aucun dataset de ce projet").into());
            }
            return self.resolve_by_schema(q, inputs, &r.column);
        }
        let (name, table) = self.dataset_for(q, inputs, &r.qualifier);
        if name.is_empty() {
            return (
                Vec::new(),
                String::new(),
                tr(format!("« {table} » matches none of the datasets this recipe reads"), format!("« {table} » ne correspond à aucun des datasets que cette recipe lit")),
            );
        }
        (vec![name], String::new(), String::new())
    }

    /// Settles a bare column of a join by asking the tables the query reads
    /// which of them declares it — only when every one has a schema to ask: an
    /// empty schema is a table nobody has said anything about.
    fn resolve_by_schema(&self, q: &QueryColumns, inputs: &[String], column: &str) -> (Vec<String>, String, String) {
        let (read, elsewhere) = self.read_datasets(q, inputs);
        let all = read.join(", ");
        let fail = tr(format!("column « {column} » without a prefix in a query that reads {all}"), format!("colonne « {column} » sans préfixe dans une requête qui lit {all}"));
        let (mut declared, mut unknown) = (Vec::new(), Vec::new());
        for name in &read {
            match self.tables.get(name) {
                Some(s) if !s.columns.is_empty() => {
                    if s.columns.iter().any(|c| eq_fold(&c.name, column)) {
                        declared.push(name.clone());
                    }
                }
                _ => unknown.push(name.clone()),
            }
        }
        if !unknown.is_empty() {
            return (
                Vec::new(),
                String::new(),
                {
                    let unknown = unknown.join(", ");
                    tr(format!("{fail}: the schema of {unknown} is not declared, impossible to say which carries it"), format!("{fail} : le schéma de {unknown} n'est pas déclaré, impossible de dire laquelle la porte"))
                },
            );
        }
        match declared.len() {
            1 => {
                let note = tr(format!("column without a prefix: of {all}, only {} declares it", declared[0]), format!("colonne sans préfixe : de {all}, seul {} la déclare", declared[0]));
                return (declared, note, String::new());
            }
            n if n > 1 => {
                let note = tr(
                    format!("column without a prefix: {} declare it (a USING join?), both paths are shown", declared.join(" and ")),
                    format!("colonne sans préfixe : {} la déclarent (jointure USING ?), les deux chemins sont montrés", declared.join(" et ")),
                );
                return (declared, note, String::new());
            }
            _ => {}
        }
        if !elsewhere.is_empty() {
            return (
                Vec::new(),
                String::new(),
                {
                    let elsewhere = elsewhere.join(" », « ");
                    tr(
                        format!("{fail}: none of their schemas declares it, it may come from « {elsewhere} », which is not a dataset of this recipe"),
                        format!("{fail} : aucun de leurs schémas ne la déclare, elle peut venir de « {elsewhere} », qui n'est pas un dataset de cette recipe"),
                    )
                },
            );
        }
        (Vec::new(), String::new(), tr(format!("{fail}: none of their schemas declares it"), format!("{fail} : aucun de leurs schémas ne la déclare")))
    }

    /// The inputs the final FROM names, or all of them when the FROM cannot be
    /// matched to any. `elsewhere` is the tables it names that are none of the
    /// recipe's inputs: a bare column that no input declares may be theirs.
    fn read_datasets(&self, q: &QueryColumns, inputs: &[String]) -> (Vec<String>, Vec<String>) {
        let (mut read, mut elsewhere) = (Vec::new(), Vec::new());
        for f in &q.from {
            let (name, table) = self.dataset_for(q, inputs, &f.table);
            if name.is_empty() {
                if !contains(&elsewhere, &table) {
                    elsewhere.push(table);
                }
            } else if !contains(&read, &name) {
                read.push(name);
            }
        }
        if read.is_empty() {
            return (inputs.to_vec(), Vec::new());
        }
        (read, elsewhere)
    }

    /// The qualifier half of that join: the alias, then the table it stands
    /// for, then the dataset whose address is that table. The table is returned
    /// either way, so a failure can say what it was looking for.
    fn dataset_for(&self, q: &QueryColumns, inputs: &[String], qualifier: &str) -> (String, String) {
        let mut table = qualifier.to_string();
        for f in &q.from {
            if (!f.alias.is_empty() && eq_fold(&f.alias, qualifier)) || eq_fold(&f.table, qualifier) {
                table = f.table.clone();
                break;
            }
        }
        let written = self.with_project_key(&table);
        for name in inputs {
            if eq_fold(name, &table) {
                return (name.clone(), table);
            }
            if let Some(s) = self.tables.get(name) {
                let got = super::create::field_value(&s.storage, "table");
                if !got.is_empty() && eq_fold(&self.with_project_key(got), &written) {
                    return (name.clone(), table);
                }
            }
        }
        (String::new(), table)
    }

    /// Writes out `${projectKey}` in a table name: DSS stores a table as
    /// `${projectKey}_CLIENTS`, and a query may spell it either way.
    fn with_project_key(&self, table: &str) -> String {
        table.replace("${projectKey}", &self.project)
    }

    /// A dataset declares a schema and the column is not in it. A table with no
    /// declared schema lacks nothing: nothing is known about it.
    fn lacks(&self, dataset: &str, column: &str) -> bool {
        match self.tables.get(dataset) {
            Some(s) if !s.columns.is_empty() => !s.columns.iter().any(|c| eq_fold(&c.name, column)),
            _ => false,
        }
    }
}

/// How many recipes a hop by name may jump over. Past a few, a column of the
/// same name is a coincidence more often than it is the same column.
const MAX_BY_NAME_HOPS: usize = 4;

/// A dataset found to declare a column of the name looked for, and the recipes
/// crossed to get there after the one the walk could not read.
struct NameMatch {
    dataset: String,
    column: String,
    through: Vec<String>,
}

/// What a hop by name says about itself: that it was not read, why, and what it
/// jumps over.
fn by_name_note(why: &str, m: &NameMatch, matches: usize) -> String {
    let mut note = tr(format!("≈ linked by name, without reading: {why}"), format!("≈ relié par le nom, sans lecture : {why}"));
    if !m.through.is_empty() {
        let through = m.through.join(", ");
        note += &tr(format!("; the column only reappears after {through}"), format!(" ; la colonne ne réapparaît qu'après {through}"));
    }
    if matches > 1 {
        note += &tr(format!("; {matches} datasets have a column of this name, all shown"), format!(" ; {matches} datasets ont une colonne de ce nom, tous montrés"));
    }
    note
}

/// What an impasse adds when nothing near it has the name.
fn no_name_note() -> &'static str {
    tr(" — and no dataset within four recipes has a column of this name", " — et aucun dataset à moins de quatre recipes n'a de colonne de ce nom")
}

/// The query's account of one of its output columns.
fn find_origin(q: &QueryColumns, column: &str) -> Option<ColumnOrigin> {
    q.columns.iter().find(|c| !c.name.is_empty() && eq_fold(&c.name, column)).cloned()
}

/// The expression worth showing beside a step, and nothing for a plain rename.
fn derived_expr(c: Option<&ColumnOrigin>) -> String {
    match c {
        Some(c) if c.derived => shorten(&c.expr),
        _ => String::new(),
    }
}

// ---- every column of a dataset, followed at once ----
//
// The same walk run from every column of the declared schema with one tracer,
// and the tracer's memory of where it has been is what makes that a union
// rather than a sum. It does not walk sideways: the lineage of a table is what
// its columns are made of and what is made of them.

/// The trail's bound, for a whole table.
const MAX_LINEAGE_STEPS: usize = 3000;

/// Where every column of a dataset comes from and goes to.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DatasetLineage {
    pub project: String,
    pub dataset: String,
    /// Every dataset a column of this one passes through, this one included,
    /// each with the columns the lineage touches.
    pub tables: Vec<LineageTable>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<TrailStep>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<LineageEnd>,
    /// The recipes the lineage reached and could not read at all, once each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<LineageStop>,
    /// There was nothing to follow from: a dataset whose schema is not declared
    /// has no columns to start from, and saying so is the answer.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The walk hit its bound before it was done.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub partial: String,
}

/// One dataset of the lineage and the columns of it that take part.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LineageTable {
    pub name: String,
    /// In the order the schema declares them; for the dataset asked about that
    /// is every column, for the others only those a link reaches.
    #[serde(serialize_with = "super::null_empty")]
    pub columns: Vec<DatasetColumn>,
    /// How many declared columns the lineage does not touch.
    #[serde(skip_serializing_if = "is_zero")]
    pub others: usize,
    /// No declared schema to read types and order from.
    #[serde(skip_serializing_if = "is_false")]
    pub undeclared: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// A lost end with the direction it was met in.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LineageEnd {
    #[serde(flatten)]
    pub end: LostEnd,
    /// "up" when the recipe that could not be read writes the dataset, "down"
    /// when it reads it.
    pub side: String,
    /// The whole recipe was unreadable, and not just this column of it.
    #[serde(skip_serializing_if = "is_false")]
    pub stop: bool,
}

/// A recipe the lineage could not read.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LineageStop {
    pub recipe: String,
    #[serde(rename = "type")]
    pub r#type: String,
    pub side: String,
    pub reason: String,
}

impl Client {
    /// Follows every declared column of a dataset up and down the flow.
    pub async fn trace_dataset(&self, project_key: &str, graph: Option<&Graph>, dataset: &str) -> Result<DatasetLineage> {
        let mut out = DatasetLineage { project: project_key.into(), dataset: dataset.into(), ..Default::default() };
        let Some(graph) = graph else {
            out.reason = tr("the project's flow could not be read", "le flow du projet n'a pas pu être lu").into();
            return Ok(out);
        };
        let mut t = self.new_tracer(project_key, graph, dataset, MAX_LINEAGE_STEPS).await;
        let Some(start) = t.tables.get(dataset).filter(|s| !s.columns.is_empty()).cloned() else {
            out.tables = vec![LineageTable { name: dataset.into(), undeclared: true, ..Default::default() }];
            out.reason = tr(format!("the schema of {dataset} is not declared: there is no column to start from"), format!("le schéma de {dataset} n'est pas déclaré : il n'y a pas de colonne d'où partir"));
            return Ok(out);
        };
        let empty = ColumnTrail { project: project_key.into(), dataset: dataset.into(), ..Default::default() };
        let trail = self
            .walk(&mut t, |t, trail| {
                for col in &start.columns {
                    t.walk_up(trail, dataset, &col.name, 0);
                    t.walk_down(trail, dataset, &col.name, 0);
                }
            }, empty)
            .await;
        if t.steps > t.limit {
            out.partial = tr(format!("lineage cut after {} steps: the rest is not shown", t.limit), format!("lineage coupé après {} étapes : le reste n'est pas montré", t.limit));
        }
        Ok(assemble_lineage(out, &trail, &t, &start))
    }
}

/// Turns the walk into tables: which datasets, which of their columns, in which
/// order.
fn assemble_lineage(mut out: DatasetLineage, trail: &ColumnTrail, t: &Tracer, start: &DatasetSettings) -> DatasetLineage {
    // table -> lower(column) -> as named
    let mut used: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    let mut touch = |table: &str, column: &str| {
        used.entry(table.to_string()).or_default().entry(column.to_lowercase()).or_insert_with(|| column.to_string());
    };
    let mut seen = HashSet::new();
    for s in &trail.steps {
        if !seen.insert(s.key()) {
            continue;
        }
        out.links.push(s.clone());
        touch(&s.from_dataset, &s.from_column);
        touch(&s.to_dataset, &s.to_column);
    }
    let mut stopped = HashSet::new();
    for l in &trail.lost {
        let side = if contains(t.up_of(&l.dataset), &l.recipe) { "up" } else { "down" };
        let mut end = LineageEnd { end: l.clone(), side: side.into(), stop: false };
        if let Some(q) = t.queries.get(&l.recipe).filter(|q| !q.parsed) {
            end.stop = true;
            if stopped.insert(l.recipe.clone()) {
                out.stops.push(LineageStop {
                    recipe: l.recipe.clone(),
                    r#type: t.subtypes.get(&l.recipe).cloned().unwrap_or_default(),
                    side: side.into(),
                    reason: q.reason.clone(),
                });
            }
        }
        out.lost.push(end);
        touch(&l.dataset, &l.column);
    }
    let name = if start.name.is_empty() { out.dataset.clone() } else { start.name.clone() };
    out.tables.push(LineageTable { name, columns: start.columns.clone(), ..Default::default() });
    for (name, mut cols) in used {
        if name == out.dataset {
            continue;
        }
        let mut table = LineageTable { name: name.clone(), ..Default::default() };
        match t.tables.get(&name).filter(|s| !s.columns.is_empty()) {
            Some(s) => {
                for col in &s.columns {
                    if cols.remove(&col.name.to_lowercase()).is_some() {
                        table.columns.push(col.clone());
                    } else {
                        table.others += 1;
                    }
                }
            }
            None => table.undeclared = true,
        }
        // What the links name and the schema does not is shown all the same,
        // after the declared ones: the link is what was read.
        let mut rest: Vec<String> = cols.into_values().collect();
        rest.sort();
        table.columns.extend(rest.into_iter().map(|n| DatasetColumn { name: n, r#type: String::new() }));
        out.tables.push(table);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edge, Node};
    use serde_json::Value;

    fn kind_of(s: &str) -> NodeKind {
        match s {
            "dataset" => NodeKind::Dataset,
            "recipe" => NodeKind::Recipe,
            "managed_folder" => NodeKind::ManagedFolder,
            "saved_model" => NodeKind::SavedModel,
            "streaming_endpoint" => NodeKind::StreamingEndpoint,
            "model_evaluation_store" => NodeKind::ModelEvaluationStore,
            _ => NodeKind::Unknown,
        }
    }

    /// A tracer over a recorded project: its flow, its listing and its recipes,
    /// as the Go client read them from the demo.
    fn tracer_of(key: &str, p: &Value, limit: usize) -> (Graph, Tracer) {
        let nodes: Vec<Node> = p["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|n| Node {
                id: n["id"].as_str().unwrap().into(),
                name: n["name"].as_str().unwrap().into(),
                kind: kind_of(n["kind"].as_str().unwrap()),
                sub_type: n["subType"].as_str().unwrap().into(),
                foreign_project: n["foreign"].as_str().unwrap().into(),
                ..Default::default()
            })
            .collect();
        let edges = p["edges"].as_array().into_iter().flatten().map(|e| Edge::new(e[0].as_str().unwrap(), e[1].as_str().unwrap())).collect();
        let g = Graph::new(key, nodes, edges);
        let (up, down) = adjacency(&g);
        let mut t = Tracer {
            project: key.into(),
            kinds: g.nodes.iter().map(|n| (n.id.clone(), n.kind)).collect(),
            subtypes: g.nodes.iter().map(|n| (n.id.clone(), n.sub_type.clone())).collect(),
            up,
            down,
            limit,
            ..Default::default()
        };
        for d in p["datasets"].as_array().into_iter().flatten() {
            let d = d.as_object().unwrap();
            let name = str_of(d, "name");
            t.tables.insert(name.into(), read_dataset_settings(name, d));
        }
        for (name, r) in p["recipes"].as_object().into_iter().flatten() {
            let (q, code) = match r.get("error") {
                Some(e) => (QueryColumns { reason: format!("recipe illisible : {}", e.as_str().unwrap()), ..Default::default() }, String::new()),
                None => query_of(r["type"].as_str().unwrap(), r["payload"].as_str().unwrap()),
            };
            t.queries.insert(name.clone(), Arc::new(q));
            t.code.insert(name.clone(), code);
        }
        // A recipe of another project is never readable from this one.
        for n in &g.nodes {
            if n.kind == NodeKind::Recipe && !t.queries.contains_key(&n.id) {
                t.missing.insert(n.id.clone());
            }
        }
        (g, t)
    }

    fn run(t: &mut Tracer, f: impl Fn(&mut Tracer, &mut ColumnTrail), empty: ColumnTrail) -> ColumnTrail {
        t.reset();
        let mut trail = empty;
        f(t, &mut trail);
        trail
    }

    #[test]
    fn trails_of_the_demo_follow_the_go_client() {
        let raw = crate::dss::golden::golden("traces");
        let all: Value = serde_json::from_str(&raw).unwrap();
        let mut bad = Vec::new();
        let mut total = 0;
        for (key, p) in all.as_object().unwrap() {
            let (g, base) = tracer_of(key, p, MAX_TRAIL_STEPS);
            for want in p["traces"].as_array().into_iter().flatten() {
                total += 1;
                let (ds, col) = (want["dataset"].as_str().unwrap(), want["column"].as_str().unwrap());
                let mut t = Tracer { start: ds.into(), ..base.clone() };
                let empty = ColumnTrail { project: key.clone(), dataset: ds.into(), column: col.into(), ..Default::default() };
                let mut trail = run(&mut t, |t, tr| {
                    t.walk_up(tr, ds, col, 0);
                    t.walk_down(tr, ds, col, 0);
                }, empty);
                trail.objects = g.nodes.iter().filter(|n| t.objects.contains(&n.id)).map(|n| n.id.clone()).collect();
                t.locate(&mut trail);
                let got = serde_json::to_value(&trail).unwrap();
                if &got != want {
                    bad.push(format!("{key} {ds}.{col}\nwant {want}\ngot  {got}"));
                }
            }
            for want in p["lineages"].as_array().into_iter().flatten() {
                total += 1;
                let ds = want["dataset"].as_str().unwrap();
                let mut t = Tracer { start: ds.into(), limit: MAX_LINEAGE_STEPS, ..base.clone() };
                let mut out = DatasetLineage { project: key.clone(), dataset: ds.into(), ..Default::default() };
                let got = match t.tables.get(ds).filter(|s| !s.columns.is_empty()).cloned() {
                    None => {
                        out.tables = vec![LineageTable { name: ds.into(), undeclared: true, ..Default::default() }];
                        out.reason = tr(format!("the schema of {ds} is not declared: there is no column to start from"), format!("le schéma de {ds} n'est pas déclaré : il n'y a pas de colonne d'où partir"));
                        out
                    }
                    Some(start) => {
                        let empty = ColumnTrail { project: key.clone(), dataset: ds.into(), ..Default::default() };
                        let trail = run(&mut t, |t, tr| {
                            for c in &start.columns {
                                t.walk_up(tr, ds, &c.name, 0);
                                t.walk_down(tr, ds, &c.name, 0);
                            }
                        }, empty);
                        if t.steps > t.limit {
                            out.partial = tr(format!("lineage cut after {} steps: the rest is not shown", t.limit), format!("lineage coupé après {} étapes : le reste n'est pas montré", t.limit));
                        }
                        assemble_lineage(out, &trail, &t, &start)
                    }
                };
                let got = serde_json::to_value(&got).unwrap();
                if &got != want {
                    bad.push(format!("{key} lineage {ds}\nwant {want}\ngot  {got}"));
                }
            }
        }
        assert!(total > 100, "only {total} recorded");
        assert!(bad.is_empty(), "{} of {total} differ\n{}", bad.len(), bad[..bad.len().min(2)].join("\n\n"));
    }
}

#[cfg(test)]
mod trail_tests;
