// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 projections of the shared 6502 symbol and listing formats.
//!
//! The full SALLY address and stripped cartridge offset distinguish code that
//! shares a CPU address. DASM supplies physical ORG and logical RORG positions.
//! ld65 reports file offsets, including the optional 128-byte A78 header.
//! See <https://cc65.github.io/doc/atari7800.html> and
//! <https://www.randomterrain.com/7800basic.html> for the toolchain outputs.

use alloc::{collections::BTreeSet, format, string::String, vec::Vec};

use super::{
    A2600Symbols, MAX_BYTES, MAX_OFFSET, RawRow,
    listing::{Listing, Named, Window},
    skipped_warning,
};
use crate::symbols::ld65;

pub use super::export::{MariaData, MariaRecord, export_a7800_dasm as export_dasm};
pub use super::{Place, Sidecar, SourceMap, Symbol, detect};

const WINDOW: Window = Window {
    bus_mask: 0xffff,
    cart_base: 0x4000,
    in_cart: |address| address >= 0x4000,
};

/// Labels and source coordinates for a SALLY program.
#[derive(Clone, Debug)]
pub struct A7800Symbols(A2600Symbols);

impl Default for A7800Symbols {
    fn default() -> Self {
        let mut table = A2600Symbols::default();
        table.source.full_bus = true;
        Self(table)
    }
}

impl A7800Symbols {
    pub fn entries(&self) -> impl Iterator<Item = Symbol<'_>> {
        self.0.entries()
    }

    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<Place> {
        self.0.lookup(name)
    }

    /// The closest symbol in the mapped code or the exact unqualified label.
    #[must_use]
    pub fn resolve(&self, address: u16, image: Option<u32>) -> Option<(&str, u32)> {
        if let Some(image) = image
            && let Some((&start, ids)) = self.0.by_image.range(..=image).next_back()
        {
            let distance = image - start;
            if distance < MAX_OFFSET
                && let Some(symbol) = ids
                    .iter()
                    .map(|&id| &self.0.entries[id])
                    .find(|symbol| u32::from(symbol.place.address) + distance == u32::from(address))
            {
                return Some((&symbol.name, distance));
            }
        }
        let id = *self.0.by_bus.get(&address)?.first()?;
        Some((&self.0.entries[id].name, 0))
    }

    #[must_use]
    pub fn source(&self) -> &SourceMap {
        self.0.source()
    }

    pub fn source_mut(&mut self) -> &mut SourceMap {
        self.0.source_mut()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Import DASM symbols and their optional assembly listing, including
    /// 7800basic's generated assembly and original BASIC line coordinates.
    ///
    /// # Errors
    /// Unrecognized files, malformed records or debugger size limits.
    pub fn add_dasm(
        &mut self,
        file: &str,
        text: &str,
        listing: Option<(&str, &str)>,
    ) -> Result<Vec<String>, String> {
        self.0.add_dasm(file, text, listing)
    }

    /// Import ACME or 64tass labels and their optional report/listing.
    ///
    /// # Errors
    /// Unrecognized files, malformed records or debugger size limits.
    pub fn add_labels(
        &mut self,
        file: &str,
        text: &str,
        listing: Option<(&str, &str)>,
    ) -> Result<Vec<String>, String> {
        self.0.add_labels(file, text, listing)
    }

    /// Import ld65 version 2 debug information from the cc65 Atari 7800 target.
    ///
    /// # Errors
    /// Unrecognized files, malformed records or debugger size limits.
    pub fn add_ld65(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        if text.len() > MAX_BYTES || !ld65::is_debug_info(text) {
            return Err(format!("{file}: invalid or oversized ld65 debug file"));
        }
        let parsed = ld65::parse(text).map_err(|error| format!("{file}: {error}"))?;
        let header = if ld65::has_a78_header(text) { 128 } else { 0 };
        let project = |(address, offset): ld65::Location| {
            let image = match offset {
                Some(offset) => Some(offset.checked_sub(header)?),
                None => None,
            };
            Some(Place { address, image })
        };
        let symbols = parsed
            .symbols
            .into_iter()
            .filter_map(|(name, at)| Some((name, project(at)?)))
            .collect();
        let rows = parsed
            .rows
            .into_iter()
            .filter_map(|row| {
                Some(RawRow {
                    file: row.file,
                    line: row.line,
                    place: project(row.location)?,
                    len: row.len,
                })
            })
            .collect();
        let mut warnings = BTreeSet::new();
        skipped_warning(&mut warnings, file, parsed.skipped);
        self.0.commit(file, symbols, rows, warnings)
    }
}

#[allow(clippy::cast_possible_truncation, reason = "masked to 16 bits")]
pub(super) fn place(bus: u32, image: Option<u32>) -> Place {
    Place {
        address: (bus & WINDOW.bus_mask) as u16,
        image,
    }
}

pub(super) fn place_listing(
    listing: Listing,
    named: Vec<Named>,
) -> (Vec<(String, Place)>, Vec<RawRow>, usize) {
    let paired = listing.pair(named, WINDOW);
    let symbols = paired
        .symbols
        .into_iter()
        .map(|(name, bus, image)| (name, place(bus, image)))
        .collect();
    let rows = paired
        .rows
        .into_iter()
        .filter(|row| row.bus <= WINDOW.bus_mask)
        .map(|row| RawRow {
            file: row.file,
            line: row.line,
            place: place(row.bus, row.image.filter(|_| (WINDOW.in_cart)(row.bus))),
            len: row.len,
        })
        .collect();
    (symbols, rows, paired.missing)
}
