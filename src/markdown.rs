use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow};

use crate::model::{
    ApiAssocItem, ApiCrate, ApiEnum, ApiField, ApiImpl, ApiItem, ApiLeafItem, ApiModule, ApiPage,
    ApiStruct, ApiTrait, ApiUnion, ApiUse,
};

/// Reports the output files produced by the Markdown renderer.
pub struct RenderedDocs {
    /// The root page of the generated Markdown tree.
    pub root_page: PathBuf,
    /// The total number of Markdown files written.
    pub page_count: usize,
}

/// Renders a parsed crate model into a directory of Markdown pages.
pub fn render_markdown(crate_model: &ApiCrate, output_dir: &Path) -> Result<RenderedDocs> {
    let mut renderer = MarkdownRenderer::new(crate_model, output_dir);
    renderer.render()
}

/// Holds the shared state required while rendering one crate.
struct MarkdownRenderer<'a> {
    /// The parsed crate model being rendered.
    crate_model: &'a ApiCrate,
    /// The destination directory for generated Markdown pages.
    output_dir: &'a Path,
    /// The output path assigned to each page-backed item.
    page_paths: HashMap<String, PathBuf>,
}

/// Names the grouped sections used on module index pages.
enum ModuleSection {
    /// Nested modules.
    Modules,
    /// Structs, enums, unions, and type aliases.
    Types,
    /// Traits.
    Traits,
    /// Free-standing functions.
    Functions,
    /// Constants and statics.
    Values,
    /// Re-exports.
    ReExports,
}

impl ModuleSection {
    /// Returns the display title for one module section.
    fn title(&self) -> &'static str {
        match self {
            Self::Modules => "Modules",
            Self::Types => "Types",
            Self::Traits => "Traits",
            Self::Functions => "Functions",
            Self::Values => "Values",
            Self::ReExports => "Re-exports",
        }
    }
}

impl<'a> MarkdownRenderer<'a> {
    /// Creates a renderer for one parsed crate.
    fn new(crate_model: &'a ApiCrate, output_dir: &'a Path) -> Self {
        Self {
            crate_model,
            output_dir,
            page_paths: HashMap::new(),
        }
    }

    /// Writes every page for the crate to disk.
    fn render(&mut self) -> Result<RenderedDocs> {
        fs::create_dir_all(self.output_dir)
            .with_context(|| format!("failed to create {}", self.output_dir.display()))?;

        self.collect_page_paths_for_module(&self.crate_model.root)?;
        self.write_module(&self.crate_model.root)?;

        let root_key = self.crate_model.root.page.path.join("::");
        let root_page = self
            .page_paths
            .get(&root_key)
            .cloned()
            .ok_or_else(|| anyhow!("root page path is missing"))?;

        Ok(RenderedDocs {
            root_page,
            page_count: self.page_paths.len(),
        })
    }

