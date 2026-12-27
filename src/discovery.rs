use crate::{
    CATALOG, Ctx, Error, Output, Result, confirm, documents::Provider, integer, locale_cmp,
};
use serde_json::{Value, json};
use std::sync::LazyLock;

static TASKS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../assets/tasks.json")).unwrap());
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn normalize(s: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfkc()
        .normalize(&s.to_lowercase())
        .into_owned()
}
fn tokens(query: &str) -> impl Iterator<Item = &str> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|s| s.encode_utf16().count() >= 2)
}
fn yes(v: &Value) -> &'static str {
    if v == true { "yes" } else { "no" }
}
fn catalog(t: &Value) -> Value {
    let steps = t["steps"].as_array().unwrap();
    let mut level = 0;
    let mut required = false;
    for step in steps {
        let policy = confirm(text(&step["operation"]), json!({}));
        required |= policy["requiresConfirmation"] == true;
        level = level.max(match text(&policy["riskLevel"]) {
            "high" => 2,
            "medium" => 1,
            _ => 0,
        })
    }
    json!({"id":t["id"],"title":t["title"],"summary":t["summary"],"aliases":t["aliases"],"riskLevel":(["low","medium","high"][level]),"requiresConfirmation":required})
}
fn steps(t: &Value) -> Vec<Value> {
    t["steps"].as_array().unwrap().iter().enumerate().map(|(i,s)|{
        let mut step=confirm(text(&s["operation"]),json!({"index":i+1,"title":s["title"],"command":s["command"],"operation":s["operation"]}));
        step["note"]=s["note"].clone();step
    }).collect()
}
fn guide(t: &Value, skill: bool) -> Value {
    let mut g = catalog(t);
    g.as_object_mut().unwrap().shift_remove("aliases");
    let id = text(&g["id"]);
    let title = text(&g["title"]);
    let summary = text(&g["summary"]);
    let risk = text(&g["riskLevel"]);
    let consent = yes(&g["requiresConfirmation"]);
    let mut lines = if skill {
        vec![format!(
            "### `{id}` - {title}\n\n{summary}\n\nRisk: `{risk}`\nRequires confirmation: `{consent}`\n"
        )]
    } else {
        vec![format!(
            "# {title}\n\nTask ID: `{id}`\nRisk: `{risk}`\nRequires Confirmation: `{consent}`\n\n{summary}\n\n## Steps\n"
        )]
    };
    let steps = steps(t);
    for s in &steps {
        let index = &s["index"];
        let command = text(&s["command"]);
        let level = text(&s["riskLevel"]);
        let requires = yes(&s["requiresConfirmation"]);
        let bullet = if skill { "" } else { "- " };
        lines.push(if skill{format!("{index}. `{command}`\n   Risk: `{level}`, confirmation: `{requires}`")}
        else{format!("{index}. {}\n   - Command: `{command}`\n   - Risk: `{level}`\n   - Requires confirmation: `{requires}`",text(&s["title"]))});
        for (k, label) in [("confirmationReason", "Reason"), ("note", "Note")] {
            if let Some(msg) = s[k].as_str() {
                lines.push(format!("   {bullet}{label}: {msg}"))
            }
        }
    }
    g["steps"] = json!(steps);
    g["markdown"] = json!(lines.join("\n"));
    g
}
pub fn skill() -> String {
    let workflow = TASKS
        .iter()
        .map(|t| text(&guide(t, true)["markdown"]).to_owned())
        .collect::<Vec<_>>()
        .join("\n\n");
    let template = concat!(include_str!("../assets/skill.md"), "\n");
    for line in template.lines().filter_map(|s| s.strip_prefix("microcms ")) {
        assert!(
            CATALOG["spec"]["commands"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| line.starts_with(text(&c["path"]))),
            "Skill refers to unknown command {line}"
        );
    }
    template.replace("{{WORKFLOWS}}", &format!("{workflow}\n"))
}
fn task_score(t: &Value, q: &str) -> i32 {
    if q.is_empty() {
        return 1;
    }
    let id = normalize(text(&t["id"]));
    let aliases: Vec<_> = t["aliases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| normalize(text(v)))
        .collect();
    let haystack = [
        id.clone(),
        normalize(text(&t["title"])),
        normalize(text(&t["summary"])),
        aliases.join("\n"),
    ]
    .join("\n");
    let mut score = 30 * i32::from(id == q)
        + 24 * i32::from(aliases.iter().any(|s| s == q))
        + 12 * i32::from(haystack.contains(q));
    for tok in tokens(q) {
        score += if id.contains(tok) {
            5
        } else if aliases.iter().any(|s| s.contains(tok)) {
            4
        } else if haystack.contains(tok) {
            2
        } else {
            0
        }
    }
    score
}
fn suggest(ctx: &Ctx) -> Result<Value> {
    let max = integer("limit", ctx.get("limit"), Some(1), Some(20))?.unwrap_or(5) as usize;
    let input = ctx.args.first();
    let q = normalize(input.map_or("", |s| s.trim()));
    let mut tasks: Vec<_> = TASKS
        .iter()
        .map(|t| (t, task_score(t, &q)))
        .filter(|(_, n)| *n > 0)
        .collect();
    if !q.is_empty() {
        if tasks.is_empty() {
            return Err(Error::invalid(format!(
                "No task suggestions found for query: {}",
                ctx.args[0]
            )));
        }
        tasks.sort_by(|(a, n), (b, m)| {
            m.cmp(n)
                .then_with(|| locale_cmp(text(&a["id"]), text(&b["id"])))
        });
    }
    let suggestions: Vec<_> = tasks
        .into_iter()
        .take(max)
        .map(|(t, n)| {
            let mut item = catalog(t);
            item["score"] = json!(n);
            item["stepsPreview"] = json!(
                t["steps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .take(3)
                    .map(|s| &s["command"])
                    .collect::<Vec<_>>()
            );
            item["guideCommand"] = json!(format!("microcms task guide {} --json", text(&t["id"])));
            item
        })
        .collect();
    Ok(json!({"query":input,"suggestions":suggestions,"total":suggestions.len()}))
}
fn search(ctx: &Ctx, source: &str, category: Option<&str>) -> Result<Value> {
    let raw = ctx.get("scope").unwrap_or("all");
    let scope = raw.trim().to_lowercase();
    if !matches!(scope.as_str(), "all" | "spec" | "docs") {
        return Err(Error::invalid(format!(
            "Invalid scope: {raw}. Expected all, spec, or docs."
        )));
    }
    let limit = integer("limit", ctx.get("limit"), Some(1), Some(50))?.unwrap_or(10) as usize;
    let mut hits = vec![];
    if scope != "docs" {
        for c in CATALOG["spec"]["commands"].as_array().unwrap() {
            let title = format!("microcms {}", text(&c["path"]));
            let mut recs = vec![title.clone()];
            recs.extend(
                c["relatedCommands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(3)
                    .map(|s| format!("microcms {}", text(s))),
            );
            let opts = c["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join(", ");
            let snippet = format!(
                "{}. options: {}",
                text(&c["description"]),
                if opts.is_empty() { "none" } else { &opts }
            );
            hits.push(json!({"kind":"command","title":title,"ref":c["path"],"snippet":snippet,"score":0,"source":"local","recommendedCommands":recs}))
        }
    }
    let mut resolved = if source == "mcp" { "mcp" } else { "local" };
    let mut warnings = vec![];
    if scope != "spec" {
        let mut p = Provider::new(source)?;
        resolved = p.source;
        for (cat, file) in p.list(category, 200)? {
            let title = file
                .rsplit_once('.')
                .filter(|(_, ext)| ext.eq_ignore_ascii_case("md"))
                .map_or(file.as_str(), |(name, _)| name);
            hits.push(json!({"kind":"doc","title":title,"ref":format!("{cat}/{file}"),"snippet":format!("{cat} {file}"),"score":0,"source":resolved,"category":cat,"filename":file,"recommendedCommands":[format!("microcms docs get --category {cat} --file \"{file}\" --json"),format!("microcms search \"{title}\" --scope docs --category {cat} --json")]}))
        }
        warnings = p.warnings;
    }
    let query = &ctx.args[0];
    let q = normalize(query);
    hits.retain_mut(|h| {
        let s = normalize(&format!(
            "{}\n{}\n{}",
            text(&h["title"]),
            text(&h["ref"]),
            text(&h["snippet"])
        ));
        let n = 5 * usize::from(!q.is_empty() && s.contains(&q))
            + 2 * tokens(&q).filter(|tok| s.contains(tok)).count();
        h["score"] = json!(n);
        n > 0
    });
    hits.sort_by(|a, b| {
        b["score"]
            .as_i64()
            .cmp(&a["score"].as_i64())
            .then_with(|| locale_cmp(text(&a["title"]), text(&b["title"])))
    });
    hits.truncate(limit);
    let mut recs = vec![];
    for c in hits
        .iter()
        .flat_map(|h| h["recommendedCommands"].as_array().unwrap())
    {
        if !recs.contains(c) && recs.len() < 8 {
            recs.push(c.clone())
        }
    }
    Ok(
        json!({"query":query,"scope":scope,"sourceResolved":resolved,"warnings":warnings,"hits":hits,"recommendedCommands":recs}),
    )
}
fn docs(ctx: &Ctx) -> Result<Value> {
    let raw = ctx.get("source").unwrap_or("auto");
    let source = raw.trim().to_lowercase();
    if !matches!(source.as_str(), "auto" | "mcp" | "local") {
        return Err(Error::invalid(format!(
            "Invalid source: {raw}. Expected auto, mcp, or local."
        )));
    }
    let category = ctx.get("category").map(str::trim).filter(|s| !s.is_empty());
    if ctx.path == "search" {
        return search(ctx, &source, category);
    }
    if ctx.path == "docs list" {
        let n = integer("limit", ctx.get("limit"), Some(1), Some(200))?.unwrap_or(100);
        let mut provider = Provider::new(&source)?;
        let mut counts = indexmap::IndexMap::<String, usize>::new();
        let docs: Vec<_> = provider
            .list(category, n as usize)?
            .into_iter()
            .map(|(c, f)| {
                *counts.entry(c.clone()).or_default() += 1;
                json!({"category":c,"filename":f})
            })
            .collect();
        let categories: Vec<_> = counts
            .into_iter()
            .map(|(c, n)| json!({"category":c,"count":n}))
            .collect();
        return Ok(
            json!({"sourceResolved":provider.source,"warnings":provider.warnings,"categories":categories,"docs":docs,"total":docs.len()}),
        );
    }
    let category = category.ok_or_else(|| Error::invalid("--category is required"))?;
    let file = ctx
        .get("file")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::invalid("--file is required"))?;
    let max = integer("max-chars", ctx.get("max-chars"), Some(1), Some(1000000))?
        .unwrap_or(u64::MAX) as usize;
    let mut provider = Provider::new(&source)?;
    let mut markdown = provider.get(category, file)?;
    let size = markdown.encode_utf16().count();
    if max < size {
        markdown = String::from_utf16_lossy(&markdown.encode_utf16().take(max).collect::<Vec<_>>())
            + "\n\n<!-- truncated -->"
    }
    if !ctx.json {
        return Ok(json!(markdown));
    }
    Ok(
        json!({"category":category,"filename":file,"markdown":markdown,"truncated":size>max,"originalLength":size,"sourceResolved":provider.source,"warnings":provider.warnings}),
    )
}
pub fn run(ctx: &Ctx) -> Result<Output> {
    Ok(Output::new(match ctx.path.as_str() {
        "spec" => {
            let spec = &CATALOG["spec"];
            let mut obj = json!({"name":spec["name"],"version":env!("CARGO_PKG_VERSION")});
            crate::error::merge(&mut obj, spec);
            obj
        }
        "task list" => {
            json!({"tasks":TASKS.iter().map(catalog).collect::<Vec<_>>(),"total":TASKS.len()})
        }
        "task suggest" => suggest(ctx)?,
        "task guide" => {
            let q = normalize(ctx.args[0].trim());
            let t = TASKS
                .iter()
                .find(|t| t["id"] == q || t["aliases"].as_array().unwrap().iter().any(|a| a == &q))
                .ok_or_else(|| Error::invalid(format!("Unknown task id: {}", ctx.args[0])))?;
            let mut g = guide(t, false);
            if ctx.json { g } else { g["markdown"].take() }
        }
        _ => docs(ctx)?,
    }))
}
