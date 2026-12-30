//! Puts the Help articles (`v2/help`) into the program, so that AI
//! assistants can read them (`src/assistants/help.rs`).

use std::fmt::Write as _;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let help = Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("../../help");
    println!("cargo:rerun-if-changed={}", help.display());
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&help)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "md")
            && let Some(slug) = path.file_stem().and_then(|s| s.to_str())
        {
            names.push((slug.to_owned(), path.canonicalize()?));
        }
    }
    names.sort();
    let mut code = "/// Every article: its name and its Markdown.\n\
                    pub const ARTICLES: &[(&str, &str)] = &[\n"
        .to_owned();
    for (slug, path) in names {
        writeln!(
            code,
            "    ({slug:?}, include_str!({:?})),",
            path.display().to_string()
        )?;
    }
    code.push_str("];\n");
    std::fs::write(
        Path::new(&std::env::var("OUT_DIR")?).join("help_articles.rs"),
        code,
    )?;
    Ok(())
}
