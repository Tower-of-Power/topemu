// SPDX-License-Identifier: MPL-2.0
//! ADR-0006 §2.1 `CoreSource` and `CoreProvider` abstractions.
//!
//! [`CoreProvider`] hides where loadable libretro core libraries live on disk
//! behind an object-safe trait implemented by [`DlProvider`] (user/configured
//! dynamic search directories) and [`BundledProvider`] (read-only application
//! bundle directory).

use std::path::{Path, PathBuf};
use std::slice;

use crate::catalog::{CoreCatalog, CoreDescriptor};

/// Origin of a hosted libretro core library (ADR-0006 §2.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoreSource {
    /// Dynamically loaded from a user- or configuration-supplied path.
    Dynamic(PathBuf),
    /// Packaged inside a signed application bundle directory under `name`.
    Bundled { dir: PathBuf, name: String },
}

/// Object-safe provider that discovers and resolves hosted libretro cores
/// (ADR-0006 §2.1).
pub trait CoreProvider {
    /// Resolve a core identifier (file stem, such as `foo_libretro`) to its
    /// library path on disk.
    #[must_use]
    fn resolve(&self, id: &str) -> Option<PathBuf>;

    /// Return all core descriptors currently visible to this provider.
    #[must_use]
    fn list(&self) -> Vec<CoreDescriptor>;
}

/// Dynamic-library [`CoreProvider`] over one or more configured directories,
/// backed by a cached [`CoreCatalog`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DlProvider {
    dirs: Vec<PathBuf>,
    catalog: CoreCatalog,
}

impl DlProvider {
    /// Create a provider scanning `dirs` into its initial cached catalog.
    #[must_use]
    pub fn new(dirs: Vec<PathBuf>) -> Self {
        let catalog = CoreCatalog::scan(&dirs);
        Self { dirs, catalog }
    }

    /// Search directories configured for this provider.
    #[must_use]
    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// Cached [`CoreCatalog`] from the most recent scan.
    #[must_use]
    pub fn catalog(&self) -> &CoreCatalog {
        &self.catalog
    }

    /// Rescan all configured directories and replace the cached catalog.
    pub fn rescan(&mut self) {
        self.catalog = CoreCatalog::scan(&self.dirs);
    }
}

impl CoreProvider for DlProvider {
    fn resolve(&self, id: &str) -> Option<PathBuf> {
        self.catalog.core_by_id(id).map(|core| core.path.clone())
    }

    fn list(&self) -> Vec<CoreDescriptor> {
        self.catalog.cores().to_vec()
    }
}

/// Read-only [`CoreProvider`] over a single application bundle directory
/// (ADR-0006 §2.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BundledProvider {
    dir: PathBuf,
    catalog: CoreCatalog,
}

impl BundledProvider {
    /// Create a bundled provider indexing `dir`.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        let catalog = CoreCatalog::scan(slice::from_ref(&dir));
        Self { dir, catalog }
    }

    /// Read-only bundle directory root.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Indexed [`CoreCatalog`] for the bundle directory.
    #[must_use]
    pub fn catalog(&self) -> &CoreCatalog {
        &self.catalog
    }
}

impl CoreProvider for BundledProvider {
    fn resolve(&self, id: &str) -> Option<PathBuf> {
        self.catalog.core_by_id(id).map(|core| core.path.clone())
    }

    fn list(&self) -> Vec<CoreDescriptor> {
        self.catalog.cores().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn core_file_name(stem: &str) -> String {
        format!("{stem}{}", CoreCatalog::platform_core_extension())
    }

    #[test]
    fn dl_provider_scans_resolves_and_rescans() {
        let root = tempfile::tempdir().expect("create tempdir");
        let dir = root.path().join("cores");
        fs::create_dir_all(&dir).expect("create cores dir");

        let first = dir.join(core_file_name("first_libretro"));
        fs::write(&first, b"").expect("write first core");

        let mut provider = DlProvider::new(vec![dir.clone()]);
        assert_eq!(provider.dirs(), slice::from_ref(&dir));
        assert_eq!(provider.catalog().cores().len(), 1);
        assert_eq!(provider.resolve("first_libretro"), Some(first.clone()));
        assert_eq!(provider.resolve("second_libretro"), None);
        assert_eq!(provider.list().len(), 1);

        let second = dir.join(core_file_name("second_libretro"));
        fs::write(&second, b"").expect("write second core");
        // Cached until rescan is called.
        assert_eq!(provider.resolve("second_libretro"), None);

        provider.rescan();
        assert_eq!(provider.resolve("second_libretro"), Some(second));
        assert_eq!(provider.list().len(), 2);
    }

    #[test]
    fn bundled_provider_and_trait_object_safety() {
        let root = tempfile::tempdir().expect("create tempdir");
        let bundle = root.path().join("bundle");
        fs::create_dir_all(&bundle).expect("create bundle dir");

        let core_path = bundle.join(core_file_name("bundled_libretro"));
        fs::write(&core_path, b"").expect("write bundled core");

        let provider = BundledProvider::new(bundle.clone());
        assert_eq!(provider.dir(), bundle.as_path());
        assert_eq!(provider.catalog().cores().len(), 1);

        let dyn_provider: Box<dyn CoreProvider> = Box::new(provider);
        assert_eq!(dyn_provider.resolve("bundled_libretro"), Some(core_path));
        assert_eq!(dyn_provider.resolve("../escape"), None);
        assert_eq!(dyn_provider.list().len(), 1);

        let src_dyn = CoreSource::Dynamic(PathBuf::from("a"));
        let src_bundle = CoreSource::Bundled {
            dir: bundle,
            name: String::from("bundled_libretro"),
        };
        assert_ne!(src_dyn, src_bundle);
    }
}
