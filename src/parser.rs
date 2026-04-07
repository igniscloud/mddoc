use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use quote::ToTokens;
use syn::Token;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Expr, ExprLit, Fields, File, ImplItem, Item, ItemConst, ItemEnum, ItemFn, ItemImpl,
    ItemMod, ItemStatic, ItemStruct, ItemTrait, ItemType, ItemUnion, Lit, Meta, TraitItem, Type,
    UseTree, Visibility,
};

use crate::model::{
    ApiAssocItem, ApiCrate, ApiEnum, ApiField, ApiImpl, ApiItem, ApiLeafItem, ApiModule, ApiPage,
    ApiStruct, ApiTrait, ApiUnion, ApiUse, ApiVariant,
};
use crate::{ResolvedTarget, cargo_target::CfgContext};

/// Parses a cargo target into the crate model used by the Markdown renderer.
pub fn parse_crate(target: &ResolvedTarget, include_private: bool) -> Result<ApiCrate> {
    let mut parser =
        SourceParser::new(target.crate_name.clone(), include_private).with_cfg(target.cfg.clone());
    parser.parse_root_module(&target.source_path)?;
    parser.attach_impls();

    Ok(ApiCrate {
        root: parser.root_module,
    })
}

/// Holds parser state while recursively walking Rust source files.
struct SourceParser {
    /// The crate name used as the root path segment.
    crate_name: String,
    /// Whether private items should be retained.
    include_private: bool,
    /// The cfg context used to approximate cargo's active item set.
    cfg: CfgContext,
    /// All impl blocks that need to be attached after parsing declarations.
    pending_impls: Vec<PendingImpl>,
    /// The parsed root module that is updated in place during post-processing.
    root_module: ApiModule,
}

/// Captures one local path together with the module context used to resolve it.
#[derive(Clone)]
struct PendingPath {
    /// The module path that was active when the path was parsed.
    module_path: Vec<String>,
    /// The raw syntactic path from the source code.
    path: syn::Path,
}

/// Stores an impl block before it is attached to its target type and trait pages.
#[derive(Clone)]
struct PendingImpl {
    /// The local type targeted by the impl, if it can be represented as a path.
    self_target: Option<PendingPath>,
    /// The local trait targeted by the impl, if any.
    trait_target: Option<PendingPath>,
    /// The rendered impl block data.
    impl_block: ApiImpl,
}

/// Identifies which page kind a fully-qualified path refers to.
#[derive(Clone, Copy, Eq, PartialEq)]
enum DeclKind {
    /// A struct, enum, or union page.
    Type,
    /// A trait page.
    Trait,
}

impl SourceParser {
    /// Creates a fresh parser for one crate.
    fn new(crate_name: String, include_private: bool) -> Self {
        let root_page = ApiPage {
            name: crate_name.clone(),
            path: vec![crate_name.clone()],
            signature: None,
            docs: None,
        };

        Self {
            crate_name,
            include_private,
            cfg: CfgContext {
                active_features: Default::default(),
                target_arch: String::new(),
                target_os: String::new(),
                target_family: None,
                target_pointer_width: String::new(),
                target_endian: String::new(),
            },
            pending_impls: Vec::new(),
            root_module: ApiModule {
                page: root_page,
                items: Vec::new(),
            },
        }
    }

    /// Creates a parser with an explicit cfg context.
    fn with_cfg(mut self, cfg: CfgContext) -> Self {
        self.cfg = cfg;
        self
    }

    /// Parses the crate root module from its source file.
    fn parse_root_module(&mut self, source_path: &Path) -> Result<&ApiModule> {
        let parsed = self.parse_file_module(
            source_path,
            vec![self.crate_name.clone()],
            None,
            None,
            source_path
                .parent()
                .ok_or_else(|| {
                    anyhow!(
                        "source file {} does not have a parent directory",
                        source_path.display()
                    )
                })?
                .to_path_buf(),
        )?;
        self.root_module = parsed;
        Ok(&self.root_module)
    }

    /// Parses one module whose items live in a source file.
    fn parse_file_module(
        &mut self,
        file_path: &Path,
        module_path: Vec<String>,
        declaration_docs: Option<String>,
        declaration_signature: Option<String>,
        descendant_dir: PathBuf,
    ) -> Result<ApiModule> {
        let source = fs::read_to_string(file_path)
            .with_context(|| format!("failed to read {}", file_path.display()))?;
        let parsed = syn::parse_file(&source)
            .with_context(|| format!("failed to parse {}", file_path.display()))?;

        let docs = merge_docs(declaration_docs, extract_docs(&parsed.attrs));
        let items = self.parse_items(&parsed, &module_path, &descendant_dir)?;
        let name = module_path
            .last()
            .cloned()
            .ok_or_else(|| anyhow!("module path may not be empty"))?;

        Ok(ApiModule {
            page: ApiPage {
                name,
                path: module_path,
                signature: declaration_signature,
                docs,
            },
            items,
        })
    }

