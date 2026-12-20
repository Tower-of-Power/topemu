// SPDX-License-Identifier: MPL-2.0
//! SNES debugger symbol and source-line importers (`S-CPU` 65C816 and `SPC700`).
//!
//! Used in: the SNES native debugger (`SnesDebugSession`, M-SNES T-SNES-6 / #965,
//! part of epic #651). Nothing here touches an emulated bus or alters execution;
//! symbol tables are opt-in host metadata and cost nothing when unused.
//!
//! Overview
//!
//! SNES homebrew and test programs use several distinct toolchains and two
//! independent processors: the 24-bit 65C816 `S-CPU` (`$00:0000..=$FF:FFFF`)
//! and the 16-bit Sony `SPC700` sound CPU (`$0000..=$FFFF` ARAM). [`SnesSymbols`]
//! keeps the two processors strictly partitioned so an `S-CPU` label or source
//! line never aliases an `SPC700` address and vice versa.
//!
//! All parsers are `#![no_std]` (`alloc` only) and never perform filesystem I/O.
//! Source file text is resolved lazily through a caller-supplied [`SourceResolver`].
//! Missing or unreadable source files emit typed [`SymbolDiagnosticKind::MissingSource`]
//! diagnostics without aborting the import or panicking.
//!
//! Formats and numbered behaviours
//!
//! 1. **`WLA-DX` `.sym`** (pinned `wla-dx a8880e7`, `wlalink` v5.25a, symbol
//!    versions 1 through 3; confidence: observed on `wla-dx a8880e7` output and
//!    `WLA-DX` public documentation \[1]):
//!    - Comments start with `;`; section headers are bracketed (`[information]`,
//!      `[labels]`, `[definitions]`, `[source files]`, `[source files v2]`,
//!      `[addr-to-line mapping]`, `[addr-to-line mapping v2]`).
//!    - `[labels]` entries are `BB:OOOO name`, producing 24-bit `(BB << 16) | OOOO`
//!      for `S-CPU` or 16-bit `OOOO` (requiring `BB == 00`) for `SPC700`.
//!    - `[definitions]` entries (`HEX_VALUE name`) are recorded separately as
//!      assembler constants so `_sizeof_*` and numeric equates do not pollute CPU
//!      address tables.
//!    - `[source files]` (v1: `FFFF CRC32 path`) and `[source files v2]` (v2/v3:
//!      `OOOO:FFFF CRC32 path`) index source paths and optional CRC32 checksums.
//!    - `[addr-to-line mapping]` (v1: `BB:OOOO FFFF:LLLL`) and
//!      `[addr-to-line mapping v2]` (v2/v3: `ROMADDR BB:OFFSET CPUADDR OOOO:FFFF:LLLLLLLL`)
//!      map runtime addresses and optional ROM offsets to 1-based source lines.
//!      Line `0` acts as a sequence terminator and is never emitted as a source row.
//! 2. **`asar` `.sym`** (confidence: `asar` public documentation \[2]):
//!    - Supports both `--symbols=wla` (delegating to the `WLA-DX` section parser
//!      with [`SnesImporter::Asar`] provenance) and `--symbols=nocash` (`NO$SNS`
//!      flat entries `BB:OOOO label` or 6-digit `BBOOOO label` with `;` comments
//!      and optional `[labels]` / `[symbols]` section headers).
//! 3. **`ld65` `.dbg`** (version 2, pinned `cc65 V2.19` / `V2.18`; confidence:
//!    observed on `ca65 --cpu 65816 -g` + `ld65 --dbgfile` output and `ld65`
//!    public documentation \[3]):
//!    - Tab-separated `key=value` records: `version`, `file`, `seg`, `scope`,
//!      `sym`, `span`, and `line`.
//!    - Segment relocation supports both 24-bit `start` values (for example
//!      `LoROM` `$00:8000`, `HiROM` `$C0:0000`) and 16-bit `start` paired with an
//!      explicit `bank` attribute (`(bank << 16) | start`).
//!    - Scoped symbols are qualified `outer::name`; cheap locals are qualified
//!      `parent:name`; imports (`type=imp` or missing `val`) are skipped; segmentless
//!      equates (`type=equ`) are recorded in definitions.
//!    - C source lines (`type=1`) take priority over generated assembly lines
//!      covering the same segment spans.
//! 4. **Calypsi 65816 `ELF`/`DWARF`** (confidence: ELF generic-ABI `EM_65816`
//!    registry, Calypsi public documentation, and `elf`/`gimli` specifications \[4]):
//!    - Accepts 32-bit little-endian linked executables (`ET_EXEC`) with
//!      `e_machine = 257` (`EM_65816`, `0x0101`).
//!    - Extracts allocated `.symtab`/`.dynsym` functions (`STT_FUNC`), objects
//!      (`STT_OBJECT`), and labels (`STT_NOTYPE`), retaining optional `st_size` and
//!      preferring typed symbols over untyped markers at the same address.
//!    - Extracts uncompressed `DWARF` line programs (file, line, optional column,
//!      24-bit address, span length). Compressed (`SHF_COMPRESSED` / `.zdebug_*`),
//!      truncated, or malformed `DWARF` sections emit a typed diagnostic while
//!      preserving extracted ELF symbols.
//! 5. **`SPC700` symbols** (confidence: observed on `wla-spc700` + `wlalink`
//!    `wla-dx a8880e7` output and `TopEmu` SPC700 bus model \[1]\[5]):
//!    - Imports `WLA-DX` `SPC700` `.sym` files or flat 16-bit tables (`00:0200`,
//!      `0200`, `$0200`, or `spc700 0200` prefix) strictly into [`SnesCpu::Spc700`]
//!      (`$0000..=$FFFF`). Non-zero banks or addresses above `$FFFF` emit
//!      [`SymbolDiagnosticKind::AddressOutOfRange`].
//! 6. **Lookup bounds and missing-source diagnostics**:
//!    - [`SnesSymbols::resolve`] returns the nearest label at or below `pc`
//!      within the same 64 KiB bank and strictly closer than [`MAX_DISTANCE`]
//!      (`0x1_0000`).
//!    - [`SnesSymbols::load_sources`] resolves all recorded source files across
//!      both CPUs and emits [`SymbolDiagnosticKind::MissingSource`] for any file
//!      that cannot be read or exceeds the cache limit.
//!
//! Known unknowns
//!
//! - None recorded. All five formats are toolchain specifications rather than
//!   unobserved hardware behaviours.
//!
//! References
//!
//! - \[1] `WLA-DX` documentation ("WLALINK", symbol file format) and pinned
//!   `wla-dx a8880e7` (`wla-spc700` v10.9a / `wlalink` v5.25a) output on
//!   `testroms/snes/spc_echo.s`.
//! - \[2] `asar` documentation (`--symbols=wla`, `--symbols=nocash`),
//!   <https://rpg-hacker.github.io/asar/>.
//! - \[3] `cc65` / `ld65` users guide (`--dbgfile`, version 2),
//!   <https://cc65.github.io/doc/ld65.html>, and pinned `ca65`/`ld65` output on
//!   `testroms/snes/lorom_template.s` and `testroms/snes/hirom_template.s`.
//! - \[4] ELF generic-ABI `EM_65816 = 257` (`0x0101`), Calypsi 65816 compiler
//!   documentation (<https://www.calypsi.cc/>), and DWARF v4/v5 line number
//!   program specification.
//! - \[5] `TopEmu` SNES debugger address spaces: `crates/top-session/src/debug/snes.rs`.

mod asar;
mod calypsi;
mod ld65;
mod source;
mod spc;
mod wla;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
pub use calypsi::EM_65816;
use core::fmt::{self, Display, Formatter};
use source::{RawSourceFile, RawSourceRow};
pub use source::{SnesSourceMap, SourceLocation};

