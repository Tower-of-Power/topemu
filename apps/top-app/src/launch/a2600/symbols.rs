// SPDX-License-Identifier: MPL-2.0
//! The symbol and listing sidecars of an Atari 2600 program (`docs/debug-symbols.md`).
//!
//! The assemblers write their files next to the image, with its base name, and the
//! debugger searches for them there: `game.sym` and `game.lst` (DASM, and batari Basic
//! as `game.bas.sym`/`game.bas.lst`), `game.dbg` (ld65), `game.lbl` and `game.vice`
//! (64tass, ACME), `game.rep` (ACME's report) and `game.map` (the `TopEmu` text map). A
//! file's text, not its extension, says which importer reads it, and a listing is paired
//! with the label file of the same assembler. llvm-mos writes a linked ELF file named for
//! the image (`game.bin.elf`); `game.elf` is read too. Nothing here reads a ROM byte or
//! reaches the machine: the session keeps what is found for display.

use std::path::Path;

use top_session::{
    A2600Session,
    a2600_symbols::{
        A2600Symbols, ImageLayout, Sidecar, detect, is_llvm_mos_elf, unpaired_symbols,
    },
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
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    /// Read the sidecars of the cartridge at `rom` and import them. `layout` is how its
    /// image is cut into banks, which a linked ELF file needs to place its bytes.
    pub(crate) fn discover(rom: &Path, layout: ImageLayout) -> Self {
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
        sidecars.import_elf(rom, layout);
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
        let is_map = |file: &&Found| file.kind == Some(Sidecar::Map);
        let maps = found.iter().filter(is_map);
        let others = found.iter().filter(|file| !is_map(file));
        for file in maps.chain(others) {
            let result = match file.kind {
                Some(Sidecar::Map) => self.symbols.add_map(&file.name, &file.text),
                Some(Sidecar::Ca65DebugInfo) => self.symbols.add_ca65(&file.name, &file.text),
                Some(Sidecar::DasmSymbols) => {
                    let listing = self.pair(found, file, &[Sidecar::DasmListing]);
                    self.symbols.add_dasm(&file.name, &file.text, listing)
                }
                Some(Sidecar::Labels) => {
                    let listing =
                        self.pair(found, file, &[Sidecar::AcmeReport, Sidecar::TassListing]);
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

    /// The listing to read with the label file `labels`: of the files of the wanted
    /// kinds, the one that leaves the fewest of its labels without a bank, the first
    /// of them when that ties. Several candidates are reported, so a stray listing of
    /// another program cannot take the place of the right one without a word.
    fn pair<'a>(
        &mut self,
        found: &'a [Found],
        labels: &Found,
        wanted: &[Sidecar],
    ) -> Option<(&'a str, &'a str)> {
        let candidates: Vec<&Found> = found
            .iter()
            .filter(|file| file.kind.is_some_and(|kind| wanted.contains(&kind)))
            .collect();
        let best = candidates
            .iter()
            .filter_map(|&file| unpaired_symbols(&labels.text, &file.text).map(|n| (file, n)))
            .min_by_key(|&(_, unpaired)| unpaired)
            .map(|(file, _)| file)
            .or_else(|| candidates.first().copied())?;
        if candidates.len() > 1 {
            let others = candidates
                .iter()
                .filter(|file| file.name != best.name)
                .map(|file| file.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            self.diagnostics.push(format!(
                "{}: more than one listing could go with it; read {} and left out {others}",
                labels.name, best.name
            ));
        }
        Some((best.name.as_str(), best.text.as_str()))
    }

    /// The linked ELF file of an llvm-mos program, named for the image or for its base.
    fn import_elf(&mut self, rom: &Path, layout: ImageLayout) {
        let mut paths = Vec::new();
        if let Some(name) = rom.file_name() {
            let mut appended = name.to_os_string();
            appended.push(".elf");
            paths.push(rom.with_file_name(appended));
        }
        paths.push(rom.with_extension("elf"));
        paths.dedup();
        for path in paths {
            if matches!(std::fs::symlink_metadata(&path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
            {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            // The first ELF file found is the program's. A failure is reported once.
            let bytes = match super::super::read_sidecar(&path, MAX_SIDECAR_BYTES) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.failed(&format!("{name}: {error}"));
                    return;
                }
            };
            if !is_llvm_mos_elf(&bytes) {
                self.failed(&format!(
                    "{name}: not a linked llvm-mos (MOS 6502) ELF file"
                ));
                return;
            }
            match self.symbols.add_llvm_mos(&name, &bytes, layout) {
                Ok(warnings) => self.diagnostics.extend(warnings),
                Err(error) => self.failed(&error),
            }
            return;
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
    const ACME_SYM: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/acme/game.sym");
    const ACME_REP: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/acme/game.rep");
    const TASS_LST: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/tass/game.lst");
    const LLVM_MOS_ELF: &[u8] = include_bytes!(
        "../../../../../crates/top-probe/tests/fixtures/a2600/llvm-mos/game.bin.elf"
    );
    const LLVM_MOS_SOURCE: &str =
        include_str!("../../../../../crates/top-probe/tests/fixtures/a2600/llvm-mos/game.c");
    /// Two 4 KiB banks, as the DASM fixture.
    const LAYOUT: ImageLayout = ImageLayout {
        image_len: 8192,
        bank_len: 4096,
    };

    #[test]
    fn dasm_sidecars_beside_a_cartridge_give_names_and_lines() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        fs::write(rom.with_extension("sym"), DASM_SYM).unwrap();
        fs::write(rom.with_extension("lst"), DASM_LST).unwrap();
        let found = Sidecars::discover(&rom, LAYOUT);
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
        let found = Sidecars::discover(&rom, LAYOUT);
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
        let found = Sidecars::discover(&scratch.path().join("game.bin"), LAYOUT);
        assert!(found.symbols.is_empty());
        assert!(found.diagnostics.is_empty());
    }

    #[test]
    fn an_llvm_mos_elf_beside_the_image_gives_names_lines_and_source() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        // The linker names the ELF file for the image.
        fs::write(scratch.path().join("game.bin.elf"), LLVM_MOS_ELF).unwrap();
        fs::write(scratch.path().join("game.c"), LLVM_MOS_SOURCE).unwrap();
        let layout = ImageLayout {
            image_len: 4096,
            bank_len: 4096,
        };
        let found = Sidecars::discover(&rom, layout);
        assert_eq!(found.diagnostics, Vec::<String>::new());
        assert!(found.symbols.lookup("main").is_some());
        assert_eq!(
            found.symbols.source().line_for(0xf013, Some(0x13)),
            Some(("game.c", 16))
        );
        let text = found.symbols.source().text("game.c").unwrap();
        assert_eq!(text.unwrap(), LLVM_MOS_SOURCE);
    }

    #[test]
    fn an_elf_that_is_not_llvm_mos_output_is_reported() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        fs::write(rom.with_extension("elf"), b"\x7fELF but nothing else").unwrap();
        let found = Sidecars::discover(&rom, LAYOUT);
        assert!(found.symbols.is_empty());
        assert_eq!(
            found.diagnostics,
            ["symbols not loaded: game.elf: not a linked llvm-mos (MOS 6502) ELF file"]
        );
    }

    #[test]
    fn several_listings_for_one_label_file_are_reported_and_the_best_pairing_is_read() {
        let scratch = tempfile::tempdir().unwrap();
        let rom = scratch.path().join("game.bin");
        // An ACME label file, its report, and a 64tass listing that is read first
        // in extension order but belongs to another program.
        fs::write(rom.with_extension("sym"), ACME_SYM).unwrap();
        fs::write(rom.with_extension("rep"), ACME_REP).unwrap();
        fs::write(rom.with_extension("lst"), TASS_LST).unwrap();
        let found = Sidecars::discover(&rom, LAYOUT);
        assert!(
            found
                .diagnostics
                .iter()
                .any(|message| message.starts_with("game.sym: more than one listing")),
            "{:?}",
            found.diagnostics
        );
        assert!(found.symbols.lookup("Bank1Entry").is_some());
    }
}
