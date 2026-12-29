use super::{
    Bundle, Error, Output, Purpose, Result, Source,
    fields::{allowed, fields, flag, hint, kind, multiple, string},
    normalize_schemas, read_json, save, save_json,
};
use crate::{
    args::{Arguments, Matches, endpoints, file, output, schema_file},
    auth::Session,
    values::Endpoint,
};
use clap::Arg;
use serde_json::{Value, json};
use std::{collections::HashSet, fmt::Write};

fn declarations() -> Arg {
    output().default_value("microcms-types.d.ts")
}

pub(crate) struct TypesGenerate {
    pub schema: Option<String>,
    out: String,
    /// Limits what is fetched. A saved bundle is used as it is.
    endpoints: Vec<Endpoint>,
}

impl Arguments for TypesGenerate {
    fn define() -> Vec<Arg> {
        vec![schema_file(), declarations(), endpoints()]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            schema: m.text("schema"),
            out: m.required("out"),
            endpoints: m.endpoints().unwrap_or_default(),
        })
    }
}

pub(crate) struct TypesSync {
    out: String,
    schema_out: Option<String>,
    endpoints: Vec<Endpoint>,
}

impl Arguments for TypesSync {
    fn define() -> Vec<Arg> {
        vec![
            declarations(),
            file("schema-out", "Also save the schema bundle"),
            endpoints(),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            out: m.required("out"),
            schema_out: m.text("schema-out"),
            endpoints: m.endpoints().unwrap_or_default(),
        })
    }
}

/// Writes the declarations for `schemas` to `out`. Returns the number of
/// endpoints covered and the warnings.
fn write(out: &str, schemas: &Value) -> Result<(usize, Vec<String>)> {
    let (code, count, warnings) = generate(schemas);
    if count == 0 {
        return Err(Error::invalid(
            "No schema entries were found to generate types.",
        ));
    }
    save(out, code)?;
    Ok((count, warnings))
}

pub(crate) fn types_generate(source: &Source, args: &TypesGenerate) -> Result<Output> {
    let out = &args.out;
    let (schemas, request_id, origin) = match source {
        Source::File(path) => (read_json(path)?, None, "schema_file"),
        Source::Service(session) => {
            let purpose = Purpose::TypesFromFileOrService;
            let remote = Bundle::fetch(session, purpose, &args.endpoints)?;
            (remote.encode(), remote.request_id, "management_api")
        }
    };
    let (count, warnings) = write(out, &schemas)?;
    Ok(Output::with_id(
        json!({"out":out,"endpointCount":count,"warnings":warnings,"source":origin}),
        request_id,
    ))
}

pub(crate) fn types_sync(session: &Session, args: &TypesSync) -> Result<Output> {
    let out = &args.out;
    let remote = Bundle::fetch(session, Purpose::TypesFromService, &args.endpoints)?;
    let schemas = remote.encode();
    let (count, warnings) = write(out, &schemas)?;
    if let Some(path) = &args.schema_out {
        save_json(path, &schemas)?;
    }
    Ok(Output::with_id(
        json!({"out":out,"schemaOut":args.schema_out,"endpointCount":count,"warnings":warnings,"source":"management_api"}),
        remote.request_id,
    ))
}

fn property_type(field: &Value) -> String {
    let values = allowed(field);
    let multi = multiple(field);
    if !values.is_empty() {
        let union = values
            .iter()
            .map(|s| json!(s).to_string())
            .collect::<Vec<_>>()
            .join(" | ");
        return if multi { format!("({union})[]") } else { union };
    }
    for name in hint(field)
        .into_iter()
        .chain(std::iter::once(kind(&field["kind"])))
    {
        let ty = match name.as_str() {
            "string" | "text" | "textarea" | "richtext" | "richeditor" | "wysiwyg" | "date"
            | "datetime" | "time" | "slug" | "url" | "radio" | "image" | "media" | "file" => {
                "string"
            }
            "number" | "int" | "integer" | "float" | "double" | "decimal" => "number",
            "boolean" | "bool" | "switch" | "checkbox" => "boolean",
            "array" | "list" | "repeater" => "unknown[]",
            "group" | "object" => "Record<string, unknown>",
            "select" | "relation" if multi => "string[]",
            "select" | "relation" => "string",
            _ => continue,
        };
        return ty.to_owned();
    }
    "unknown".into()
}