/// Maximum byte length accepted by any single SNES symbol or debug file.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Maximum number of symbols retained per SNES debug session.
pub const MAX_SYMBOLS: usize = 65_536;
/// Maximum number of source-line rows retained per CPU.
pub const MAX_ROWS: usize = 262_144;
/// Maximum number of distinct source files tracked per CPU.
pub const MAX_FILES: usize = 4096;
/// Maximum byte length of a single source path.
pub const MAX_PATH: usize = 4096;
/// Maximum byte distance from a symbol to an address that still resolves to it.
pub const MAX_DISTANCE: u32 = 0x1_0000;

/// Which SNES processor address space a symbol or source line belongs to.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SnesCpu {
    /// 65C816 `S-CPU` 24-bit logical address space (`$00:0000..=$FF:FFFF`).
    Scpu,
    /// Sony `SPC700` (`S-SMP`) 16-bit `ARAM` address space (`$0000..=$FFFF`).
    Spc700,
}

impl SnesCpu {
    /// Highest valid logical address in this processor's address space.
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Scpu => 0x00ff_ffff,
            Self::Spc700 => 0x0000_ffff,
        }
    }

    /// Lowercase prefix used in qualified symbol lookups (`scpu:` / `spc700:`).
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Scpu => "scpu",
            Self::Spc700 => "spc700",
        }
    }
}

impl Display for SnesCpu {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scpu => out.write_str("S-CPU"),
            Self::Spc700 => out.write_str("SPC700"),
        }
    }
}

/// Toolchain importer that produced a symbol, source row, or diagnostic.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SnesImporter {
    WlaDx,
    Asar,
    Ld65,
    CalypsiElf,
    Spc700,
}

impl Display for SnesImporter {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::WlaDx => out.write_str("wla-dx"),
            Self::Asar => out.write_str("asar"),
            Self::Ld65 => out.write_str("ld65"),
            Self::CalypsiElf => out.write_str("calypsi-elf"),
            Self::Spc700 => out.write_str("spc700"),
        }
    }
}

/// Semantic kind of an imported SNES symbol when reported by the toolchain.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SnesSymbolKind {
    /// General address label (default for `.sym` files and untyped symbols).
    Label,
    /// Function / subroutine entry point (`STT_FUNC` in ELF).
    Function,
    /// Data object / variable (`STT_OBJECT` in ELF).
    Object,
}

/// Borrowed view of one imported SNES symbol and its provenance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolEntry<'a> {
    pub cpu: SnesCpu,
    pub name: &'a str,
    pub address: u32,
    pub size: Option<u32>,
    pub rom_offset: Option<u32>,
    pub kind: SnesSymbolKind,
    pub importer: SnesImporter,
    pub origin: &'a str,
}

/// Structured non-fatal diagnostic emitted during symbol import or source loading.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SymbolDiagnostic {
    pub importer: SnesImporter,
    pub origin: String,
    pub kind: SymbolDiagnosticKind,
}

impl SymbolDiagnostic {
    /// Returns `true` when this diagnostic reports a missing or unreadable source file.
    #[must_use]
    pub const fn is_missing_source(&self) -> bool {
        matches!(self.kind, SymbolDiagnosticKind::MissingSource { .. })
    }

    /// Returns the unresolved source path when this is a missing-source diagnostic.
    #[must_use]
    pub fn missing_source_path(&self) -> Option<&str> {
        match &self.kind {
            SymbolDiagnosticKind::MissingSource { path, .. } => Some(path.as_str()),
            _ => None,
        }
    }
}

impl Display for SymbolDiagnostic {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        write!(out, "{} ({}): ", self.origin, self.importer)?;
        match &self.kind {
            SymbolDiagnosticKind::MissingSource { path, reason } => {
                write!(out, "missing source file '{path}': {reason}")
            }
            SymbolDiagnosticKind::MalformedRecord {
                line: Some(line),
                detail,
            } => {
                write!(out, "line {line}: {detail}")
            }
            SymbolDiagnosticKind::MalformedRecord { line: None, detail } => out.write_str(detail),
            SymbolDiagnosticKind::AddressOutOfRange {
                line,
                name,
                address,
            } => {
                if let Some(line) = line {
                    write!(out, "line {line}: ")?;
                }
                if let Some(name) = name {
                    write!(out, "symbol '{name}' ")?;
                }
                write!(out, "address 0x{address:X} outside CPU address space")
            }
            SymbolDiagnosticKind::UnsupportedFeature { detail }
            | SymbolDiagnosticKind::MalformedDwarf { detail } => out.write_str(detail),
            SymbolDiagnosticKind::UnresolvedReference {
                line: Some(line),
                detail,
            } => {
                write!(out, "line {line}: {detail}")
            }
            SymbolDiagnosticKind::UnresolvedReference { line: None, detail } => {
                out.write_str(detail)
            }
        }
    }
}

/// Specific structured cause of a [`SymbolDiagnostic`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SymbolDiagnosticKind {
    /// A source file referenced by debug metadata could not be resolved or read.
    MissingSource { path: String, reason: String },
    /// A malformed line or record was skipped without aborting the import.
    MalformedRecord { line: Option<usize>, detail: String },
    /// A symbol or source line address fell outside the target processor's range.
    AddressOutOfRange {
        line: Option<usize>,
        name: Option<String>,
        address: u64,
    },
    /// The file used an unsupported optional feature (for example compressed DWARF).
    UnsupportedFeature { detail: String },
    /// A `DWARF` section was truncated or malformed; ELF symbols remain usable.
    MalformedDwarf { detail: String },
    /// A line or symbol record referenced an unknown file, segment, or span ID.
    UnresolvedReference { line: Option<usize>, detail: String },
}

/// Fatal error rejecting an entire symbol or debug file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportError {
    pub importer: SnesImporter,
    pub origin: String,
    pub kind: ImportErrorKind,
}

impl Display for ImportError {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        write!(out, "{} ({}): ", self.origin, self.importer)?;
        match &self.kind {
            ImportErrorKind::TooLarge { len, limit } => {
                write!(out, "file length {len} exceeds limit {limit}")
            }
            ImportErrorKind::UnrecognizedFormat { detail }
            | ImportErrorKind::UnsupportedVersion { detail }
            | ImportErrorKind::LimitExceeded { detail } => out.write_str(detail),
            ImportErrorKind::UnsupportedMachine { machine } => {
                write!(
                    out,
                    "unsupported ELF e_machine {machine} (expected EM_65816 = {EM_65816})"
                )
            }
            ImportErrorKind::MalformedHeader {
                line: Some(line),
                detail,
            } => {
                write!(out, "line {line}: {detail}")
            }
            ImportErrorKind::MalformedHeader { line: None, detail } => out.write_str(detail),
        }
    }
}

impl core::error::Error for ImportError {}

/// Specific fatal error kind returned in [`ImportError`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImportErrorKind {
    TooLarge { len: usize, limit: usize },
    UnrecognizedFormat { detail: String },
    UnsupportedVersion { detail: String },
    UnsupportedMachine { machine: u16 },
    MalformedHeader { line: Option<usize>, detail: String },
    LimitExceeded { detail: String },
}

/// Summary returned by an importer call.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ImportReport {
    pub symbols_added: usize,
    pub definitions_added: usize,
    pub lines_added: usize,
    pub diagnostics: Vec<SymbolDiagnostic>,
}

/// Classification of a text sidecar returned by [`detect_text`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesSidecar {
    WlaDx,
    AsarNoCash,
    Ld65Dbg,
}

