//! history_test.go, ported: a commit's patch read, an old version put back,
//! and an object followed through its renames.

use std::collections::HashMap;
use std::sync::Arc;

use super::*;
use crate::config::{Instance, Role};
use crate::dss::Options;
use crate::dss::fake::{body, fake_dss_q};

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// What a DSS 12.6.6 design node answers for the patch of one commit, trimmed.
const REAL_PATCH: &str = r#"{
  "addedLines": 1, "changedFiles": 2, "removedLines": 1,
  "commitFrom": {"author": "u04217", "commit": "e2c7522e", "message": "Saved recipe: P.compute_x",
                 "timestamp": "2026-10-01T07:30:06.000Z",
                 "tags": [{"name": "dss-bundle-P-gds_20261001_01", "timestamp": "2026-10-01T07:32:23.000Z"}]},
  "entries": [
    {"changeType": "MODIFY", "newPath": "recipes/compute_x.json", "oldPath": "recipes/compute_x.json",
     "fileChange": {"addedLines": 1, "removedLines": 1, "patch": [
       "@@ -4,7 +4,7 @@",
       "   \"optionalDependencies\": false,",
       "   \"params\": {",
       "     \"envSelection\": {",
       "-      \"envMode\": \"EXPLICIT_ENV\",",
       "+      \"envMode\": \"INHERIT\",",
       "       \"envName\": \"Python-3_7-pd135\"",
       "     },",
       "     \"containerSelection\": {"]}},
    {"changeType": "MODIFY", "newPath": "datasets/other.json", "oldPath": "datasets/other.json",
     "fileChange": {"addedLines": 0, "removedLines": 0, "patch": []}}
  ]
}"#;

#[test]
fn a_real_patch_is_read_into_numbered_lines() {
    let p = read_git_patch("P", &serde_json::from_str(REAL_PATCH).unwrap()).unwrap();
    let from = p.from.as_ref().expect("from");
    assert!(from.bundles.len() == 1 && from.bundles[0].id == "gds_20261001_01", "from = {from:?}");
    let (kept, others) = p.only_files(&strings(&["recipes/compute_x.json", "recipes/compute_x.py"]));
    assert!(kept.len() == 1 && others == 1, "kept={} others={others}", kept.len());
    let lines = &kept[0].lines;
    assert!(lines[0].kind == "@" && lines[0].text == "… 3 lignes identiques", "first = {:?}", lines[0]);
    let minus = lines.iter().rfind(|l| l.kind == "-").unwrap();
    let plus = lines.iter().rfind(|l| l.kind == "+").unwrap();
    assert!(minus.there == 7 && minus.here == 0 && plus.here == 7 && plus.there == 0, "minus={minus:?} plus={plus:?}");
}

#[test]
fn a_recipe_is_followed_through_its_settings_and_its_code() {
    let (files, note) = object_files("recipe", "compute_x", "python");
    assert!(files.len() == 2 && files[1] == "recipes/compute_x.py" && note.is_empty(), "files={files:?} note={note:?}");
    let (files, note) = object_files("recipe", "compute_x", "some_plugin_sql");
    assert!(files.len() == 1 && !note.is_empty(), "an unknown code type is said, not guessed: files={files:?} note={note:?}");
    assert_eq!(object_files("dataset", "d", "").0[0], "datasets/d.json");
}