    /// Assigns output paths to one module and all of its descendants.
    fn collect_page_paths_for_module(&mut self, module: &ApiModule) -> Result<()> {
        self.page_paths.insert(
            module.page.path.join("::"),
            self.output_path_for_page(&module.page, true)?,
        );
        for item in &module.items {
            match item {
                ApiItem::Module(child) => self.collect_page_paths_for_module(child)?,
                ApiItem::Use(_) => {}
                _ => {
                    if let Some(page) = item.page() {
                        self.page_paths.insert(
                            page.path.join("::"),
                            self.output_path_for_page(page, false)?,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Writes one module page and recursively writes its child pages.
    fn write_module(&self, module: &ApiModule) -> Result<()> {
        self.write_page(&module.page, self.render_module_page(module)?)?;
        for item in &module.items {
            match item {
                ApiItem::Module(child) => self.write_module(child)?,
                ApiItem::Struct(item) => {
                    self.write_page(&item.page, self.render_struct_page(item)?)?
                }
                ApiItem::Enum(item) => self.write_page(&item.page, self.render_enum_page(item)?)?,
                ApiItem::Trait(item) => {
                    self.write_page(&item.page, self.render_trait_page(item)?)?
                }
                ApiItem::Union(item) => {
                    self.write_page(&item.page, self.render_union_page(item)?)?
                }
                ApiItem::Function(item) => {
                    self.write_page(&item.page, self.render_leaf_page(item, "function")?)?
                }
                ApiItem::TypeAlias(item) => {
                    self.write_page(&item.page, self.render_leaf_page(item, "type alias")?)?
                }
                ApiItem::Constant(item) => {
                    self.write_page(&item.page, self.render_leaf_page(item, "constant")?)?
                }
                ApiItem::Static(item) => {
                    self.write_page(&item.page, self.render_leaf_page(item, "static")?)?
                }
                ApiItem::Use(_) => {}
            }
        }
        Ok(())
    }

    /// Writes one rendered Markdown page to disk.
    fn write_page(&self, page: &ApiPage, markdown: String) -> Result<()> {
        let output_path = self.page_path(page)?;
        if let Some(parent) = output_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        fs::write(&output_path, markdown)
            .with_context(|| format!("failed to write {}", output_path.display()))
    }

    /// Renders one module index page.
    fn render_module_page(&self, module: &ApiModule) -> Result<String> {
        let current_page = self.page_path(&module.page)?;
        let mut buffer = String::new();
        self.push_title(&mut buffer, "module", &module.page);
        self.push_signature(&mut buffer, &module.page.signature);
        self.push_docs(&mut buffer, &module.page.docs, None);

        for section in [
            ModuleSection::Modules,
            ModuleSection::Types,
            ModuleSection::Traits,
            ModuleSection::Functions,
            ModuleSection::Values,
            ModuleSection::ReExports,
        ] {
            let entries = module_entries_for_section(module, &section);
            if entries.is_empty() {
                continue;
            }

            buffer.push_str(&format!("## {}\n\n", section.title()));
            for item in entries {
                match item {
                    ModuleEntry::Page(item) => {
                        buffer.push_str(&self.link_entry(&current_page, item)?);
                    }
                    ModuleEntry::Use(item) => {
                        buffer.push_str(&self.use_entry(&current_page, item));
                    }
                }
                buffer.push('\n');
            }
            buffer.push('\n');
        }

        Ok(buffer)
    }

    /// Renders one struct page.
    fn render_struct_page(&self, item: &ApiStruct) -> Result<String> {
        let mut buffer = self.render_page_header("struct", &item.page);
        self.push_field_section(&mut buffer, &item.fields);
        let (inherent, trait_impls) = split_impls(&item.impls);
        self.push_impl_section(&mut buffer, "Inherent Implementations", &inherent);
        self.push_impl_section(&mut buffer, "Trait Implementations", &trait_impls);
        Ok(buffer)
    }

    /// Renders one enum page.
    fn render_enum_page(&self, item: &ApiEnum) -> Result<String> {
        let mut buffer = self.render_page_header("enum", &item.page);
        if !item.variants.is_empty() {
            buffer.push_str("## Variants\n\n");
            for variant in &item.variants {
                buffer.push_str(&format!("### `{}`\n\n", variant.name));
                self.push_code_block(&mut buffer, &variant.signature);
                self.push_docs(&mut buffer, &variant.docs, Some("No documentation."));
                self.push_field_section(&mut buffer, &variant.fields);
            }
        }
        let (inherent, trait_impls) = split_impls(&item.impls);
        self.push_impl_section(&mut buffer, "Inherent Implementations", &inherent);
        self.push_impl_section(&mut buffer, "Trait Implementations", &trait_impls);
        Ok(buffer)
    }

    /// Renders one trait page.
    fn render_trait_page(&self, item: &ApiTrait) -> Result<String> {
        let mut buffer = self.render_page_header("trait", &item.page);
        if !item.items.is_empty() {
            buffer.push_str("## Associated Items\n\n");
            for assoc_item in &item.items {
                self.push_assoc_item(&mut buffer, assoc_item, 3);
            }
        }
        self.push_impl_section(&mut buffer, "Implementors", &item.implementors);
        Ok(buffer)
    }

    /// Renders one union page.
    fn render_union_page(&self, item: &ApiUnion) -> Result<String> {
        let mut buffer = self.render_page_header("union", &item.page);
        self.push_field_section(&mut buffer, &item.fields);
        let (inherent, trait_impls) = split_impls(&item.impls);
        self.push_impl_section(&mut buffer, "Inherent Implementations", &inherent);
        self.push_impl_section(&mut buffer, "Trait Implementations", &trait_impls);
        Ok(buffer)
    }

    /// Renders one simple leaf page.
    fn render_leaf_page(&self, item: &ApiLeafItem, kind: &str) -> Result<String> {
        Ok(self.render_page_header(kind, &item.page))
    }

    /// Renders the shared header for one page-backed item.
    fn render_page_header(&self, kind: &str, page: &ApiPage) -> String {
        let mut buffer = String::new();
        self.push_title(&mut buffer, kind, page);
        self.push_signature(&mut buffer, &page.signature);
        self.push_docs(&mut buffer, &page.docs, Some("No documentation."));
        buffer
    }

    /// Adds a page title.
    fn push_title(&self, buffer: &mut String, kind: &str, page: &ApiPage) {
        buffer.push_str("# ");
        buffer.push_str(kind);
        buffer.push(' ');
        buffer.push_str(&page.path.join("::"));
        buffer.push_str("\n\n");
    }

    /// Adds a Rust code block for a signature when available.
    fn push_signature(&self, buffer: &mut String, signature: &Option<String>) {
        if let Some(signature) = signature {
            self.push_code_block(buffer, signature);
        }
    }

    /// Adds a Rust code block with the provided declaration.
    fn push_code_block(&self, buffer: &mut String, code: &str) {
        buffer.push_str("```rust\n");
        buffer.push_str(code.trim());
        buffer.push_str("\n```\n\n");
    }

    /// Adds Markdown docs text or a fallback placeholder.
    fn push_docs(&self, buffer: &mut String, docs: &Option<String>, fallback: Option<&str>) {
        match docs.as_deref() {
            Some(docs) if !docs.trim().is_empty() => {
                buffer.push_str(docs.trim());
                buffer.push_str("\n\n");
            }
            _ => {
                if let Some(fallback) = fallback {
                    buffer.push_str(fallback);
                    buffer.push_str("\n\n");
                }
            }
        }
    }

    /// Adds a fields section when the item exposes fields.
    fn push_field_section(&self, buffer: &mut String, fields: &[ApiField]) {
        if fields.is_empty() {
            return;
        }

        buffer.push_str("## Fields\n\n");
        for field in fields {
            buffer.push_str(&format!("### `{}`\n\n", field.name));
            self.push_code_block(buffer, &field.signature);
            self.push_docs(buffer, &field.docs, Some("No documentation."));
        }
    }

    /// Adds an associated item heading and content.
    fn push_assoc_item(&self, buffer: &mut String, item: &ApiAssocItem, level: usize) {
        let hashes = "#".repeat(level);
        buffer.push_str(&format!("{hashes} `{}`\n\n", item.name));
        self.push_code_block(buffer, &item.signature);
        self.push_docs(buffer, &item.docs, Some("No documentation."));
    }

    /// Adds an impl section when impl blocks are available.
    fn push_impl_section(&self, buffer: &mut String, title: &str, impls: &[ApiImpl]) {
        if impls.is_empty() {
            return;
        }

        buffer.push_str(&format!("## {title}\n\n"));
        for impl_block in impls {
            buffer.push_str(&format!(
                "### `{}`\n\n",
                collapse_whitespace(&impl_block.signature)
            ));
            self.push_code_block(buffer, &impl_block.signature);
            self.push_docs(buffer, &impl_block.docs, None);
            for assoc_item in &impl_block.items {
                self.push_assoc_item(buffer, assoc_item, 4);
            }
        }
    }

    /// Builds a list entry for a page-backed item.
    fn link_entry(&self, current_page: &Path, item: &ApiItem) -> Result<String> {
        let page = item
            .page()
            .ok_or_else(|| anyhow!("expected a page-backed item"))?;
        let target = self.page_path(page)?;
        let summary = summarize_docs(&page.docs);
        let href = relative_path(current_page, &target);
        let mut entry = format!("- [`{}`]({href}) ({})", page.name, item.kind_name());
        if let Some(summary) = summary {
            entry.push_str(&format!(": {summary}"));
        }
        Ok(entry)
    }

    /// Builds a list entry for a re-export item.
    fn use_entry(&self, current_page: &Path, item: &ApiUse) -> String {
        let mut entry = String::from("- ");
        if let Some(target_path) = &item.target_path {
            if let Some(target_page) = self.page_paths.get(&target_path.join("::")) {
                let href = relative_path(current_page, target_page);
                entry.push_str(&format!("[`{}`]({href})", item.name));
            } else {
                entry.push_str(&format!("`{}`", item.name));
            }
        } else {
            entry.push_str(&format!("`{}`", item.name));
        }
        entry.push_str(&format!(" (`{}`)", item.signature));
        if let Some(summary) = summarize_docs(&item.docs) {
            entry.push_str(&format!(": {summary}"));
        }
        entry
    }

    /// Returns the output path assigned to one page.
    fn page_path(&self, page: &ApiPage) -> Result<PathBuf> {
        self.page_paths
            .get(&page.path.join("::"))
            .cloned()
            .ok_or_else(|| anyhow!("missing output path for {}", page.path.join("::")))
    }

    /// Computes the output path for one page-backed item.
    fn output_path_for_page(&self, page: &ApiPage, is_module: bool) -> Result<PathBuf> {
        if page.path.is_empty() {
            return Err(anyhow!("page path may not be empty"));
        }
        if page.path.len() == 1 {
            return Ok(self.output_dir.join("index.md"));
        }

        let mut segments = page.path[1..].to_vec();
        if is_module {
            Ok(self
                .output_dir
                .join(PathBuf::from_iter(segments))
                .join("index.md"))
        } else {
            let name = segments
                .pop()
                .ok_or_else(|| anyhow!("missing terminal path segment"))?;
            Ok(self
                .output_dir
                .join(PathBuf::from_iter(segments))
                .join(format!("{name}.md")))
        }
    }
}

/// Represents one entry that can appear in a module section.
enum ModuleEntry<'a> {
    /// A page-backed child item.
    Page(&'a ApiItem),
    /// A public `use` re-export.
    Use(&'a ApiUse),
}

/// Returns the items that belong in one module section.
fn module_entries_for_section<'a>(
    module: &'a ApiModule,
    section: &ModuleSection,
) -> Vec<ModuleEntry<'a>> {
    module
        .items
        .iter()
        .filter_map(|item| match (section, item) {
            (ModuleSection::Modules, ApiItem::Module(_))
            | (ModuleSection::Types, ApiItem::Struct(_))
            | (ModuleSection::Types, ApiItem::Enum(_))
            | (ModuleSection::Types, ApiItem::Union(_))
            | (ModuleSection::Types, ApiItem::TypeAlias(_))
            | (ModuleSection::Traits, ApiItem::Trait(_))
            | (ModuleSection::Functions, ApiItem::Function(_))
            | (ModuleSection::Values, ApiItem::Constant(_))
            | (ModuleSection::Values, ApiItem::Static(_)) => Some(ModuleEntry::Page(item)),
            (ModuleSection::ReExports, ApiItem::Use(item)) => Some(ModuleEntry::Use(item)),
            _ => None,
        })
        .collect()
}

/// Splits a list of impl blocks into inherent and trait implementations.
fn split_impls(impls: &[ApiImpl]) -> (Vec<ApiImpl>, Vec<ApiImpl>) {
    let mut inherent = Vec::new();
    let mut trait_impls = Vec::new();
    for impl_block in impls {
        if impl_block.is_trait_impl {
            trait_impls.push(impl_block.clone());
        } else {
            inherent.push(impl_block.clone());
        }
    }
    (inherent, trait_impls)
}

/// Returns the first paragraph or line from an item's docs.
fn summarize_docs(docs: &Option<String>) -> Option<String> {
    let docs = docs.as_deref()?.trim();
    if docs.is_empty() {
        return None;
    }
    docs.split("\n\n")
        .next()
        .and_then(|paragraph| paragraph.lines().next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Collapses multiline declarations into a single line for headings.
fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Computes the relative Markdown link from one file to another.
fn relative_path(from_file: &Path, to_file: &Path) -> String {
    let from_dir = from_file.parent().unwrap_or_else(|| Path::new(""));
    let from_components = normalize_components(from_dir);
    let to_components = normalize_components(to_file);

    let common = from_components
        .iter()
        .zip(&to_components)
        .take_while(|(left, right)| left == right)
        .count();

    let mut parts = Vec::new();
    for _ in common..from_components.len() {
        parts.push("..".to_owned());
    }
    for component in to_components.into_iter().skip(common) {
        parts.push(component);
    }

    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

/// Converts a path into a list of normalized string components.
fn normalize_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}
