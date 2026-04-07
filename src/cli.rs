use std::path::PathBuf;

use clap::Parser;

use crate::RunOptions;

/// Parses command-line arguments for the Markdown API generator.
#[derive(Debug, Parser)]
#[command(
    name = "mddoc",
    version,
    about = "Generate Markdown API documentation from stable Rust source parsing"
)]
pub struct Cli {
    /// The `Cargo.toml` file that should be documented.
    #[arg(long, default_value = "Cargo.toml")]
    pub manifest_path: PathBuf,
    /// The package to document when the manifest is a workspace.
    #[arg(long)]
    pub package: Option<String>,
    /// The binary target to document.
    #[arg(long)]
    pub bin: Option<String>,
    /// Forces documentation of the library target.
    #[arg(long)]
    pub lib: bool,
    /// The directory that will receive generated Markdown files.
    #[arg(short, long, default_value = "target/mddoc")]
    pub output_dir: PathBuf,
    /// Includes private items, mirroring `cargo doc --document-private-items`.
    #[arg(long)]
    pub document_private_items: bool,
    /// Requests dependency documentation generation.
    ///
    /// The current stable source parser does not support this mode yet.
    #[arg(long)]
    pub deps: bool,
}

impl Cli {
    /// Converts parsed arguments into the generator's internal run options.
    pub fn into_options(self) -> RunOptions {
        RunOptions {
            manifest_path: self.manifest_path,
            package: self.package,
            bin: self.bin,
            lib: self.lib,
            output_dir: self.output_dir,
            document_private_items: self.document_private_items,
            include_dependencies: self.deps,
        }
    }
}