    /// Parses the documented child items of one source file or inline module.
    fn parse_items(
        &mut self,
        file: &File,
        module_path: &[String],
        descendant_dir: &Path,
    ) -> Result<Vec<ApiItem>> {
        let mut items = Vec::new();
        for item in &file.items {
            if is_doc_hidden(item.attrs()) || !is_cfg_active(item.attrs(), &self.cfg) {
                continue;
            }

            match item {
                Item::Mod(module) => {
                    if !is_visible(&module.vis, self.include_private) {
                        continue;
                    }
                    items.push(ApiItem::Module(self.parse_module_item(
                        module,
                        module_path,
                        descendant_dir,
                    )?));
                }
                Item::Struct(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Struct(self.parse_struct(item, module_path)));
                }
                Item::Enum(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Enum(self.parse_enum(item, module_path)));
                }
                Item::Trait(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Trait(self.parse_trait(item, module_path)));
                }
                Item::Union(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Union(self.parse_union(item, module_path)));
                }
                Item::Fn(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Function(self.parse_function(item, module_path)));
                }
                Item::Type(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::TypeAlias(self.parse_type_alias(item, module_path)));
                }
                Item::Const(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Constant(self.parse_const(item, module_path)));
                }
                Item::Static(item) if is_visible(&item.vis, self.include_private) => {
                    items.push(ApiItem::Static(self.parse_static(item, module_path)));
                }
                Item::Use(item) if is_visible(&item.vis, self.include_private) => {
                    items.extend(
                        self.parse_use(item, module_path)
                            .into_iter()
                            .map(ApiItem::Use),
                    );
                }
                Item::Impl(item) => {
                    if let Some(pending_impl) = self.parse_impl(item, module_path) {
                        self.pending_impls.push(pending_impl);
                    }
                }
                _ => {}
            }
        }

        Ok(items)
    }

    /// Parses one `mod` item, loading an external file when needed.
    fn parse_module_item(
        &mut self,
        module: &ItemMod,
        parent_path: &[String],
        parent_descendant_dir: &Path,
    ) -> Result<ApiModule> {
        let module_name = module.ident.to_string();
        let mut module_path = parent_path.to_vec();
        module_path.push(module_name.clone());
        let declaration_docs = extract_docs(&module.attrs);
        let declaration_signature = Some(module_signature(module));

        if let Some((_, inline_items)) = &module.content {
            let inline_file = File {
                shebang: None,
                attrs: Vec::new(),
                items: inline_items.clone(),
            };
            let docs = declaration_docs;
            let items = self.parse_items(
                &inline_file,
                &module_path,
                &parent_descendant_dir.join(&module_name),
            )?;
            return Ok(ApiModule {
                page: ApiPage {
                    name: module_name,
                    path: module_path,
                    signature: declaration_signature,
                    docs,
                },
                items,
            });
        }

        let file_path = resolve_module_file(module, parent_descendant_dir)?;
        let descendant_dir = module_descendant_dir(&file_path);
        self.parse_file_module(
            &file_path,
            module_path,
            declaration_docs,
            declaration_signature,
            descendant_dir,
        )
    }

    /// Parses one public struct declaration.
    fn parse_struct(&self, item: &ItemStruct, module_path: &[String]) -> ApiStruct {
        ApiStruct {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(struct_signature(item)),
                extract_docs(&item.attrs),
            ),
            fields: parse_fields(&item.fields, self.include_private, &self.cfg),
            impls: Vec::new(),
        }
    }

    /// Parses one public enum declaration.
    fn parse_enum(&self, item: &ItemEnum, module_path: &[String]) -> ApiEnum {
        let variants = item
            .variants
            .iter()
            .filter(|variant| is_cfg_active(&variant.attrs, &self.cfg))
            .map(|variant| parse_variant(variant, &self.cfg))
            .collect();
        ApiEnum {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(enum_signature(item)),
                extract_docs(&item.attrs),
            ),
            variants,
            impls: Vec::new(),
        }
    }

    /// Parses one public trait declaration.
    fn parse_trait(&self, item: &ItemTrait, module_path: &[String]) -> ApiTrait {
        let items = item
            .items
            .iter()
            .filter_map(|item| parse_trait_assoc_item(item, &self.cfg))
            .collect();
        ApiTrait {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(trait_signature(item)),
                extract_docs(&item.attrs),
            ),
            items,
            implementors: Vec::new(),
        }
    }

    /// Parses one public union declaration.
    fn parse_union(&self, item: &ItemUnion, module_path: &[String]) -> ApiUnion {
        ApiUnion {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(union_signature(item)),
                extract_docs(&item.attrs),
            ),
            fields: item
                .fields
                .named
                .iter()
                .filter(|field| {
                    is_visible(&field.vis, self.include_private)
                        && is_cfg_active(&field.attrs, &self.cfg)
                })
                .enumerate()
                .map(|(index, field)| parse_named_field(index, field))
                .collect(),
            impls: Vec::new(),
        }
    }

    /// Parses one public free function.
    fn parse_function(&self, item: &ItemFn, module_path: &[String]) -> ApiLeafItem {
        ApiLeafItem {
            page: page_from_item(
                item.sig.ident.to_string(),
                module_path,
                Some(function_signature(&item.vis, &item.sig)),
                extract_docs(&item.attrs),
            ),
        }
    }

    /// Parses one public type alias.
    fn parse_type_alias(&self, item: &ItemType, module_path: &[String]) -> ApiLeafItem {
        ApiLeafItem {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(type_alias_signature(item)),
                extract_docs(&item.attrs),
            ),
        }
    }

    /// Parses one public constant.
    fn parse_const(&self, item: &ItemConst, module_path: &[String]) -> ApiLeafItem {
        ApiLeafItem {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(const_signature(item)),
                extract_docs(&item.attrs),
            ),
        }
    }

    /// Parses one public static item.
    fn parse_static(&self, item: &ItemStatic, module_path: &[String]) -> ApiLeafItem {
        ApiLeafItem {
            page: page_from_item(
                item.ident.to_string(),
                module_path,
                Some(static_signature(item)),
                extract_docs(&item.attrs),
            ),
        }
    }

    /// Parses one public `use` declaration.
    fn parse_use(&self, item: &syn::ItemUse, module_path: &[String]) -> Vec<ApiUse> {
        flatten_use_tree(&item.tree, Vec::new())
            .into_iter()
            .map(|entry| ApiUse {
                name: entry.name,
                signature: format!(
                    "{}use {};",
                    visibility_prefix(&item.vis),
                    entry.rendered_path
                ),
                docs: extract_docs(&item.attrs),
                target_path: entry
                    .path_segments
                    .map(|segments| resolve_use_segments(segments, module_path)),
            })
            .collect()
    }

    /// Parses one impl block if it can be rendered approximately.
    fn parse_impl(&self, item: &ItemImpl, module_path: &[String]) -> Option<PendingImpl> {
        let is_trait_impl = item.trait_.is_some();
        let assoc_items = item
            .items
            .iter()
            .filter_map(|impl_item| {
                parse_impl_assoc_item(impl_item, self.include_private || is_trait_impl, &self.cfg)
            })
            .collect::<Vec<_>>();
        if assoc_items.is_empty() && extract_docs(&item.attrs).is_none() {
            return None;
        }

        Some(PendingImpl {
            self_target: impl_target_path(&item.self_ty, module_path),
            trait_target: item.trait_.as_ref().map(|(_, path, _)| PendingPath {
                module_path: module_path.to_vec(),
                path: path.clone(),
            }),
            impl_block: ApiImpl {
                signature: impl_signature(item),
                is_trait_impl,
                docs: extract_docs(&item.attrs),
                items: assoc_items,
            },
        })
    }

    /// Attaches all collected impl blocks to their corresponding page items.
    fn attach_impls(&mut self) {
        let mut index = HashMap::new();
        collect_decl_kinds_from_module(&self.root_module, &mut index);

        for pending_impl in self.pending_impls.clone() {
            if let Some(self_target) = pending_impl
                .self_target
                .as_ref()
                .and_then(|reference| resolve_local_path(reference, &index, &self.crate_name))
            {
                attach_impl_to_type(
                    &mut self.root_module,
                    &self_target,
                    pending_impl.impl_block.clone(),
                );
            }
            if let Some(trait_target) = pending_impl
                .trait_target
                .as_ref()
                .and_then(|reference| resolve_local_path(reference, &index, &self.crate_name))
            {
                attach_impl_to_trait(
                    &mut self.root_module,
                    &trait_target,
                    pending_impl.impl_block.clone(),
                );
            }
        }
    }
}

