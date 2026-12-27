use crate::{CATALOG, Ctx, Error, Result};
use serde_json::{Value, json};

fn failure(ctx: &Ctx, path: &str, kind: &str, reason: String) -> Result<Option<i32>> {
    let message = format!("error: {reason}");
    if !ctx.json {
        eprint!("{message}\n\n{}", help(path))
    }
    if !path.is_empty() {
        return Ok(Some(1));
    }
    Err(Error::invalid(message).details(json!({"commanderCode":format!("commander.{kind}")})))
}
fn help(path: &str) -> &'static str {
    CATALOG["tree"][path]["help"].as_str().unwrap()
}
fn flags(opt: &Value) -> &str {
    opt["flags"].as_str().unwrap()
}
fn name(opt: &Value) -> &str {
    flags(opt)
        .split_whitespace()
        .find_map(|x| x.strip_prefix("--"))
        .unwrap()
}
fn options(path: &str) -> impl Iterator<Item = &'static Value> {
    CATALOG["tree"][path]["options"].as_array().unwrap().iter()
}
fn join(path: &str, token: &str) -> String {
    if path.is_empty() {
        token.into()
    } else {
        format!("{path} {token}")
    }
}
fn show(ctx: &Ctx) -> Result<Option<i32>> {
    if !ctx.json {
        print!("{}", help(&ctx.path))
    }
    Ok(Some(0))
}
// A command that also has a handler (content snapshot) accepts operands
// directly. Only command groups implicitly register the help subcommand.
fn group(path: &str) -> bool {
    !CATALOG["tree"][path]["children"]
        .as_array()
        .unwrap()
        .is_empty()
        && !CATALOG["spec"]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|cmd| cmd["path"] == path)
}
fn missing_command(ctx: &Ctx) -> Result<Option<i32>> {
    if !ctx.json {
        eprint!("{}", help(&ctx.path));
    }
    if ctx.path.is_empty() {
        return Err(
            Error::invalid("(outputHelp)").details(json!({"commanderCode":"commander.help"}))
        );
    }
    Ok(Some(1))
}

// Match the previous CLI's typo hints, including adjacent transpositions.
// Bound both dimensions by the catalog entry before allocating any rows.
fn typo_distance(typed: &str, candidate: &str) -> Option<usize> {
    let target: Vec<_> = candidate.encode_utf16().collect();
    let n = target.len();
    if n <= 1 || typed.len() > 3 * (n + 3) {
        return None;
    }
    let input: Vec<_> = typed.encode_utf16().collect();
    if input.len().abs_diff(n) > 3 {
        return None;
    }
    let mut previous: Vec<_> = (0..=n).collect();
    let mut older = previous.clone();
    for (i, ch) in input.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, expected) in target.iter().enumerate() {
            let mut cost = (previous[j] + usize::from(ch != expected))
                .min(1 + current[j].min(previous[j + 1]));
            if i > 0 && j > 0 && ch == &target[j - 1] && input[i - 1] == *expected {
                cost = cost.min(older[j - 1] + 1);
            }
            current.push(cost);
        }
        older = previous;
        previous = current;
    }
    let distance = previous[n];
    (distance <= 3 && distance * 5 < 3 * n.max(input.len())).then_some(distance)
}

fn suggestion(path: &str, word: &str, option: bool) -> String {
    let mut candidates = Vec::new();
    let mut prefix = "";
    let mut typed = word;
    if option {
        let Some(flag) = word.strip_prefix("--") else {
            return String::new();
        };
        prefix = "--";
        typed = flag;
        candidates.push("help");
        let mut parent = path;
        loop {
            candidates.extend(options(parent).map(name));
            if parent.is_empty() {
                break;
            }
            parent = parent.rsplit_once(' ').map_or("", |(p, _)| p);
        }
    } else {
        candidates.extend(
            CATALOG["tree"][path]["children"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str),
        );
        if group(path) {
            candidates.push("help");
        }
    }
    let matches: Vec<_> = candidates
        .iter()
        .filter_map(|s| typo_distance(typed, s).map(|d| (d, s)))
        .collect();
    let Some(best) = matches.iter().map(|(d, _)| d).min() else {
        return String::new();
    };
    let mut hints: Vec<_> = matches
        .iter()
        .filter(|(d, _)| d == best)
        .map(|(_, s)| format!("{prefix}{s}"))
        .collect();
    hints.sort_by(|a, b| crate::locale_cmp(a, b));
    hints.dedup();
    let plural = if hints.len() > 1 { "one of " } else { "" };
    format!("\n(Did you mean {plural}{}?)", hints.join(", "))
}

