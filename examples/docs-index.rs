//! Regenerate the offline title index. Article bodies stay on the official host.
//!
//!   curl --proto '=https' -fsS https://document.microcms.io/llms.txt -o /tmp/llms.txt
//!   cargo run --locked --example docs-index -- /tmp/llms.txt
//!
//! Review the diff before committing, especially new categories or removed pages.

use regex::Regex;
use std::{collections::BTreeMap, env, error::Error, fs};

fn index(input: &str) -> Result<BTreeMap<&str, &str>, String> {
    let link = Regex::new(
        r"^- \[(.+)\]\(https://document\.microcms\.io/([a-z0-9_-]+(?:/[a-z0-9_-]+)+)\.md\)$",
    )
    .unwrap();
    let mut docs = BTreeMap::new();
    for (number, line) in input.lines().enumerate() {
        if !line.starts_with("- ") {
            continue;
        }
        let Some((_, [title, id])) = link.captures(line).map(|c| c.extract()) else {
            return Err(format!("Unexpected document link at line {}", number + 1));
        };
        let title = title.trim();
        if title.is_empty() || title.chars().any(char::is_control) {
            return Err(format!("Invalid title for {id}"));
        }
        if docs.insert(id, title).is_some() {
            return Err(format!("Duplicate document ID {id}"));
        }
    }
    if docs.is_empty() {
        return Err("No document links found".into());
    }
    Ok(docs)
}

fn main() -> Result<(), Box<dyn Error>> {
    let path = env::args_os().nth(1).ok_or("Pass the path to llms.txt")?;
    let input = fs::read_to_string(path)?;
    let docs = index(&input)?;
    fs::write(
        concat!(env!("CARGO_MANIFEST_DIR"), "/assets/documents.json"),
        serde_json::to_string_pretty(&docs)? + "\n",
    )?;
    eprintln!("Indexed {} documents", docs.len());
    Ok(())
}

#[test]
fn accepts_only_unique_official_markdown_links() {
    let valid = "- [ Example ](https://document.microcms.io/tutorial/example/page.md)";
    assert_eq!(index(valid).unwrap()["tutorial/example/page"], "Example");
    assert!(index(&format!("{valid}\n{valid}")).is_err());
    assert!(index(&valid.replace("example/", "../")).is_err());
    assert!(index(&valid.replace("microcms.io", "example.org")).is_err());
    assert!(index("no links").is_err());
}