/// Builds one common page descriptor from parsed item data.
fn page_from_item(
    name: String,
    module_path: &[String],
    signature: Option<String>,
    docs: Option<String>,
) -> ApiPage {
    let mut path = module_path.to_vec();
    path.push(name.clone());
    ApiPage {
        name,
        path,
        signature,
        docs,
    }
}

/// Determines whether an item should be included based on its visibility.
fn is_visible(visibility: &Visibility, include_private: bool) -> bool {
    include_private || matches!(visibility, Visibility::Public(_))
}

/// Detects `#[doc(hidden)]` items that should not be rendered.
fn is_doc_hidden(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| match &attr.meta {
        Meta::List(list) if attr.path().is_ident("doc") => {
            list.tokens.to_string().replace(' ', "") == "(hidden)"
        }
        _ => false,
    })
}

/// Evaluates all `#[cfg(...)]` attributes attached to an item.
fn is_cfg_active(attrs: &[Attribute], cfg: &CfgContext) -> bool {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .all(|attr| attr_cfg_meta(attr).is_none_or(|meta| eval_cfg_meta(&meta, cfg)))
}

/// Parses the inner cfg predicate from one `#[cfg(...)]` attribute.
fn attr_cfg_meta(attr: &Attribute) -> Option<Meta> {
    let Meta::List(list) = &attr.meta else {
        return None;
    };
    syn::parse2::<Meta>(list.tokens.clone()).ok()
}

