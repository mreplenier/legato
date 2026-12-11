use serde_json::Value;

use super::*;
use crate::layout::{Options, compute};
use crate::model::{Detail, Edge, Zone};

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

fn graph_of(v: &Value) -> Graph {
    let s = |n: &Value, k: &str| n[k].as_str().unwrap_or("").to_string();
    let details = v["details"].as_array().cloned().unwrap_or_default();
    let nodes = v["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, n)| Node {
            id: s(n, "id"),
            name: s(n, "name"),
            kind: kind_of(&s(n, "kind")),
            sub_type: s(n, "subType"),
            zone: s(n, "zone"),
            foreign_project: s(n, "foreign"),
            details: details.get(i).and_then(|d| serde_json::from_value::<Option<Vec<Detail>>>(d.clone()).unwrap()),
            ..Default::default()
        })
        .collect();
    let edges = v["edges"].as_array().into_iter().flatten().map(|e| Edge::new(e[0].as_str().unwrap(), e[1].as_str().unwrap())).collect();
    let mut g = Graph::new(v["key"].as_str().unwrap_or(""), nodes, edges);
    g.zones = v["zones"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|z| Zone { id: s(z, "id"), name: s(z, "name"), color: s(z, "color"), empty: z["empty"].as_bool().unwrap_or(false) })
        .collect();
    g
}

/// The first line two texts differ on, for the report.
fn first_line_diff(a: &str, b: &str) -> String {
    let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let from = at.saturating_sub(120);
    let cut = |s: &str| s.get(from..(at + 120).min(s.len())).unwrap_or("").to_string();
    format!("at byte {at} (lens {} / {})\n  rust: {}\n  go:   {}", a.len(), b.len(), cut(a), cut(b))
}

#[test]
fn documents_read_as_the_go_client_wrote_them() {
    let recs: Vec<Value> = serde_json::from_str(&crate::dss::golden::golden_path("doc")).unwrap();
    let read_at = DateTime::parse_from_rfc3339("2026-03-04T09:05:00Z").unwrap();
    let fonts = [Font { family: "Inter".into(), weight: "100 900".into(), range: "U+0000-00FF".into(), woff2: b"abc".to_vec() }];
    let mut bad = Vec::new();
    for (i, rec) in recs.iter().enumerate() {
        let g = graph_of(&rec["graph"]);
        let res = compute(&g, &Options { char_scale: 1.0, ..Default::default() });
        let input = Input {
            project: serde_json::from_value(rec["project"].clone()).unwrap(),
            instance: "dev".into(),
            read_at: Some(read_at),
            graph: &g,
            layout: &res,
            schemas: serde_json::from_value(rec["schemas"].clone()).unwrap(),
            notes: serde_json::from_value::<Option<Vec<String>>>(rec["notes"].clone()).unwrap().unwrap_or_default(),
        };
        let d = build(&input);
        let html = String::from_utf8(d.html(&fonts)).unwrap();
        let want = rec["html"].as_str().unwrap();
        if html != want {
            bad.push(format!("#{i} {} html {}", g.project_key, first_line_diff(&html, want)));
        }
        let md = d.markdown();
        let want: BTreeMap<String, String> = serde_json::from_value(rec["markdown"].clone()).unwrap();
        let got: BTreeMap<String, String> = md.into_iter().map(|(k, v)| (k, String::from_utf8(v).unwrap())).collect();
        if got.keys().ne(want.keys()) {
            bad.push(format!("#{i} markdown files {:?} vs {:?}", got.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>()));
        }
        for (k, w) in &want {
            if let Some(v) = got.get(k).filter(|v| *v != w) {
                bad.push(format!("#{i} {k} {}", first_line_diff(v, w)));
            }
        }
    }
    assert!(bad.is_empty(), "{} differences over {} documents\n{}", bad.len(), recs.len(), bad.join("\n"));
}

// document_test.go and svg_test.go, ported.

use std::collections::HashSet;

use super::markdown::{md_cell, md_code};
use super::svg::{MONO_ADVANCE, truncate_middle};
use crate::dss::Column;

