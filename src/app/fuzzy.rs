//! How well a name answers what was typed, and where. Exact beats a
//! prefix, which beats a match at a word's start, inside a word, a near miss
//! (a typo or two), and last the letters in order with gaps.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tier {
    All,
    Exact,
    Prefix,
    Inside,
    Near,
    Scattered,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Match {
    pub score: f32,
    pub tier: Option<Tier>,
    /// What matched, in characters of the text.
    pub span: Option<(usize, usize)>,
}

pub const NONE: Match = Match { score: 0.0, tier: None, span: None };

/// `match`: `q` is lower case already.
pub fn matches(text: &str, q: &str) -> Match {
    if q.is_empty() {
        return Match { score: 1.0, tier: Some(Tier::All), span: None };
    }
    let hay: Vec<char> = text.to_lowercase().chars().collect();
    let q: Vec<char> = q.chars().collect();
    let len = hay.len() as f32;
    if hay == q {
        return Match { score: 1000.0, tier: Some(Tier::Exact), span: Some((0, hay.len())) };
    }
    if let Some(at) = find(&hay, &q) {
        if at == 0 {
            return Match { score: 700.0 - len, tier: Some(Tier::Prefix), span: Some((0, q.len())) };
        }
        let boundary = matches!(hay[at - 1], ' ' | '_' | '.' | '-');
        let score = if boundary { 500.0 } else { 300.0 } - len - at as f32;
        return Match { score, tier: Some(Tier::Inside), span: Some((at, at + q.len())) };
    }
    if let Some((edits, at, end)) = approximate(&hay, &q) {
        return Match { score: 220.0 - len - at as f32 - 60.0 * edits as f32, tier: Some(Tier::Near), span: Some((at, end)) };
    }
    scattered(&hay, &q)
}

fn find(hay: &[char], q: &[char]) -> Option<usize> {
    (0..=hay.len().checked_sub(q.len())?).find(|&i| hay[i..i + q.len()] == *q)
}

/// The letters in order, gaps counted.
fn scattered(hay: &[char], q: &[char]) -> Match {
    let (mut i, mut gaps, mut last) = (0, 0, None);
    for (j, c) in hay.iter().enumerate() {
        if i == q.len() {
            break;
        }
        if *c != q[i] {
            continue;
        }
        if last.is_some_and(|l| j != l + 1) {
            gaps += 1;
        }
        last = Some(j);
        i += 1;
    }
    if i < q.len() {
        return NONE;
    }
    Match { score: 120.0 - gaps as f32 - hay.len() as f32 / 10.0, tier: Some(Tier::Scattered), span: None }
}

/// `approximate`: the best substring within one edit for five letters typed,
/// two for ten — insertions, deletions, substitutions and swaps of two
/// neighbours; as (edits, start, end).
fn approximate(hay: &[char], q: &[char]) -> Option<(usize, usize, usize)> {
    let budget = if q.len() >= 10 {
        2
    } else if q.len() >= 5 {
        1
    } else {
        0
    };
    if budget == 0 || hay.len() + budget < q.len() {
        return None;
    }
    if q.iter().filter(|c| !hay.contains(c)).count() > budget {
        return None;
    }
    let n = hay.len();
    let mut prev2: Option<(Vec<usize>, Vec<usize>)> = None;
    let mut prev: (Vec<usize>, Vec<usize>) = ((0..=n).map(|_| 0).collect(), (0..=n).collect());
    for i in 1..=q.len() {
        let mut cost = vec![0; n + 1];
        let mut start = vec![0; n + 1];
        cost[0] = i;
        for j in 1..=n {
            let same = hay[j - 1] == q[i - 1];
            let mut c = prev.0[j - 1] + usize::from(!same);
            let mut s = prev.1[j - 1];
            if prev.0[j] + 1 < c {
                c = prev.0[j] + 1;
                s = prev.1[j];
            }
            if cost[j - 1] + 1 < c {
                c = cost[j - 1] + 1;
                s = start[j - 1];
            }
            if let Some(p2) = &prev2
                && i > 1
                && j > 1
                && hay[j - 1] == q[i - 2]
                && hay[j - 2] == q[i - 1]
                && p2.0[j - 2] + 1 < c
            {
                c = p2.0[j - 2] + 1;
                s = p2.1[j - 2];
            }
            cost[j] = c;
            start[j] = s;
        }
        prev2 = Some(std::mem::replace(&mut prev, (cost, start)));
    }
    let mut best: Option<(usize, usize, usize)> = None;
    for j in 1..=n {
        let edits = prev.0[j];
        if edits > budget {
            continue;
        }
        if best.is_none_or(|b| edits < b.0) {
            best = Some((edits, prev.1[j], j));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answers recorded from the Go client's palette (2026-11-17).
    #[test]
    fn scores_as_fuzzy_js_scores() {
        let cases: [(&str, &str, f32, Option<(usize, usize)>); 16] = [
            ("contrats_enrichis", "contrats_enrichis", 1000.0, Some((0, 17))),
            ("contrats_enrichis", "contrat", 683.0, Some((0, 7))),
            ("contrats_enrichis", "enrich", 474.0, Some((9, 15))),
            ("contrats_enrichis", "rats", 279.0, Some((4, 8))),
            ("contrats_enrichis", "cntrats", 142.0, Some((1, 8))),
            ("contrats_enrichis", "contrst", 143.0, Some((0, 7))),
            ("compute_sinistres_par_client", "sinistres_par_clinet", 124.0, Some((8, 28))),
            ("compute_sinistres_par_client", "cspc", 114.2, None),
            ("Construire cet objet", "cons", 680.0, Some((0, 4))),
            ("Thème clair / sombre", "theme", 140.0, Some((0, 5))),
            ("kpi_agence", "xyz", 0.0, None),
            ("SINISTRES", "sin", 691.0, Some((0, 3))),
            ("ref_tarifs", "tarifs", 486.0, Some((4, 10))),
            ("export_bi", "exprt", 151.0, Some((0, 6))),
            ("portefeuille_tarife", "portefeuile", 141.0, Some((0, 10))),
            ("PATRIMOINE", "", 1.0, None),
        ];
        for (text, q, score, span) in cases {
            let m = matches(text, q);
            assert!((m.score - score).abs() < 1e-3, "{text} / {q}: {m:?}");
            assert_eq!(m.span, span, "{text} / {q}");
        }
    }
}
