use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use cargo_metadata::{Metadata, MetadataCommand, Package, Target, TargetKind};

use crate::RunOptions;

/// Resolves the local cargo target that should be parsed.
#[derive(Clone, Debug)]
pub struct ResolvedTarget {
    /// The workspace root used to resolve relative source paths.
    pub workspace_root: PathBuf,
    /// The crate name emitted by the target.
    pub crate_name: String,
    /// The root source file for the selected target.
    pub source_path: PathBuf,
    /// The active cfg context used while approximating `cargo doc` visibility.
    pub cfg: CfgContext,
}

/// Stores the host and feature cfg values used by the stable parser.
#[derive(Clone, Debug)]
pub struct CfgContext {
    /// The enabled cargo features used for `cfg(feature = "...")`.
    pub active_features: HashSet<String>,
    /// The active target architecture.
    pub target_arch: String,
    /// The active target operating system.
    pub target_os: String,
    /// The active target family when one is known.
    pub target_family: Option<String>,
    /// The host pointer width in bits.
    pub target_pointer_width: String,
    /// The host endianness.
    pub target_endian: String,
}

/// Resolves the cargo package and target selected by the current run options.
pub fn resolve_target(options: &RunOptions) -> Result<ResolvedTarget> {
    if options.include_dependencies {
        bail!("stable source parsing does not support documenting dependency crates");
    }

    let metadata = load_metadata(&options.manifest_path)?;
    let package = select_package(&metadata, options.package.as_deref())?;
    let target = select_target(package, options)?;
    let workspace_root = metadata.workspace_root.clone().into_std_path_buf();

    Ok(ResolvedTarget {
        workspace_root,
        crate_name: normalize_crate_name(&target.name),
        source_path: target.src_path.clone().into_std_path_buf(),
        cfg: build_cfg_context(package),
    })
}

/// Loads cargo metadata for the requested manifest.
fn load_metadata(manifest_path: &Path) -> Result<Metadata> {
    MetadataCommand::new()
        .manifest_path(manifest_path)
        .exec()
        .with_context(|| {
            format!(
                "failed to read cargo metadata for {}",
                manifest_path.display()
            )
        })
}

/// Selects the package that should be documented.
fn select_package<'a>(metadata: &'a Metadata, package_name: Option<&str>) -> Result<&'a Package> {
    if let Some(package_name) = package_name {
        return metadata
            .packages
            .iter()
            .find(|package| package.name == package_name)
            .ok_or_else(|| anyhow!("package `{package_name}` was not found in the workspace"));
    }

    let root_manifest = metadata.workspace_root.join("Cargo.toml");
    metadata
        .packages
        .iter()
        .find(|package| package.manifest_path == root_manifest)
        .or_else(|| metadata.packages.first())
        .ok_or_else(|| anyhow!("workspace does not contain any packages"))
}

/// Selects the cargo target that best matches the requested options.
fn select_target<'a>(package: &'a Package, options: &RunOptions) -> Result<&'a Target> {
    if let Some(bin_name) = options.bin.as_deref() {
        return package
            .targets
            .iter()
            .find(|target| {
                target
                    .kind
                    .iter()
                    .any(|kind| matches!(kind, TargetKind::Bin))
                    && target.name == bin_name
            })
            .ok_or_else(|| {
                anyhow!(
                    "binary target `{bin_name}` was not found in package `{}`",
                    package.name
                )
            });
    }

    let library_target = package.targets.iter().find(|target| {
        target
            .kind
            .iter()
            .any(|kind| matches!(kind, TargetKind::Lib))
    });
    if options.lib || library_target.is_some() {
        return library_target.ok_or_else(|| {
            anyhow!(
                "package `{}` does not define a library target; pass --bin to document a binary",
                package.name
            )
        });
    }

    package
        .targets
        .iter()
        .find(|target| {
            target
                .kind
                .iter()
                .any(|kind| matches!(kind, TargetKind::Bin))
        })
        .ok_or_else(|| {
            anyhow!(
                "package `{}` does not define a documentable target",
                package.name
            )
        })
}

/// Normalizes a cargo target name to the crate name used in Rust paths.
fn normalize_crate_name(name: &str) -> String {
    name.replace('-', "_")
}

/// Builds the cfg context used by the stable source parser.
fn build_cfg_context(package: &Package) -> CfgContext {
    let mut active_features = HashSet::new();
    if let Some(defaults) = package.features.get("default") {
        for feature in defaults {
            activate_feature(package, feature, &mut active_features);
        }
    }

    CfgContext {
        active_features,
        target_arch: std::env::consts::ARCH.to_owned(),
        target_os: std::env::consts::OS.to_owned(),
        target_family: (!std::env::consts::FAMILY.is_empty())
            .then(|| std::env::consts::FAMILY.to_owned()),
        target_pointer_width: (std::mem::size_of::<usize>() * 8).to_string(),
        target_endian: if cfg!(target_endian = "little") {
            "little".to_owned()
        } else {
            "big".to_owned()
        },
    }
}

/// Activates one cargo feature and recursively expands local feature aliases.
fn activate_feature(package: &Package, feature: &str, active_features: &mut HashSet<String>) {
    if feature.starts_with("dep:") {
        return;
    }

    let feature_name = feature
        .split_once('/')
        .map(|(name, _)| name)
        .unwrap_or(feature);
    if !active_features.insert(feature_name.to_owned()) {
        return;
    }

    let Some(members) = package.features.get(feature_name) else {
        return;
    };
    for member in members {
        activate_feature(package, member, active_features);
    }
}
