use anyhow::Result;
use clap::Parser;

use mddoc::{Cli, run};

/// Parses CLI arguments and generates Markdown documentation.
fn main() -> Result<()> {
    let outcome = run(&Cli::parse().into_options())?;
    println!(
        "generated {} pages in {} (root: {})",
        outcome.page_count,
        outcome.output_dir.display(),
        outcome.root_page.display()
    );
    Ok(())
}
