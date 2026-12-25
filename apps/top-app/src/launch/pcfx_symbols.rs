// SPDX-License-Identifier: MPL-2.0
//! The symbol and source sidecars of a PC-FX program (`docs/debug-symbols.md`,
//! "PC-FX debugger symbols and source").
//!
//! A sidecar is named like the disc it belongs to and sits next to it: for
//! `game.cue` (or `.chd`, `.m3u`) the files are `game.map`, `game.sym` and
//! `game.elf`. A file the user names instead replaces that search. Nothing here
//! reads a disc byte or reaches the machine.

use std::path::{Path, PathBuf};

use top_session::v810_symbols::{MAX_ELF_BYTES, SIDECAR_EXTENSIONS, V810Symbols};

/// The names and source lines found for a PC-FX disc, and what could not be
/// loaded.
#[derive(Clone, Default)]
pub(crate) struct PcfxSidecars {
    pub symbols: V810Symbols,
    pub diagnostics: Vec<String>,
}

impl PcfxSidecars {
    pub(crate) fn has_symbols(&self) -> bool {
        self.symbols.entries().next().is_some() || self.symbols.source().has_data()
    }

    /// Load the sidecars beside `disc`. A missing file is no problem.
    pub(crate) fn discover(disc: &Path) -> Self {
        let paths: Vec<_> = SIDECAR_EXTENSIONS
            .iter()
            .map(|extension| disc.with_extension(extension))
            .filter(|path| {
                !matches!(
                    std::fs::symlink_metadata(path),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound
                )
            })
            .collect();
        Self::import(&paths)
    }

    /// Load the files a user named. One that fails is reported and the others
    /// still load.
    pub(crate) fn import(paths: &[PathBuf]) -> Self {
        let mut found = Self::default();
        let mut files = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            match super::read_sidecar(path, MAX_ELF_BYTES) {
                Ok(bytes) => files.push((path, name, bytes)),
                Err(error) => found
                    .diagnostics
                    .push(format!("symbols not loaded: {name}: {error}")),
            }
        }
        let messages = found.symbols.import(
            files
                .iter()
                .map(|(_, name, bytes)| (name.as_str(), bytes.as_slice())),
        );
        found.diagnostics.extend(messages);
        // Only an ELF names sources. They are looked up beside it.
        if let Some((elf, ..)) = files
            .iter()
            .find(|(_, _, bytes)| bytes.starts_with(b"\x7fELF"))
        {
            found.symbols.load_sources(super::source::reader(elf));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecars_beside_a_disc_load_and_a_named_file_replaces_the_search() {
        let scratch = tempfile::tempdir().unwrap();
        let disc = scratch.path().join("game.cue");
        std::fs::write(disc.with_extension("map"), "v810 1000 entry\n").unwrap();
        std::fs::write(disc.with_extension("elf"), b"not an elf").unwrap();
        let found = PcfxSidecars::discover(&disc);
        assert_eq!(found.symbols.lookup("entry"), Some(0x1000));
        assert_eq!(found.diagnostics.len(), 1, "{:?}", found.diagnostics);

        let named = scratch.path().join("other.txt");
        std::fs::write(&named, "v810 2000 other\n").unwrap();
        let found = PcfxSidecars::import(&[named]);
        assert_eq!(found.symbols.lookup("other"), Some(0x2000));
        assert_eq!(found.symbols.lookup("entry"), None);
        assert!(found.diagnostics.is_empty(), "{:?}", found.diagnostics);
    }
}