/// Host-supplied source file reader used by [`SnesSymbols::load_sources`] so
/// `top-probe` stays `#![no_std]` with zero filesystem dependencies.
pub trait SourceResolver {
    /// Read up to `max_bytes` of UTF-8 source text for `path` (and optional
    /// `DWARF` compilation directory `comp_dir`).
    ///
    /// # Errors
    /// Returns a human-readable reason when the file is missing or unreadable.
    fn read_source(
        &mut self,
        path: &str,
        comp_dir: Option<&str>,
        max_bytes: usize,
    ) -> Result<String, String>;
}

impl<F> SourceResolver for F
where
    F: FnMut(&str, Option<&str>, usize) -> Result<String, String>,
{
    fn read_source(
        &mut self,
        path: &str,
        comp_dir: Option<&str>,
        max_bytes: usize,
    ) -> Result<String, String> {
        self(path, comp_dir, max_bytes)
    }
}

/// Classify a text sidecar file as `ld65` `.dbg`, `WLA-DX` `.sym`, or `asar` `NO$SNS` `.sym`.
#[must_use]
pub fn detect_text(text: &str) -> Option<SnesSidecar> {
    if ld65::is_dbg_file(text) {
        Some(SnesSidecar::Ld65Dbg)
    } else if wla::is_wla_sym(text) {
        Some(SnesSidecar::WlaDx)
    } else if asar::is_nocash_sym(text) {
        Some(SnesSidecar::AsarNoCash)
    } else {
        None
    }
}

/// Returns `true` if `bytes` begin with a 32-bit little-endian `EM_65816` (`257`) ELF header.
#[must_use]
pub fn is_calypsi_elf(bytes: &[u8]) -> bool {
    calypsi::is_calypsi_elf(bytes)
}

pub(super) struct RawSymbol {
    pub cpu: SnesCpu,
    pub name: String,
    pub address: u32,
    pub size: Option<u32>,
    pub rom_offset: Option<u32>,
    pub kind: SnesSymbolKind,
    pub rank: u8,
    pub importer: SnesImporter,
    pub origin: String,
}

pub(super) struct ParsedImport {
    pub symbols: Vec<RawSymbol>,
    pub definitions: Vec<(String, u64)>,
    pub source_files: Vec<RawSourceFile>,
    pub source_rows: Vec<RawSourceRow>,
    pub diagnostics: Vec<SymbolDiagnostic>,
}

#[derive(Clone, Debug)]
struct StoredSymbol {
    cpu: SnesCpu,
    name: String,
    address: u32,
    size: Option<u32>,
    rom_offset: Option<u32>,
    kind: SnesSymbolKind,
    rank: u8,
    importer: SnesImporter,
    origin: String,
}

impl StoredSymbol {
    fn as_entry(&self) -> SymbolEntry<'_> {
        SymbolEntry {
            cpu: self.cpu,
            name: self.name.as_str(),
            address: self.address,
            size: self.size,
            rom_offset: self.rom_offset,
            kind: self.kind,
            importer: self.importer,
            origin: self.origin.as_str(),
        }
    }
}

/// Partitioned SNES symbol and source-line tables for `S-CPU` (24-bit) and `SPC700` (16-bit).
#[derive(Clone, Debug)]
pub struct SnesSymbols {
    entries: Vec<StoredSymbol>,
    by_addr: BTreeMap<(SnesCpu, u32), usize>,
    by_name: BTreeMap<(SnesCpu, String), Vec<usize>>,
    by_rom_offset: BTreeMap<u32, usize>,
    definitions: BTreeMap<String, u64>,
    scpu_source: SnesSourceMap,
    spc_source: SnesSourceMap,
    diagnostics: Vec<SymbolDiagnostic>,
}

impl Default for SnesSymbols {
    fn default() -> Self {
        Self::new()
    }
}

