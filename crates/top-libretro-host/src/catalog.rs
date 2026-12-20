// SPDX-License-Identifier: MPL-2.0
//! Target-portable scanner and catalog for hosted libretro core libraries.
//!
//! [`CoreCatalog::scan`] inspects each configured directory non-recursively for
//! platform shared libraries, resolves matching `.info` metadata from sibling
//! `<stem>.info`, sibling `info/<stem>.info`, or parent `info/<stem>.info`,
//! deduplicates by canonical path, and sorts entries deterministically.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::info::{CoreInfoFile, FirmwareSpec};

/// Metadata for one discovered libretro core library on disk.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct CoreDescriptor {
    /// File stem without the platform shared-library extension (for example
    /// `foo_libretro` from `foo_libretro.so`), matching `<stem>.info` lookup.
    pub id: String,
    pub path: PathBuf,
    pub display_name: String,
    pub core_name: String,
    pub version: String,
    pub system_name: String,
    pub extensions: Vec<String>,
    pub supports_no_game: bool,
    pub needs_fullpath: bool,
    pub block_extract: bool,
    pub has_info: bool,
    pub license: Option<String>,
    pub firmware: Vec<FirmwareSpec>,
    pub savestate_features: Option<String>,
}

/// Deduplicated, deterministically sorted catalog of discovered libretro cores.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CoreCatalog {
    cores: Vec<CoreDescriptor>,
}

impl CoreCatalog {
    /// Platform shared-library suffix (including the leading `.`) used to
    /// identify loadable libretro core files.
    #[must_use]
    pub const fn platform_core_extension() -> &'static str {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            ".dylib"
        } else if cfg!(target_os = "windows") {
            ".dll"
        } else {
            ".so"
        }
    }

    /// Returns `true` when `path` has a non-empty file stem and a file
    /// extension matching [`Self::platform_core_extension`] (ASCII
    /// case-insensitive).
    #[must_use]
    pub fn is_core_library_path(path: &Path) -> bool {
        let expected = Self::platform_core_extension().trim_start_matches('.');
        let Some(ext) = path.extension() else {
            return false;
        };
        if !ext.eq_ignore_ascii_case(expected) {
            return false;
        }
        path.file_stem().is_some_and(|stem| !stem.is_empty())
    }

    /// Scan `dirs` non-recursively for libretro core libraries and associated
    /// `.info` metadata files.
    ///
    /// Missing or unreadable directories are skipped without error. Duplicate
    /// libraries resolving to the same canonical path keep the first
    /// occurrence, and the resulting list is sorted deterministically by
    /// `(display_name.to_ascii_lowercase(), display_name, path)`.
    #[must_use]
    pub fn scan(dirs: &[PathBuf]) -> Self {
        let mut seen = HashSet::new();
        let mut cores = Vec::new();

        for dir in dirs {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            let mut entry_paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect();
            entry_paths.sort();

            for path in entry_paths {
                if !Self::is_core_library_path(&path) {
                    continue;
                }
                if !matches!(fs::metadata(&path), Ok(meta) if meta.is_file()) {
                    continue;
                }

                let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !seen.insert(canonical) {
                    continue;
                }

                let Some(stem) = path.file_stem() else {
                    continue;
                };
                let id = stem.to_string_lossy().into_owned();
                let info = load_info_for_core(dir, &id);
                cores.push(descriptor_from_path(id, path, info));
            }
        }

        cores.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.display_name.cmp(&b.display_name))
                .then_with(|| a.path.cmp(&b.path))
        });

        Self { cores }
    }

    /// All discovered cores in deterministic display order.
    #[must_use]
    pub fn cores(&self) -> &[CoreDescriptor] {
        &self.cores
    }

    /// Cores declaring support for `ext` (leading `.` stripped, ASCII
    /// case-insensitive).
    #[must_use]
    pub fn cores_for_extension(&self, ext: &str) -> Vec<&CoreDescriptor> {
        let normalized = ext.trim().trim_start_matches('.').trim();
        if normalized.is_empty() {
            return Vec::new();
        }
        self.cores
            .iter()
            .filter(|core| {
                core.extensions
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(normalized))
            })
            .collect()
    }

    /// Look up a discovered core by exact path or canonicalized path.
    #[must_use]
    pub fn core_by_path(&self, path: &Path) -> Option<&CoreDescriptor> {
        if let Some(found) = self.cores.iter().find(|core| core.path.as_path() == path) {
            return Some(found);
        }
        let target = fs::canonicalize(path).ok()?;
        self.cores
            .iter()
            .find(|core| fs::canonicalize(&core.path).is_ok_and(|canonical| canonical == target))
    }

    /// Look up a discovered core by its stem identifier.
    #[must_use]
    pub fn core_by_id(&self, id: &str) -> Option<&CoreDescriptor> {
        self.cores.iter().find(|core| core.id == id)
    }

    /// Deduplicated, sorted list of all content extensions supported by cores
    /// in this catalog.
    #[must_use]
    pub fn all_extensions(&self) -> Vec<String> {
        let unique: BTreeSet<&str> = self
            .cores
            .iter()
            .flat_map(|core| core.extensions.iter().map(String::as_str))
            .collect();
        unique.into_iter().map(str::to_owned).collect()
    }
}

