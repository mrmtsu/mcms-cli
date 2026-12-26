fn main() -> std::io::Result<()> {
    let content = mcms_cli::skill();
    let file = "skills/mcms-cli/SKILL.md";
    if std::env::args().any(|s| s == "--check") {
        if std::fs::read_to_string(file)? != content {
            return Err(std::io::Error::other(
                "Outdated Skill. Run cargo run --locked --bin generate-skill",
            ));
        }
        Ok(())
    } else {
        std::fs::write(file, content)
    }
}