impl SnesSymbols {
    /// Create an empty SNES symbol table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            by_addr: BTreeMap::new(),
            by_name: BTreeMap::new(),
            by_rom_offset: BTreeMap::new(),
            definitions: BTreeMap::new(),
            scpu_source: SnesSourceMap::new(SnesCpu::Scpu),
            spc_source: SnesSourceMap::new(SnesCpu::Spc700),
            diagnostics: Vec::new(),
        }
    }

    /// Returns `true` when no symbols, definitions, or source mappings are loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.definitions.is_empty()
            && self.scpu_source.is_empty()
            && self.spc_source.is_empty()
    }

    /// Import a `WLA-DX` `.sym` file into the 24-bit `S-CPU` table.
    ///
    /// # Errors
    /// Returns [`ImportError`] if the file exceeds [`MAX_BYTES`], lacks recognised
    /// `WLA-DX` sections, or exceeds debugger symbol/row limits.
    pub fn add_wla(&mut self, origin: &str, text: &str) -> Result<ImportReport, ImportError> {
        self.add_wla_for(SnesCpu::Scpu, origin, text)
    }

    /// Import a `WLA-DX` `.sym` file explicitly targeting `S-CPU` or `SPC700`.
    ///
    /// # Errors
    /// Returns [`ImportError`] if the file exceeds [`MAX_BYTES`], lacks recognised
    /// `WLA-DX` sections, or exceeds debugger symbol/row limits.
    pub fn add_wla_for(
        &mut self,
        cpu: SnesCpu,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        let importer = match cpu {
            SnesCpu::Scpu => SnesImporter::WlaDx,
            SnesCpu::Spc700 => SnesImporter::Spc700,
        };
        let parsed = wla::parse(origin, text, cpu, importer)?;
        self.commit(cpu, importer, origin, parsed)
    }

    /// Import an `asar` `.sym` file (`WLA-DX` or `NO$SNS` format) into `S-CPU`.
    ///
    /// # Errors
    /// Returns [`ImportError`] if the file exceeds [`MAX_BYTES`], has no
    /// recognised `asar` symbol format, or exceeds debugger limits.
    pub fn add_asar(&mut self, origin: &str, text: &str) -> Result<ImportReport, ImportError> {
        let parsed = asar::parse(origin, text)?;
        self.commit(SnesCpu::Scpu, SnesImporter::Asar, origin, parsed)
    }

    /// Import an `ld65` version-2 `.dbg` file (`cc65 V2.19` / `V2.18`) into `S-CPU`.
    ///
    /// # Errors
    /// Returns [`ImportError`] if the file exceeds [`MAX_BYTES`], lacks a version-2
    /// header, or exceeds debugger symbol/row limits.
    pub fn add_ld65(&mut self, origin: &str, text: &str) -> Result<ImportReport, ImportError> {
        let parsed = ld65::parse(origin, text)?;
        self.commit(SnesCpu::Scpu, SnesImporter::Ld65, origin, parsed)
    }

    /// Import a linked Calypsi 65816 `ELF`/`DWARF` executable (`EM_65816 = 257`) into `S-CPU`.
    ///
    /// # Errors
    /// Returns [`ImportError`] if the buffer is too large, is not a linked
    /// `EM_65816` `ET_EXEC` ELF binary, or exceeds debugger symbol/row limits.
    /// Truncated, compressed, or corrupt `DWARF` sections emit a non-fatal
    /// diagnostic in [`ImportReport::diagnostics`] while keeping ELF symbols.
    pub fn add_calypsi_elf(
        &mut self,
        origin: &str,
        bytes: &[u8],
    ) -> Result<ImportReport, ImportError> {
        let parsed = calypsi::parse(origin, bytes)?;
        self.commit(SnesCpu::Scpu, SnesImporter::CalypsiElf, origin, parsed)
    }

    /// Import `SPC700` symbols and optional source lines (`WLA-DX` `wla-spc700`
    /// `.sym` or flat 16-bit `ARAM` symbol table) into [`SnesCpu::Spc700`].
    ///
    /// # Errors
    /// Returns [`ImportError`] if the file exceeds [`MAX_BYTES`], has no
    /// recognised `SPC700` symbol entries, or exceeds debugger limits.
    pub fn add_spc700(&mut self, origin: &str, text: &str) -> Result<ImportReport, ImportError> {
        let parsed = spc::parse(origin, text)?;
        self.commit(SnesCpu::Spc700, SnesImporter::Spc700, origin, parsed)
    }

    /// Nearest symbol on `cpu` at or below `pc` within the same 64 KiB bank,
    /// returning `(name, byte_offset)`.
    #[must_use]
    pub fn resolve(&self, cpu: SnesCpu, pc: u32) -> Option<(&str, u32)> {
        self.resolve_entry(cpu, pc)
            .map(|(entry, offset)| (entry.name, offset))
    }

    /// Full [`SymbolEntry`] for the nearest symbol on `cpu` at or below `pc`
    /// within the same 64 KiB bank, plus its byte offset.
    #[must_use]
    pub fn resolve_entry(&self, cpu: SnesCpu, pc: u32) -> Option<(SymbolEntry<'_>, u32)> {
        if pc > cpu.mask() {
            return None;
        }
        let bank_start = pc & 0x00ff_0000;
        let ((_, address), &idx) = self
            .by_addr
            .range((cpu, bank_start)..=(cpu, pc))
            .next_back()?;
        let distance = pc - address;
        if distance >= MAX_DISTANCE {
            return None;
        }
        let stored = self.entries.get(idx)?;
        Some((stored.as_entry(), distance))
    }

    /// Nearest `S-CPU` symbol at or below a ROM file byte offset, when imported
    /// with ROM segment placement (`ld65` `.dbg`).
    #[must_use]
    pub fn resolve_rom_offset(&self, rom_offset: u32) -> Option<(&str, u32)> {
        let (&start, &idx) = self.by_rom_offset.range(..=rom_offset).next_back()?;
        let distance = rom_offset - start;
        if distance >= MAX_DISTANCE {
            return None;
        }
        let stored = self.entries.get(idx)?;
        Some((stored.name.as_str(), distance))
    }

    /// Exact logical address for `name` in `cpu`'s address space when unambiguous.
    #[must_use]
    pub fn lookup(&self, cpu: SnesCpu, name: &str) -> Option<u32> {
        self.lookup_entry(cpu, name).map(|entry| entry.address)
    }

    /// Full [`SymbolEntry`] for `name` in `cpu`'s address space when unambiguous.
    #[must_use]
    pub fn lookup_entry(&self, cpu: SnesCpu, name: &str) -> Option<SymbolEntry<'_>> {
        let ids = self.by_name.get(&(cpu, name.to_string()))?;
        let [only] = ids.as_slice() else {
            return None;
        };
        self.entries.get(*only).map(StoredSymbol::as_entry)
    }

    /// Resolve a symbol name optionally prefixed with `scpu:`, `cpu:`, `spc700:`, or `smp:`.
    /// Returns `None` if unknown or ambiguous across addresses or CPUs.
    #[must_use]
    pub fn lookup_qualified(&self, name: &str) -> Option<(SnesCpu, u32)> {
        let (filter, bare) = if let Some((prefix, rest)) = name.split_once(':') {
            match prefix {
                "scpu" | "cpu" => (Some(SnesCpu::Scpu), rest),
                "spc700" | "smp" => (Some(SnesCpu::Spc700), rest),
                _ => (None, name),
            }
        } else {
            (None, name)
        };
        let mut found = None;
        for cpu in [SnesCpu::Scpu, SnesCpu::Spc700] {
            if filter.is_some_and(|want| want != cpu) {
                continue;
            }
            if let Some(addr) = self.lookup(cpu, bare) {
                if found.is_some() {
                    return None;
                }
                found = Some((cpu, addr));
            }
        }
        found
    }

    /// Iterate every symbol belonging to `cpu`, in name and import order.
    pub fn entries(&self, cpu: SnesCpu) -> impl Iterator<Item = SymbolEntry<'_>> {
        self.by_name
            .range((cpu, String::new())..)
            .take_while(move |((owner, _), _)| *owner == cpu)
            .flat_map(|(_, ids)| {
                ids.iter()
                    .filter_map(|&idx| self.entries.get(idx).map(StoredSymbol::as_entry))
            })
    }

    /// Look up an assembler constant / definition (`WLA-DX` `[definitions]` or `ld65` `type=equ`).
    #[must_use]
    pub fn definition(&self, name: &str) -> Option<u64> {
        self.definitions.get(name).copied()
    }

    /// Iterate all imported assembler definitions in name order.
    pub fn definitions(&self) -> impl Iterator<Item = (&str, u64)> {
        self.definitions
            .iter()
            .map(|(name, &value)| (name.as_str(), value))
    }

    /// Read-only source map for `cpu`.
    #[must_use]
    pub const fn source(&self, cpu: SnesCpu) -> &SnesSourceMap {
        match cpu {
            SnesCpu::Scpu => &self.scpu_source,
            SnesCpu::Spc700 => &self.spc_source,
        }
    }

    /// Mutable source map for `cpu`.
    pub fn source_mut(&mut self, cpu: SnesCpu) -> &mut SnesSourceMap {
        match cpu {
            SnesCpu::Scpu => &mut self.scpu_source,
            SnesCpu::Spc700 => &mut self.spc_source,
        }
    }

    /// Look up the source file, line, and optional column for `pc` on `cpu`.
    #[must_use]
    pub fn line_for(&self, cpu: SnesCpu, pc: u32) -> Option<SourceLocation<'_>> {
        self.source(cpu).line_for(pc)
    }

    /// Resolve all unloaded source files across both `S-CPU` and `SPC700` via
    /// `resolver`. Any missing or unreadable file produces a structured
    /// [`SymbolDiagnosticKind::MissingSource`] diagnostic, recorded in
    /// [`Self::diagnostics`] and returned to the caller.
    #[must_use]
    pub fn load_sources(&mut self, resolver: &mut dyn SourceResolver) -> Vec<SymbolDiagnostic> {
        let mut emitted = self.scpu_source.load_sources(resolver);
        emitted.extend(self.spc_source.load_sources(resolver));
        self.diagnostics.extend(emitted.iter().cloned());
        emitted
    }

    /// All non-fatal diagnostics recorded across imports and source resolution.
    #[must_use]
    pub fn diagnostics(&self) -> &[SymbolDiagnostic] {
        &self.diagnostics
    }

    /// Iterate only missing-source diagnostics.
    pub fn missing_source_diagnostics(&self) -> impl Iterator<Item = &SymbolDiagnostic> {
        self.diagnostics
            .iter()
            .filter(|diag| diag.is_missing_source())
    }

    fn commit(
        &mut self,
        cpu: SnesCpu,
        importer: SnesImporter,
        origin: &str,
        parsed: ParsedImport,
    ) -> Result<ImportReport, ImportError> {
        if self.entries.len().saturating_add(parsed.symbols.len()) > MAX_SYMBOLS {
            return Err(ImportError {
                importer,
                origin: origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: format!("symbol limit ({MAX_SYMBOLS}) exceeded"),
                },
            });
        }
        let source_map = match cpu {
            SnesCpu::Scpu => &mut self.scpu_source,
            SnesCpu::Spc700 => &mut self.spc_source,
        };
        let lines_added = source_map
            .append(parsed.source_files, parsed.source_rows)
            .map_err(|detail| ImportError {
                importer,
                origin: origin.to_string(),
                kind: ImportErrorKind::LimitExceeded {
                    detail: detail.to_string(),
                },
            })?;

        let mut symbols_added = 0usize;
        for sym in parsed.symbols {
            if self.insert_symbol(sym) {
                symbols_added = symbols_added.saturating_add(1);
            }
        }
        let mut definitions_added = 0usize;
        for (name, value) in parsed.definitions {
            if self.definitions.insert(name, value).is_none() {
                definitions_added = definitions_added.saturating_add(1);
            }
        }
        self.diagnostics.extend(parsed.diagnostics.iter().cloned());
        Ok(ImportReport {
            symbols_added,
            definitions_added,
            lines_added,
            diagnostics: parsed.diagnostics,
        })
    }

    fn insert_symbol(&mut self, sym: RawSymbol) -> bool {
        let key = (sym.cpu, sym.name.clone());
        if let Some(existing) = self.by_name.get(&key)
            && existing
                .iter()
                .filter_map(|&idx| self.entries.get(idx))
                .any(|entry| entry.address == sym.address)
        {
            return false;
        }
        let idx = self.entries.len();
        let cpu = sym.cpu;
        let address = sym.address;
        let rom_offset = sym.rom_offset;
        let rank = sym.rank;
        self.entries.push(StoredSymbol {
            cpu,
            name: sym.name,
            address,
            size: sym.size,
            rom_offset,
            kind: sym.kind,
            rank,
            importer: sym.importer,
            origin: sym.origin,
        });
        let replace = self
            .by_addr
            .get(&(cpu, address))
            .copied()
            .and_then(|prev_idx| self.entries.get(prev_idx))
            .is_none_or(|prev| rank < prev.rank);
        if replace {
            let _ = self.by_addr.insert((cpu, address), idx);
        }
        if cpu == SnesCpu::Scpu
            && let Some(offset) = rom_offset
        {
            let _ = self.by_rom_offset.entry(offset).or_insert(idx);
        }
        self.by_name.entry(key).or_default().push(idx);
        true
    }
}

