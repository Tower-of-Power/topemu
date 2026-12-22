// SPDX-License-Identifier: MPL-2.0
//! The symbol sidecars of an Atari 5200 program, searched beside the image with
//! its base name: `game.lab` and `game.lst` (MADS, xasm, `ATasm`), `game.sym`
//! with `game.lst` (DASM) or alone (`ATasm`), `game.dbg` (ld65) and
//! `game.bin.elf` or `game.elf` (llvm-mos). A file's text says which importer
//! reads it. Nothing here reaches the machine.

use std::path::Path;

use top_session::{
    A5200Session,
    a5200_symbols::{A5200Symbols, detect},
};

/// What a sidecar may weigh before it is refused.
const MAX_SIDECAR_BYTES: usize = 8 * 1024 * 1024;
/// What one source file may weigh.
const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const EXTENSIONS: [&str; 4] = ["lab", "sym", "lst", "dbg"];

/// The names and source lines found beside a cartridge, and what could not be
/// loaded.
#[derive(Clone, Default)]
pub(crate) struct Sidecars {
    pub(super) symbols: A5200Symbols,
    pub diagnostics: Vec<String>,
}

impl Sidecars {
    /// Read and import the sidecars of the cartridge at `rom`, whose payload is
    /// `image_len` bytes.
    pub(crate) fn discover(rom: &Path, image_len: u32) -> Self {
        let mut sidecars = Self::default();
        let mut paths: Vec<_> = EXTENSIONS
            .iter()
            .map(|extension| (rom.with_extension(extension), *extension == "lst"))
            .collect();
        if let Some(name) = rom.file_name() {
            let mut appended = name.to_os_string();
            appended.push(".elf");
            paths.push((rom.with_file_name(appended), false));
        }
        paths.push((rom.with_extension("elf"), false));
        paths.dedup();
        let mut files = Vec::new();
        for (path, listing) in paths {
            if matches!(std::fs::symlink_metadata(&path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
            {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            match super::super::read_sidecar(&path, MAX_SIDECAR_BYTES) {
                // Other tools write `.lst` files too: one that is not known is
                // no error.
                Ok(bytes)
                    if listing && std::str::from_utf8(&bytes).ok().and_then(detect).is_none() => {}
                Ok(bytes) => files.push((name, bytes)),
                Err(error) => sidecars
                    .diagnostics
                    .push(format!("symbols not loaded: {name}: {error}")),
            }
        }
        let borrowed: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        let messages = sidecars.symbols.import_files(&borrowed, image_len);
        sidecars.diagnostics.extend(messages);
        let sources: Vec<String> = sidecars.symbols.files().map(ToOwned::to_owned).collect();
        for file in sources {
            let text = super::super::source::read_beside(rom, &file, MAX_SOURCE_BYTES);
            sidecars.symbols.set_text(&file, text);
        }
        sidecars
    }

    /// Hand the names and source lines to a session.
    pub(crate) fn install(&self, session: &mut A5200Session) {
        if !self.symbols.is_empty() {
            session.set_symbols(self.symbols.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const DBG: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a5200/cc65/game.dbg");
    const SOURCE: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a5200/cc65/game.c");

    #[test]
    fn sidecars_beside_a_cartridge_give_names_lines_and_source() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        fs::write(rom.with_extension("dbg"), DBG).unwrap();
        fs::write(scratch.path().join("game.c"), SOURCE).unwrap();
        fs::write(rom.with_extension("lst"), "another tool's listing\n").unwrap();
        let found = Sidecars::discover(&rom, 0x8000);
        assert_eq!(found.diagnostics, Vec::<String>::new());
        assert!(found.symbols.lookup("_main").is_some());
        assert_eq!(found.symbols.text("game.c"), Some(Ok(SOURCE)));
    }

    #[test]
    fn a_cartridge_with_no_sidecar_has_no_symbols_and_no_message() {
        let scratch = tempfile::tempdir().unwrap();
        let found = Sidecars::discover(&scratch.path().join("game.bin"), 0x8000);
        assert!(found.symbols.is_empty());
        assert!(found.diagnostics.is_empty());
    }
}