/// `twoZones`: a source zone feeding a reporting zone, with a recipe in the
/// second reading a table of the first.
fn two_zones() -> (Graph, LayoutResult) {
    let node = |id: &str, name: &str, kind, sub: &str| Node { id: id.into(), name: name.into(), kind, sub_type: sub.into(), ..Default::default() };
    let nodes = vec![
        node("raw", "raw_clients", NodeKind::Dataset, "PostgreSQL"),
        node("compute_clients", "compute_clients", NodeKind::Recipe, "sql_query"),
        node("clients", "clients", NodeKind::Dataset, "Snowflake"),
        node("compute_kpi", "compute_kpi", NodeKind::Recipe, "python"),
        node("kpi", "kpi_mensuels", NodeKind::Dataset, "Snowflake"),
    ];
    let edges = [("raw", "compute_clients"), ("compute_clients", "clients"), ("clients", "compute_kpi"), ("compute_kpi", "kpi")];
    let mut g = Graph::new("TEST", nodes, edges.iter().map(|(a, b)| Edge::new(*a, *b)).collect());
    let zone = |id: &str, name: &str, color: &str| Zone { id: id.into(), name: name.into(), color: color.into(), ..Default::default() };
    let by_ref = [("raw", "src"), ("compute_clients", "src"), ("clients", "src"), ("compute_kpi", "rep"), ("kpi", "rep")];
    g.attach_zones(vec![zone("src", "Sources", "#2ab1ac"), zone("rep", "Reporting", "#ff9900")], &by_ref.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
    let r = compute(&g, &Options::default());
    (g, r)
}

fn some_schemas() -> Option<Vec<DatasetSchema>> {
    let col = |name: &str, ty: &str, comment: &str| Column { name: name.into(), r#type: ty.into(), comment: comment.into(), ..Default::default() };
    Some(vec![
        DatasetSchema { name: "clients".into(), columns: vec![col("id", "bigint", "Identifiant"), col("nom", "string", "")], ..Default::default() },
        DatasetSchema { name: "kpi_mensuels".into(), ..Default::default() },
    ])
}

/// `sample`: the two zones as a document; kpi has a description, the others
/// do not.
fn sample(schemas: Option<Vec<DatasetSchema>>) -> Document {
    let (mut g, r) = two_zones();
    if let Some(kpi) = g.node_mut("kpi") {
        kpi.details = Some(vec![Detail::new("Connexion", "snowflake_prod"), Detail::prose("Description", "Les indicateurs du mois")]);
    }
    let mut project = Project::default();
    (project.key, project.name, project.description) = ("TEST".into(), "Projet test".into(), "Ce que fait le projet".into());
    build(&Input {
        project,
        instance: "dev".into(),
        read_at: Some(DateTime::parse_from_rfc3339("2026-11-02T09:05:00Z").unwrap()),
        graph: &g,
        layout: &r,
        schemas,
        notes: vec![],
    })
}

fn page(d: &Document) -> String {
    String::from_utf8(d.html(&[])).unwrap()
}

/// `html.UnescapeString`, for the entities a page writes.
fn unescape(s: &str) -> String {
    s.replace("&#39;", "'").replace("&#x27;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn captures<'a>(re: &str, s: &'a str) -> Vec<&'a str> {
    regex::Regex::new(re).unwrap().captures_iter(s).map(|c| c.get(1).unwrap().as_str()).collect()
}

/// Every link in a document leads somewhere in it: a dictionary whose « Lu
/// par » points at a recipe with no entry is a dead end in the one place a
/// reader follows links.
#[test]
fn every_link_lands_on_an_anchor() {
    let d = sample(some_schemas());
    let html = page(&d);
    let ids: HashSet<&str> = captures(r#"id="([^"]+)""#, &html).into_iter().collect();
    for target in captures(r##"href="#([^"]+)""##, &html) {
        assert!(ids.contains(target), "HTML link to #{target}, which nothing carries");
    }
    // A card in a picture leads to its entry the same way.
    let refs = captures(r#"data-ref="([^"]+)""#, &html);
    assert!(!refs.is_empty(), "no card in the pictures leads anywhere");
    for r in refs {
        assert!(ids.contains(r), "a picture leads to #{r}, which nothing carries");
    }
    let md = String::from_utf8(d.markdown().remove("README.md").unwrap()).unwrap();
    let md_ids: HashSet<&str> = captures(r#"<a id="([^"]+)"></a>"#, &md).into_iter().collect();
    for target in captures(r"\]\(#([^)]+)\)", &md) {
        assert!(md_ids.contains(target), "Markdown link to #{target}, which nothing carries");
    }
}

/// What could not be read is said where it would have been: a dataset whose
/// schema DSS does not know is not shown as a dataset with no columns.
#[test]
fn what_could_not_be_read_is_said() {
    let html = unescape(&page(&sample(some_schemas())));
    for want in [
        "DSS ne connaît pas le schéma de ce dataset", // kpi_mensuels, listed with no columns
        "1 colonne sur 2 a un commentaire",           // clients
        "Pas de description",                         // clients has none
        "Les indicateurs du mois",                    // kpi has one
    ] {
        assert!(html.contains(want), "the page does not say {want:?}");
    }
    assert!(!html.contains("La liste des datasets n'a pas pu être lue"), "a listing that was read is said to be missing");
    let unread = unescape(&page(&sample(None)));
    assert!(unread.contains("La liste des datasets n'a pas pu être lue"), "a listing that could not be read is not said to be missing");
    assert!(!unread.contains("DSS ne connaît pas le schéma"), "with no listing, each dataset is blamed on DSS instead of on the reading");
}

#[test]
fn the_markdown_keeps_its_pictures_beside_it() {
    let files = sample(some_schemas()).markdown();
    let md = String::from_utf8(files["README.md"].clone()).unwrap();
    for name in ["img/carte.svg", "img/flow.svg", "img/zone-sources.svg", "img/zone-reporting.svg"] {
        assert!(files.contains_key(name), "{name} is not written");
        assert!(md.contains(&format!("({name})")), "the README does not show {name}");
    }
    // A name is a name: its underscores must not turn into emphasis.
    assert!(md.contains("`raw_clients`"), "a dataset's name is not written as code");
    assert!(!md.contains("compute_kpi |") || md.contains("`compute_kpi`"), "a recipe's name is written as prose");
}

#[test]
fn a_table_cell_stays_on_its_row() {
    assert_eq!(md_cell("a | b\nc"), r"a \| b c");
    assert_eq!(md_code("x`y"), "``x`y``");
}

/// The figures at the top say how much of the project is documented, counted
/// over what was read.
#[test]
fn the_stats_say_how_much_is_documented() {
    let d = sample(some_schemas());
    let stat = |label: &str| d.stats.iter().find(|s| s.label == label).cloned().unwrap_or_default();
    let s = stat("Datasets décrits");
    assert!(s.sub == "1 sur 3" && s.has_ratio, "datasets described: {s:?}");
    let s = stat("Colonnes commentées");
    assert!(s.sub == "1 sur 2" && s.value == "50 %", "columns commented: {s:?}");
    assert!(!sample(None).stats.iter().any(|s| s.label == "Colonnes commentées"), "columns are counted although no schema was read");
}

/// A dataset's entry says what it lacks, so that the page can show the entries
/// still to write; and a stat about coverage leads to them.
#[test]
fn the_entries_say_what_they_lack() {
    let d = sample(some_schemas());
    let gaps: HashMap<&str, &Vec<String>> = d.sections.iter().flat_map(|s| &s.sections).filter(|s| s.kind == "dataset").map(|s| (s.title.as_str(), &s.gaps)).collect();
    assert_eq!(*gaps["clients"], [GAP_DESCRIPTION, GAP_COMMENTS], "clients, undescribed with an uncommented column");
    // kpi_mensuels is described, and its schema is unknown: nothing to comment.
    assert!(gaps["kpi_mensuels"].is_empty(), "kpi_mensuels lacks {:?}", gaps["kpi_mensuels"]);
    for s in d.stats.iter().filter(|s| s.label == "Datasets décrits") {
        assert!(s.gap == GAP_DESCRIPTION && s.r#ref == DICTIONARY_ID, "the described stat does not lead to the undescribed: {s:?}");
    }
    let html = page(&d);
    assert!(html.contains(r#"data-gap="description""#) && html.contains(r#"id="ds-clients--nom""#), "the page has no filter for the undescribed, or no anchor on a column");
}

/// Fails when `svg` is not XML a browser would load: an unescaped name in an
/// SVG file gives an image that does not open at all.
fn well_formed(svg: &[u8]) {
    let s = std::str::from_utf8(svg).unwrap();
    if let Err(e) = roxmltree::Document::parse(s) {
        panic!("not well-formed XML: {e}\n{s}");
    }
}

fn text(svg: &[u8]) -> String {
    String::from_utf8(svg.to_vec()).unwrap()
}

#[test]
fn the_whole_flow_shows_every_object_and_zone() {
    let (g, r) = two_zones();
    let svg = flow_svg(&g, &r);
    well_formed(&svg);
    let s = text(&svg);
    for want in ["raw_clients", "clients", "kpi_mensuels", "Sources", "Reporting", ">SQL<", ">Python<", "PostgreSQL"] {
        assert!(s.contains(want), "the flow does not say {want:?}");
    }
}

/// A zone's picture holds its own objects and the stand-ins for what it reads
/// from elsewhere, and nothing of the zones around it.
#[test]
fn a_zone_is_drawn_with_its_own_objects_and_its_inputs_from_elsewhere() {
    let (g, r) = two_zones();
    let svg = zone_svg(&g, &r, "rep").unwrap();
    well_formed(&svg);
    let s = text(&svg);
    assert!(s.contains("kpi_mensuels"), "the zone's own table is missing");
    assert!(s.contains("dans Sources"), "the table read from Sources is not drawn as coming from there");
    assert!(!s.contains("raw_clients"), "an object of another zone, which this one does not read, is drawn in it");
    assert!(zone_svg(&g, &r, "nowhere").is_none(), "a zone the layout has no box for still gives a picture");
}

/// The Go wrote « 1 recipe »: the map says script since 2026-12-09.
#[test]
fn the_map_says_what_each_zone_holds() {
    let (g, r) = two_zones();
    let svg = map_svg(&r).unwrap();
    well_formed(&svg);
    assert!(text(&svg).contains("2 datasets · 1 script"), "the source zone's card does not say what it holds:\n{}", text(&svg));
    let mut nodes = g.nodes.clone();
    for n in &mut nodes {
        n.zone.clear();
    }
    let plain = Graph::new("TEST", nodes, g.edges.clone());
    assert!(map_svg(&compute(&plain, &Options::default())).is_none(), "a project without zones has a map");
}

/// Names and colours are whatever a project's authors typed. Neither may break
/// the file, and a colour may not carry anything into an attribute.
#[test]
fn names_and_colours_cannot_break_the_picture() {
    let node = |id: &str, name: &str, kind, sub: &str| Node { id: id.into(), name: name.into(), kind, sub_type: sub.into(), ..Default::default() };
    let nodes = vec![node("a", r#"ventes <2024> & "retours""#, NodeKind::Dataset, ""), node("r", "r", NodeKind::Recipe, "sync"), node("b", "b", NodeKind::Dataset, "")];
    let mut g = Graph::new("TEST", nodes, vec![Edge::new("a", "r"), Edge::new("r", "b")]);
    let zone = Zone { id: "z".into(), name: "Zone <&>".into(), color: r#"red" onload="x"#.into(), ..Default::default() };
    g.attach_zones(vec![zone], &[("a", "z"), ("r", "z"), ("b", "z")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
    let r = compute(&g, &Options::default());
    for svg in [flow_svg(&g, &r), map_svg(&r).unwrap(), zone_svg(&g, &r, "z").unwrap()] {
        well_formed(&svg);
        assert!(!text(&svg).contains("onload"), "a zone's colour reached an attribute as written:\n{}", text(&svg));
    }
}

#[test]
fn a_long_name_keeps_both_ends() {
    let got = truncate_middle("NUMERO_DOSSIER_ETABLISSEMENT_REFERENT", 12.0 * MONO_ADVANCE * 15.0);
    let (head, tail) = got.split_once('…').unwrap_or_else(|| panic!("not cut: {got:?}"));
    assert!(got.starts_with("NUMERO") && got.ends_with("FERENT"), "got {got:?}");
    // The end is what tells these names apart, so it gets the odd character.
    assert!(tail.len() >= head.len(), "{got:?} keeps less of its end than of its start");
    assert_eq!(got.chars().count(), 15, "{got:?}, room for 15");
}
