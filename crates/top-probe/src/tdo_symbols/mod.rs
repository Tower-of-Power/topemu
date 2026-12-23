// SPDX-License-Identifier: MPL-2.0
//! Sidecar symbols and source lines for the 3DO ARM60 debugger.
//!
//! The host supplies bytes from files beside the disc image. Addresses are
//! ARM byte addresses with all 32 bits preserved. Sidecars never run code
//! or access the disc, emulated memory, or the host filesystem.
//!
//! # Format rules
//!
//! 1. Linked ARM ELF32 uses the file's byte order. Names come from allocated
//!    sections and DWARF line spans stay inside executable sections [1, 2].
//! 2. AIF locates its debug area after initialized code and data. Its
//!    128-byte header counts as code only for executable AIF. ASD sections
//!    carry linked addresses, not offsets from the AIF base [3, 4].
//! 3. Text maps import names and addresses only. The `TopEmu` tag is `arm`.
//!    GNU link maps, BSD `nm` and Arm Symdefs supply additional spellings [5, 6].
//! 4. A source breakpoint uses exact statement starts. Multiple paths with
//!    the same basename require a full path. The host can supply a load bias
//!    when the runtime address differs from the link address.
//!
//! The native SDT text listing columns and MPW `Stripaif` wrapper are
//! unverified. See `docs/3do-debug-symbols.md` for the supported outputs.
//!
//! # References
//!
//! - [1] [ELF for the Arm Architecture](https://github.com/ARM-software/abi-aa/blob/main/aaelf32/aaelf32.rst).
//! - [2] [DWARF 5](https://dwarfstd.org/doc/DWARF5.pdf), §6.2.
//! - [3] [Portfolio AIF header](https://ext.3dodev.com/3DO/Portfolio_2.5/OnLineDoc/DevDocs.backup/tktfldr/atsfldr/1atsb.html).
//! - [4] [Acorn Desktop Tools appendix E](https://riscos.com/support/developers/dde/appe.html), ASD.
//! - [5] [GNU ld](https://sourceware.org/binutils/docs/ld.html) and [GNU nm](https://sourceware.org/binutils/docs/binutils/nm.html).
//! - [6] [Arm linker guide](https://documentation-service.arm.com/static/5ea19e9f9931941038de96c2#page=128), §6.18.
//! - Stop API: `crates/top-machine-tdo/src/debug.rs:849`, `debug.rs:906`.

#![forbid(unsafe_code)]

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use core::fmt::{self, Display};
use top_core::tdo::debug::{Access, Debugger, Error as DebugError, Phase, Rule, Space};

mod aif;
mod elf;
mod map;

#[cfg(test)]
mod tests;

/// Same-basename candidates, in import order.
pub const SIDECAR_EXTENSIONS: &[&str] = &["map", "sym", "elf", "axf", "aif", "asd"];

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 250_000;
const MAX_NAME: usize = 4096;
const ADDRESS_LIMIT: u64 = 1 << 32;

type ParseResult<T> = Result<T, String>;

struct Symbol {
    name: String,
    address: u32,
}

/// A half-open ARM address range associated with one source line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceLine {
    pub file: Arc<str>,
    pub line: u32,
    pub start: u32,
    /// Exclusive end. May equal `0x1_0000_0000`.
    pub end: u64,
    pub statement: bool,
}

/// A sidecar read or import diagnostic.
#[derive(Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub path: String,
    pub detail: String,
}

impl Display for Diagnostic {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {}", self.path, self.detail)
    }
}

/// A rejected source breakpoint request.
#[derive(Debug)]
pub enum BreakpointError {
    InvalidLocation,
    AmbiguousFile,
    NoStatement,
    Debugger(DebugError),
}

impl Display for BreakpointError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocation => {
                out.write_str("expected file:line with a positive line number")
            }
            Self::AmbiguousFile => out.write_str("source basename matches more than one file"),
            Self::NoStatement => out.write_str("no ARM statement starts on that source line"),
            Self::Debugger(error) => write!(out, "3DO debugger rejected the breakpoint: {error:?}"),
        }
    }
}

#[derive(Default)]
struct Parsed {
    symbols: Vec<Symbol>,
    lines: Vec<SourceLine>,
    warning: Option<String>,
}

