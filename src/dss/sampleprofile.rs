//! What the rows read say about each column, and the orders they can be shown
//! in.
//!
//! Both are about the rows on screen and nothing else. A hundred rows of a
//! million-row table have a shape — a column that is always empty, one whose
//! values are all different, the range a number moves in — worth seeing at a
//! glance, as long as it is never read as the table's. The panel says « of N
//! rows read » next to every figure; this only counts.
//!
//! The orders are computed here rather than while drawing because sorting is
//! where a table quietly lies: "10" before "9", an empty cell first, a number
//! that is not one in the middle. Each column gets its two orders, decided
//! once, and the panel only rearranges rows by index.

use std::collections::HashMap;

use serde::Serialize;

use super::data::CELL_LIMIT;
use super::rowfilter::parse_float;

/// How many bars a numeric column's distribution is drawn with.
const HISTOGRAM_BINS: usize = 12;

/// How many of the most frequent values a column reports.
const TOP_VALUES: usize = 3;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One value and how many hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ValueCount {
    pub value: String,
    pub count: usize,
}

/// One column, as the rows read show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColumnProfile {
    pub empty: usize,
    pub distinct: usize,
    /// Every non-empty value is different: an identifier, probably — a
    /// statement about these rows only.
    #[serde(skip_serializing_if = "is_false")]
    pub unique: bool,
    /// The most frequent values, when some value occurs twice. A value too long
    /// to be shown whole is left out: clicking it would filter on something
    /// other than what is on screen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<ValueCount>,
    /// A numeric column's readable values; `unreadable` counts the non-empty
    /// cells that are not numbers — a schema that says double over text.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub min: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub max: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bins: Vec<usize>,
    #[serde(skip_serializing_if = "is_zero")]
    pub unreadable: usize,
}

/// The two ways a column sorts the rows: indices into the rows. Empty cells
/// come last both ways — they are not small, and a descending sort that opened
/// on a screen of blanks would hide the values asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ColumnOrder {
    pub asc: Vec<usize>,
    pub desc: Vec<usize>,
}

pub fn at(row: &[String], j: usize) -> &str {
    row.get(j).map(String::as_str).unwrap_or("")
}

/// Reads one column of the rows, before any value is cut.
pub fn profile_column(rows: &[Vec<String>], j: usize, numeric: bool) -> (ColumnProfile, ColumnOrder) {
    let mut p = ColumnProfile::default();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut nums = Vec::new();
    let (mut min_v, mut max_v) = ("", "");
    let (mut min_n, mut max_n) = (0.0f64, 0.0f64);
    let mut parsed = vec![None; rows.len()];
    let mut present = Vec::with_capacity(rows.len());
    let mut empties = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let v = at(row, j);
        if v.is_empty() {
            p.empty += 1;
            empties.push(i);
            continue;
        }
        present.push(i);
        *counts.entry(v).or_default() += 1;
        if !numeric {
            continue;
        }
        match parse_float(v.trim()).filter(|n| n.is_finite()) {
            None => p.unreadable += 1,
            Some(n) => {
                parsed[i] = Some(n);
                // Kept as text as well, so the bounds are shown as the data
                // writes them.
                if nums.is_empty() || n < min_n {
                    min_n = n;
                    min_v = v;
                }
                if nums.is_empty() || n > max_n {
                    max_n = n;
                    max_v = v;
                }
                nums.push(n);
            }
        }
    }
    p.distinct = counts.len();
    p.unique = present.len() > 1 && p.distinct == present.len();

    let mut top: Vec<ValueCount> = counts
        .iter()
        .filter(|(v, n)| **n > 1 && v.len() <= CELL_LIMIT)
        .map(|(v, n)| ValueCount { value: v.to_string(), count: *n })
        .collect();
    top.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
    top.truncate(TOP_VALUES);
    p.top = top;

    if !nums.is_empty() {
        p.min = min_v.into();
        p.max = max_v.into();
        p.bins = histogram(&nums);
    }

    // Numbers in their order; then what a numeric column holds that is not a
    // number, as text and always after them, like the empty cells after
    // everything — neither is a value at either end of the range.
    let text_cmp = |a: usize, b: usize| {
        let (va, vb) = (at(&rows[a], j), at(&rows[b], j));
        va.to_lowercase().cmp(&vb.to_lowercase()).then_with(|| va.cmp(vb))
    };
    let (mut values, mut others): (Vec<usize>, Vec<usize>) =
        present.iter().partition(|&&i| !numeric || parsed[i].is_some());
    values.sort_by(|&a, &b| {
        if numeric {
            let (x, y) = (parsed[a].unwrap(), parsed[b].unwrap());
            if x != y {
                return x.partial_cmp(&y).unwrap();
            }
        }
        text_cmp(a, b)
    });
    others.sort_by(|&a, &b| text_cmp(a, b));
    let mut desc: Vec<usize> = values.iter().rev().copied().collect();
    let mut asc = values;
    asc.extend(&others);
    asc.extend(&empties);
    desc.extend(&others);
    desc.extend(&empties);
    (p, ColumnOrder { asc, desc })
}

fn histogram(nums: &[f64]) -> Vec<usize> {
    let lo = nums.iter().copied().fold(nums[0], f64::min);
    let hi = nums.iter().copied().fold(nums[0], f64::max);
    let mut bins = vec![0; HISTOGRAM_BINS];
    if hi == lo {
        // One value: one bar, in the middle, rather than a bar at the left edge
        // that would read as "everything is small".
        bins[HISTOGRAM_BINS / 2] = nums.len();
        return bins;
    }
    for &n in nums {
        let k = (((n - lo) / (hi - lo)) * HISTOGRAM_BINS as f64) as usize;
        bins[k.min(HISTOGRAM_BINS - 1)] += 1;
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(vals: &[&str]) -> Vec<Vec<String>> {
        vals.iter().map(|v| vec![v.to_string()]).collect()
    }

    #[test]
    fn numbers_sort_as_numbers_and_blanks_go_last() {
        let r = rows(&["10", "9", "", "abc", "9"]);
        let (p, o) = profile_column(&r, 0, true);
        assert_eq!(o.asc, vec![1, 4, 0, 3, 2]);
        assert_eq!(o.desc, vec![0, 4, 1, 3, 2]);
        assert_eq!((p.empty, p.distinct, p.unreadable), (1, 3, 1));
        assert_eq!((p.min.as_str(), p.max.as_str()), ("9", "10"));
        assert_eq!(p.top, vec![ValueCount { value: "9".into(), count: 2 }]);
        assert_eq!(p.bins.iter().sum::<usize>(), 3);
    }
}
