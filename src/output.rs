use crate::{Ctx, Error, Output};
use indexmap::IndexSet;
use serde_json::{Value, json};

pub fn success(ctx: &Ctx, out: &Output) {
    let v = &out.data;
    if ctx.path == "completion endpoints" {
        if let Some(s) = v.as_str() {
            print!("{s}")
        }
    } else if ctx.json {
        println!(
            "{}",
            json!({"ok":true,"data":v,"meta":{"requestId":out.request_id,"version":"0.x"}})
        );
    } else if let Some(s) = v.as_str() {
        println!("{s}")
    } else if ctx.has("plain") || ctx.has("table") {
        println!("{}", render(v, &ctx.select, ctx.has("table")))
    } else {
        println!("{}", inspect(v, 0, !ctx.has("no-color")))
    }
}
pub fn failure(ctx: &Ctx, error: Error) -> i32 {
    if ctx.json {
        eprintln!(
            "{}",
            json!({"ok":false,"error":error.to_json(ctx.verbose),"meta":{"requestId":null,"version":"0.x"}})
        );
    } else {
        eprintln!("[{}] {}", error.code, error.message);
        if ctx.verbose
            && let Some(d) = error.details
        {
            eprintln!("{}", inspect(&d, 0, !ctx.has("no-color")))
        }
    }
    error.exit_code
}
fn scalar(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
fn len(s: &str) -> usize {
    s.encode_utf16().count()
}
fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .filter(|s| !s.is_empty())
        .try_fold(v, |v, k| v.get(k))
}
fn render(data: &Value, fields: &[String], table: bool) -> String {
    let rows = data
        .as_array()
        .or_else(|| data["contents"].as_array())
        .map_or(std::slice::from_ref(data), Vec::as_slice);
    if rows.is_empty() {
        return if table { "(no rows)" } else { "(empty)" }.into();
    }
    let mut columns: IndexSet<String> = fields.iter().cloned().collect();
    let mut plain = vec![];
    let items: Vec<_> = rows
        .iter()
        .map(|row| {
            if !table && !row.is_object() {
                plain.push(scalar(row));
                return json!({});
            }
            let mut v = if row.is_object() {
                row.clone()
            } else {
                json!({"value":row})
            };
            if !fields.is_empty() {
                v = fields
                    .iter()
                    .map(|k| (k.clone(), lookup(&v, k).cloned().unwrap_or(json!(""))))
                    .collect();
            }
            let map = v.as_object().unwrap();
            columns.extend(map.keys().cloned());
            if !table {
                let text = map
                    .iter()
                    .map(|(k, v)| format!("{k}={}", scalar(v)))
                    .collect::<Vec<_>>()
                    .join("\t");
                plain.push(if text.is_empty() { "{}".into() } else { text });
            }
            v
        })
        .collect();
    if !table {
        return plain.join("\n");
    }
    if columns.is_empty() {
        return "(no columns)".into();
    }
    let mut lines = vec![columns.iter().cloned().collect::<Vec<_>>()];
    for row in items {
        lines.push(
            columns
                .iter()
                .map(|k| row.get(k).map(scalar).unwrap_or_default())
                .collect(),
        )
    }
    let widths: Vec<_> = (0..columns.len())
        .map(|i| lines.iter().map(|line| len(&line[i])).max().unwrap())
        .collect();
    let mut text = lines
        .into_iter()
        .map(|line| {
            line.into_iter()
                .zip(&widths)
                .map(|(v, w)| format!("{v}{}", " ".repeat(w - len(&v))))
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>();
    text.insert(
        1,
        widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("-+-"),
    );
    text.join("\n")
}
fn quote(s: &str) -> String {
    let q = if !s.contains('\'') {
        '\''
    } else if !s.contains('"') {
        '"'
    } else if !s.contains('`') && !s.contains("${") {
        '`'
    } else {
        '\''
    };
    let s = s
        .replace('\\', "\\\\")
        .replace(q, &format!("\\{q}"))
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("{q}{s}{q}")
}
fn inspect(v: &Value, depth: usize, color: bool) -> String {
    let style = |s: String, c: u8| {
        if color {
            format!("\x1b[{c}m{s}\x1b[{}m", if c == 1 { 22 } else { 39 })
        } else {
            s
        }
    };
    let (l, r) = match v {
        Value::String(s) => return style(quote(s), 32),
        Value::Null => return style("null".into(), 1),
        Value::Number(_) | Value::Bool(_) => return style(scalar(v), 33),
        Value::Object(_) => ("{", "}"),
        Value::Array(_) => ("[", "]"),
    };
    if depth > 6 {
        return style(
            if v.is_object() { "[Object]" } else { "[Array]" }.into(),
            36,
        );
    }
    let mut parts = vec![];
    if let Some(a) = v.as_array() {
        parts.extend(a.iter().take(100).map(|x| inspect(x, depth + 1, color)));
        if a.len() > 100 {
            parts.push(format!("... {} more items", a.len() - 100))
        }
    }
    if let Some(obj) = v.as_object() {
        for (k, value) in obj {
            let key = if !k.is_empty()
                && !k.starts_with(|c: char| c.is_ascii_digit())
                && k.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
            {
                k.clone()
            } else {
                quote(k)
            };
            parts.push(format!("{key}: {}", inspect(value, depth + 1, color)));
        }
    }
    if parts.is_empty() {
        return format!("{l}{r}");
    }
    let short = format!("{l} {} {r}", parts.join(", "));
    if !short.contains('\n') && len(&short) + depth * 2 <= 80 {
        return short;
    }
    let indent = "  ".repeat(depth);
    let body = parts.join(&format!(",\n{indent}  "));
    format!("{l}\n{indent}  {body}\n{indent}{r}")
}