fn load_info_for_core(dir: &Path, stem: &str) -> Option<CoreInfoFile> {
    let info_file_name = format!("{stem}.info");
    let candidates = [
        Some(dir.join(&info_file_name)),
        Some(dir.join("info").join(&info_file_name)),
        dir.parent()
            .map(|parent| parent.join("info").join(&info_file_name)),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Ok(info) = CoreInfoFile::load(&candidate) {
            return Some(info);
        }
    }
    None
}

fn descriptor_from_path(id: String, path: PathBuf, info: Option<CoreInfoFile>) -> CoreDescriptor {
    if let Some(info) = info {
        let core_name = info
            .corename
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| id.clone());
        let display_name = info
            .display_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| core_name.clone());
        let mut extensions = info.supported_extensions;
        extensions.sort();
        extensions.dedup();
        CoreDescriptor {
            id,
            path,
            display_name,
            core_name,
            version: info.display_version.unwrap_or_default(),
            system_name: info.systemname.unwrap_or_default(),
            extensions,
            supports_no_game: info.supports_no_game.unwrap_or(false),
            needs_fullpath: info.need_fullpath.unwrap_or(false),
            block_extract: info.block_extract.unwrap_or(false),
            has_info: true,
            license: info.license,
            firmware: info.firmware,
            savestate_features: info.savestate_features,
        }
    } else {
        CoreDescriptor {
            display_name: id.clone(),
            core_name: id.clone(),
            id,
            path,
            ..CoreDescriptor::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_file_name(stem: &str) -> String {
        format!("{stem}{}", CoreCatalog::platform_core_extension())
    }

    #[test]
    fn recognizes_platform_library_paths_case_insensitively() {
        let ext = CoreCatalog::platform_core_extension();
        let upper_ext = ext.to_ascii_uppercase();

        assert!(CoreCatalog::is_core_library_path(Path::new(&format!(
            "foo_libretro{ext}"
        ))));
        assert!(CoreCatalog::is_core_library_path(Path::new(&format!(
            "foo_libretro{upper_ext}"
        ))));
        assert!(!CoreCatalog::is_core_library_path(Path::new(
            "foo_libretro.info"
        )));
        assert!(!CoreCatalog::is_core_library_path(Path::new(
            "foo_libretro"
        )));
        assert!(!CoreCatalog::is_core_library_path(Path::new(ext)));
    }

    #[test]
    fn resolves_info_in_sibling_nested_and_parent_directories() {
        let root = tempfile::tempdir().expect("create tempdir");
        let cores_dir = root.path().join("cores");
        let nested_info_dir = cores_dir.join("info");
        let parent_info_dir = root.path().join("info");
        fs::create_dir_all(&nested_info_dir).expect("create cores/info");
        fs::create_dir_all(&parent_info_dir).expect("create parent info");

        // 1. Sibling .info takes precedence over nested and parent .info.
        fs::write(cores_dir.join(core_file_name("alpha_libretro")), b"").expect("write alpha core");
        fs::write(
            cores_dir.join("alpha_libretro.info"),
            "display_name = \"Alpha Sibling\"\n\
             corename = \"Alpha\"\n\
             display_version = \"1.0\"\n\
             systemname = \"Sys A\"\n\
             supported_extensions = \"ZIP|bin\"\n\
             supports_no_game = \"true\"\n\
             needs_fullpath = \"true\"\n\
             block_extract = \"true\"\n\
             license = \"MIT\"\n\
             savestate_features = \"deterministic\"\n",
        )
        .expect("write sibling info");
        fs::write(
            nested_info_dir.join("alpha_libretro.info"),
            "display_name = \"Should Not Win\"\n",
        )
        .expect("write shadowed nested info");

        // 2. Sibling info/<stem>.info when no direct sibling exists.
        fs::write(cores_dir.join(core_file_name("beta_libretro")), b"").expect("write beta core");
        fs::write(
            nested_info_dir.join("beta_libretro.info"),
            "corename = \"Beta Core\"\nsupported_extensions = \"sfc|smc\"\n",
        )
        .expect("write nested info");

        // 3. Parent info/<stem>.info when neither sibling nor cores/info exists.
        fs::write(cores_dir.join(core_file_name("gamma_libretro")), b"").expect("write gamma core");
        fs::write(
            parent_info_dir.join("gamma_libretro.info"),
            "display_name = \"Gamma Parent\"\nsupported_extensions = \"gb|gbc\"\n",
        )
        .expect("write parent info");

        let catalog = CoreCatalog::scan(&[cores_dir]);
        assert_eq!(catalog.cores().len(), 3);

        let alpha = catalog.core_by_id("alpha_libretro").expect("alpha present");
        assert!(alpha.has_info);
        assert_eq!(alpha.display_name, "Alpha Sibling");
        assert_eq!(alpha.core_name, "Alpha");
        assert_eq!(alpha.version, "1.0");
        assert_eq!(alpha.system_name, "Sys A");
        assert_eq!(alpha.extensions, vec!["bin", "zip"]);
        assert!(alpha.supports_no_game);
        assert!(alpha.needs_fullpath);
        assert!(alpha.block_extract);
        assert_eq!(alpha.license.as_deref(), Some("MIT"));
        assert_eq!(alpha.savestate_features.as_deref(), Some("deterministic"));

        let beta = catalog.core_by_id("beta_libretro").expect("beta present");
        assert!(beta.has_info);
        assert_eq!(beta.display_name, "Beta Core");
        assert_eq!(beta.core_name, "Beta Core");
        assert_eq!(beta.extensions, vec!["sfc", "smc"]);

        let gamma = catalog.core_by_id("gamma_libretro").expect("gamma present");
        assert!(gamma.has_info);
        assert_eq!(gamma.display_name, "Gamma Parent");
        assert_eq!(gamma.core_name, "gamma_libretro");

        assert_eq!(
            catalog.all_extensions(),
            vec!["bin", "gb", "gbc", "sfc", "smc", "zip"]
        );
    }

    #[test]
    fn falls_back_without_info_and_ignores_non_library_entries() {
        let root = tempfile::tempdir().expect("create tempdir");
        let cores_dir = root.path().join("cores");
        fs::create_dir_all(&cores_dir).expect("create cores dir");

        fs::write(cores_dir.join(core_file_name("delta_libretro")), b"").expect("write delta core");
        fs::write(cores_dir.join("readme.txt"), b"hello").expect("write readme");
        fs::create_dir_all(cores_dir.join(core_file_name("fake_dir")))
            .expect("create fake dir with core extension");

        let catalog = CoreCatalog::scan(&[cores_dir]);
        assert_eq!(catalog.cores().len(), 1);

        let delta = catalog.core_by_id("delta_libretro").expect("delta present");
        assert!(!delta.has_info);
        assert_eq!(delta.display_name, "delta_libretro");
        assert_eq!(delta.core_name, "delta_libretro");
        assert!(delta.extensions.is_empty());
    }

    #[test]
    fn deduplicates_canonical_paths_sorts_deterministically_and_filters_extensions() {
        let root = tempfile::tempdir().expect("create tempdir");
        let dir_a = root.path().join("dir_a");
        let sub = dir_a.join("sub");
        fs::create_dir_all(&sub).expect("create dir_a/sub");

        fs::write(dir_a.join(core_file_name("z_core")), b"").expect("write z_core");
        fs::write(
            dir_a.join("z_core.info"),
            "display_name = \"zeta\"\nsupported_extensions = \"md|bin\"\n",
        )
        .expect("write z_core info");

        fs::write(dir_a.join(core_file_name("a_core")), b"").expect("write a_core");
        fs::write(
            dir_a.join("a_core.info"),
            "display_name = \"Alpha\"\nsupported_extensions = \"bin|nes\"\n",
        )
        .expect("write a_core info");

        fs::write(dir_a.join(core_file_name("b_core")), b"").expect("write b_core");
        fs::write(
            dir_a.join("b_core.info"),
            "display_name = \"alpha\"\nsupported_extensions = \"nes\"\n",
        )
        .expect("write b_core info");

        let missing_dir = root.path().join("does_not_exist");
        let non_canonical_dir = sub.join("..");
        let catalog = CoreCatalog::scan(&[missing_dir, dir_a.clone(), non_canonical_dir]);

        // Only 3 unique cores despite scanning dir_a twice via non-canonical path.
        let names: Vec<&str> = catalog
            .cores()
            .iter()
            .map(|core| core.display_name.as_str())
            .collect();
        assert_eq!(names, vec!["Alpha", "alpha", "zeta"]);

        // Case-insensitive extension filtering with and without leading dot.
        let bin_ids: Vec<&str> = catalog
            .cores_for_extension(".BIN")
            .into_iter()
            .map(|core| core.id.as_str())
            .collect();
        assert_eq!(bin_ids, vec!["a_core", "z_core"]);

        let nes_ids: Vec<&str> = catalog
            .cores_for_extension("nes")
            .into_iter()
            .map(|core| core.id.as_str())
            .collect();
        assert_eq!(nes_ids, vec!["a_core", "b_core"]);
        assert!(catalog.cores_for_extension("").is_empty());
        assert!(catalog.cores_for_extension(".").is_empty());

        // Exact and canonicalized path lookup.
        let exact_path = dir_a.join(core_file_name("z_core"));
        let alias_path = sub.join("..").join(core_file_name("z_core"));
        assert_eq!(
            catalog.core_by_path(&exact_path).map(|c| c.id.as_str()),
            Some("z_core")
        );
        assert_eq!(
            catalog.core_by_path(&alias_path).map(|c| c.id.as_str()),
            Some("z_core")
        );
        assert!(catalog.core_by_path(&dir_a.join("missing.so")).is_none());
    }
}
