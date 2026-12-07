//! `cargo run -p tyde-project --example check -- <project dir> [content.typ ...]`
//!
//! Prints what TyDE sees in a project: its components, its tokens, the index's problems, and
//! for each content file the constructs that fall outside the subset Flow view edits visually.

use std::path::Path;

use tyde_project::{Discovery, Project};

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .expect("usage: check <project dir> [content.typ ...]");
    let project = match Project::discover(Path::new(&dir)) {
        Discovery::Project(project) => project,
        Discovery::Plain { folder, reason } => {
            println!("not a TyDE project ({}): {reason}", folder.display());
            std::process::exit(1);
        }
    };
    let index = project.index();
    println!("components ({}):", index.components.len());
    for component in &index.components {
        let params: Vec<String> = component
            .params
            .iter()
            .map(|p| format!("{}: {:?}", p.name, p.kind))
            .collect();
        println!("  {}({})", component.name, params.join(", "));
    }
    println!("tokens ({}):", index.tokens.len());
    for token in &index.tokens {
        println!("  {} = {} ({:?})", token.key, token.value, token.kind);
    }
    for problem in &index.problems {
        println!("problem: {problem}");
    }
    let mut total = 0;
    for file in args {
        let text = std::fs::read_to_string(&file).expect("content file is readable");
        for diagnostic in index.check_content(&text) {
            total += 1;
            let line = text[..diagnostic.range.start].matches('\n').count() + 1;
            println!(
                "{file}:{line}: {:?}: {}",
                diagnostic.kind, diagnostic.message
            );
        }
    }
    println!("{total} construct(s) outside the Flow subset");
}