/// The Go said « recipe renommée »: the interface says script since 2026-12-09.
#[test]
fn the_messages_dss_writes_are_said_in_words() {
    for (msg, want) in [
        ("Saved recipe: P.compute_x", "enregistrement"),
        ("Created dataset P.t", "création"),
        (r#"Updated dataset "P.t" schema"#, "schéma mis à jour"),
        ("Renamed dataset P.sf_t to P.t", "dataset renommé : sf_t → t"),
        ("Renamed recipe compute_sf_t to compute_t", "script renommé : compute_sf_t → compute_t"),
        ("Updated recipe P.compute_t", "mise à jour par DSS"),
        ("Reverted project P to 807b7cedbda777882e8965cff", "projet restauré à 807b7ced"),
        ("Merge de la branche release/v1.1.1 (à la main)", "Merge de la branche release/v1.1.1 (à la main)"),
    ] {
        assert_eq!(summary(msg), want, "summary({msg:?})");
    }
    assert_eq!(parse_time("2024-01-02T03:04:05.006+0100"), 1704161045006);
}

#[tokio::test]
async fn the_history_follows_a_rename() {
    let logs: HashMap<&str, &str> = HashMap::from([
        ("datasets/t.json", r#"{"entries":[{"commit":"c3","author":"a","message":"Renamed dataset P.old_t to P.t","timestamp":"2026-03-01T10:00:00.000Z"}]}"#),
        (
            "datasets/old_t.json",
            r#"{"entries":[{"commit":"c3","author":"a","message":"Renamed dataset P.old_t to P.t","timestamp":"2026-03-01T10:00:00.000Z"},
                          {"commit":"c1","author":"a","message":"Created dataset P.old_t","timestamp":"2026-01-01T10:00:00.000Z"}]}"#,
        ),
    ]);
    let url = fake_dss_q(Arc::new(move |_, _, q, _| {
        body(q.get("path").and_then(|p| logs.get(p.as_str())).copied().unwrap_or(r#"{"entries":[]}"#))
    }))
    .await;
    let c = Client::new(Instance { name: "t".into(), url, role: Role::design(), api_key: "k".into(), ..Default::default() }, Options::default())
        .unwrap();
    let (commits, files, _) = c.follow_renames("P", "dataset", "t", "", strings(&["datasets/t.json"]), 30).await.unwrap();
    assert!(commits.len() == 2 && commits[1].summary == "création" && files.len() == 2, "commits={commits:?} files={files:?}");
}

/// An old version is the current file with the patch undone, to the byte: the
/// lines nobody touched, the ones a patch folds away, and the end of the file
/// with or without its newline.
#[test]
fn an_old_version_is_the_current_file_with_the_patch_undone() {
    for (name, before, after) in [
        ("middle", "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n", "a\nb\nC\nd\ne\nf\ng\nh\ni\nj\n"),
        ("two hunks", "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n", "1\n2\nx\n4\n5\n6\n7\n8\n9\n10\n11\n12\ny\n14\n"),
        ("added at the end", "a\nb\n", "a\nb\nc\n"),
        ("removed at the end", "a\nb\nc\n", "a\nb\n"),
        ("newline lost", "a\nb\n", "a\nb"),
        ("newline gained", "a\nb", "a\nb\n"),
        ("last line changed, no newline", "a\nb", "a\nB"),
        ("from nothing", "", "a\nb\n"),
        ("to nothing", "a\nb\n", ""),
        ("everything", "a\nb\n", "x\ny\nz\n"),
    ] {
        let f = FilePatch { change_type: "MODIFY".into(), lines: read_patch(&golden_patch(before, after)), ..Default::default() };
        match reverse_file(after, &f) {
            Ok(got) => assert_eq!(got, before, "{name}"),
            Err(e) => panic!("{name} : {e}"),
        }
    }
}

/// git's unified diff, with one line of context so that the folded runs are
/// exercised, from a plain longest common subsequence.
fn golden_patch(before: &str, after: &str) -> Vec<String> {
    fn split(s: &str) -> (Vec<&str>, bool) {
        if s.is_empty() {
            return (vec![], true);
        }
        (s.strip_suffix('\n').unwrap_or(s).split('\n').collect(), s.ends_with('\n'))
    }
    let (a, a_eol) = split(before);
    let (b, b_eol) = split(after);
    let mut lcs = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    // kind, text, zero-based position in each file
    let mut ops: Vec<(char, &str, usize, usize)> = vec![];
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            ops.push((' ', a[i], i, j));
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || lcs[i][j + 1] >= lcs[i + 1][j]) {
            ops.push(('+', b[j], i, j));
            j += 1;
        } else {
            ops.push(('-', a[i], i, j));
            i += 1;
        }
    }
    // A line the two files share but one ends without a newline is a change.
    if !a.is_empty() && !b.is_empty() && a_eol != b_eol && ops.last().unwrap().0 == ' ' {
        let (_, text, x, y) = ops.pop().unwrap();
        ops.extend([('-', text, x, y), ('+', text, x, y)]);
    }
    let last_old = ops.iter().rposition(|o| o.0 != '+');
    let last_new = ops.iter().rposition(|o| o.0 != '-');
    const CONTEXT: usize = 1;
    let mut keep = vec![false; ops.len()];
    for (k, o) in ops.iter().enumerate() {
        if o.0 != ' ' {
            keep[k.saturating_sub(CONTEXT)..(k + CONTEXT + 1).min(ops.len())].fill(true);
        }
    }
    let mut out = vec![];
    let mut k = 0;
    while k < ops.len() {
        if !keep[k] {
            k += 1;
            continue;
        }
        let end = k + keep[k..].iter().take_while(|&&x| x).count();
        let run = &ops[k..end];
        let old: Vec<_> = run.iter().filter(|o| o.0 != '+').collect();
        let new: Vec<_> = run.iter().filter(|o| o.0 != '-').collect();
        // An empty side starts one before, as git writes it: "-0,0" from nothing.
        let old_start = old.first().map_or(ops[k].2 as i64 - 1, |o| o.2 as i64);
        let new_start = new.first().map_or(ops[k].3 as i64 - 1, |o| o.3 as i64);
        out.push(format!("@@ -{},{} +{},{} @@", old_start + 1, old.len(), new_start + 1, new.len()));
        for (n, o) in run.iter().enumerate() {
            out.push(format!("{}{}", o.0, o.1));
            let at = Some(k + n);
            let ends_old = o.0 != '+' && at == last_old && !a_eol;
            let ends_new = o.0 != '-' && at == last_new && !b_eol;
            if ends_old || ends_new {
                out.push(r"\ No newline at end of file".into());
            }
        }
        k = end;
    }
    out
}