pub(crate) fn parse(ctx: &mut Ctx, argv: &[String]) -> Result<Option<i32>> {
    let tree = &CATALOG["tree"];
    let mut tokens = argv.iter();
    let mut literal = false;
    while let Some(arg) = tokens.next() {
        if !literal {
            match arg.as_str() {
                "--" => {
                    literal = true;
                    continue;
                }
                "--help" | "-h" => return show(ctx),
                "--version" | "-V" => {
                    if !ctx.json {
                        println!("{}", env!("CARGO_PKG_VERSION"))
                    }
                    return Ok(Some(0));
                }
                "help" if group(&ctx.path) => {
                    if let Some(sub) = tokens.find(|token| !token.starts_with('-')) {
                        let path = join(&ctx.path, sub);
                        if !tree[&ctx.path]["children"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|name| name == sub.as_str())
                        {
                            return missing_command(ctx);
                        }
                        ctx.path = path;
                    }
                    return show(ctx);
                }
                _ => {}
            }
            if arg.starts_with('-') && arg != "-" {
                let (key, value) = arg
                    .split_once('=')
                    .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
                let mut found = None;
                let mut path = ctx.path.as_str();
                loop {
                    if let Some(o) = options(path).find(|o| {
                        key.strip_prefix("--") == Some(name(o))
                            && (value.is_none() || flags(o).contains('<'))
                    }) {
                        found = Some(o);
                        break;
                    }
                    if path.is_empty() {
                        break;
                    }
                    path = path.rsplit_once(' ').map_or("", |(p, _)| p);
                }
                let Some(opt) = found else {
                    return failure(
                        ctx,
                        &ctx.path,
                        "unknownOption",
                        format!("unknown option '{arg}'{}", suggestion(&ctx.path, arg, true)),
                    );
                };
                let v = if flags(opt).contains('<') {
                    let Some(v) = value.or_else(|| tokens.next().map(String::as_str)) else {
                        return failure(
                            ctx,
                            path,
                            "optionMissingArgument",
                            format!("option '{}' argument missing", flags(opt)),
                        );
                    };
                    v.to_owned()
                } else {
                    "true".into()
                };
                ctx.options.insert(name(opt).to_owned(), v);
                continue;
            }
            let path = join(&ctx.path, arg);
            if !arg.contains(' ') && tree.get(&path).is_some() && ctx.args.is_empty() {
                ctx.path = path;
                continue;
            }
            if group(&ctx.path) {
                return failure(
                    ctx,
                    &ctx.path,
                    "unknownCommand",
                    format!(
                        "unknown command '{arg}'{}",
                        suggestion(&ctx.path, arg, false)
                    ),
                );
            }
        }
        ctx.args.push(arg.clone());
    }
    let cmd = &tree[&ctx.path];
    if group(&ctx.path) {
        return missing_command(ctx);
    }
    for opt in options("").chain(options(&ctx.path)) {
        if let Some(v) = opt["default"].as_str() {
            ctx.options
                .entry(name(opt).into())
                .or_insert_with(|| v.to_owned());
        }
        if opt["required"] == true && !ctx.has(name(opt)) {
            return failure(
                ctx,
                &ctx.path,
                "missingMandatoryOptionValue",
                format!("required option '{}' not specified", flags(opt)),
            );
        }
    }
    let args = cmd["arguments"].as_array().unwrap();
    for a in args.iter().skip(ctx.args.len()) {
        if a["required"] == true {
            return failure(
                ctx,
                &ctx.path,
                "missingArgument",
                format!(
                    "missing required argument '{}'",
                    a["name"].as_str().unwrap()
                ),
            );
        }
    }
    let n = args.len();
    if ctx.args.len() > n {
        let command = ctx.path.split_whitespace().last().unwrap_or("microcms");
        return failure(
            ctx,
            &ctx.path,
            "excessArguments",
            format!(
                "too many arguments for '{command}'. Expected {n} argument{} but got {}: {}.",
                if n == 1 { "" } else { "s" },
                ctx.args.len(),
                ctx.args[n..].join(", ")
            ),
        );
    }
    Ok(None)
}