/// Evaluates one cfg predicate against the stable parser context.
fn eval_cfg_meta(meta: &Meta, cfg: &CfgContext) -> bool {
    match meta {
        Meta::Path(path) => path
            .get_ident()
            .map(|ident| eval_cfg_flag(&ident.to_string(), cfg))
            .unwrap_or(true),
        Meta::NameValue(name_value) => {
            let Some(name) = name_value.path.get_ident().map(ToString::to_string) else {
                return true;
            };
            let Expr::Lit(ExprLit {
                lit: Lit::Str(value),
                ..
            }) = &name_value.value
            else {
                return true;
            };
            eval_cfg_name_value(&name, &value.value(), cfg)
        }
        Meta::List(list) => {
            let Some(name) = list.path.get_ident().map(ToString::to_string) else {
                return true;
            };
            let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
            let nested = parser.parse2(list.tokens.clone()).unwrap_or_default();
            match name.as_str() {
                "all" => nested.iter().all(|meta| eval_cfg_meta(meta, cfg)),
                "any" => nested.iter().any(|meta| eval_cfg_meta(meta, cfg)),
                "not" => nested.first().is_none_or(|meta| !eval_cfg_meta(meta, cfg)),
                _ => true,
            }
        }
    }
}

/// Evaluates a flag-style cfg predicate such as `unix` or `test`.
fn eval_cfg_flag(name: &str, cfg: &CfgContext) -> bool {
    match name {
        "unix" => cfg.target_family.as_deref() == Some("unix"),
        "windows" => cfg.target_family.as_deref() == Some("windows"),
        "doc" => true,
        "test" => false,
        _ => true,
    }
}

/// Evaluates a key/value cfg predicate such as `feature = "serde"`.
fn eval_cfg_name_value(name: &str, value: &str, cfg: &CfgContext) -> bool {
    match name {
        "feature" => cfg.active_features.contains(value),
        "target_arch" => cfg.target_arch == value,
        "target_os" => cfg.target_os == value,
        "target_family" => cfg.target_family.as_deref() == Some(value),
        "target_endian" => cfg.target_endian == value,
        "target_pointer_width" => cfg.target_pointer_width == value,
        _ => true,
    }
}

/// Extracts rustdoc comment text from a set of attributes.
fn extract_docs(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("doc") {
            continue;
        }
        if let Meta::NameValue(name_value) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(value),
                ..
            }) = &name_value.value
        {
            let line = value.value();
            lines.push(
                line.strip_prefix(' ')
                    .map(ToOwned::to_owned)
                    .unwrap_or(line),
            );
        }
    }

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n").trim().to_owned())
    }
}

/// Merges declaration docs with module-file inner docs.
fn merge_docs(primary: Option<String>, secondary: Option<String>) -> Option<String> {
    match (primary, secondary) {
        (Some(primary), Some(secondary)) if !secondary.is_empty() => {
            Some(format!("{}\n\n{}", primary.trim(), secondary.trim()))
        }
        (Some(primary), None) => Some(primary),
        (None, Some(secondary)) => Some(secondary),
        (None, None) => None,
        (Some(primary), Some(_)) => Some(primary),
    }
}

/// Renders a token stream into a compact single-line string.
fn token_string<T: ToTokens>(value: &T) -> String {
    value.to_token_stream().to_string()
}

