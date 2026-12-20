// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 address projection for linked ld65 debug information.

use super::{Place, WINDOW, source::RawRow};
use crate::symbols::ld65::{self, Location};
use alloc::{string::String, vec::Vec};

pub(super) use ld65::is_debug_info;

pub(super) struct Parsed {
    pub symbols: Vec<(String, Place)>,
    pub rows: Vec<RawRow>,
    pub skipped: usize,
}

fn place((address, image): Location) -> Place {
    let address = u32::from(address);
    Place::new(address, image.filter(|_| address & WINDOW != 0))
}

pub(super) fn parse(text: &str) -> Result<Parsed, String> {
    if text.len() > super::MAX_BYTES {
        return Err("debug file exceeds the debugger's size limit".into());
    }
    let parsed = ld65::parse(text)?;
    Ok(Parsed {
        symbols: parsed
            .symbols
            .into_iter()
            .map(|(name, at)| (name, place(at)))
            .collect(),
        rows: parsed
            .rows
            .into_iter()
            .map(|row| RawRow {
                file: row.file,
                line: row.line,
                place: place(row.location),
                len: row.len,
            })
            .collect(),
        skipped: parsed.skipped,
    })
}