impl Parsed {
    fn symbol(&mut self, name: &str, address: u32) -> ParseResult<()> {
        if name.is_empty() || name.len() > MAX_NAME || self.symbols.len() == MAX_RECORDS {
            return Err("invalid symbol name or too many symbols".into());
        }
        self.symbols.push(Symbol {
            name: name.into(),
            address,
        });
        Ok(())
    }

    fn relocate(&mut self, bias: i64) -> ParseResult<()> {
        for symbol in &mut self.symbols {
            symbol.address = relocate_start(symbol.address, bias)?;
        }
        for row in &mut self.lines {
            row.start = relocate_start(row.start, bias)?;
            row.end = row
                .end
                .checked_add_signed(bias)
                .filter(|&end| end <= ADDRESS_LIMIT)
                .ok_or("relocated source span exceeds the ARM address space")?;
        }
        Ok(())
    }
}

fn relocate_start(address: u32, bias: i64) -> ParseResult<u32> {
    u64::from(address)
        .checked_add_signed(bias)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| "relocated address exceeds the ARM address space".into())
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Generate sibling sidecar paths by replacing the disc image's last extension.
pub fn sidecar_paths(disc_path: &str) -> impl Iterator<Item = String> + '_ {
    let filename = basename(disc_path);
    let stem = match filename.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => filename,
    };
    let disc_stem = disc_path.get(..disc_path.len() - filename.len() + stem.len());
    SIDECAR_EXTENSIONS.iter().filter_map(move |extension| {
        let path = format!("{}.{extension}", disc_stem?);
        (!stem.is_empty() && path != disc_path).then_some(path)
    })
}

/// Imported symbol names and source ranges for one 3DO application.
#[derive(Default)]
pub struct TdoSymbols {
    names: BTreeMap<String, BTreeSet<u32>>,
    lines: BTreeMap<u32, Vec<SourceLine>>,
}

impl TdoSymbols {
    /// Read optional sidecars through the host's reader. Return `Ok(None)`
    /// from the reader for missing files. `bias` is the runtime-minus-link
    /// address difference in bytes.
    #[must_use]
    pub fn discover<E: Display>(
        disc_path: &str,
        bias: i64,
        mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>, E>,
    ) -> (Self, Vec<Diagnostic>) {
        let mut symbols = Self::default();
        let mut diagnostics = Vec::new();
        for path in sidecar_paths(disc_path) {
            match read(&path) {
                Ok(Some(bytes)) => match symbols.add_sidecar_with_bias(&path, &bytes, bias) {
                    Ok(Some(warning)) | Err(warning) => diagnostics.push(warning),
                    Ok(None) => {}
                },
                Ok(None) => {}
                Err(error) => diagnostics.push(Diagnostic {
                    path,
                    detail: error.to_string(),
                }),
            }
        }
        (symbols, diagnostics)
    }

    /// Import one sidecar at its linked addresses. A successful import may
    /// carry a warning if the ELF's symbols loaded but its DWARF failed.
    ///
    /// # Errors
    /// Returns a diagnostic for malformed or unsupported input.
    pub fn add_sidecar(
        &mut self,
        path: &str,
        bytes: &[u8],
    ) -> Result<Option<Diagnostic>, Diagnostic> {
        self.add_sidecar_with_bias(path, bytes, 0)
    }

    /// Import one sidecar with a signed byte offset applied to its addresses.
    ///
    /// # Errors
    /// Returns a diagnostic for malformed or unsupported input, or if any
    /// relocated address falls outside the ARM address space.
    pub fn add_sidecar_with_bias(
        &mut self,
        path: &str,
        bytes: &[u8],
        bias: i64,
    ) -> Result<Option<Diagnostic>, Diagnostic> {
        let diagnostic = |detail| Diagnostic {
            path: path.into(),
            detail,
        };
        let mut parsed = parse(path, bytes).map_err(diagnostic)?;
        parsed.relocate(bias).map_err(diagnostic)?;
        for symbol in parsed.symbols {
            self.names
                .entry(symbol.name)
                .or_default()
                .insert(symbol.address);
        }
        for row in parsed.lines {
            self.lines.entry(row.start).or_default().push(row);
        }
        Ok(parsed.warning.map(diagnostic))
    }