pub(super) fn hex_u8(token: &str) -> Option<u8> {
    if token.is_empty() || token.len() > 2 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(token, 16).ok()
}

pub(super) fn hex_u16(token: &str) -> Option<u16> {
    if token.is_empty() || token.len() > 4 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(token, 16).ok()
}

pub(super) fn hex_u32(token: &str) -> Option<u32> {
    if token.is_empty() || token.len() > 8 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(token, 16).ok()
}

pub(super) fn hex_u64(token: &str) -> Option<u64> {
    if token.is_empty() || token.len() > 16 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(token, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Pinned `wla-dx a8880e7` (`wlalink` v5.25a) v3 65816 `.sym` fixture.
    const WLA_65816_V3_FIXTURE: &str = "\
; generated for TopEmu unit tests matching wla-dx a8880e7 (wlalink v5.25a)
[information]
version 3
wlasymbol true

[labels]
00:8000 reset
00:8006 main_loop
01:8000 bank1_entry
7e:0100 player_x

[definitions]
00000006 _sizeof_reset
00002100 INIDISP

[sections]
00000000 00:0000 8000 0000000c Main

[source files v2]
0001:0001 a1b2c3d4 src/reset.asm
0001:0002 11223344 src/missing_inc.inc

[rom checksum]
4fe49696

[addr-to-line mapping v2]
00000000 00:0000 8000 0001:0001:0000000a
00000003 00:0003 8003 0001:0001:0000000b
00000006 00:0006 8006 0001:0001:0000000f
0000000a 00:000a 800a 0001:0001:00000000
";

    /// Legacy WLA-DX v1 `.sym` fixture with `[source files]` and `[addr-to-line mapping]`.
    const WLA_65816_V1_FIXTURE: &str = "\
[labels]
00:8100 v1_start
[source files]
0001 deadbeef src/legacy.asm
[addr-to-line mapping]
00:8100 0001:0005
00:8103 0001:0006
00:8105 0001:0000
";

    /// Pinned `wla-dx a8880e7` (`wla-spc700` v10.9a + `wlalink` v5.25a) SPC700 `.sym` fixture.
    const WLA_SPC700_FIXTURE: &str = "\
; generated for TopEmu unit tests matching wla-dx a8880e7 (wla-spc700 v10.9a)
[information]
version 3
wlasymbol true

[labels]
00:0200 spc_entry
00:020f spc_halt

[definitions]
0000000f _sizeof_spc_entry
00000002 _sizeof_spc_halt

[source files v2]
0001:0001 d9a1b7ee testroms/snes/spc_echo.s

[addr-to-line mapping v2]
00000000 00:0000 0200 0001:0001:0000001a
0000000f 00:000f 020f 0001:0001:00000024
00000011 00:0011 0211 0001:0001:00000000
";

    /// `asar` NO$SNS-style `.sym` fixture (`BB:OOOO` and 6-digit `BBOOOO`).
    const ASAR_NOCASH_FIXTURE: &str = "\
; asar --symbols=nocash synthetic fixture
00:8000 asar_reset ; entry point
008010 asar_nmi
C00100 hirom_routine
7E0200 ram_flag
";

    /// `asar` WLA-style `.sym` fixture (`asar --symbols=wla`).
    const ASAR_WLA_FIXTURE: &str = "\
; asar --symbols=wla synthetic fixture
[labels]
80:8000 fastrom_entry
80:8020 fastrom_irq
[definitions]
00000010 TILE_COUNT
";

    /// Pinned `cc65 V2.19` (`ca65 --cpu 65816 -g` + `ld65 --dbgfile`) fixture
    /// exercising `LoROM`, `HiROM` `$C0:0000`, explicit `bank=1` relocation, scopes,
    /// cheap locals, and C (`type=1`) source priority over generated assembly.
    const LD65_DBG_FIXTURE: &str = "\
version\tmajor=2,minor=0
info\tcsym=0,file=3,lib=0,line=5,mod=1,scope=2,seg=4,span=5,sym=6,type=0
file\tid=0,name=\"src/main.c\",size=256,mtime=0x6B2818C0,mod=0
file\tid=1,name=\"src/main.s\",size=512,mtime=0x6B2818C0,mod=0
file\tid=2,name=\"src/bank1.s\",size=128,mtime=0x6B2818C0,mod=0
seg\tid=0,name=\"CODE\",start=0x008000,size=0x0040,addrsize=absolute,type=ro,oname=\"game.sfc\",ooffs=0
seg\tid=1,name=\"BANK1\",start=0x8000,bank=1,size=0x0020,addrsize=absolute,type=ro,oname=\"game.sfc\",ooffs=32768
seg\tid=2,name=\"HIROM\",start=0xC00000,size=0x0010,addrsize=absolute,type=ro,oname=\"game.sfc\",ooffs=65536
seg\tid=3,name=\"BSS\",start=0x7E0100,size=0x0020,addrsize=absolute,type=rw
scope\tid=0,name=\"\",mod=0
scope\tid=1,name=\"audio\",mod=0,parent=0
span\tid=0,seg=0,start=0,size=6
span\tid=1,seg=0,start=0,size=3
span\tid=2,seg=1,start=4,size=4
span\tid=3,seg=2,start=0,size=5
span\tid=4,seg=3,start=0,size=2
sym\tid=0,name=\"reset\",addrsize=absolute,scope=0,val=0x8000,seg=0,type=lab
sym\tid=1,name=\"@loop\",addrsize=absolute,parent=0,val=0x8004,seg=0,type=lab
sym\tid=2,name=\"tick\",addrsize=absolute,scope=1,val=0x8004,seg=1,type=lab
sym\tid=3,name=\"hi_entry\",addrsize=absolute,scope=0,val=0xC00000,seg=2,type=lab
sym\tid=4,name=\"INIDISP\",addrsize=absolute,scope=0,val=0x2100,type=equ
sym\tid=5,name=\"external_fn\",addrsize=absolute,scope=0,type=imp
line\tid=0,file=0,line=42,type=1,span=0
line\tid=1,file=1,line=10,span=1
line\tid=2,file=2,line=7,span=2
line\tid=3,file=1,line=99,span=3
line\tid=4,file=1,line=5,span=4
";

    fn write_shdrs(buf: &mut Vec<u8>, shdrs: &[[u32; 10]]) {
        for shdr in shdrs {
            for word in shdr {
                buf.extend_from_slice(&word.to_le_bytes());
            }
        }
    }

    fn write_elf32_ehdr(image: &mut [u8], shoff: u32, shnum: u16, shstrndx: u16) {
        image[0..4].copy_from_slice(b"\x7fELF");
        image[4] = 1;
        image[5] = 1;
        image[6] = 1;
        image[16..18].copy_from_slice(&2u16.to_le_bytes());
        image[18..20].copy_from_slice(&EM_65816.to_le_bytes());
        image[20..24].copy_from_slice(&1u32.to_le_bytes());
        image[24..28].copy_from_slice(&0x0000_8000u32.to_le_bytes());
        image[32..36].copy_from_slice(&shoff.to_le_bytes());
        image[40..42].copy_from_slice(&52u16.to_le_bytes());
        image[46..48].copy_from_slice(&40u16.to_le_bytes());
        image[48..50].copy_from_slice(&shnum.to_le_bytes());
        image[50..52].copy_from_slice(&shstrndx.to_le_bytes());
    }

    fn push_cstr(table: &mut Vec<u8>, text: &str) -> u32 {
        let off = u32::try_from(table.len()).unwrap();
        table.extend_from_slice(text.as_bytes());
        table.push(0);
        off
    }

    fn build_calypsi_symtab() -> (Vec<u8>, Vec<u8>) {
        let mut strtab = vec![0u8];
        let sym_local = push_cstr(&mut strtab, ".Ltmp0");
        let sym_main = push_cstr(&mut strtab, "calypsi_main");
        let sym_counter = push_cstr(&mut strtab, "frame_counter");
        let sym_oob = push_cstr(&mut strtab, "bad_high_sym");

        let mut symtab = Vec::new();
        let entries = [
            (0u32, 0u32, 0u32, 0u8, 0u16),          // SHN_UNDEF
            (sym_local, 0x0000_8004, 0, 0x00, 1),   // LOCAL .Ltmp0 (skipped)
            (sym_main, 0x0000_8000, 12, 0x12, 1),   // GLOBAL STT_FUNC in .text
            (sym_counter, 0x007e_0100, 2, 0x11, 2), // GLOBAL STT_OBJECT in .bss
            (sym_oob, 0x0200_0000, 4, 0x12, 1),     // Out-of-range 24-bit addr
        ];
        for (name, value, size, info, shndx) in entries {
            symtab.extend_from_slice(&name.to_le_bytes());
            symtab.extend_from_slice(&value.to_le_bytes());
            symtab.extend_from_slice(&size.to_le_bytes());
            symtab.push(info);
            symtab.push(0);
            symtab.extend_from_slice(&shndx.to_le_bytes());
        }
        (strtab, symtab)
    }

    fn build_calypsi_dwarf(corrupt_debug_line: bool) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let debug_abbrev = vec![
            0x01, 0x11, 0x00, // abbrev 1, DW_TAG_compile_unit, DW_CHILDREN_no
            0x10, 0x17, // DW_AT_stmt_list, DW_FORM_sec_offset
            0x1b, 0x08, // DW_AT_comp_dir, DW_FORM_string
            0x00, 0x00, 0x00,
        ];

        let mut cu_body = Vec::new();
        cu_body.extend_from_slice(&4u16.to_le_bytes()); // DWARF v4
        cu_body.extend_from_slice(&0u32.to_le_bytes()); // debug_abbrev_offset = 0
        cu_body.push(4); // address_size = 4
        cu_body.push(1); // abbrev code 1
        cu_body.extend_from_slice(&0u32.to_le_bytes()); // DW_AT_stmt_list = 0
        cu_body.extend_from_slice(b"/proj/snes\0"); // DW_AT_comp_dir
        let mut debug_info = Vec::new();
        debug_info.extend_from_slice(&u32::try_from(cu_body.len()).unwrap().to_le_bytes());
        debug_info.extend_from_slice(&cu_body);

        let mut header_fields = vec![1, 1, 1, 0xfb, 14, 13];
        header_fields.extend_from_slice(&[0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1]);
        header_fields.extend_from_slice(b"src\0\0");
        header_fields.extend_from_slice(b"kernel.c\0");
        header_fields.extend_from_slice(&[1, 0, 0, 0]);

        let mut opcodes = Vec::new();
        opcodes.extend_from_slice(&[0x00, 0x05, 0x02]);
        opcodes.extend_from_slice(&0x0000_8000u32.to_le_bytes());
        opcodes.extend_from_slice(&[0x03, 9, 0x05, 5, 0x01]);
        opcodes.extend_from_slice(&[0x02, 4, 0x03, 2, 0x05, 9, 0x01]);
        opcodes.extend_from_slice(&[0x02, 8, 0x00, 0x01, 0x01]);

        let mut line_body = Vec::new();
        line_body.extend_from_slice(&4u16.to_le_bytes());
        line_body.extend_from_slice(&u32::try_from(header_fields.len()).unwrap().to_le_bytes());
        line_body.extend_from_slice(&header_fields);
        line_body.extend_from_slice(&opcodes);

        let mut debug_line = Vec::new();
        debug_line.extend_from_slice(&u32::try_from(line_body.len()).unwrap().to_le_bytes());
        debug_line.extend_from_slice(&line_body);
        if corrupt_debug_line {
            debug_line.truncate(14);
        }
        (debug_abbrev, debug_info, debug_line)
    }

    fn build_synthetic_calypsi_elf(corrupt_debug_line: bool, compress_dwarf: bool) -> Vec<u8> {
        let mut shstrtab = vec![0u8];
        let sh_text = push_cstr(&mut shstrtab, ".text");
        let sh_bss = push_cstr(&mut shstrtab, ".bss");
        let sh_strtab = push_cstr(&mut shstrtab, ".strtab");
        let sh_symtab = push_cstr(&mut shstrtab, ".symtab");
        let sh_abbrev = push_cstr(&mut shstrtab, ".debug_abbrev");
        let sh_info = push_cstr(&mut shstrtab, ".debug_info");
        let sh_line = push_cstr(
            &mut shstrtab,
            if compress_dwarf {
                ".zdebug_line"
            } else {
                ".debug_line"
            },
        );
        let sh_shstrtab = push_cstr(&mut shstrtab, ".shstrtab");

        let (strtab, symtab) = build_calypsi_symtab();
        let (debug_abbrev, debug_info, debug_line) = build_calypsi_dwarf(corrupt_debug_line);
        let text_data = vec![0xeau8; 16];

        let mut image = vec![0u8; 52];
        let mut place = |data: &[u8]| -> (u32, u32) {
            while image.len() % 4 != 0 {
                image.push(0);
            }
            let off = u32::try_from(image.len()).unwrap();
            image.extend_from_slice(data);
            (off, u32::try_from(data.len()).unwrap())
        };
        let (text_off, text_sz) = place(&text_data);
        let (str_off, str_sz) = place(&strtab);
        let (sym_off, sym_sz) = place(&symtab);
        let (abbr_off, abbr_sz) = place(&debug_abbrev);
        let (info_off, info_sz) = place(&debug_info);
        let (line_off, line_sz) = place(&debug_line);
        let (shstr_off, shstr_sz) = place(&shstrtab);

        while image.len() % 4 != 0 {
            image.push(0);
        }
        let shoff = u32::try_from(image.len()).unwrap();
        let shdrs: [[u32; 10]; 9] = [
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            [sh_text, 1, 6, 0x0000_8000, text_off, text_sz, 0, 0, 1, 0],
            [sh_bss, 8, 3, 0x007e_0100, 0, 4, 0, 0, 1, 0],
            [sh_strtab, 3, 0, 0, str_off, str_sz, 0, 0, 1, 0],
            [sh_symtab, 2, 0, 0, sym_off, sym_sz, 3, 2, 4, 16],
            [sh_abbrev, 1, 0, 0, abbr_off, abbr_sz, 0, 0, 1, 0],
            [sh_info, 1, 0, 0, info_off, info_sz, 0, 0, 1, 0],
            [sh_line, 1, 0, 0, line_off, line_sz, 0, 0, 1, 0],
            [sh_shstrtab, 3, 0, 0, shstr_off, shstr_sz, 0, 0, 1, 0],
        ];
        write_shdrs(&mut image, &shdrs);
        write_elf32_ehdr(&mut image, shoff, 9, 8);
        image
    }

    #[test]
    fn wla_dx_v3_and_v1_import_labels_definitions_and_lines() {
        assert_eq!(detect_text(WLA_65816_V3_FIXTURE), Some(SnesSidecar::WlaDx));
        let mut syms = SnesSymbols::new();
        let report = syms.add_wla("game.sym", WLA_65816_V3_FIXTURE).unwrap();
        assert_eq!(report.symbols_added, 4);
        assert_eq!(report.definitions_added, 2);
        assert_eq!(report.lines_added, 3);
        assert!(report.diagnostics.is_empty());

        assert_eq!(syms.lookup(SnesCpu::Scpu, "reset"), Some(0x00_8000));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "bank1_entry"), Some(0x01_8000));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "player_x"), Some(0x7e_0100));
        assert_eq!(syms.resolve(SnesCpu::Scpu, 0x00_8002), Some(("reset", 2)));
        assert_eq!(
            syms.resolve(SnesCpu::Scpu, 0x00_8008),
            Some(("main_loop", 2))
        );
        // Bank boundary: bank $00 symbol must never bleed into bank $01.
        assert_eq!(syms.resolve(SnesCpu::Scpu, 0x01_0010), None);
        assert_eq!(syms.definition("INIDISP"), Some(0x2100));
        assert_eq!(syms.definition("_sizeof_reset"), Some(6));

        // Source-line lookup (v2/v3 mapping) and line-0 sequence boundary.
        let loc0 = syms.line_for(SnesCpu::Scpu, 0x00_8000).unwrap();
        assert_eq!(loc0.file, "src/reset.asm");
        assert_eq!(loc0.line, 10);
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x00_8002).map(|l| l.line),
            Some(10)
        );
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x00_8003).map(|l| l.line),
            Some(11)
        );
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x00_8009).map(|l| l.line),
            Some(15)
        );
        assert_eq!(syms.line_for(SnesCpu::Scpu, 0x00_800a), None);
        assert_eq!(
            syms.source(SnesCpu::Scpu).file_crc32("src/reset.asm"),
            Some(0xa1b2_c3d4)
        );

        // Legacy v1 mapping appends cleanly.
        let v1_report = syms.add_wla("legacy.sym", WLA_65816_V1_FIXTURE).unwrap();
        assert_eq!(v1_report.symbols_added, 1);
        assert_eq!(v1_report.lines_added, 2);
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x00_8101),
            Some(SourceLocation {
                file: "src/legacy.asm",
                line: 5,
                column: None,
            })
        );
        assert_eq!(syms.line_for(SnesCpu::Scpu, 0x00_8105), None);
    }

    #[test]
    fn asar_nocash_and_wla_styles_import_cleanly() {
        assert_eq!(
            detect_text(ASAR_NOCASH_FIXTURE),
            Some(SnesSidecar::AsarNoCash)
        );
        let mut syms = SnesSymbols::new();
        let r1 = syms.add_asar("nocash.sym", ASAR_NOCASH_FIXTURE).unwrap();
        assert_eq!(r1.symbols_added, 4);
        assert!(r1.diagnostics.is_empty());
        assert_eq!(syms.lookup(SnesCpu::Scpu, "asar_reset"), Some(0x00_8000));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "asar_nmi"), Some(0x00_8010));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "hirom_routine"), Some(0xc0_0100));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "ram_flag"), Some(0x7e_0200));

        let r2 = syms.add_asar("wla_asar.sym", ASAR_WLA_FIXTURE).unwrap();
        assert_eq!(r2.symbols_added, 2);
        assert_eq!(r2.definitions_added, 1);
        assert_eq!(syms.lookup(SnesCpu::Scpu, "fastrom_entry"), Some(0x80_8000));
        assert_eq!(syms.definition("TILE_COUNT"), Some(0x10));
    }

    #[test]
    fn ld65_dbg_relocates_banks_scopes_and_c_lines() {
        assert_eq!(detect_text(LD65_DBG_FIXTURE), Some(SnesSidecar::Ld65Dbg));
        let mut syms = SnesSymbols::new();
        let report = syms.add_ld65("game.dbg", LD65_DBG_FIXTURE).unwrap();
        assert_eq!(report.symbols_added, 4);
        assert_eq!(report.definitions_added, 1);
        assert!(report.diagnostics.is_empty());

        assert_eq!(syms.lookup(SnesCpu::Scpu, "reset"), Some(0x00_8000));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "reset:@loop"), Some(0x00_8004));
        // Explicit bank=1 relocation on 16-bit start=0x8000 -> $01:8004.
        assert_eq!(syms.lookup(SnesCpu::Scpu, "audio::tick"), Some(0x01_8004));
        // HiROM 24-bit segment start -> $C0:0000.
        assert_eq!(syms.lookup(SnesCpu::Scpu, "hi_entry"), Some(0xc0_0000));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "external_fn"), None);
        assert_eq!(syms.definition("INIDISP"), Some(0x2100));

        // C source line (type=1) wins over generated asm span at $00:8000..$00:8006.
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x00_8001),
            Some(SourceLocation {
                file: "src/main.c",
                line: 42,
                column: None,
            })
        );
        // Bank 1 span relocated to $01:8004..$01:8008.
        assert_eq!(
            syms.line_for(SnesCpu::Scpu, 0x01_8006),
            Some(SourceLocation {
                file: "src/bank1.s",
                line: 7,
                column: None,
            })
        );
        // HiROM span at $C0:0000 with ROM offset 65536.
        assert_eq!(syms.resolve_rom_offset(65_538), Some(("hi_entry", 2)));
        // BSS rw segment with no ooffs produces no code line at $7E:0100.
        assert_eq!(syms.line_for(SnesCpu::Scpu, 0x7e_0100), None);
    }

    #[test]
    fn calypsi_elf_dwarf_extracts_symbols_columns_and_survives_corruption() {
        let elf = build_synthetic_calypsi_elf(false, false);
        assert!(is_calypsi_elf(&elf));
        let mut syms = SnesSymbols::new();
        let report = syms.add_calypsi_elf("game.elf", &elf).unwrap();
        assert_eq!(report.symbols_added, 2);
        assert_eq!(report.lines_added, 2);
        // Out-of-range symbol emitted a typed diagnostic rather than panicking.
        assert!(report.diagnostics.iter().any(|d| matches!(
            d.kind,
            SymbolDiagnosticKind::AddressOutOfRange {
                address: 0x0200_0000,
                ..
            }
        )));

        let main_entry = syms.lookup_entry(SnesCpu::Scpu, "calypsi_main").unwrap();
        assert_eq!(main_entry.address, 0x00_8000);
        assert_eq!(main_entry.size, Some(12));
        assert_eq!(main_entry.kind, SnesSymbolKind::Function);
        let counter = syms.lookup_entry(SnesCpu::Scpu, "frame_counter").unwrap();
        assert_eq!(counter.address, 0x7e_0100);
        assert_eq!(counter.size, Some(2));
        assert_eq!(counter.kind, SnesSymbolKind::Object);
        assert_eq!(syms.lookup(SnesCpu::Scpu, ".Ltmp0"), None);

        let loc1 = syms.line_for(SnesCpu::Scpu, 0x00_8002).unwrap();
        assert_eq!(loc1.file, "/proj/snes/src/kernel.c");
        assert_eq!(loc1.line, 10);
        assert_eq!(loc1.column, Some(5));

        let loc2 = syms.line_for(SnesCpu::Scpu, 0x00_8006).unwrap();
        assert_eq!(loc2.line, 12);
        assert_eq!(loc2.column, Some(9));
        assert_eq!(syms.line_for(SnesCpu::Scpu, 0x00_800c), None);

        // Truncated .debug_line emits MalformedDwarf diagnostic and preserves ELF symbols.
        let truncated = build_synthetic_calypsi_elf(true, false);
        let mut syms_trunc = SnesSymbols::new();
        let trunc_report = syms_trunc.add_calypsi_elf("trunc.elf", &truncated).unwrap();
        assert_eq!(trunc_report.symbols_added, 2);
        assert_eq!(trunc_report.lines_added, 0);
        assert!(
            trunc_report
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, SymbolDiagnosticKind::MalformedDwarf { .. }))
        );

        // Compressed .zdebug_line emits UnsupportedFeature and preserves ELF symbols.
        let compressed = build_synthetic_calypsi_elf(false, true);
        let mut syms_comp = SnesSymbols::new();
        let comp_report = syms_comp.add_calypsi_elf("comp.elf", &compressed).unwrap();
        assert_eq!(comp_report.symbols_added, 2);
        assert!(
            comp_report
                .diagnostics
                .iter()
                .any(|d| matches!(d.kind, SymbolDiagnosticKind::UnsupportedFeature { .. }))
        );
    }

    #[test]
    fn spc700_symbols_stay_strictly_partitioned_from_scpu() {
        let mut syms = SnesSymbols::new();
        let _ = syms.add_wla("cpu.sym", WLA_65816_V3_FIXTURE).unwrap();
        let spc_report = syms.add_spc700("spc.sym", WLA_SPC700_FIXTURE).unwrap();
        assert_eq!(spc_report.symbols_added, 2);
        assert_eq!(spc_report.lines_added, 2);

        // Flat SPC700 table also imports cleanly into SPC700 space.
        let flat = "; flat spc700 map\n$0300 dsp_tick\nspc700 0310 dsp_end\n01:0200 bad_bank\n";
        let flat_report = syms.add_spc700("flat_spc.sym", flat).unwrap();
        assert_eq!(flat_report.symbols_added, 2);
        assert!(flat_report.diagnostics.iter().any(|d| matches!(
            d.kind,
            SymbolDiagnosticKind::AddressOutOfRange {
                address: 0x01_0200,
                ..
            }
        )));

        // Strict S-CPU vs SPC700 separation.
        assert_eq!(syms.lookup(SnesCpu::Spc700, "spc_entry"), Some(0x0200));
        assert_eq!(syms.lookup(SnesCpu::Scpu, "spc_entry"), None);
        assert_eq!(syms.lookup(SnesCpu::Spc700, "reset"), None);
        assert_eq!(
            syms.lookup_qualified("spc700:spc_entry"),
            Some((SnesCpu::Spc700, 0x0200))
        );
        assert_eq!(
            syms.lookup_qualified("scpu:reset"),
            Some((SnesCpu::Scpu, 0x00_8000))
        );
        assert_eq!(
            syms.resolve(SnesCpu::Spc700, 0x0204),
            Some(("spc_entry", 4))
        );
        assert_eq!(syms.resolve(SnesCpu::Scpu, 0x0204), None);
        assert_eq!(
            syms.line_for(SnesCpu::Spc700, 0x0202)
                .map(|l| (l.file, l.line)),
            Some(("testroms/snes/spc_echo.s", 26))
        );
        assert_eq!(syms.line_for(SnesCpu::Scpu, 0x0202), None);
    }

    #[test]
    fn missing_sources_emit_typed_diagnostics_without_failing() {
        let mut syms = SnesSymbols::new();
        let _ = syms.add_wla("game.sym", WLA_65816_V3_FIXTURE).unwrap();
        let _ = syms.add_spc700("spc.sym", WLA_SPC700_FIXTURE).unwrap();

        let mut resolver = |path: &str, _comp_dir: Option<&str>, _limit: usize| match path {
            "src/reset.asm" => Ok(String::from("reset:\n    nop\n")),
            other => Err(format!("file not found: {other}")),
        };
        let emitted = syms.load_sources(&mut resolver);
        assert_eq!(emitted.len(), 2);
        assert!(emitted.iter().all(SymbolDiagnostic::is_missing_source));
        assert!(
            emitted
                .iter()
                .any(|d| d.missing_source_path() == Some("src/missing_inc.inc"))
        );
        assert!(
            emitted
                .iter()
                .any(|d| d.missing_source_path() == Some("testroms/snes/spc_echo.s"))
        );
        assert_eq!(
            syms.source(SnesCpu::Scpu).text("src/reset.asm"),
            Some(Ok("reset:\n    nop\n"))
        );
        assert!(matches!(
            syms.source(SnesCpu::Scpu).text("src/missing_inc.inc"),
            Some(Err(_))
        ));
        assert_eq!(syms.missing_source_diagnostics().count(), 2);
    }

    #[test]
    fn malformed_inputs_return_typed_errors_or_diagnostics_and_never_panic() {
        let mut syms = SnesSymbols::new();

        // Wrong ELF magic & wrong e_machine.
        let err_magic = syms.add_calypsi_elf("bad.elf", b"not an elf").unwrap_err();
        assert!(matches!(
            err_magic.kind,
            ImportErrorKind::UnrecognizedFormat { .. }
        ));
        let mut wrong_machine = build_synthetic_calypsi_elf(false, false);
        wrong_machine[18..20].copy_from_slice(&4u16.to_le_bytes()); // EM_68K
        let err_mach = syms
            .add_calypsi_elf("m68k.elf", &wrong_machine)
            .unwrap_err();
        assert!(matches!(
            err_mach.kind,
            ImportErrorKind::UnsupportedMachine { machine: 4 }
        ));

        // Unsupported ld65 version & missing version.
        let err_ver = syms
            .add_ld65("v9.dbg", "version\tmajor=9,minor=0\n")
            .unwrap_err();
        assert!(matches!(
            err_ver.kind,
            ImportErrorKind::UnsupportedVersion { .. }
        ));
        let err_hdr = syms
            .add_ld65("nohdr.dbg", "file\tid=0,name=\"a.s\"\n")
            .unwrap_err();
        assert!(matches!(
            err_hdr.kind,
            ImportErrorKind::MalformedHeader { .. }
        ));

        // Unrecognized WLA / asar / SPC700 inputs.
        assert!(matches!(
            syms.add_wla("junk.sym", "just garbage").unwrap_err().kind,
            ImportErrorKind::UnrecognizedFormat { .. }
        ));
        assert!(matches!(
            syms.add_asar("junk.sym", "just garbage").unwrap_err().kind,
            ImportErrorKind::UnrecognizedFormat { .. }
        ));
        assert!(matches!(
            syms.add_spc700("junk.sym", "just garbage")
                .unwrap_err()
                .kind,
            ImportErrorKind::UnrecognizedFormat { .. }
        ));

        // Non-fatal malformed lines inside an otherwise valid WLA file emit diagnostics.
        let mixed = "[labels]\n00:8000 ok_label\nnot_hex bad_line\nZZ:0000 bad_bank\n";
        let rep = syms.add_wla("mixed.sym", mixed).unwrap();
        assert_eq!(rep.symbols_added, 1);
        assert_eq!(rep.diagnostics.len(), 2);
    }
}