/// Formats one visibility token stream.
fn visibility_prefix(visibility: &Visibility) -> String {
    let rendered = token_string(visibility);
    if rendered.is_empty() {
        String::new()
    } else {
        format!("{rendered} ")
    }
}

/// Formats the declaration signature of one module item.
fn module_signature(item: &ItemMod) -> String {
    format!(
        "{}mod {} {{ ... }}",
        visibility_prefix(&item.vis),
        item.ident
    )
}

/// Formats the declaration signature of one struct.
fn struct_signature(item: &ItemStruct) -> String {
    let head = format!(
        "{}struct {}{}",
        visibility_prefix(&item.vis),
        item.ident,
        token_string(&item.generics)
    );
    match &item.fields {
        Fields::Named(_) => format!("{head} {{ ... }}"),
        Fields::Unnamed(fields) => format!(
            "{head}({});",
            fields
                .unnamed
                .iter()
                .map(field_signature_body)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Fields::Unit => format!("{head};"),
    }
}

/// Formats the declaration signature of one enum.
fn enum_signature(item: &ItemEnum) -> String {
    format!(
        "{}enum {}{} {{ ... }}",
        visibility_prefix(&item.vis),
        item.ident,
        token_string(&item.generics)
    )
}

/// Formats the declaration signature of one trait.
fn trait_signature(item: &ItemTrait) -> String {
    let bounds = if item.supertraits.is_empty() {
        String::new()
    } else {
        format!(": {}", token_string(&item.supertraits))
    };
    format!(
        "{}{}trait {}{}{}",
        visibility_prefix(&item.vis),
        item.unsafety.map(|_| "unsafe ").unwrap_or(""),
        item.ident,
        token_string(&item.generics),
        bounds
    )
}

/// Formats the declaration signature of one union.
fn union_signature(item: &ItemUnion) -> String {
    format!(
        "{}union {}{} {{ ... }}",
        visibility_prefix(&item.vis),
        item.ident,
        token_string(&item.generics)
    )
}

/// Formats the declaration signature of one free function.
fn function_signature(visibility: &Visibility, signature: &syn::Signature) -> String {
    format!(
        "{}{}",
        visibility_prefix(visibility),
        token_string(signature)
    )
}

/// Formats the declaration signature of one type alias.
fn type_alias_signature(item: &ItemType) -> String {
    format!(
        "{}type {}{} = {};",
        visibility_prefix(&item.vis),
        item.ident,
        token_string(&item.generics),
        token_string(&item.ty)
    )
}

/// Formats the declaration signature of one constant.
fn const_signature(item: &ItemConst) -> String {
    format!(
        "{}const {}: {};",
        visibility_prefix(&item.vis),
        item.ident,
        token_string(&item.ty)
    )
}

/// Formats the declaration signature of one static item.
fn static_signature(item: &ItemStatic) -> String {
    let mutability = matches!(item.mutability, syn::StaticMutability::Mut(_))
        .then_some("mut ")
        .unwrap_or("");
    format!(
        "{}static {}{}: {};",
        visibility_prefix(&item.vis),
        mutability,
        item.ident,
        token_string(&item.ty)
    )
}

/// Parses the visible fields of one struct-like field list.
fn parse_fields(fields: &Fields, include_private: bool, cfg: &CfgContext) -> Vec<ApiField> {
    match fields {
        Fields::Named(fields) => fields
            .named
            .iter()
            .enumerate()
            .filter(|(_, field)| {
                is_visible(&field.vis, include_private) && is_cfg_active(&field.attrs, cfg)
            })
            .map(|(index, field)| parse_named_field(index, field))
            .collect(),
        Fields::Unnamed(fields) => fields
            .unnamed
            .iter()
            .enumerate()
            .filter(|(_, field)| {
                is_visible(&field.vis, include_private) && is_cfg_active(&field.attrs, cfg)
            })
            .map(|(index, field)| ApiField {
                name: format!("field {index}"),
                signature: field_signature_body(field),
                docs: extract_docs(&field.attrs),
            })
            .collect(),
        Fields::Unit => Vec::new(),
    }
}

/// Parses one named field into the renderer model.
fn parse_named_field(index: usize, field: &syn::Field) -> ApiField {
    ApiField {
        name: field
            .ident
            .as_ref()
            .map(|ident| ident.to_string())
            .unwrap_or_else(|| format!("field {index}")),
        signature: field_signature(field),
        docs: extract_docs(&field.attrs),
    }
}

/// Formats one named field signature.
fn field_signature(field: &syn::Field) -> String {
    let name = field
        .ident
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "_".to_owned());
    format!(
        "{}{}: {}",
        visibility_prefix(&field.vis),
        name,
        token_string(&field.ty)
    )
}

