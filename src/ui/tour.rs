//! The guided tour: a dozen steps that walk someone new through the window on
//! one of their own projects rather than on screenshots.
//!
//! The steps are written here and not in the page because half of each one is
//! a choice about the project — which dataset has a lineage worth lighting,
//! which recipe has code to open, which table has columns to follow — and the
//! other half is saying so when the project has none. The page only places the
//! card and waits for the gesture.

use crate::i18n::tr;
use std::collections::HashSet;
use std::time::Instant;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;

use super::history::{Answer, answer};
use super::{ErrorResponse, Params, Server, elapsed_ms, param, project_key, within};
use crate::dss::projects::DatasetSchema;
use crate::dss::projects::is_code_recipe;
use crate::model::{Graph, NodeKind};

/// One stop of the tour. Title and body are text in the interface language
/// with two marks the page renders: [Ctrl+K] is a chord, drawn as keys;
/// {NAME} is an object of the flow, drawn as a name.
#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TourStep {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) body: String,
    /// What the step points at, as a CSS selector; `node` is an object of the
    /// flow instead, and `on_selection` says the selection, when there is one,
    /// is a better thing to point at than `node`.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub(crate) target: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) node: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) on_selection: bool,
    /// The gesture that moves the tour on: a signal the page sends ("flow",
    /// "fit", "select", "lineage"), or "shown:<selector>" / "hidden:<selector>".
    /// Without one the step moves on with its button.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub(crate) r#await: &'static str,
    /// Why the step cannot be shown on this project. It stays in the tour, with
    /// this in place of its gesture: a feature the project has nothing for is
    /// still a feature, and leaving it out would say the window cannot do it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) missing: String,
}

/// The tour for one project, or its opening step alone when no project is open.
#[derive(Serialize)]
pub(crate) struct TourResponse {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) project: String,
    pub(crate) steps: Vec<TourStep>,
}

/// The one step that needs no project: choosing one.
fn open_step() -> TourStep {
    TourStep {
        id: "open",
        title: tr("Open a project", "Ouvrir un projet"),
        body: tr(
            "Everything starts from a project's flow. Search for one here, or pick it in the list: a click, or [↑] [↓] then [Enter].",
            "Tout part du flow d'un projet. Cherchez-en un ici, ou choisissez-le dans la liste : un clic, ou [↑] [↓] puis [Entrée].",
        )
        .into(),
        target: "#home-search",
        r#await: "flow",
        ..Default::default()
    }
}

pub(crate) async fn handle_tour(State(s): State<Server>, q: Params) -> Response {
    answer(s.tour(param(&q, "instance"), param(&q, "project").trim()).await)
}

impl Server {
    /// The tour of `project`, or its opening step alone without one.
    pub(crate) async fn tour(&self, instance: &str, project: &str) -> Answer<TourResponse> {
        if project.is_empty() {
            return Ok(TourResponse { project: String::new(), steps: vec![open_step()] });
        }
        let client = self.client(instance).map_err(|e| (StatusCode::BAD_REQUEST, ErrorResponse { error: format!("{e:#}"), hint: String::new() }))?;
        let key = project_key(&client, project);
        // The tour starts on a flow already on screen, so its graph is in the
        // cache whatever its age: which object makes a good example does not go
        // stale in a minute the way a build state does.
        let Some(graph) = self.graph_for_names(&key) else {
            return Err((StatusCode::CONFLICT, ErrorResponse { error: tr("This project's flow is not read yet: open it before the tour.", "Le flow de ce projet n'est pas encore lu : ouvrez-le avant la visite.").into(), hint: String::new() }));
        };
        // The schemas are read with the flow and kept a minute; past that they are
        // read again, since the column step is the one choice they decide.
        let schemas = match self.columns_for_names(&key) {
            Some(hit) => Ok(hit.datasets.clone()),
            None => {
                let start = Instant::now();
                let read = within(30, client.schemas(project)).await;
                match &read {
                    Ok(schemas) => {
                        self.store_columns(&key, project, &client.instance().name, schemas.clone(), elapsed_ms(start));
                    }
                    Err(e) => crate::journal!("ui: schemas of {key} unavailable for the tour: {e:#}"),
                }
                read
            }
        };
        Ok(TourResponse { project: project.into(), steps: plan_tour(&graph, schemas.as_deref().map_err(|e| format!("{e:#}"))) })
    }
}

