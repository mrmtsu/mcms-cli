use crate::{Ctx, Error, Output, Result, args, confirm, documents, integer};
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
        .filter(|s| s.chars().count() >= 2)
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
    let spec = args::spec();
    for line in template.lines().filter_map(|s| s.strip_prefix("microcms ")) {
        assert!(
            spec["commands"]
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
        tasks.sort_by(|(a, n), (b, m)| m.cmp(n).then_with(|| text(&a["id"]).cmp(text(&b["id"]))));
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
fn search(ctx: &Ctx) -> Result<Value> {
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
        for c in args::spec()["commands"].as_array().unwrap() {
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
    if scope != "spec" {
        for doc in documents::entries(ctx.get("category")) {
            hits.push(json!({
                "kind": "doc",
                "title": doc.title,
                "ref": doc.id,
                "category": doc.category(),
                "url": doc.url(),
                "snippet": doc.id.replace(['/', '-'], " "),
                "source": "index",
                "recommendedCommands": [format!("microcms docs get {} --json", doc.id)],
            }));
        }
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
            .then_with(|| text(&a["title"]).cmp(text(&b["title"])))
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
    Ok(json!({"query":query,"scope":scope,"hits":hits,"recommendedCommands":recs}))
}
pub fn run(ctx: &Ctx) -> Result<Output> {
    Ok(Output::new(match ctx.path.as_str() {
        "spec" => args::spec(),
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
        "search" => search(ctx)?,
        "docs list" => documents::list(ctx)?,
        "docs get" => documents::get(ctx)?,
        _ => return Err(Error::invalid("Unknown discovery command")),
    }))
}
