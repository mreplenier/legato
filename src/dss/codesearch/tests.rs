//! codesearch_test.go, ported: the code of every recipe searched, while the
//! index fills.

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::IntoResponse;

use super::*;
use crate::dss::fake::{body, client};

fn index_of(sources: &[(&str, &str)]) -> CodeIndex {
    let ix = CodeIndex::new();
    for (r, code) in sources {
        ix.replace(r, code);
    }
    ix.held.write().unwrap().done = true;
    ix
}

#[test]
fn search_finds_the_line_and_says_where() {
    let ix = index_of(&[
        ("SINISTRES.compute_actifs", "SELECT *\nFROM ANALYTICS.PUBLIC.CONTRATS\nWHERE statut = 'CLOS'"),
        ("RISQUE.compute_expo", "SELECT 1"),
    ]);
    let res = ix.search("contrats", SearchOptions::default());
    assert!(res.matched == 1 && res.hits.len() == 1, "matched = {}, hits = {}, want one of each", res.matched, res.hits.len());
    let hit = &res.hits[0];
    assert!(hit.project == "SINISTRES" && hit.name == "compute_actifs", "hit = {hit:?}, want the recipe split into its project and name");
    assert!(hit.lines.len() == 1 && hit.lines[0].n == 2, "lines = {:?}, want line 2 alone", hit.lines);
    // The line arrives already split, so the caller underlines the match
    // without doing arithmetic on a string it did not search.
    let line = &hit.lines[0];
    assert_eq!(line.matched.to_lowercase(), "contrats", "the query as the code spells it");
    let whole = format!("{}{}{}", line.before, line.matched, line.after);
    assert!(whole.to_lowercase().contains("from analytics"), "the three pieces do not rebuild the line: {whole:?}");
}

/// A query is a table name, not a pattern: what the reader typed matches
/// whatever case the code happens to use.
#[test]
fn search_ignores_case() {
    let res = index_of(&[("P.r", "select MontantPrime from t")]).search("montantprime", SearchOptions::default());
    assert_eq!(res.hits.len(), 1, "hits = {:?}", res.hits);
}

/// Count is every occurrence; lines is what fits in a row.
#[test]
fn count_is_not_the_number_of_lines_shown() {
    let code = "where statut = 'CLOS'\n".repeat(9);
    let res = index_of(&[("P.r", &code)]).search("statut", SearchOptions { max_lines: 2, ..Default::default() });
    assert_eq!(res.hits.len(), 1);
    assert_eq!(res.hits[0].count, 9, "all 9 occurrences");
    assert_eq!(res.hits[0].lines.len(), 2, "the cap of 2");
}

/// Matched counts everything; hits stops at the cap. A list of sixty with no
/// count would read as « sixty recipes » when there are four hundred.
#[test]
fn matched_counts_past_the_cap() {
    let sources: Vec<(String, &str)> = ["a", "b", "c", "d", "e"].iter().map(|n| (format!("P.{n}"), "from contrats")).collect();
    let sources: Vec<(&str, &str)> = sources.iter().map(|(r, c)| (r.as_str(), *c)).collect();
    let res = index_of(&sources).search("contrats", SearchOptions { max_hits: 2, ..Default::default() });
    assert_eq!(res.hits.len(), 2, "the cap of 2");
    assert_eq!(res.matched, 5, "all 5");
}

/// A generated query can be one line of forty thousand characters. What comes
/// back has to fit a row, and has to still contain what was searched for.
#[test]
fn a_long_line_is_cut_around_the_match() {
    let code = format!("{}NEEDLE{}", "x".repeat(4000), "y".repeat(4000));
    let res = index_of(&[("P.r", &code)]).search("needle", SearchOptions::default());
    let line = &res.hits[0].lines[0];
    let whole = format!("{}{}{}", line.before, line.matched, line.after);
    assert!(whole.len() <= MAX_LINE_TEXT + 8, "line is {} characters, want it cut to about {MAX_LINE_TEXT}", whole.len());
    assert_eq!(line.matched, "NEEDLE", "the cut lost the match");
}

