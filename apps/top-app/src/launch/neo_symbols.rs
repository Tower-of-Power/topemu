// SPDX-License-Identifier: MPL-2.0
//! The symbol and source sidecars of a Neo Geo program (`docs/debug-symbols.md`,
//! "Neo Geo debugger symbols").
//!
//! The family reads the same files for every board. A sidecar is named like the
//! image it belongs to, and sits next to it: for `game.cue` (or `.chd`, `.iso`,
//! and for the cartridge `game.neo` or a set archive `game.zip`) the files are
//! `game.map`, `game.sym`, `game.noi`, `game.cdb`, `game.lst` and `game.elf`. A set
//! directory holds them under its own name: `set/set.map`, and so on. Nothing
//! here reads an image byte or reaches the machine; the session keeps what is
//! found for display.
//!
//! - `.map`, `.sym`: the `TopEmu` text map (`m68k HEX name`, `z80 HEX name`).
//! - `.noi`, `.cdb`: SDCC's linker output for the Z80, names and source lines.
//! - `.lst`: a vasm or ASM68K listing of the 68000 program.
//! - `.elf`: a linked 68000 (or Z80) ELF with DWARF source lines, as a GCC build
//!   of ngdevkit writes it.
//!
//! **Cartridge extension point.** The cartridge board takes the path of the
//! `.neo` file or of the set, calls [`NeoSidecars::discover`] on it, and installs
//! the result in its session as the Neo Geo CD does. No cartridge type is named here.

use std::path::{Path, PathBuf};

use super::source;

/// Extensions in the order they are imported. A text map goes first, so its names
/// win over a tool's, and the ELF last, as the importer requires.
const EXTENSIONS: [&str; 6] = ["map", "sym", "noi", "cdb", "lst", "elf"];

/// The names and source lines found beside a Neo Geo image, and what could not be
/// loaded.
#[derive(Clone)]
pub(crate) struct NeoSidecars {
    symbols: top_session::Symbols,
    pub diagnostics: Vec<String>,
}

impl Default for NeoSidecars {
    fn default() -> Self {
        Self {
            symbols: top_session::Symbols::neo_geo(),
            diagnostics: Vec::new(),
        }
    }
}

/// Where the sidecars of `image` live, in import order. A directory is a set
/// directory and holds files named for itself (`set/set.map`); anything else gets
/// its own extension replaced (`game.cue` has `game.map`).
fn candidates(image: &Path) -> Vec<PathBuf> {
    EXTENSIONS
        .iter()
        .filter_map(|extension| {
            if image.is_dir() {
                let mut name = image.file_name()?.to_os_string();
                name.push(".");
                name.push(extension);
                Some(image.join(name))
            } else {
                Some(image.with_extension(extension))
            }
        })
        .collect()
}

impl NeoSidecars {
    /// Read and import the sidecars of the image or set at `image`. A missing file
    /// is no problem; a file that cannot be read or imported is reported and the
    /// others still load.
    pub(crate) fn discover(image: &Path) -> Self {
        let mut found = Self::default();
        for path in candidates(image) {
            if matches!(
                std::fs::symlink_metadata(&path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound
            ) {
                continue;
            }
            found.load(&path);
        }
        found
    }

    pub(crate) fn symbols(&self) -> &top_session::Symbols {
        &self.symbols
    }

    /// The names and source lines, for a session.
    pub(crate) fn clone_symbols(&self) -> top_session::Symbols {
        self.symbols.clone()
    }

    fn failed(&mut self, reason: &str) {
        self.diagnostics
            .push(format!("symbols not loaded: {reason}"));
    }

    fn load(&mut self, path: &Path) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let extension = path.extension().and_then(std::ffi::OsStr::to_str);
        let limit = match extension {
            Some("elf") => super::Sidecars::MAX_ELF_BYTES,
            Some("lst") => top_session::Symbols::MAX_VASM_LISTING_BYTES,
            _ => top_session::Symbols::MAX_SDCC_SIDECAR_BYTES,
        };
        let bytes = match super::read_sidecar(path, limit) {
            Ok(bytes) => bytes,
            Err(error) => return self.failed(&format!("{name}: {error}")),
        };
        let result = if extension == Some("elf") {
            self.symbols.add_elf(&name, &bytes)
        } else {
            match std::str::from_utf8(&bytes) {
                Ok(text) => self.import_text(&name, extension, text),
                Err(_) => Err(format!("{name}: invalid UTF-8")),
            }
        };
        match result {
            Ok(warnings) => {
                if matches!(extension, Some("cdb" | "lst" | "elf")) {
                    source::load(&mut self.symbols, path);
                }
                self.diagnostics.extend(warnings);
            }
            Err(reason) => self.failed(&reason),
        }
    }

