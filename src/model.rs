/// Represents one parsed Rust crate ready for Markdown rendering.
#[derive(Clone, Debug)]
pub struct ApiCrate {
    /// The root module for the crate.
    pub root: ApiModule,
}

/// Stores the common metadata shared by every documented page item.
#[derive(Clone, Debug)]
pub struct ApiPage {
    /// The display name of the item.
    pub name: String,
    /// The fully qualified path segments of the item.
    pub path: Vec<String>,
    /// The rendered declaration signature, if available.
    pub signature: Option<String>,
    /// The extracted rustdoc comment text.
    pub docs: Option<String>,
}

/// Describes one Rust module and its documented children.
#[derive(Clone, Debug)]
pub struct ApiModule {
    /// The page metadata for the module itself.
    pub page: ApiPage,
    /// The child items declared in this module.
    pub items: Vec<ApiItem>,
}

/// Describes one Rust struct.
#[derive(Clone, Debug)]
pub struct ApiStruct {
    /// The page metadata for the struct itself.
    pub page: ApiPage,
    /// The public fields of the struct.
    pub fields: Vec<ApiField>,
    /// The implementation blocks attached to the struct.
    pub impls: Vec<ApiImpl>,
}

/// Describes one Rust enum.
#[derive(Clone, Debug)]
pub struct ApiEnum {
    /// The page metadata for the enum itself.
    pub page: ApiPage,
    /// The documented enum variants.
    pub variants: Vec<ApiVariant>,
    /// The implementation blocks attached to the enum.
    pub impls: Vec<ApiImpl>,
}

/// Describes one Rust trait.
#[derive(Clone, Debug)]
pub struct ApiTrait {
    /// The page metadata for the trait itself.
    pub page: ApiPage,
    /// The associated items declared by the trait.
    pub items: Vec<ApiAssocItem>,
    /// The local impl blocks that implement this trait.
    pub implementors: Vec<ApiImpl>,
}

/// Describes one Rust union.
#[derive(Clone, Debug)]
pub struct ApiUnion {
    /// The page metadata for the union itself.
    pub page: ApiPage,
    /// The public union fields.
    pub fields: Vec<ApiField>,
    /// The implementation blocks attached to the union.
    pub impls: Vec<ApiImpl>,
}

/// Describes a simple page item such as a function, constant, static, or type alias.
#[derive(Clone, Debug)]
pub struct ApiLeafItem {
    /// The page metadata for the item.
    pub page: ApiPage,
}

/// Describes one public field.
#[derive(Clone, Debug)]
pub struct ApiField {
    /// The field name, or a tuple-position label.
    pub name: String,
    /// The rendered field declaration.
    pub signature: String,
    /// The extracted documentation text.
    pub docs: Option<String>,
}

/// Describes one enum variant.
#[derive(Clone, Debug)]
pub struct ApiVariant {
    /// The variant name.
    pub name: String,
    /// The rendered declaration for the variant.
    pub signature: String,
    /// The extracted documentation text.
    pub docs: Option<String>,
    /// The fields carried by the variant, if any.
    pub fields: Vec<ApiField>,
}

/// Describes one associated item in a trait or impl block.
#[derive(Clone, Debug)]
pub struct ApiAssocItem {
    /// The item name.
    pub name: String,
    /// The rendered declaration signature.
    pub signature: String,
    /// The extracted documentation text.
    pub docs: Option<String>,
}

/// Describes one impl block together with its associated items.
#[derive(Clone, Debug)]
pub struct ApiImpl {
    /// The rendered impl signature.
    pub signature: String,
    /// Whether this impl is implementing a trait instead of being inherent.
    pub is_trait_impl: bool,
    /// The extracted documentation text.
    pub docs: Option<String>,
    /// The associated items declared in the impl.
    pub items: Vec<ApiAssocItem>,
}

/// Describes one public `use` re-export entry.
#[derive(Clone, Debug)]
pub struct ApiUse {
    /// The imported name as it appears in this module.
    pub name: String,
    /// The rendered `use` declaration.
    pub signature: String,
    /// The extracted documentation text.
    pub docs: Option<String>,
    /// The resolved local page path targeted by this re-export, when it can be determined.
    pub target_path: Option<Vec<String>>,
}

/// Represents any documented item in the parsed crate model.
#[derive(Clone, Debug)]
pub enum ApiItem {
    /// A nested Rust module.
    Module(ApiModule),
    /// A Rust struct.
    Struct(ApiStruct),
    /// A Rust enum.
    Enum(ApiEnum),
    /// A Rust trait.
    Trait(ApiTrait),
    /// A Rust union.
    Union(ApiUnion),
    /// A free function.
    Function(ApiLeafItem),
    /// A type alias.
    TypeAlias(ApiLeafItem),
    /// A constant.
    Constant(ApiLeafItem),
    /// A static item.
    Static(ApiLeafItem),
    /// A public re-export.
    Use(ApiUse),
}

impl ApiItem {
    /// Returns the common page metadata for page-backed items.
    pub fn page(&self) -> Option<&ApiPage> {
        match self {
            Self::Module(module) => Some(&module.page),
            Self::Struct(item) => Some(&item.page),
            Self::Enum(item) => Some(&item.page),
            Self::Trait(item) => Some(&item.page),
            Self::Union(item) => Some(&item.page),
            Self::Function(item)
            | Self::TypeAlias(item)
            | Self::Constant(item)
            | Self::Static(item) => Some(&item.page),
            Self::Use(_) => None,
        }
    }

    /// Returns the short kind label used in page titles and lists.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Module(_) => "module",
            Self::Struct(_) => "struct",
            Self::Enum(_) => "enum",
            Self::Trait(_) => "trait",
            Self::Union(_) => "union",
            Self::Function(_) => "function",
            Self::TypeAlias(_) => "type alias",
            Self::Constant(_) => "constant",
            Self::Static(_) => "static",
            Self::Use(_) => "use",
        }
    }
}