/// Formats the body of one tuple field.
fn field_signature_body(field: &syn::Field) -> String {
    format!(
        "{}{}",
        visibility_prefix(&field.vis),
        token_string(&field.ty)
    )
}

/// Parses one enum variant.
fn parse_variant(variant: &syn::Variant, cfg: &CfgContext) -> ApiVariant {
    let signature = match &variant.fields {
        Fields::Named(_) => format!("{} {{ ... }}", variant.ident),
        Fields::Unnamed(fields) => format!(
            "{}({})",
            variant.ident,
            fields
                .unnamed
                .iter()
                .map(field_signature_body)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Fields::Unit => variant.ident.to_string(),
    };

    ApiVariant {
        name: variant.ident.to_string(),
        signature,
        docs: extract_docs(&variant.attrs),
        fields: parse_fields(&variant.fields, true, cfg),
    }
}

/// Parses one trait associated item that should appear in documentation.
fn parse_trait_assoc_item(item: &TraitItem, cfg: &CfgContext) -> Option<ApiAssocItem> {
    match item {
        TraitItem::Fn(function) if is_cfg_active(&function.attrs, cfg) => Some(ApiAssocItem {
            name: function.sig.ident.to_string(),
            signature: trait_fn_signature(function),
            docs: extract_docs(&function.attrs),
        }),
        TraitItem::Const(constant) if is_cfg_active(&constant.attrs, cfg) => Some(ApiAssocItem {
            name: constant.ident.to_string(),
            signature: format!("const {}: {};", constant.ident, token_string(&constant.ty)),
            docs: extract_docs(&constant.attrs),
        }),
        TraitItem::Type(assoc_type) if is_cfg_active(&assoc_type.attrs, cfg) => {
            Some(ApiAssocItem {
                name: assoc_type.ident.to_string(),
                signature: format!("type {};", assoc_type.ident),
                docs: extract_docs(&assoc_type.attrs),
            })
        }
        _ => None,
    }
}

/// Formats one trait method signature.
fn trait_fn_signature(item: &syn::TraitItemFn) -> String {
    if item.default.is_some() {
        format!("{} {{ ... }}", token_string(&item.sig))
    } else {
        format!("{};", token_string(&item.sig))
    }
}

/// Parses one impl associated item that should appear in documentation.
fn parse_impl_assoc_item(
    item: &ImplItem,
    include_private: bool,
    cfg: &CfgContext,
) -> Option<ApiAssocItem> {
    match item {
        ImplItem::Fn(function)
            if is_visible(&function.vis, include_private)
                && is_cfg_active(&function.attrs, cfg) =>
        {
            Some(ApiAssocItem {
                name: function.sig.ident.to_string(),
                signature: function_signature(&function.vis, &function.sig),
                docs: extract_docs(&function.attrs),
            })
        }
        ImplItem::Const(constant)
            if is_visible(&constant.vis, include_private)
                && is_cfg_active(&constant.attrs, cfg) =>
        {
            Some(ApiAssocItem {
                name: constant.ident.to_string(),
                signature: format!(
                    "{}const {}: {};",
                    visibility_prefix(&constant.vis),
                    constant.ident,
                    token_string(&constant.ty)
                ),
                docs: extract_docs(&constant.attrs),
            })
        }
        ImplItem::Type(assoc_type)
            if is_visible(&assoc_type.vis, include_private)
                && is_cfg_active(&assoc_type.attrs, cfg) =>
        {
            Some(ApiAssocItem {
                name: assoc_type.ident.to_string(),
                signature: format!(
                    "{}type {} = ...;",
                    visibility_prefix(&assoc_type.vis),
                    assoc_type.ident
                ),
                docs: extract_docs(&assoc_type.attrs),
            })
        }
        _ => None,
    }
}

/// Stores one flattened leaf from a `use` tree.
struct FlattenedUseEntry {
    /// The imported name as it appears in the current module.
    name: String,
    /// The rendered path fragment without the leading `use`.
    rendered_path: String,
    /// The raw path segments that should be resolved to a local target page.
    path_segments: Option<Vec<String>>,
}

/// Flattens a possibly grouped use tree into leaf entries.
fn flatten_use_tree(tree: &UseTree, prefix: Vec<String>) -> Vec<FlattenedUseEntry> {
    match tree {
        UseTree::Name(name) => {
            let mut segments = prefix;
            segments.push(name.ident.to_string());
            vec![FlattenedUseEntry {
                name: name.ident.to_string(),
                rendered_path: segments.join("::"),
                path_segments: Some(segments),
            }]
        }
        UseTree::Rename(rename) => {
            let mut segments = prefix;
            segments.push(rename.ident.to_string());
            vec![FlattenedUseEntry {
                name: rename.rename.to_string(),
                rendered_path: format!("{} as {}", segments.join("::"), rename.rename),
                path_segments: Some(segments),
            }]
        }
        UseTree::Path(path) => {
            let mut prefix = prefix;
            prefix.push(path.ident.to_string());
            flatten_use_tree(&path.tree, prefix)
        }
        UseTree::Glob(_) => vec![FlattenedUseEntry {
            name: "*".to_owned(),
            rendered_path: if prefix.is_empty() {
                "*".to_owned()
            } else {
                format!("{}::*", prefix.join("::"))
            },
            path_segments: None,
        }],
        UseTree::Group(group) => group
            .items
            .iter()
            .flat_map(|tree| flatten_use_tree(tree, prefix.clone()))
            .collect(),
    }
}

/// Resolves a `use` path to an absolute crate-local path when possible.
fn resolve_use_segments(path_segments: Vec<String>, module_path: &[String]) -> Vec<String> {
    if path_segments.is_empty() {
        return module_path.to_vec();
    }

    let crate_root = module_path.first().cloned().into_iter().collect::<Vec<_>>();
    match path_segments.first().map(String::as_str) {
        Some("crate") => crate_root
            .into_iter()
            .chain(path_segments.into_iter().skip(1))
            .collect(),
        Some("self") => module_path
            .iter()
            .cloned()
            .chain(path_segments.into_iter().skip(1))
            .collect(),
        Some("super") => {
            let mut resolved = module_path.to_vec();
            let mut offset = 0usize;
            while matches!(path_segments.get(offset).map(String::as_str), Some("super")) {
                if resolved.len() > 1 {
                    resolved.pop();
                }
                offset += 1;
            }
            resolved.extend(path_segments.into_iter().skip(offset));
            resolved
        }
        _ => crate_root.into_iter().chain(path_segments).collect(),
    }
}

/// Extracts a local path reference from an impl self type when possible.
fn impl_target_path(self_ty: &Type, module_path: &[String]) -> Option<PendingPath> {
    match self_ty {
        Type::Path(path) if path.qself.is_none() => Some(PendingPath {
            module_path: module_path.to_vec(),
            path: path.path.clone(),
        }),
        Type::Group(group) => impl_target_path(&group.elem, module_path),
        Type::Paren(paren) => impl_target_path(&paren.elem, module_path),
        _ => None,
    }
}

/// Formats one impl signature.
fn impl_signature(item: &ItemImpl) -> String {
    let unsafety = item.unsafety.map(|_| "unsafe ").unwrap_or("");
    let generics = token_string(&item.generics);
    let generics = if generics.is_empty() {
        String::new()
    } else {
        format!("{generics} ")
    };
    if let Some((polarity, path, _)) = &item.trait_ {
        let polarity = polarity.map(|_| "!").unwrap_or("");
        format!(
            "{unsafety}impl {generics}{polarity}{} for {}",
            token_string(path),
            token_string(&item.self_ty)
        )
    } else {
        format!("{unsafety}impl {generics}{}", token_string(&item.self_ty))
    }
}

/// Resolves the source file that contains an out-of-line module.
fn resolve_module_file(module: &ItemMod, parent_descendant_dir: &Path) -> Result<PathBuf> {
    if let Some(path_override) = module_path_override(&module.attrs) {
        return Ok(parent_descendant_dir.join(path_override));
    }

    let module_name = module.ident.to_string();
    let file_candidate = parent_descendant_dir.join(format!("{module_name}.rs"));
    if file_candidate.is_file() {
        return Ok(file_candidate);
    }

    let mod_candidate = parent_descendant_dir.join(&module_name).join("mod.rs");
    if mod_candidate.is_file() {
        return Ok(mod_candidate);
    }

    Err(anyhow!(
        "could not find source file for module `{}` under {}",
        module_name,
        parent_descendant_dir.display()
    ))
}

/// Resolves the directory used for descendants of a file-backed module.
fn module_descendant_dir(file_path: &Path) -> PathBuf {
    if file_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mod.rs")
    {
        file_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    } else {
        let stem = file_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        file_path
            .parent()
            .map(|parent| parent.join(stem))
            .unwrap_or_default()
    }
}

/// Extracts a `#[path = "..."]` override from module attributes.
fn module_path_override(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if !attr.path().is_ident("path") {
            continue;
        }
        if let Meta::NameValue(name_value) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(value),
                ..
            }) = &name_value.value
        {
            return Some(value.value());
        }
    }
    None
}

