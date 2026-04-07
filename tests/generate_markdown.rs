use std::path::PathBuf;

use anyhow::Result;
use tempfile::TempDir;

use mddoc::{RunOptions, run};

/// Generates Markdown for the fixture crate and validates the emitted pages.
#[test]
fn generates_markdown_pages_for_public_api_items() -> Result<()> {
    let fixture_manifest = fixture_manifest("demo_crate");
    let output_dir = TempDir::new()?;
    let output_path = output_dir.path().to_path_buf();

    let outcome = run(&RunOptions {
        manifest_path: fixture_manifest,
        package: None,
        bin: None,
        lib: true,
        output_dir: output_path.clone(),
        document_private_items: false,
        include_dependencies: false,
    })?;

    let root_page = std::fs::read_to_string(output_path.join("index.md"))?;
    assert!(root_page.contains("# module demo_crate"));
    assert!(root_page.contains("[`demo`](demo/index.md)"));
    assert!(root_page.contains("[`Thing`](demo/PublicThing.md)"));
    assert!(root_page.contains("[`DescribeTrait`](demo/Describable.md)"));
    assert!(!root_page.contains("hidden_by_cfg"));

    let struct_page = std::fs::read_to_string(output_path.join("demo/PublicThing.md"))?;
    assert!(struct_page.contains("Stores a string value for demonstration purposes."));
    assert!(struct_page.contains("## Fields"));
    assert!(struct_page.contains("## Inherent Implementations"));
    assert!(struct_page.contains("Creates a new value wrapper."));

    let trait_page = std::fs::read_to_string(output_path.join("demo/Describable.md"))?;
    assert!(trait_page.contains("## Associated Items"));
    assert!(trait_page.contains("Returns a human-readable label."));
    assert!(trait_page.contains("## Implementors"));

    let module_page = std::fs::read_to_string(output_path.join("demo/index.md"))?;
    assert!(!module_page.contains("DISABLED"));

    assert_eq!(outcome.root_page, output_path.join("index.md"));
    assert!(outcome.page_count >= 5);
    Ok(())
}

/// Resolves a fixture manifest from the repository root.
fn fixture_manifest(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
        .join("Cargo.toml")
}
