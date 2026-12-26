use crate::{CATALOG, Ctx, Error, Result};
use serde_json::{Value, json};

fn failure(ctx: &Ctx, path: &str, kind: &str, reason: String) -> Result<Option<i32>> {
    let message = format!("error: {reason}");
    if !ctx.json {
        eprintln!("{message}\n\n{}", help(path))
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
pub(crate) fn parse(ctx: &mut Ctx, argv: &[String]) -> Result<Option<i32>> {
    let tree = &CATALOG["tree"];
    let mut tokens = argv.iter();
    let mut literal = false;
    let mut help_command = false;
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
                "help" if !tree[&ctx.path]["children"].as_array().unwrap().is_empty() => {
                    help_command = true;
                    continue;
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
                        format!("unknown option '{arg}'"),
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
            if tree.get(&path).is_some() && ctx.args.is_empty() {
                ctx.path = path;
                continue;
            }
            if !tree[&ctx.path]["children"].as_array().unwrap().is_empty()
                && ctx.path != "content snapshot"
            {
                return failure(
                    ctx,
                    &ctx.path,
                    "unknownCommand",
                    format!("unknown command '{arg}'"),
                );
            }
        }
        ctx.args.push(arg.clone());
    }
    if help_command {
        return show(ctx);
    }
    let cmd = &tree[&ctx.path];
    if !cmd["children"].as_array().unwrap().is_empty() && ctx.path != "content snapshot" {
        if !ctx.json {
            eprint!("{}", help(&ctx.path))
        }
        return Ok(Some(1));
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
                ctx.args[n..].join(" ")
            ),
        );
    }
    Ok(None)
}