/// A file that is not the one the patch was made on is refused, not read off at
/// the wrong place.
#[test]
fn an_old_version_is_not_read_off_a_file_that_has_drifted() {
    let lines = read_patch(&strings(&["@@ -1,3 +1,3 @@", " a", "-b", "+B", " c"]));
    let f = FilePatch { change_type: "MODIFY".into(), lines, ..Default::default() };
    if let Err(e) = reverse_file("a\nB\nc\n", &f) {
        panic!("le fichier du patch est refusé : {e}");
    }
    for (name, drifted) in [("line changed", "a\nZ\nc\n"), ("line shifted", "x\na\nB\nc\n"), ("too short", "a\n")] {
        if let Ok(got) = reverse_file(drifted, &f) {
            panic!("{name} : accepté, donne {got:?}");
        }
    }
    let added = FilePatch { change_type: "ADD".into(), ..Default::default() };
    assert!(reverse_file("a\n", &added).is_err(), "un fichier ajouté depuis n'a pas de version antérieure");
}

/// The Rust's own case before the port: a fold of one line, and a last line
/// without its newline put back.
#[test]
fn a_patch_reads_back_and_undoes() {
    let lines = read_patch(&strings(&["@@ -2,3 +2,3 @@", " b", "-c", "+C", " d", "\\ No newline at end of file"]));
    assert_eq!(lines[0].kind, "@");
    assert_eq!(lines[0].text, "… 1 ligne identique");
    let f = FilePatch { change_type: "MODIFY".into(), lines, ..Default::default() };
    assert_eq!(reverse_file("a\nb\nC\nd", &f).unwrap(), "a\nb\nc\nd");
    assert!(reverse_file("a\nb\nX\nd", &f).is_err());
}
