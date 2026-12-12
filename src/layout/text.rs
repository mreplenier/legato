//! How wide a card's label is, so that the card can be made to fit it.
//!
//! A card used to be one width whatever it held, and the renderer cut the name
//! to what was left — the one defect zooming cannot fix, since the card and the
//! text scale together. The table below is **measured, not guessed** (Inter
//! at the card's own size), so that the layout knows a card's width before
//! anything is drawn.

use crate::model::Node;

/// The width of one character of the label font, in flow units, measured at
/// `500 12px Inter` (Inter 4.1, the face embedded in src/app/fonts).
fn advance(c: char) -> Option<f64> {
    Some(match c {
        'a' => 6.814, 'b' => 7.418, 'c' => 6.926, 'd' => 7.418, 'e' => 7.049, 'f' => 4.553,
        'g' => 7.436, 'h' => 7.219, 'i' => 3.023, 'j' => 3.023, 'k' => 6.709, 'l' => 3.023,
        'm' => 10.658, 'n' => 7.219, 'o' => 7.248, 'p' => 7.418, 'q' => 7.418, 'r' => 4.641,
        's' => 6.463, 't' => 4.084, 'u' => 7.219, 'v' => 6.896, 'w' => 9.949, 'x' => 6.686,
        'y' => 6.902, 'z' => 6.709,
        'A' => 8.508, 'B' => 7.881, 'C' => 8.801, 'D' => 8.660, 'E' => 7.236, 'F' => 7.072,
        'G' => 8.971, 'H' => 8.936, 'I' => 3.270, 'J' => 6.902, 'K' => 8.250, 'L' => 6.785,
        'M' => 10.951, 'N' => 9.076, 'O' => 9.199, 'P' => 7.699, 'Q' => 9.223, 'R' => 7.775,
        'S' => 7.752, 'T' => 7.834, 'U' => 8.883, 'V' => 8.508, 'W' => 12.035, 'X' => 8.408,
        'Y' => 8.355, 'Z' => 7.688,
        '0' => 7.746, '1' => 4.980, '2' => 7.395, '3' => 7.523, '4' => 7.875, '5' => 7.236,
        '6' => 7.559, '7' => 6.855, '8' => 7.553, '9' => 7.559,
        '_' => 5.555, '-' => 5.549, '.' => 3.639, ' ' => 3.199, '/' => 4.436,
        _ => return None,
    })
}

/// What a character outside the table costs, taken high on purpose: a card a
/// few units too wide costs nothing, one too narrow brings the ellipsis back.
const UNKNOWN_ADVANCE: f64 = 9.0;

fn text_width(s: &str) -> f64 {
    s.chars().fold(0.0, |w, c| w + advance(c).unwrap_or(UNKNOWN_ADVANCE))
}

/// How much room a name needs, at `scale` times the table (the goldens record
/// other scales). A scale of zero or less is the table as it is.
pub fn label_width(s: &str, scale: f64) -> f64 {
    text_width(s) * if scale <= 0.0 { 1.0 } else { scale }
}

/// The sizes names (in the mono) and operations are written at.
pub const LABEL_FONT: f64 = 12.0;
pub const RECIPE_FONT: f64 = 12.0;
/// What a recipe's pill keeps around its operation: insets, the dot and its gap.
pub const RECIPE_PAD: f64 = 40.0;

/// How wide a name is in the mono: every glyph advances 0.6 em in JetBrains
/// Mono and within a few percent of it in the fallbacks — rounded up.
pub fn mono_width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.61
}

/// The operations as DSS's own interface names them, for the types whose
/// identifier says it differently.
fn recipe_name(t: &str) -> Option<&'static str> {
    Some(match t {
        "sql" => "SQL",
        "sql_script" => "SQL script",
        "sparksql" => "Spark SQL",
        "hive" => "Hive",
        "impala" => "Impala",
        "python" => "Python",
        "pyspark" => "PySpark",
        "spark_scala" => "Spark Scala",
        "r" => "R",
        "sparkr" => "SparkR",
        "shell" => "Shell",
        "shaker" => "Prepare",
        "grouping" => "Group",
        "vstack" => "Stack",
        "topn" => "Top N",
        "sampling" => "Sample",
        "fuzzyjoin" => "Fuzzy join",
        "geojoin" => "Geo join",
        "prediction_scoring" | "clustering_scoring" => "Score",
        "evaluation" | "standalone_evaluation" => "Evaluate",
        "generate_features" => "Generate features",
        "merge_folder" => "Merge folder",
        "csync" => "Sync",
        _ => return None,
    })
}

/// What a recipe's pill says: its operation, spelt the way you would say it,
/// or its name when the instance did not say. recipeLabel in flow.js is the
/// same rule and the same table.
pub fn recipe_label(n: &Node) -> String {
    if n.sub_type.is_empty() {
        return if n.name.is_empty() { n.id.clone() } else { n.name.clone() };
    }
    let t = n.sub_type.strip_suffix("_query").unwrap_or(&n.sub_type);
    if let Some(name) = recipe_name(t) {
        return name.into();
    }
    let t = t.replace('_', " ");
    let mut c = t.chars();
    match c.next() {
        None => n.sub_type.clone(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}
