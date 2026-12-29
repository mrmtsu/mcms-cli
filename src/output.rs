//! The only code that writes results to standard output.
use crate::{
    Error, Exit, Output,
    args::{Format, OutputOptions, Shape},
};
use indexmap::IndexSet;
use serde::Serialize;
use serde_json::Value;
use std::io::{self, BufWriter, IsTerminal, Write};
use unicode_width::UnicodeWidthStr;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Meta<'a> {
    version: &'static str,
    schema_version: u8,
    request_id: Option<&'a str>,
}

impl<'a> Meta<'a> {
    fn new(request_id: Option<&'a str>) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            schema_version: 1,
            request_id,
        }
    }
}

#[derive(Serialize)]
struct Success<'a> {
    ok: bool,
    data: &'a Value,
    meta: Meta<'a>,
}

#[derive(Serialize)]
struct Failure<'a> {
    ok: bool,
    error: &'a Value,
    meta: Meta<'a>,
}

pub fn success(options: &OutputOptions, shape: Shape, out: &Output) -> Exit {
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    let terminal = stdout.is_terminal();
    match write_success(&mut writer, options, shape, out, terminal).and_then(|_| writer.flush()) {
        Ok(()) => out.exit,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => out.exit,
        Err(e) => failure(options, e.into()),
    }
}

fn write_success(
    mut w: impl Write,
    options: &OutputOptions,
    shape: Shape,
    out: &Output,
    terminal: bool,
) -> io::Result<()> {
    let data = &out.data;
    if options.json {
        serde_json::to_writer(
            &mut w,
            &Success {
                ok: true,
                data,
                meta: Meta::new(out.request_id.as_deref()),
            },
        )?;
    } else if let Some(s) = data.as_str() {
        return writeln!(w, "{}", s.trim_end_matches('\n'));
    } else if shape == Shape::Lines {
        for endpoint in data
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            writeln!(w, "{}", cell(endpoint))?;
        }
        return Ok(());
    } else if options.format != Format::Auto
        || !options.select.is_empty()
        || (terminal && shape == Shape::Table)
    {
        return render(
            &mut w,
            data,
            &options.select,
            options.format != Format::Plain,
        );
    } else {
        serde_json::to_writer_pretty(&mut w, data)?;
    }
    writeln!(w)
}

pub fn failure(options: &OutputOptions, error: Error) -> Exit {
    let mut w = io::stderr().lock();
    let value = error.to_json(options.verbose);
    if options.json {
        let _ = serde_json::to_writer(
            &mut w,
            &Failure {
                ok: false,
                error: &value,
                meta: Meta::new(error.request_id()),
            },
        );
        let _ = writeln!(w);
    } else {
        let _ = writeln!(w, "[{}] {}", error.kind(), error.message());
        if let Some(next) = value["nextAction"]["message"].as_str() {
            let _ = writeln!(w, "{next}");
        }
        if let Some(d) = value.get("details") {
            let _ = writeln!(w, "{d:#}");
        }
    }
    error.exit()
}

fn cell(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

fn field<'a>(row: &'a Value, key: &str) -> Option<&'a Value> {
    if !row.is_object() && key == "value" {
        return Some(row);
    }
    row.get(key)
        .or_else(|| key.split('.').try_fold(row, |v, part| v.get(part)))
}

fn render(mut w: impl Write, data: &Value, fields: &[String], table: bool) -> io::Result<()> {
    let rows = data
        .as_array()
        .or_else(|| {
            [
                "contents", "profiles", "docs", "hits", "tasks", "media", "apis",
            ]
            .iter()
            .find_map(|key| data[*key].as_array())
        })
        .map_or(std::slice::from_ref(data), Vec::as_slice);
    if rows.is_empty() {
        if table {
            writeln!(w, "(no rows)")?;
        }
        return Ok(());
    }
    let mut columns: IndexSet<&str> = fields.iter().map(String::as_str).collect();
    if fields.is_empty() {
        for row in rows {
            if let Some(object) = row.as_object() {
                columns.extend(object.keys().map(String::as_str));
            } else {
                columns.insert("value");
            }
        }
    }
    let mut lines = Vec::new();
    if table {
        lines.push(columns.iter().map(|s| cell(s)).collect::<Vec<_>>());
    }
    for row in rows {
        let values: Vec<String> = columns
            .iter()
            .map(|key| match field(row, key) {
                Some(Value::String(s)) => cell(s),
                Some(v) => v.to_string(),
                None => String::new(),
            })
            .collect();
        if table {
            lines.push(values);
        } else {
            writeln!(w, "{}", values.join("\t"))?;
        }
    }
    if !table {
        return Ok(());
    }
    let widths: Vec<_> = (0..columns.len())
        .map(|i| {
            lines
                .iter()
                .map(|line| line[i].width())
                .max()
                .unwrap_or_default()
        })
        .collect();
    for line in lines {
        for (i, text) in line.iter().enumerate() {
            write!(w, "{text}")?;
            if i + 1 < widths.len() {
                write!(w, "{:width$}", "", width = widths[i] - text.width() + 2)?;
            }
        }
        writeln!(w)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn columns_handle_nested_fields_control_characters_and_wide_text() {
        let data = json!({"contents":[{"a":{"b":"日本"},"n":42},{"n":"\n\t\u{1b}"}]});
        let mut buf = vec![];
        let fields = ["a.b".to_string(), "n".to_string()];
        render(&mut buf, &data, &fields, true).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "a.b   n\n日本  42\n      \\n\\t\\u{1b}\n"
        );
        let mut buf = vec![];
        render(&mut buf, &data, &fields, false).unwrap();
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "日本\t42\n\t\\n\\t\\u{1b}\n"
        );
    }
}
