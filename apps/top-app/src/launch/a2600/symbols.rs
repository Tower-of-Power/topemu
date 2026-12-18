// SPDX-License-Identifier: MPL-2.0
//! The symbol and listing sidecars of an Atari 2600 program (`docs/debug-symbols.md`).
//!
//! The assemblers write their files next to the image, with its base name, and the
//! debugger searches for them there: `game.sym` and `game.lst` (DASM, and batari Basic
//! as `game.bas.sym`/`game.bas.lst`), `game.dbg` (ld65), `game.lbl` and `game.vice`
//! (64tass, ACME), `game.rep` (ACME's report) and `game.map` (the `TopEmu` text map). A
//! file's text, not its extension, says which importer reads it, and a listing is paired
//! with the label file of the same assembler. Nothing here reads a ROM byte or reaches
//! the machine: the session keeps what is found for display.

use std::path::Path;

use top_session::{
    A2600Session,
    a2600_symbols::{A2600Symbols, Sidecar, detect},
};

/// What a sidecar may weigh before it is refused. The importers apply their own limit
/// to the text as well.
const MAX_SIDECAR_BYTES: usize = 8 * 1024 * 1024;
/// What one source file may weigh.
const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// Extensions of the sidecars, in the order they are read.
const EXTENSIONS: [&str; 7] = ["map", "sym", "lbl", "vice", "lst", "rep", "dbg"];

/// The names and source lines found beside a cartridge, and what could not be loaded.
#[derive(Clone, Default)]
pub(crate) struct Sidecars {
    symbols: A2600Symbols,
    pub diagnostics: Vec<String>,
}

/// A sidecar that was read, with its text classified.
struct Found {
    name: String,
    text: String,
    kind: Option<Sidecar>,
    /// A listing, which other tools write too: unknown text is left unread.
    listing: bool,
}

impl Sidecars {
    /// Read the sidecars of the cartridge at `rom` and import them.
    pub(crate) fn discover(rom: &Path) -> Self {
        let mut sidecars = Self::default();
        let mut found = Vec::new();
        for extension in EXTENSIONS {
            let path = rom.with_extension(extension);
            if let Some(mut file) = sidecars.read(&path) {
                file.listing = matches!(extension, "lst" | "rep");
                found.push(file);
            }
        }
        sidecars.import(&found);
        if sidecars.symbols.source().has_data() {
            sidecars.load_sources(rom);
        }
        sidecars
    }

    /// Hand the names and source lines to a session.
    pub(crate) fn install(&self, session: &mut A2600Session) {
        if !self.symbols.is_empty() {
            session.set_symbols(self.symbols.clone());
        }
    }

    fn failed(&mut self, reason: &str) {
        self.diagnostics
            .push(format!("symbols not loaded: {reason}"));
    }

    /// A sidecar that exists, read and classified. A missing file is no problem.
    fn read(&mut self, path: &Path) -> Option<Found> {
        if matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return None;
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        let result = super::super::read_sidecar(path, MAX_SIDECAR_BYTES)
            .map_err(|error| error.to_string())
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "invalid UTF-8".to_string()));
        match result {
            Ok(text) => {
                let kind = detect(&text);
                Some(Found {
                    name,
                    text,
                    kind,
                    listing: false,
                })
            }
            Err(error) => {
                self.failed(&format!("{name}: {error}"));
                None
            }
        }
    }

    /// Import every file by its kind. A text map goes first, so that its names win
    /// over an assembler's for the same name.
    fn import(&mut self, found: &[Found]) {
        let first = |wanted: &[Sidecar]| {
            found
                .iter()
                .find(|file| file.kind.is_some_and(|kind| wanted.contains(&kind)))
                .map(|file| (file.name.as_str(), file.text.as_str()))
        };
        let is_map = |file: &&Found| file.kind == Some(Sidecar::Map);
        let maps = found.iter().filter(is_map);
        let others = found.iter().filter(|file| !is_map(file));
        for file in maps.chain(others) {
            let result = match file.kind {
                Some(Sidecar::Map) => self.symbols.add_map(&file.name, &file.text),
                Some(Sidecar::Ca65DebugInfo) => self.symbols.add_ca65(&file.name, &file.text),
                Some(Sidecar::DasmSymbols) => {
                    let listing = first(&[Sidecar::DasmListing]);
                    self.symbols.add_dasm(&file.name, &file.text, listing)
                }
                Some(Sidecar::Labels) => {
                    let listing = first(&[Sidecar::AcmeReport, Sidecar::TassListing]);
                    self.symbols.add_labels(&file.name, &file.text, listing)
                }
                // A listing is read with the label file it belongs to.
                Some(Sidecar::DasmListing | Sidecar::AcmeReport | Sidecar::TassListing) => {
                    continue;
                }
                // Other tools write `.lst` and `.rep` listings too (a ca65 listing is
                // one). They are not an error, only not read.
                None if file.listing => continue,
                None => Err(format!("{}: not a symbol file TopEmu knows", file.name)),
            };
            match result {
                Ok(warnings) => self.diagnostics.extend(warnings),
                Err(error) => self.failed(&error),
            }
        }
    }

    /// Read the text of the source files the sidecars name, from beside the image.
    fn load_sources(&mut self, rom: &Path) {
        let files: Vec<String> = self
            .symbols
            .source()
            .files()
            .map(ToOwned::to_owned)
            .collect();
        for file in files {
            let text = super::super::source::read_beside(rom, &file, MAX_SOURCE_BYTES);
            self.symbols.source_mut().set_text(&file, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const DASM_SYM: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/dasm/game.sym");
    const DASM_LST: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/dasm/game.lst");

    #[test]
    fn dasm_sidecars_beside_a_cartridge_give_names_and_lines() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        fs::write(rom.with_extension("sym"), DASM_SYM).unwrap();
        fs::write(rom.with_extension("lst"), DASM_LST).unwrap();
        let found = Sidecars::discover(&rom);
        assert!(
            !found
                .diagnostics
                .iter()
                .any(|message| message.starts_with("symbols not loaded"))
        );
        let symbols = &found.symbols;
        assert!(symbols.lookup("Bank1Entry").is_some());
        assert!(symbols.source().has_data());
    }

    #[test]
    fn a_file_that_is_no_symbol_file_is_reported_and_the_rest_still_load() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        fs::write(rom.with_extension("sym"), DASM_SYM).unwrap();
        fs::write(rom.with_extension("map"), "nothing to see here\n").unwrap();
        let found = Sidecars::discover(&rom);
        assert!(found.symbols.lookup("Bank1Entry").is_some());
        assert!(
            found
                .diagnostics
                .iter()
                .any(|message| message.starts_with("symbols not loaded: game.map:"))
        );
    }

    #[test]
    fn a_cartridge_with_no_sidecar_has_no_symbols_and_no_message() {
        let scratch = tempfile::tempdir().unwrap();
        let found = Sidecars::discover(&scratch.path().join("game.bin"));
        assert!(found.symbols.is_empty());
        assert!(found.diagnostics.is_empty());
    }
}