fn identifier(id: &str) -> String {
    if id.bytes().enumerate().all(|(i, c)| {
        c.is_ascii_alphabetic() || matches!(c, b'_' | b'$') || i > 0 && c.is_ascii_digit()
    }) {
        id.to_owned()
    } else {
        json!(id).to_string()
    }
}

fn type_name(endpoint: &str, used: &mut HashSet<String>) -> String {
    let mut name = String::new();
    for word in endpoint
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        name.push_str(&word[..1].to_ascii_uppercase());
        name.push_str(&word[1..]);
    }
    if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
        name.insert_str(0, "Api");
    }
    name.push_str("Content");
    if used.insert(name.clone()) {
        return name;
    }
    for i in 2..10000 {
        let unique = format!("{name}{i}");
        if used.insert(unique.clone()) {
            return unique;
        }
    }
    format!("{name}X")
}

fn generate(input: &Value) -> (String, usize, Vec<String>) {
    let schemas = normalize_schemas(input);
    let mut code = String::from(
        "/* eslint-disable */
/**
 * Generated by mcms-cli types generate
 * Do not edit manually.
 */

",
    );
    let mut map = String::from("export interface MicroCMSEndpointMap {\n");
    let mut used = HashSet::new();
    let mut warnings = vec![];
    for &(endpoint, api) in &schemas {
        let name = type_name(endpoint, &mut used);
        writeln!(map, "  {}: {name};", json!(endpoint)).unwrap();
        writeln!(code, "export interface {name} {{\n  id?: string;").unwrap();
        let items = fields(api);
        if !items.iter().any(|f| f.is_object() || f.is_array()) {
            warnings.push(format!("No fields found for endpoint: {endpoint}"));
        }
        let mut seen = HashSet::new();
        for field in items {
            if let Some(id) = string(&field["fieldId"])
                && seen.insert(id)
            {
                let optional = if flag(&field["required"]) { "" } else { "?" };
                writeln!(
                    code,
                    "  {}{optional}: {};",
                    identifier(id),
                    property_type(field)
                )
                .unwrap();
            }
        }
        code.push_str("}\n\n");
    }
    code.push_str(&map);
    code.push_str("}\n\nexport type MicroCMSEndpoint = keyof MicroCMSEndpointMap;\nexport type MicroCMSContent<E extends MicroCMSEndpoint> = MicroCMSEndpointMap[E];\n");
    (code, schemas.len(), warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interfaces_property_names_unions_and_warnings() {
        let input = json!({"apis":[
            {"endpoint":"posts","api":{"apiFields":[
                {"fieldId":"title","required":true,"kind":"text"},
                {"fieldId":"views","kind":"number"},
                {"fieldId":"status","kind":"select","selectItems":[{"value":"draft"},{"value":"published"}]},
                {"fieldId":"my-tags","kind":"select","multipleSelect":true,"options":["one","two"]}
            ]}},
            {"endpoint":"empty","api":{}},
            {"endpoint":"invalid","api":{"apiFields":[null,false,42]}}
        ]});
        let (code, count, warnings) = generate(&input);
        assert_eq!(count, 3);
        assert_eq!(
            warnings,
            [
                "No fields found for endpoint: empty",
                "No fields found for endpoint: invalid"
            ]
        );
        assert!(code.contains("export interface PostsContent {\n  id?: string;\n  title: string;\n  views?: number;\n  status?: \"draft\" | \"published\";\n  \"my-tags\"?: (\"one\" | \"two\")[];"));
        assert!(code.contains("\"posts\": PostsContent;"));
        assert!(code.ends_with("MicroCMSEndpointMap[E];\n"));
    }

    #[test]
    fn normalizes_legacy_arrays_and_resolves_collisions() {
        let input = json!([{"id":"1-posts"},{"apiId":"1_posts"},{"id":"1-posts"}]);
        let (code, count, _) = generate(&input);
        assert_eq!(count, 2);
        assert!(code.contains("export interface Api1PostsContent2 {"));
    }
}
