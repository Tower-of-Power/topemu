// SPDX-License-Identifier: MPL-2.0
//! Bind the labels of a whole program to one checked window. The formats are
//! in `symbols/asl.rs` and `symbols/convsym.rs`.

use super::{MAX_ALIASES, MAX_BYTES, MAX_ROWS, Pending, Provenance, QualifiedSymbols};
use crate::symbols::{SourceLines, asl, convsym, vasm};
use alloc::{borrow::Cow, collections::BTreeMap, format, string::String, vec::Vec};
use top_host_api::evidence::LocationScope;

/// Entries in one file. A window keeps far fewer.
pub(in crate::symbols) const MAX_ENTRIES: usize = 262_144;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProgramFormat {
    /// Listing of the Macro Assembler AS, with its symbol table.
    AsListing,
    /// Text log of `ConvSym`.
    ConvSymLog,
    /// Binary `DEB2` table of `ConvSym`.
    ConvSymDeb2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgramImport {
    pub loaded: usize,
    /// Valid entries that are no named label or lie outside the window.
    pub skipped: usize,
}

/// A parsed label, not yet bound to a window.
pub(in crate::symbols) struct Row<'a> {
    /// Text line, or the number of the entry in a binary table. From 1.
    pub line: usize,
    pub name: Cow<'a, str>,
    pub address: u64,
}

pub(in crate::symbols) fn address(text: &str) -> Result<u64, &'static str> {
    let digits = text
        .strip_prefix('$')
        .or_else(|| text.strip_prefix("0x"))
        .or_else(|| text.strip_suffix(['h', 'H']))
        .unwrap_or(text);
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid hex address");
    }
    u64::from_str_radix(digits, 16).map_err(|_| "invalid hex address")
}

/// Undo a sign extension from the bus width to 32 or 64 bits, the usual form of
/// 68000 RAM labels. The top address bit must agree with the bits above it. A
/// 16-bit bus has no such form: there it would be another CPU's RAM.
fn on_bus(address: u64, mask: u64) -> u64 {
    let filled = address | mask;
    let negative = address & !(mask >> 1) & mask != 0;
    if mask > 0xffff && negative && (filled == u64::MAX || filled == u64::from(u32::MAX)) {
        address & mask
    } else {
        address
    }
}

impl QualifiedSymbols {
    /// Maximum byte length of a whole-program symbol file.
    pub const MAX_PROGRAM_BYTES: usize = vasm::MAX_LISTING_BYTES;

    /// Replace the user bindings of one window with the labels that a
    /// whole-program file has there. Addresses are the CPU's logical ones, and
    /// `mask` covers the address bits of that CPU. Only the labels kept count
    /// towards the shared text budget.
    ///
    /// # Errors
    /// Malformed or oversized input, or no label for this window. All previous
    /// bindings stay intact.
    pub fn load_program(
        &mut self,
        scope: LocationScope,
        format: ProgramFormat,
        mask: u64,
        origin: &str,
        input: &[u8],
    ) -> Result<ProgramImport, String> {
        let prior = self.admit(scope, origin, origin.len())?;
        if input.len() > Self::MAX_PROGRAM_BYTES {
            return Err("symbol input exceeds 64 MiB".into());
        }
        let text = || core::str::from_utf8(input).map_err(|_| format!("{origin}: invalid UTF-8"));
        let (rows, mut skipped) = match format {
            ProgramFormat::AsListing => asl::parse(origin, text()?)?,
            ProgramFormat::ConvSymLog => (convsym::parse_log(origin, text()?)?, 0),
            ProgramFormat::ConvSymDeb2 => (convsym::parse_deb2(origin, input)?, 0),
        };
        let mut bytes = origin.len();
        let mut aliases = BTreeMap::new();
        let mut pending = Vec::new();
        for row in &rows {
            let Some(at) = scope.at(on_bus(row.address, mask)) else {
                skipped += 1;
                continue;
            };
            let count = aliases.entry(at).or_insert(0_usize);
            *count += 1;
            if *count > MAX_ALIASES || prior + pending.len() >= MAX_ROWS {
                return Err(format!(
                    "{origin}:{}: too many aliases or symbols",
                    row.line
                ));
            }
            bytes += row.name.len();
            pending.push(Pending {
                at,
                name: &row.name,
                origin,
                provenance: Provenance::User,
            });
        }
        if pending.is_empty() {
            return Err(format!(
                "{origin}: no symbols in this mapping ({skipped} skipped)"
            ));
        }
        if self.retained_elsewhere(scope).1.saturating_add(bytes) > MAX_BYTES {
            return Err("symbol text exceeds 4 MiB".into());
        }
        let loaded = self.replace(scope, &pending, bytes, SourceLines::linear())?;
        Ok(ProgramImport { loaded, skipped })
    }
}