    /// List names and addresses, including different names at the same address.
    pub fn entries(&self) -> impl Iterator<Item = (&str, u32)> {
        self.names.iter().flat_map(|(name, addresses)| {
            addresses
                .iter()
                .map(move |&address| (name.as_str(), address))
        })
    }

    /// Resolve a name that points to exactly one address.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<u32> {
        let addresses = self.names.get(name)?;
        if addresses.len() == 1 {
            addresses.first().copied()
        } else {
            None
        }
    }

    /// Find a source span covering the address. Prefer the closest containing
    /// start, then the earliest imported span at that start.
    #[must_use]
    pub fn line_for(&self, address: u32) -> Option<&SourceLine> {
        self.lines
            .range(..=address)
            .rev()
            .flat_map(|(_, rows)| rows)
            .find(|row| u64::from(address) < row.end)
    }

    /// Find the distinct ARM statement starts for an exact `file:line`.
    ///
    /// # Errors
    /// Returns an error for an invalid location, an ambiguous basename,
    /// or a source line without an aligned ARM statement.
    pub fn source_addresses(&self, location: &str) -> Result<Vec<u32>, BreakpointError> {
        let (file, line) = location
            .rsplit_once(':')
            .ok_or(BreakpointError::InvalidLocation)?;
        let line = line
            .parse::<u32>()
            .ok()
            .filter(|&number| number != 0)
            .ok_or(BreakpointError::InvalidLocation)?;
        if file.is_empty() {
            return Err(BreakpointError::InvalidLocation);
        }
        let qualified = file.contains(['/', '\\']);
        let file = normalize_path(file);
        let rows = || self.lines.values().flatten();
        let mut matching = rows().filter(|row| {
            let path = if qualified {
                row.file.as_ref()
            } else {
                basename(&row.file)
            };
            path == file
        });
        let path = &matching.next().ok_or(BreakpointError::NoStatement)?.file;
        if matching.any(|row| row.file != *path) {
            return Err(BreakpointError::AmbiguousFile);
        }
        let addresses: BTreeSet<_> = rows()
            .filter(|row| {
                row.file == *path && row.line == line && row.statement && row.start % 4 == 0
            })
            .map(|row| row.start)
            .collect();
        if addresses.is_empty() {
            return Err(BreakpointError::NoStatement);
        }
        Ok(addresses.into_iter().collect())
    }

    /// Install one pre-execute rule per ARM statement start on the source line.
    /// The caller can remove the breakpoint with the returned rule IDs.
    ///
    /// # Errors
    /// Returns source resolution or debugger errors. If installing a rule
    /// fails, removes any rules already installed by this call.
    pub fn break_at_source(
        &self,
        debugger: &mut Debugger,
        location: &str,
    ) -> Result<Vec<u64>, BreakpointError> {
        let mut ids = Vec::new();
        for address in self.source_addresses(location)? {
            let rule = Rule {
                space: Space::Arm,
                access: Access::Execute,
                addresses: address..=address,
                phase: Phase::Pre,
                value: None,
                status: None,
            };
            match debugger.set_rule(rule) {
                Ok(id) => ids.push(id),
                Err(error) => {
                    for id in ids {
                        let _ = debugger.clear_rule(id);
                    }
                    return Err(BreakpointError::Debugger(error));
                }
            }
        }
        Ok(ids)
    }
}

fn normalize_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.strip_prefix("./").unwrap_or(&path).into()
}

fn parse(path: &str, bytes: &[u8]) -> ParseResult<Parsed> {
    if bytes.len() > MAX_BYTES {
        return Err("sidecar exceeds the size limit".into());
    }
    if bytes.starts_with(b"\x7fELF") {
        return elf::parse(bytes);
    }
    let extension = path.rsplit_once('.').map(|(_, ext)| ext);
    match extension {
        Some("aif") => aif::parse_image(bytes),
        Some("asd") => aif::parse_sections(bytes),
        Some("elf" | "axf") => Err("expected ARM ELF32".into()),
        _ if aif::is_asd(bytes) => aif::parse_sections(bytes),
        _ => map::parse(bytes),
    }
}
