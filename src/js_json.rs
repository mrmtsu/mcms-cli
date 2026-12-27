//! The TypeScript CLI used JSON.stringify for generated files and uniqueness
//! checks, and locale-sorted object keys only for managed record hashes.
use crate::locale_cmp;
use serde_json::Value;
use std::io::{self, Write};

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Pretty,
    Compact,
    Canonical,
}

// JSON.stringify enumerates array-index names ahead of ordinary string keys.
pub(crate) fn index_key(name: &str) -> u32 {
    if name.starts_with('+') || name.len() > 1 && name.starts_with('0') {
        return u32::MAX;
    }
    name.parse().unwrap_or(u32::MAX)
}

fn newline(out: &mut impl Write, depth: usize, format: Format) -> io::Result<()> {
    if format == Format::Pretty {
        out.write_all(b"\n")?;
        for _ in 0..depth {
            out.write_all(b"  ")?;
        }
    }
    Ok(())
}

fn render(out: &mut impl Write, value: &Value, depth: usize, format: Format) -> io::Result<()> {
    match value {
        Value::Object(map) => {
            out.write_all(b"{")?;
            let mut entries: Vec<_> = map.iter().collect();
            if format == Format::Canonical {
                entries.sort_by(|(a, _), (b, _)| locale_cmp(a, b));
            } else {
                entries.sort_by_key(|(key, _)| index_key(key));
            }
            for (i, (key, child)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.write_all(b",")?;
                }
                newline(out, depth + 1, format)?;
                serde_json::to_writer(&mut *out, key)?;
                out.write_all(if format == Format::Pretty {
                    b": "
                } else {
                    b":"
                })?;
                render(out, child, depth + 1, format)?;
            }
            if !map.is_empty() {
                newline(out, depth, format)?;
            }
            out.write_all(b"}")?;
        }
        Value::Array(values) => {
            out.write_all(b"[")?;
            for (i, child) in values.iter().enumerate() {
                if i > 0 {
                    out.write_all(b",")?;
                }
                newline(out, depth + 1, format)?;
                render(out, child, depth + 1, format)?;
            }
            if !values.is_empty() {
                newline(out, depth, format)?;
            }
            out.write_all(b"]")?;
        }
        Value::Number(n) => {
            out.write_all(ryu_js::Buffer::new().format(n.as_f64().unwrap()).as_bytes())?;
        }
        _ => serde_json::to_writer(out, value)?,
    }
    Ok(())
}

pub(crate) fn write_pretty(out: &mut impl Write, value: &Value) -> io::Result<()> {
    render(out, value, 0, Format::Pretty)
}

fn stringify(value: &Value, format: Format) -> String {
    let mut bytes = Vec::new();
    render(&mut bytes, value, 0, format).expect("writing JSON to memory");
    String::from_utf8(bytes).expect("JSON is UTF-8")
}

pub(crate) fn compact_json(value: &Value) -> String {
    stringify(value, Format::Compact)
}

pub(super) fn canonical_json(value: &Value) -> String {
    stringify(value, Format::Canonical)
}

pub(crate) fn json_file(value: &Value) -> String {
    let mut text = stringify(value, Format::Pretty);
    text.push('\n');
    text
}

// Both diff commands compare nested values without depending on object key
// order. The live draft diff used Object.is, which distinguishes -0 from 0.
pub(crate) fn same_json(a: &Value, b: &Value, distinguish_signed_zero: bool) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            a == b && (!distinguish_signed_zero || a.is_sign_negative() == b.is_sign_negative())
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, x)| {
                    b.get(key)
                        .is_some_and(|y| same_json(x, y, distinguish_signed_zero))
                })
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| same_json(x, y, distinguish_signed_zero))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn js_numbers_preserve_diff_semantics_and_serialization() {
        let a = json!({"x": [1.0, -0.0], "2": 1e22});
        let b = json!({"2": 1e22, "x": [1, 0]});
        assert!(same_json(&a, &b, false));
        assert!(!same_json(&a, &b, true));
        assert!(!same_json(&json!({"x":null}), &json!({}), false));
        assert_eq!(compact_json(&a), r#"{"2":1e+22,"x":[1,0]}"#);
    }
}