/// A search over nine hundred recipes out of a thousand is an answer — as long
/// as it says it is nine hundred.
#[test]
fn a_search_carries_how_much_of_the_instance_it_covered() {
    let ix = CodeIndex::new();
    ix.replace("P.a", "from contrats");
    ix.mark_unread("P.b", "recipe illisible");
    let res = ix.search("contrats", SearchOptions::default());
    assert!(!res.progress.done, "an index still filling must not report itself as whole");
    assert!(res.lost.len() == 1 && res.lost[0].r#ref == "P.b", "lost = {:?}, want the unread recipe named on every search", res.lost);
}

/// A DSS whose every recipe is a SQL one reading contrats.
async fn recipes_client() -> Client {
    client(Arc::new(|_, path, _| {
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        body(&format!(r#"{{"recipe":{{"type":"sql_query"}},"payload":"-- {name}\nselect * from contrats"}}"#))
    }))
    .await
}

fn code_refs(n: usize) -> Vec<CodeRef> {
    (0..n)
        .map(|i| {
            let name = format!("compute_{i:03}");
            CodeRef { r#ref: format!("P.{name}"), project: "P".into(), name, r#type: "sql_query".into() }
        })
        .collect()
}

/// The index is searched while it is being filled — that is the whole design:
/// a reader takes the lock the fill writes under, throughout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn searching_while_the_index_fills() {
    let c = recipes_client().await;
    let refs = code_refs(200);
    let ix = Arc::new(CodeIndex::new());
    let filler = ix.clone();
    let fill = tokio::spawn(async move { filler.fill(&c, code_refs(200)).await });

    // Search throughout, including before the first answer and after the last.
    let opts = SearchOptions { max_hits: 500, ..Default::default() };
    while !fill.is_finished() {
        let res = ix.search("contrats", opts);
        assert!(res.matched <= refs.len(), "matched = {}, more than the {} recipes there are", res.matched, refs.len());
        assert!(res.progress.read <= res.progress.total, "progress = {:?}: read more than there is to read", res.progress);
        tokio::task::yield_now().await;
    }
    fill.await.unwrap();

    let res = ix.search("contrats", opts);
    assert!(res.progress.done, "the index reports itself unfinished after fill returned");
    assert_eq!(res.matched, refs.len(), "all of them once the fill is done");
    assert!(res.lost.is_empty(), "lost = {:?}, want none: every read succeeded", res.lost);
}

/// A fill dropped before its end — its budget run out, or a fresh index asked
/// for — stops, and says it is done rather than leaving a search waiting for
/// recipes that will never arrive.
#[tokio::test]
async fn a_cancelled_fill_still_settles() {
    let c = recipes_client().await;
    let ix = CodeIndex::new();
    let cut = tokio::time::timeout(Duration::ZERO, ix.fill(&c, code_refs(500))).await;
    assert!(cut.is_err(), "the fill should not have had time to finish");
    let p = ix.progress();
    assert!(p.done, "progress = {p:?}, want done: nothing more is coming");
}

/// The offset used to be taken on a lowercased copy of the line and then used
/// to slice the original. Both of these moved it: a leading tab, because the
/// line is normalised before it is cut, and a rune that grows when lowered.
#[test]
fn the_match_is_found_in_the_line_it_is_cut_from() {
    for (name, code, query, want, before) in [
        ("ligne indentée", "\tselect foo from bar", "foo", "foo", "select "),
        ("deux tabulations", "\t\twhere statut = 'CLOS'", "statut", "statut", "where "),
        ("casse mélangée", "select MontantPrime from t", "montantprime", "MontantPrime", "select "),
        ("rune qui grandit en minuscule", "select İX orders here", "orders", "orders", "select İX "),
    ] {
        let res = index_of(&[("P.r", code)]).search(query, SearchOptions::default());
        assert!(res.hits.len() == 1 && res.hits[0].lines.len() == 1, "{name}: hits = {:?}, want one line", res.hits);
        let line = &res.hits[0].lines[0];
        assert_eq!(line.matched, want, "{name}: match");
        assert_eq!(line.before, before, "{name}: before");
    }
}

/// A real flow graph does not type its nodes: the code recipes are read off
/// the recipe listing, which carries the type — one request less per project.
#[tokio::test]
async fn the_code_refs_come_from_the_recipe_listing() {
    let c = client(Arc::new(|_, path, _| {
        if path.ends_with("/projects/") {
            body(r#"[{"projectKey":"A"},{"projectKey":"B"}]"#)
        } else if path.contains("/A/recipes/") {
            body(r#"[{"name":"compute_x","type":"sql_query"},{"name":"join_y","type":"join"},{"name":"score_z","type":"python"}]"#)
        } else {
            (StatusCode::FORBIDDEN, r#"{"message":"no"}"#).into_response()
        }
    }))
    .await;
    let (refs, lost) = c.instance_code_refs(0).await.unwrap();
    // The visual ones are left out: their payload is a blob of settings.
    assert_eq!(refs.len(), 2, "refs = {refs:?}, want the two code recipes");
    assert!(refs[0].r#ref == "A.compute_x" && refs[0].project == "A" && refs[0].name == "compute_x", "ref = {:?}", refs[0]);
    // A project refused is named, not skipped: it is a hole in every search
    // that follows.
    assert!(lost.len() == 1 && lost[0].r#ref == "B" && lost[0].reason.contains("droit"), "lost = {lost:?}, want B named with why");
}

// The Rust's own cases before the port.

#[test]
fn a_match_is_cut_around_and_never_cut_itself() {
    assert_eq!(cut_around("\t\tSELECT x FROM Clients_old", "clients_old"), ("SELECT x FROM ".into(), "Clients_old".into(), "".into()));
    let long = format!("{}é TARGET {}", "a".repeat(400), "b".repeat(400));
    let (b, m, a) = cut_around(&long, "target");
    assert_eq!(m, "TARGET");
    assert!(b.starts_with('…') && a.ends_with('…'));
    assert_eq!(index_fold("xİy", "i̇y"), Some((1, 4)));
}

#[test]
fn the_index_searches_what_it_holds_in_order() {
    let ix = CodeIndex::new();
    ix.replace("P.b", "select old_table\nfrom old_table");
    ix.replace("P.a", "OLD_TABLE");
    let r = ix.search("old_table", SearchOptions::default());
    assert_eq!(r.hits.iter().map(|h| (h.r#ref.as_str(), h.count)).collect::<Vec<_>>(), vec![("P.a", 1), ("P.b", 2)]);
    assert_eq!(r.hits[1].lines[1].n, 2);
}