/// Collects fully-qualified declaration kinds for all page-backed items.
fn collect_decl_kinds_from_module(module: &ApiModule, index: &mut HashMap<String, DeclKind>) {
    index.insert(module.page.path.join("::"), DeclKind::Type);
    for item in &module.items {
        match item {
            ApiItem::Module(child) => collect_decl_kinds_from_module(child, index),
            ApiItem::Struct(item) => {
                index.insert(item.page.path.join("::"), DeclKind::Type);
            }
            ApiItem::Enum(item) => {
                index.insert(item.page.path.join("::"), DeclKind::Type);
            }
            ApiItem::Union(item) => {
                index.insert(item.page.path.join("::"), DeclKind::Type);
            }
            ApiItem::Trait(item) => {
                index.insert(item.page.path.join("::"), DeclKind::Trait);
            }
            ApiItem::Function(_)
            | ApiItem::TypeAlias(_)
            | ApiItem::Constant(_)
            | ApiItem::Static(_)
            | ApiItem::Use(_) => {}
        }
    }
}

/// Resolves a local path reference to a fully-qualified declaration key.
fn resolve_local_path(
    reference: &PendingPath,
    index: &HashMap<String, DeclKind>,
    crate_name: &str,
) -> Option<String> {
    let segments = reference
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>();
    if segments.is_empty() {
        return None;
    }

    let mut base = reference.module_path.clone();
    let mut offset = 0usize;
    match segments.first().map(String::as_str) {
        Some("crate") => {
            base = vec![crate_name.to_owned()];
            offset = 1;
        }
        Some("self") => {
            offset = 1;
        }
        Some("super") => {
            while matches!(segments.get(offset).map(String::as_str), Some("super")) {
                if base.len() > 1 {
                    base.pop();
                }
                offset += 1;
            }
        }
        _ => {}
    }

    let mut resolved = base;
    resolved.extend(segments.into_iter().skip(offset));
    let key = resolved.join("::");
    index.contains_key(&key).then_some(key)
}