    fn import_text(
        &mut self,
        name: &str,
        extension: Option<&str>,
        text: &str,
    ) -> Result<Vec<String>, String> {
        match extension {
            Some("noi") => self.symbols.add_sdcc_noi(name, text),
            Some("cdb") => self.symbols.add_sdcc_cdb(name, text),
            Some("lst") => self.symbols.add_listing(name, text),
            _ => {
                self.symbols.add_map(name, text)?;
                Ok(Vec::new())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_session::SymbolCpu;

    const SOUND_NOI: &str =
        include_str!("../../../../crates/top-probe/tests/fixtures/neo/sound.noi");
    const SOUND_CDB: &str =
        include_str!("../../../../crates/top-probe/tests/fixtures/neo/sound.cdb");
    const CART_ELF: &[u8] =
        include_bytes!("../../../../crates/top-probe/tests/fixtures/neo/cart.elf");
    const SOUND_SOURCE: &str = "; line one\n";

    #[test]
    fn sidecars_beside_a_disc_image_load_with_their_source() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path();
        let image = dir.join("game.cue");
        std::fs::write(&image, "").unwrap();
        std::fs::write(dir.join("game.map"), "m68k 000100 entry\n").unwrap();
        std::fs::write(dir.join("game.noi"), SOUND_NOI).unwrap();
        std::fs::write(dir.join("game.cdb"), SOUND_CDB).unwrap();
        std::fs::write(dir.join("sound.s"), SOUND_SOURCE).unwrap();
        std::fs::write(dir.join("game.elf"), CART_ELF).unwrap();
        let found = NeoSidecars::discover(&image);
        assert_eq!(found.diagnostics, Vec::<String>::new());
        let symbols = found.symbols();
        assert_eq!(symbols.lookup("entry"), Some((SymbolCpu::M68k, 0x100)));
        assert_eq!(symbols.lookup("init"), Some((SymbolCpu::Z80, 0x100)));
        assert_eq!(symbols.lookup("start"), Some((SymbolCpu::M68k, 0x200)));
        let lines = symbols.source_lines_for(SymbolCpu::Z80);
        assert_eq!(lines.line_for(0x100), Some(("sound.s", 47)));
        assert_eq!(lines.text("sound.s"), Some(Ok(SOUND_SOURCE)));
    }

    #[test]
    fn a_set_directory_holds_its_sidecars_under_its_own_name() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let set = root.join("kof");
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join("kof.map"), "z80 0010 bump\n").unwrap();
        // A file beside the directory is not a sidecar of the set.
        std::fs::write(root.join("kof.map"), "z80 0020 stray\n").unwrap();
        let found = NeoSidecars::discover(&set);
        assert!(found.diagnostics.is_empty());
        assert_eq!(found.symbols().lookup("bump"), Some((SymbolCpu::Z80, 0x10)));
        assert_eq!(found.symbols().lookup("stray"), None);
    }

    #[test]
    fn a_file_that_fails_is_reported_and_the_others_still_load() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path();
        let image = dir.join("game.neo");
        std::fs::write(dir.join("game.map"), "z80 0010 bump\n").unwrap();
        std::fs::write(dir.join("game.noi"), "DEF broken 100\n").unwrap();
        std::fs::write(dir.join("game.elf"), b"not an elf").unwrap();
        let found = NeoSidecars::discover(&image);
        assert_eq!(found.symbols().lookup("bump"), Some((SymbolCpu::Z80, 0x10)));
        assert_eq!(found.diagnostics.len(), 2, "{:?}", found.diagnostics);
        assert!(
            found.diagnostics[0].starts_with("symbols not loaded: game.noi: line 1:"),
            "{:?}",
            found.diagnostics
        );
        assert!(
            found.diagnostics[1].starts_with("symbols not loaded: game.elf:"),
            "{:?}",
            found.diagnostics
        );
    }

    #[test]
    fn an_image_with_no_sidecars_has_empty_symbols_and_no_message() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path();
        let found = NeoSidecars::discover(&dir.join("game.cue"));
        assert!(found.diagnostics.is_empty());
        assert_eq!(found.symbols().entries(SymbolCpu::Z80).count(), 0);
        assert!(!found.symbols().source_lines_for(SymbolCpu::M68k).has_data());
    }
}
