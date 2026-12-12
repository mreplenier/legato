//! JSON written the way Go's encoding/json writes it.
//!
//! A few texts are compared, hashed or shown to the person as JSON: a scope of
//! variables being edited, a value pasted into SQL, the token that says a
//! schema has not moved. The Go client wrote them with sorted keys, HTML
//! characters escaped and Go's float format, and the goldens and the tests
//! expect those texts byte for byte. serde_json keeps the keys in the order DSS sent
//! them — which is what a write back to DSS wants — so these texts go through
//! here instead.

use serde_json::Value;

/// Compact, keys sorted at every level.
pub fn to_string(v: &Value) -> String {
    let mut out = String::new();
    write(&mut out, v, None, 0);
    out
}

/// Indented with `indent` per level, keys sorted, as json.MarshalIndent.
pub fn to_string_indent(v: &Value, indent: &str) -> String {
    let mut out = String::new();
    write(&mut out, v, Some(indent), 0);
    out
}

/// Any serialisable value, through `serde_json::Value`.
pub fn marshal<T: serde::Serialize>(v: &T) -> String {
    to_string(&serde_json::to_value(v).unwrap_or(Value::Null))
}

fn newline(out: &mut String, indent: Option<&str>, depth: usize) {
    if let Some(ind) = indent {
        out.push('\n');
        for _ in 0..depth {
            out.push_str(ind);
        }
    }
}

fn write(out: &mut String, v: &Value, indent: Option<&str>, depth: usize) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&number(n)),
        Value::String(s) => quote(out, s),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                write(out, x, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push(']');
        }
        Value::Object(m) => {
            if m.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                quote(out, k);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write(out, &m[k.as_str()], indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push('}');
        }
    }
}

/// A number as Go writes a float64: integers without a fraction, exponents
/// outside [1e-6, 1e21).
pub fn number(n: &serde_json::Number) -> String {
    if n.is_i64() || n.is_u64() {
        return n.to_string();
    }
    float(n.as_f64().unwrap_or(0.0))
}

pub fn float(f: f64) -> String {
    if f.is_finite() && f == f.trunc() && f.abs() < 1e21 {
        return format!("{}", f as i128);
    }
    let a = f.abs();
    if a != 0.0 && !(1e-6..1e21).contains(&a) {
        // Go writes 1e+21 and 1e-7: two exponent digits up, as few as
        // needed down.
        let s = format!("{f:e}");
        let (mant, exp) = s.split_once('e').unwrap();
        return match exp.strip_prefix('-') {
            Some(d) => format!("{mant}e-{d}"),
            None => format!("{mant}e+{exp:0>2}"),
        };
    }
    format!("{f}")
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Go escapes what an HTML page would read as markup, and the two
            // separators JavaScript reads as line ends.
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_as_go_does() {
        let v = json!({"b": [1, 2.5, 1e21, 0.0000001], "a": "<&>", "c": {}});
        assert_eq!(to_string(&v), r#"{"a":"\u003c\u0026\u003e","b":[1,2.5,1e+21,1e-7],"c":{}}"#);
        assert_eq!(to_string_indent(&json!({"x": [1], "a": null}), "  "), "{\n  \"a\": null,\n  \"x\": [\n    1\n  ]\n}");
        assert_eq!(float(12.0), "12");
    }
}
