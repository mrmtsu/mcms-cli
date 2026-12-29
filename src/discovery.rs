use crate::{
    Error, Output, Result,
    args::{
        self, Arguments, Choice, Matches, Number, Operation, OutputOptions, Range, Risk,
        WriteOperation, category, choice, number, required, risk_fields,
    },
    documents,
};
use clap::Arg;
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
/// The remote change that a workflow step makes. A step without an
/// `operation` only reads.
fn write_of(step: &Value) -> Option<WriteOperation> {
    let name = step["operation"].as_str()?;
    Some(WriteOperation::from_name(name).expect("a step names a command that changes remote data"))
}
fn catalog(t: &Value) -> Value {
    let steps = t["steps"].as_array().unwrap();
    let mut level = Risk::Low;
    let mut required = false;
    for write in steps.iter().filter_map(write_of) {
        required |= write.confirmation().is_some();
        level = level.max(write.risk());
    }
    json!({"id":t["id"],"title":t["title"],"summary":t["summary"],"aliases":t["aliases"],"riskLevel":level.as_str(),"requiresConfirmation":required})
}
fn steps(t: &Value) -> Vec<Value> {
    t["steps"].as_array().unwrap().iter().enumerate().map(|(i,s)|{
        let mut step=risk_fields(write_of(s),json!({"index":i+1,"title":s["title"],"command":s["command"],"operation":s["operation"]}));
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
pub(crate) fn task_list() -> Output {
    Output::new(json!({"tasks":TASKS.iter().map(catalog).collect::<Vec<_>>(),"total":TASKS.len()}))
}

const SUGGESTIONS: Range = Range {
    id: "limit",
    min: 1,
    max: 20,
};

pub(crate) struct Suggest {
    query: Option<String>,
    limit: Number,
}

impl Arguments for Suggest {
    fn define() -> Vec<Arg> {
        vec![
            required("query", "Describe your task").required(false),
            number(SUGGESTIONS, "Maximum results (1-20)").default_value("5"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            query: m.text("query"),
            limit: m.number(SUGGESTIONS),
        })
    }
}

pub(crate) fn suggest(args: &Suggest) -> Result<Output> {
    let max = args.limit.get()?.expect("default value") as usize;
    let input = args.query.as_deref();
    let q = normalize(input.map_or("", str::trim));
    let mut tasks: Vec<_> = TASKS
        .iter()
        .map(|t| (t, task_score(t, &q)))
        .filter(|(_, n)| *n > 0)
        .collect();
    if !q.is_empty() {
        if tasks.is_empty() {
            return Err(Error::invalid(format!(
                "No task suggestions found for query: {}",
                input.unwrap_or_default()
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
    Ok(Output::new(
        json!({"query":input,"suggestions":suggestions,"total":suggestions.len()}),
    ))
}

pub(crate) struct Guide {
    id: String,
}

impl Arguments for Guide {
    fn define() -> Vec<Arg> {
        vec![required("id", "Workflow ID from task list")]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            id: m.required("id"),
        })
    }
}

pub(crate) fn task_guide(output: &OutputOptions, args: &Guide) -> Result<Output> {
    let q = normalize(args.id.trim());
    let t = TASKS
        .iter()
        .find(|t| t["id"] == q || t["aliases"].as_array().unwrap().iter().any(|a| a == &q))
        .ok_or_else(|| Error::invalid(format!("Unknown task id: {}", args.id)))?;
    let mut g = guide(t, false);
    Ok(Output::new(if output.json {
        g
    } else {
        g["markdown"].take()
    }))
}

pub(crate) struct Spec {
    /// The words that name one command. Empty for the whole spec.
    command: Vec<String>,
}

impl Arguments for Spec {
    const EXAMPLE: Option<&'static str> = Some("microcms spec --json");

    fn define() -> Vec<Arg> {
        vec![
            Arg::new("command")
                .num_args(1..)
                .help("Describe only this command, for example: content push"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            command: m.texts("command"),
        })
    }
}

/// The whole spec, or the entry of one command. A command is named by the
/// words of its path, `content push`, or by the dotted name that previews
/// and errors report, `content.push`.
pub(crate) fn spec(args: &Spec) -> Result<Output> {
    if args.command.is_empty() {
        return Ok(Output::new(args::spec()));
    }
    let words: Vec<&str> = args
        .command
        .iter()
        .flat_map(|word| word.split(|c: char| c == '.' || c.is_whitespace()))
        .filter(|word| !word.is_empty())
        .collect();
    let name = words.join(" ");
    if let Some(operation) = Operation::ALL.iter().find(|op| op.path() == name) {
        return Ok(Output::new(args::command_spec(*operation)));
    }
    let candidates = similar_commands(&words);
    let hint = if candidates.is_empty() {
        ""
    } else {
        " details.candidates lists the closest names."
    };
    // The name is not repeated, because a misplaced secret could be in it.
    Err(Error::invalid(format!(
        "No command has that name.{hint} Run `microcms spec` to list every command."
    ))
    .always(json!({"candidates":candidates})))
}

/// The number of single-character edits that turn `a` into `b`.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// The commands whose path has a match for every given word. A word matches
/// the start of a path word, or a path word that is one typo away for every
/// three letters of the given word.
fn similar_commands(words: &[&str]) -> Vec<&'static str> {
    let close = |word: &str, part: &str| {
        let word = word.to_lowercase();
        part.starts_with(&word) || edit_distance(&word, part) <= word.chars().count() / 3
    };
    Operation::ALL
        .iter()
        .map(|operation| operation.path())
        .filter(|path| {
            let matched = |word: &&str| path.split(' ').any(|part| close(word, part));
            !words.is_empty() && words.iter().all(matched)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    All,
    Spec,
    Docs,
}

impl Choice for Scope {
    const CHOICES: &'static [(&'static str, Self)] = &[
        ("all", Self::All),
        ("spec", Self::Spec),
        ("docs", Self::Docs),
    ];
}

const HITS: Range = Range {
    id: "limit",
    min: 1,
    max: 50,
};

pub(crate) struct Search {
    pub query: String,
    scope: Scope,
    category: Option<String>,
    limit: Number,
}

impl Arguments for Search {
    const EXAMPLE: Option<&'static str> = Some("microcms search schema --json");

    fn define() -> Vec<Arg> {
        vec![
            required("query", "Search text"),
            choice::<Scope>("scope", "SCOPE", "Where to search").default_value("all"),
            category(),
            number(HITS, "Maximum results (1-50)").default_value("10"),
        ]
    }

    fn parse(m: &Matches) -> Result<Self> {
        Ok(Self {
            query: m.required("query"),
            scope: m.choice("scope").expect("default value"),
            category: m.text("category"),
            limit: m.number(HITS),
        })
    }
}

pub(crate) fn search(args: &Search) -> Result<Output> {
    let scope = args.scope;
    let limit = args.limit.get()?.expect("default value") as usize;
    let mut hits = vec![];
    if scope != Scope::Docs {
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
    if scope != Scope::Spec {
        for doc in documents::entries(args.category.as_deref()) {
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
    let query = &args.query;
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
    Ok(Output::new(
        json!({"query":query,"scope":scope.name(),"hits":hits,"recommendedCommands":recs}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_counts_single_character_changes() {
        for (a, b, expected) in [
            ("push", "push", 0),
            ("pus", "push", 1),
            ("psuh", "push", 2),
            ("contnet", "content", 2),
            ("", "get", 3),
            ("list", "diff", 3),
        ] {
            assert_eq!(edit_distance(a, b), expected, "{a} {b}");
            assert_eq!(edit_distance(b, a), expected, "{b} {a}");
        }
    }

    #[test]
    fn similar_commands_match_every_word_and_allow_typos() {
        assert_eq!(similar_commands(&["content", "pus"]), ["content push"]);
        assert_eq!(similar_commands(&["Contnet", "push"]), ["content push"]);
        assert_eq!(similar_commands(&["push", "content"]), ["content push"]);
        assert_eq!(
            similar_commands(&["meta"]),
            ["content meta list", "content meta get"]
        );
        // A short word must match exactly or as the start of a longer word.
        assert_eq!(similar_commands(&["content", "gte"]), [""; 0]);
        assert_eq!(similar_commands(&["content", "nonsense"]), [""; 0]);
        assert_eq!(similar_commands(&[]), [""; 0]);
    }

    #[test]
    fn workflow_steps_name_commands_that_change_remote_data() {
        let steps = TASKS.iter().flat_map(|t| t["steps"].as_array().unwrap());
        let writes = steps.filter_map(write_of).count();
        assert!(writes > 0);
    }
}