/// Attaches one impl block to the matching type page.
fn attach_impl_to_type(module: &mut ApiModule, target: &str, impl_block: ApiImpl) -> bool {
    for item in &mut module.items {
        match item {
            ApiItem::Module(child) => {
                if attach_impl_to_type(child, target, impl_block.clone()) {
                    return true;
                }
            }
            ApiItem::Struct(struct_item) if struct_item.page.path.join("::") == target => {
                struct_item.impls.push(impl_block);
                return true;
            }
            ApiItem::Enum(enum_item) if enum_item.page.path.join("::") == target => {
                enum_item.impls.push(impl_block);
                return true;
            }
            ApiItem::Union(union_item) if union_item.page.path.join("::") == target => {
                union_item.impls.push(impl_block);
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Attaches one impl block to the matching trait page as an implementor.
fn attach_impl_to_trait(module: &mut ApiModule, target: &str, impl_block: ApiImpl) -> bool {
    for item in &mut module.items {
        match item {
            ApiItem::Module(child) => {
                if attach_impl_to_trait(child, target, impl_block.clone()) {
                    return true;
                }
            }
            ApiItem::Trait(trait_item) if trait_item.page.path.join("::") == target => {
                trait_item.implementors.push(impl_block);
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Returns a shared attribute slice for any top-level syn item.
trait ItemAttrs {
    /// Returns the raw attributes attached to the item.
    fn attrs(&self) -> &[Attribute];
}

impl ItemAttrs for Item {
    fn attrs(&self) -> &[Attribute] {
        match self {
            Item::Const(item) => &item.attrs,
            Item::Enum(item) => &item.attrs,
            Item::ExternCrate(item) => &item.attrs,
            Item::Fn(item) => &item.attrs,
            Item::ForeignMod(item) => &item.attrs,
            Item::Impl(item) => &item.attrs,
            Item::Macro(item) => &item.attrs,
            Item::Mod(item) => &item.attrs,
            Item::Static(item) => &item.attrs,
            Item::Struct(item) => &item.attrs,
            Item::Trait(item) => &item.attrs,
            Item::TraitAlias(item) => &item.attrs,
            Item::Type(item) => &item.attrs,
            Item::Union(item) => &item.attrs,
            Item::Use(item) => &item.attrs,
            Item::Verbatim(_) => &[],
            _ => &[],
        }
    }
}