/// The tour for one project: the steps, and the objects they point at.
fn plan_tour(g: &Graph, schemas: Result<&[DatasetSchema], String>) -> Vec<TourStep> {
    let reach = Reach::new(g);
    let example = lineage_example(g, &reach);
    let recipe = recipe_example(g, &reach, example.as_deref());
    let columns = columns_example(g, &reach, schemas, example.as_deref());

    let mut steps = vec![TourStep {
        id: "canvas",
        title: tr("The project's flow", "Le flow du projet"),
        body: tr(
            "It reads from left to right, in the order everything is computed. From afar, these are its zones; the wheel zooms down to datasets and scripts, a drag moves. Press [F] to put everything back on screen.",
            "Il se lit de gauche à droite, dans l'ordre où tout se calcule. De loin, ce sont ses zones ; la molette zoome jusqu'aux datasets et aux scripts, un glisser déplace. Appuyez sur [F] pour tout remettre à l'écran.",
        )
        .into(),
        r#await: "fit",
        ..Default::default()
    }];

    let click = tr(
        "A click selects an object: what it reads and what reads it stay lit, the rest fades.",
        "Un clic sélectionne un objet : ce qu'il lit et ce qui le lit restent allumés, le reste s'efface.",
    );
    let mut sel = TourStep { id: "select", title: tr("Pick an object", "Choisir un objet"), r#await: "select", ..Default::default() };
    match &example {
        _ if g.nodes.is_empty() => (sel.body, sel.missing) = (click.into(), tr("This project is empty: it has nothing to select yet.", "Ce projet est vide : il n'a encore rien à sélectionner.").into()),
        None => (sel.body, sel.missing) = (click.into(), tr("This project has no dataset of its own: click any card.", "Ce projet n'a aucun dataset à lui : cliquez sur n'importe quelle carte.").into()),
        Some(id) => {
            let name = name_mark(g, id);
            sel.body = tr(
                format!("Click {name}. What it reads and what reads it stay lit, the rest fades: that is its lineage."),
                format!("Cliquez sur {name}. Ce qu'il lit et ce qui le lit restent allumés, le reste s'efface : c'est son lineage."),
            );
            sel.node = id.clone();
        }
    }
    let lineage = TourStep {
        id: "lineage",
        title: tr("Frame the lineage", "Cadrer le lineage"),
        body: tr(
            "[L] fits the screen to everything the selection lights, [I] isolates it in a layout of its own. The pill at the bottom always says what is lit.",
            "[L] ajuste l'écran à tout ce que la sélection allume, [I] l'isole dans une mise en page à lui. La pastille en bas dit toujours ce qui est allumé.",
        )
        .into(),
        node: example.clone().unwrap_or_default(),
        on_selection: true,
        r#await: "lineage",
        missing: if g.nodes.is_empty() { sel.missing.clone() } else { String::new() },
        ..Default::default()
    };
    steps.push(sel);
    steps.push(TourStep {
        id: "inspector",
        title: tr("The inspector", "L'inspecteur"),
        body: tr(
            "What DSS says of the object, without opening anything: where it lives, its last build, its zone, its columns. [B] builds it, [Shift+B] first builds what is missing upstream.",
            "Ce que DSS dit de l'objet, sans rien ouvrir : où il vit, son dernier build, sa zone, ses colonnes. [B] le construit, [Maj+B] construit d'abord ce qui manque en amont.",
        )
        .into(),
        target: "#inspector",
        ..Default::default()
    });
    steps.push(lineage);

    let mut col = TourStep { id: "columns", title: tr("Follow the columns", "Suivre les colonnes"), r#await: "shown:#columns", ..Default::default() };
    match &columns {
        Err(why) => {
            col.body = tr("[Shift+L] opens a dataset's column lineage: where each comes from, through which script.", "[Maj+L] ouvre le lineage des colonnes d'un dataset : d'où vient chacune, par quel script.").into();
            col.missing = why.clone();
        }
        Ok(id) => {
            let name = name_mark(g, id);
            col.body = tr(
                format!("Select {name} and press [Shift+L]: each of its columns, where it comes from and through which script. What reading the SQL could not settle is said, not guessed."),
                format!("Sélectionnez {name} et appuyez sur [Maj+L] : chacune de ses colonnes, d'où elle vient et par quel script. Ce que la lecture du SQL n'a pas pu trancher est dit, pas deviné."),
            );
            col.node = id.clone();
        }
    }
    steps.push(col);
    if columns.is_ok() {
        steps.push(TourStep {
            id: "columns-out",
            title: tr("Back to the flow", "Revenir au flow"),
            body: tr("Hover a column to read its path, then [Esc] to go back to the flow, on the same dataset.", "Survolez une colonne pour lire son chemin, puis [Échap] pour revenir au flow, sur le même dataset.").into(),
            target: "#lineage-pill",
            r#await: "hidden:#columns",
            ..Default::default()
        });
    }

    let mut edit = TourStep { id: "edit", title: tr("Open the code", "Ouvrir le code"), r#await: "shown:#editor", ..Default::default() };
    match &recipe {
        None => {
            edit.body = tr("[E] opens the selected script's code.", "[E] ouvre le code du script sélectionné.").into();
            edit.missing = tr("This project has no script with code: the editor has nothing to show there.", "Ce projet n'a aucun script avec du code : l'éditeur n'a rien à y montrer.").into();
        }
        Some(id) => {
            let name = name_mark(g, id);
            edit.body = tr(format!("Select {name} and press [E]."), format!("Sélectionnez {name} et appuyez sur [E]."));
            edit.node = id.clone();
        }
    }
    steps.push(edit);
    if recipe.is_some() {
        steps.push(TourStep {
            id: "editor",
            title: tr("The editor", "L'éditeur"),
            body: tr(
                "The code is coloured, completed, and the SQL checked as you type. [Ctrl+Enter] shows the query's result, [Ctrl+S] saves to DSS — never on its own. [Esc] closes.",
                "Le code est coloré, complété, et le SQL vérifié au fil de la frappe. [Ctrl+Entrée] montre le résultat de la requête, [Ctrl+S] enregistre dans DSS — jamais tout seul. [Échap] referme.",
            )
            .into(),
            target: "#editor",
            r#await: "hidden:#editor",
            ..Default::default()
        });
    }

    steps.extend([
        TourStep {
            id: "palette",
            title: tr("Search everything", "Tout chercher"),
            body: tr(
                "[Ctrl+K] opens the palette: an object, a column, a project, a scenario, code or a command. Each command shows its shortcut there.",
                "[Ctrl+K] ouvre la palette : un objet, une colonne, un projet, un scénario, du code ou une commande. Chaque commande y montre son raccourci.",
            )
            .into(),
            target: "#search-btn",
            r#await: "shown:#palette",
            ..Default::default()
        },
        TourStep {
            id: "palette-kinds",
            title: tr("Search by kind", "Chercher par type"),
            body: tr(
                "Type [:] then a column name to find the datasets that carry it, [$] to search the code of the whole instance. [Tab] goes from one kind to the next, [Esc] closes.",
                "Tapez [:] puis un nom de colonne pour trouver les datasets qui la portent, [$] pour chercher dans le code de toute l'instance. [Tab] passe d'un type à l'autre, [Échap] referme.",
            )
            .into(),
            // The whole palette rather than its row of types: a card laid
            // beside the row covers the results it is about.
            target: "#palette .palette-inner",
            r#await: "hidden:#palette",
            ..Default::default()
        },
        TourStep {
            id: "project",
            title: tr("The rest of the project", "Le reste du projet"),
            body: tr(
                "In the bar: compare with another instance, the build durations, the recent changes [H], the scenarios [A]. [V] opens the project's variables, [Q] the SQL console.",
                "Dans la barre : comparer à une autre instance, les durées des builds, les changements récents [H], les scénarios [A]. [V] ouvre les variables du projet, [Q] la console SQL.",
            )
            .into(),
            target: "#compare-btn, #timing-btn, #changes-btn, #scenarios-btn",
            ..Default::default()
        },
        TourStep {
            id: "end",
            title: tr("You have done the tour", "Vous avez fait le tour"),
            body: tr(
                "Every shortcut is behind this button [Ctrl+Shift+?], and so is this tour, to take it again on another project.",
                "Tous les raccourcis sont derrière ce bouton [Ctrl+Maj+?], et cette visite aussi, pour la refaire sur un autre projet.",
            )
            .into(),
            target: "#shortcuts-btn",
            ..Default::default()
        },
    ]);
    steps
}

/// An object's name as the step text marks it.
fn name_mark(g: &Graph, id: &str) -> String {
    let name = g.node(id).map(|n| n.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(id);
    format!("{{{name}}}")
}

/// Every object placed on the project's chains: the longest path to it (up)
/// and from it (down).
///
/// Not how many objects its lineage holds, which is what a click lights and
/// would be the exact measure: counting that for every dataset is a walk of
/// the flow per dataset, three quarters of a second on ten thousand objects.
/// The depths come out of one pass in topological order and pick the same kind
/// of object — the middle of a long chain.
struct Reach {
    up: Vec<usize>,
    down: Vec<usize>,
    succ: Vec<Vec<usize>>,
    pred: Vec<Vec<usize>>,
}

impl Reach {
    fn new(g: &Graph) -> Reach {
        let (succ, pred) = (g.successors(), g.predecessors());
        let n = g.nodes.len();
        let (mut up, mut down) = (vec![0; n], vec![0; n]);
        // Kahn's order. An object on a cycle — DSS does not forbid one through
        // a foreign proxy — never comes out of it and keeps depths of zero,
        // which only makes it a worse example.
        let mut indegree: Vec<usize> = pred.iter().map(Vec::len).collect();
        let mut order: Vec<usize> = (0..n).filter(|&i| indegree[i] == 0).collect();
        let mut k = 0;
        while k < order.len() {
            let i = order[k];
            for &j in &succ[i] {
                up[j] = up[j].max(up[i] + 1);
                indegree[j] -= 1;
                if indegree[j] == 0 {
                    order.push(j);
                }
            }
            k += 1;
        }
        for &i in order.iter().rev() {
            for &j in &succ[i] {
                down[i] = down[i].max(down[j] + 1);
            }
        }
        Reach { up, down, succ, pred }
    }

    /// The objects upstream and downstream of `i`, `i` included.
    fn lineage(&self, i: usize) -> HashSet<usize> {
        let mut out = HashSet::from([i]);
        for adj in [&self.pred, &self.succ] {
            let mut stack = vec![i];
            while let Some(k) = stack.pop() {
                for &j in &adj[k] {
                    if out.insert(j) {
                        stack.push(j);
                    }
                }
            }
        }
        out
    }
}

/// The dataset whose lineage best shows what a lineage is: one in the middle
/// of a chain, with as much upstream as downstream. A source lights only what
/// follows it and a final output only what precedes it; the middle of the
/// longest chain shows both. Of two in the same place, the one with more
/// around it, then the first by name.
fn lineage_example(g: &Graph, r: &Reach) -> Option<String> {
    let mut best: Option<(usize, (usize, usize, usize))> = None;
    for (i, n) in g.nodes.iter().enumerate() {
        if n.kind != NodeKind::Dataset || n.foreign() {
            continue;
        }
        let rank = (r.up[i].min(r.down[i]), r.up[i] + r.down[i], r.pred[i].len() + r.succ[i].len());
        let better = match best {
            None => true,
            Some((b, br)) => rank > br || (rank == br && n.name < g.nodes[b].name),
        };
        if better {
            best = Some((i, rank));
        }
    }
    best.map(|(i, _)| g.nodes[i].id.clone())
}

fn is_sql(sub_type: &str) -> bool {
    sub_type.to_lowercase().contains("sql")
}

/// A recipe whose code the editor can open: SQL first, since it is what the
/// editor does most for, and one in the lineage just lit before one elsewhere,
/// so the view does not jump across the project between two steps.
fn recipe_example(g: &Graph, r: &Reach, near: Option<&str>) -> Option<String> {
    let lit = near.and_then(|id| g.index(id)).map(|i| r.lineage(i)).unwrap_or_default();
    g.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.kind == NodeKind::Recipe && !n.foreign() && is_code_recipe(&n.sub_type))
        .min_by_key(|(i, n)| (!is_sql(&n.sub_type), !lit.contains(i), &n.name))
        .map(|(_, n)| n.id.clone())
}

/// A dataset whose column lineage has something to follow: it has a schema,
/// and so does a dataset on the other side of a recipe. The lineage example
/// is kept when it qualifies — it is already selected, and the step is then a
/// single key. Otherwise the dataset with the most such neighbours, those
/// written by SQL first: a SQL recipe is what the column lineage reads
/// expressions from. The error is why there is none.
fn columns_example(g: &Graph, r: &Reach, schemas: Result<&[DatasetSchema], String>, prefer: Option<&str>) -> Result<String, String> {
    let schemas = schemas.map_err(|e| tr(format!("This project's schemas could not be read: {e}"), format!("Les schémas de ce projet n'ont pas pu être lus : {e}")))?;
    let has_cols: HashSet<&str> = schemas.iter().filter(|d| !d.columns.is_empty()).map(|d| d.name.as_str()).collect();
    if has_cols.is_empty() {
        return Err(tr("No dataset of this project has a known schema: the column lineage has nothing to follow.", "Aucun dataset de ce projet n'a de schéma connu : le lineage des colonnes n'a rien à suivre.").into());
    }
    // The datasets with a schema one recipe away, and whether one of those
    // recipes is SQL.
    let neighbours = |i: usize| {
        let (mut n, mut sql) = (0, false);
        for &rec in r.pred[i].iter().chain(&r.succ[i]) {
            if g.nodes[rec].kind != NodeKind::Recipe {
                continue;
            }
            sql |= is_sql(&g.nodes[rec].sub_type);
            n += r.pred[rec].iter().chain(&r.succ[rec]).filter(|&&d| d != i && has_cols.contains(g.nodes[d].name.as_str())).count();
        }
        (n, sql)
    };
    if let Some(i) = prefer.and_then(|id| g.index(id))
        && has_cols.contains(g.nodes[i].name.as_str())
        && neighbours(i).0 > 0
    {
        return Ok(g.nodes[i].id.clone());
    }
    let mut best: Option<(usize, usize, bool)> = None;
    for (i, node) in g.nodes.iter().enumerate() {
        if node.kind != NodeKind::Dataset || node.foreign() || !has_cols.contains(node.name.as_str()) {
            continue;
        }
        let (n, sql) = neighbours(i);
        if n == 0 {
            continue;
        }
        let better = match best {
            None => true,
            Some((b, bn, bsql)) => (sql && !bsql) || (sql == bsql && (n > bn || (n == bn && node.name < g.nodes[b].name))),
        };
        if better {
            best = Some((i, n, sql));
        }
    }
    best.map(|(i, ..)| g.nodes[i].id.clone()).ok_or_else(|| {
        tr(
            "No dataset of this project has a schema on both sides of a script: the column lineage has nothing to link.",
            "Aucun dataset de ce projet n'a de schéma de part et d'autre d'un script : le lineage des colonnes n'a rien à relier.",
        )
        .into()
    })
}

impl Server {
    /// The column index kept for a project, however old: like
    /// graph_for_names, for a question its age does not spoil.
    fn columns_for_names(&self, key: &str) -> Option<std::sync::Arc<super::flow::ColumnsResponse>> {
        self.cache.read().unwrap().columns.get(key).map(|hit| hit.payload.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dss::Column;
    use crate::model::{Edge, Node};

    /// A flow from "from>to" pairs. A name starting with r_ is a recipe, its
    /// type after the second underscore (r_1_sql_query); anything else is a
    /// dataset.
    fn tour_graph(links: &[&str]) -> Graph {
        let (mut nodes, mut edges, mut seen) = (vec![], vec![], HashSet::new());
        for l in links {
            let (from, to) = l.split_once('>').unwrap();
            for id in [from, to] {
                if !seen.insert(id) {
                    continue;
                }
                let mut n = Node { id: id.into(), name: id.into(), kind: NodeKind::Dataset, ..Default::default() };
                if id.starts_with("r_") {
                    n.kind = NodeKind::Recipe;
                    n.sub_type = id.splitn(3, '_').nth(2).unwrap_or("").into();
                }
                nodes.push(n);
            }
            edges.push(Edge::new(from, to));
        }
        Graph::new("P", nodes, edges)
    }

    fn schemas_for(names: &[&str]) -> Vec<DatasetSchema> {
        names.iter().map(|n| DatasetSchema { name: (*n).into(), columns: vec![Column::new("ID", "bigint")], ..Default::default() }).collect()
    }

    fn step<'a>(steps: &'a [TourStep], id: &str) -> &'a TourStep {
        steps.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("no step {id}"))
    }

    fn has(steps: &[TourStep], id: &str) -> bool {
        steps.iter().any(|s| s.id == id)
    }

    // A source lights only what follows it: the example is in the middle of
    // the chain, where a click lights as much upstream as downstream.
    #[test]
    fn the_tour_selects_the_middle_of_the_longest_chain() {
        let g = tour_graph(&["a>r_1_sync", "r_1_sync>b", "b>r_2_sync", "r_2_sync>c", "c>r_3_sync", "r_3_sync>d", "side>r_4_sync", "r_4_sync>end"]);
        let steps = plan_tour(&g, Ok(&[]));
        // Two upstream, four downstream; c ties and sorts after.
        assert_eq!(step(&steps, "select").node, "b");
        let lineage = step(&steps, "lineage");
        assert!(lineage.node == "b" && lineage.on_selection);
    }

    // SQL before other code, then a recipe in the lineage just lit, so the
    // view does not cross the project between two steps.
    #[test]
    fn the_tour_opens_sql_first_and_in_the_lineage_it_just_lit() {
        let g = tour_graph(&["a>r_1_python", "r_1_python>b", "b>r_2_sync", "r_2_sync>c", "x>r_3_sql_query", "r_3_sql_query>y"]);
        assert_eq!(step(&plan_tour(&g, Ok(&[])), "edit").node, "r_3_sql_query");
        let g = tour_graph(&[
            "a>r_1_sync", "r_1_sync>b", "b>r_2_sync", "r_2_sync>c", "c>r_z_sql_query", "r_z_sql_query>d", "x>r_a_sql_query", "r_a_sql_query>y",
        ]);
        assert_eq!(step(&plan_tour(&g, Ok(&[])), "edit").node, "r_z_sql_query");
    }

    // A visual recipe is a settings blob, not code: the step says so instead
    // of pointing at a join.
    #[test]
    fn a_project_without_code_says_so_at_the_edit_step() {
        let steps = plan_tour(&tour_graph(&["a>r_1_join", "r_1_join>b"]), Ok(&[]));
        let edit = step(&steps, "edit");
        assert!(edit.node.is_empty() && edit.missing.contains("aucun script avec du code"));
        assert!(!has(&steps, "editor"));
    }

    // Schemas that could not be read are said, with the error, at the step
    // that needed them; one schema alone has nothing to be linked to.
    #[test]
    fn the_column_step_says_why_it_has_nothing() {
        let g = tour_graph(&["a>r_1_sql_query", "r_1_sql_query>b"]);
        let steps = plan_tour(&g, Err("403 interdit".into()));
        let col = step(&steps, "columns");
        assert!(col.node.is_empty() && col.missing.contains("403 interdit"));
        assert!(!has(&steps, "columns-out"));
        let one = schemas_for(&["a"]);
        let col = step(&plan_tour(&g, Ok(&one)), "columns").missing.clone();
        assert!(!col.is_empty());
    }

    // The selected example is kept when it has columns to follow: the step is
    // then one key, on what is already selected.
    #[test]
    fn the_column_step_keeps_the_selected_example() {
        let g = tour_graph(&["a>r_1_sync", "r_1_sync>b", "b>r_2_sync", "r_2_sync>c", "c>r_3_sync", "r_3_sync>d", "x>r_4_sql_query", "r_4_sql_query>y"]);
        let schemas = schemas_for(&["a", "b", "x", "y"]);
        let steps = plan_tour(&g, Ok(&schemas));
        assert_eq!(step(&steps, "columns").node, "b");
        assert!(has(&steps, "columns-out"));
    }

    // An empty project has nothing to click: the steps that need an object say
    // so rather than waiting for a click that cannot come.
    #[test]
    fn an_empty_project_says_so_at_the_steps_that_need_an_object() {
        let steps = plan_tour(&Graph::new("P", vec![], vec![]), Ok(&[]));
        for id in ["select", "lineage", "columns", "edit"] {
            let s = step(&steps, id);
            assert!(!s.missing.is_empty() && s.node.is_empty(), "{id}: {s:?}");
        }
        assert!(step(&steps, "select").missing.contains("vide"));
    }
}
