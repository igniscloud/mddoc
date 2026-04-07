#![forbid(unsafe_code)]

mod cargo_target;
pub mod cli;
mod markdown;
mod model;
mod parser;

use std::path::PathBuf;

use anyhow::Result;
use cargo_target::resolve_target;
use markdown::render_markdown;
use parser::parse_crate;

pub use cargo_target::ResolvedTarget;
pub use cli::Cli;

/// Describes a single Markdown generation run.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// The `Cargo.toml` that should be documented.
    pub manifest_path: PathBuf,
    /// The package to document when the manifest belongs to a workspace.
    pub package: Option<String>,
    /// The binary target to document.
    pub bin: Option<String>,
    /// Whether the library target should be documented.
    pub lib: bool,
    /// The output directory that will receive generated Markdown files.
    pub output_dir: PathBuf,
    /// Whether private items should be included.
    pub document_private_items: bool,
    /// Whether dependency crates should be documented as well.
    ///
    /// The current stable parser only supports the selected local crate target.
    pub include_dependencies: bool,
}

/// Reports the main files produced by a successful generation run.
#[derive(Clone, Debug)]
pub struct GenerationOutcome {
    /// The root directory that contains the generated Markdown pages.
    pub output_dir: PathBuf,
    /// The root Markdown page for the documented crate.
    pub root_page: PathBuf,
    /// The number of Markdown pages written to disk.
    pub page_count: usize,
}

/// Generates Markdown API documentation for the selected Rust target.
pub fn run(options: &RunOptions) -> Result<GenerationOutcome> {
    let target = resolve_target(options)?;
    let crate_model = parse_crate(&target, options.document_private_items)?;
    let rendered = render_markdown(&crate_model, &options.output_dir)?;

    Ok(GenerationOutcome {
        output_dir: options.output_dir.clone(),
        root_page: rendered.root_page,
        page_count: rendered.page_count,
    })
}
