// SPDX-License-Identifier: MPL-2.0
//! `PlayStation` homebrew RAM symbols (X8).
//!
//! # Format and lookup
//!
//! 1. Accept a simple hexadecimal `address name` map or the value, type and
//!    name printed by GNU `nm -B --defined-only` on a linked MIPS program
//!    (documented tool format \[1]). Absolute and debug records are not RAM
//!    labels. Names are case-sensitive tokens. Blank lines and lines starting
//!    with `#` are ignored.
//! 2. Fold segments and mirrors on both import and query, as the machine
//!    does for RAM breakpoints \[2] (high confidence). Remember the first
//!    spelling for display and the original CPU address for each name.
//!    A name bound to different storage locations is ambiguous.
//! 3. Debugger policy limits input to 8 MiB, 65,536 records and 256 bytes
//!    per name. Show the closest preceding name within 64 KiB in main RAM.
//!    A bad import never replaces a good table.
//! 4. Like address rules, labels live across resets and state restores.
//!    Loading a new executable replaces them even if its map is empty.
//!    They are never part of a state file or hash.
//!
//! # References
//!
//! 1. GNU Binutils, `nm`, <https://sourceware.org/binutils/docs/binutils/nm.html>.
//! 2. `top-machine-psx/src/debug.rs:143-171`, `top-psx/src/map.rs:159-188,229-239`.

use alloc::{collections::BTreeMap, string::String};

use top_core::psx::debug::{Space, storage};
use top_host_api::DebugError;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_RECORDS: usize = 65_536;
const MAX_NAME: usize = 256;

#[derive(Default)]
pub(super) struct Symbols {
    labels: BTreeMap<u32, String>,
    names: BTreeMap<String, Option<u32>>,
}

fn ram_offset(address: u32) -> Option<u32> {
    match storage(address)? {
        (Space::Ram, offset) => Some(offset),
        _ => None,
    }
}

impl Symbols {
    pub(super) fn parse(text: &str) -> Result<Self, DebugError> {
        let invalid = DebugError::InvalidTarget;
        if text.len() > MAX_BYTES {
            return Err(invalid);
        }
        let mut table = Self::default();
        let lines = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        for (index, line) in lines.enumerate() {
            if index >= MAX_RECORDS {
                return Err(invalid);
            }
            let mut fields = line.split_ascii_whitespace();
            let hex = fields.next().ok_or(invalid)?;
            let digits = hex
                .strip_prefix("0x")
                .or_else(|| hex.strip_prefix("0X"))
                .unwrap_or(hex);
            let address = u32::from_str_radix(digits, 16).map_err(|_| invalid)?;
            let name = match (fields.next(), fields.next(), fields.next()) {
                (Some(name), None, None) => name,
                (Some("A" | "a" | "N" | "n"), Some(_), None) => continue,
                (Some(kind), Some(name), None)
                    if kind.len() == 1 && "BbDdGgRrSsTtVvWw".contains(kind) =>
                {
                    name
                }
                _ => return Err(invalid),
            };
            if name.len() > MAX_NAME || name.chars().any(char::is_control) {
                return Err(invalid);
            }
            let offset = ram_offset(address).ok_or(invalid)?;
            table.labels.entry(offset).or_insert_with(|| name.into());
            let binding = table.names.entry(name.into()).or_insert(Some(address));
            if binding.and_then(ram_offset) != Some(offset) {
                *binding = None;
            }
        }
        if table.labels.is_empty() && !text.trim().is_empty() {
            return Err(invalid);
        }
        Ok(table)
    }

    pub(super) fn resolve(&self, pc: u32) -> Option<(String, u32)> {
        let offset = ram_offset(pc)?;
        let (&start, name) = self.labels.range(..=offset).next_back()?;
        (offset - start < 0x1_0000).then(|| (name.clone(), offset - start))
    }

    pub(super) fn lookup(&self, name: &str) -> Result<u32, DebugError> {
        self.names
            .get(name)
            .copied()
            .flatten()
            .ok_or(DebugError::InvalidTarget)
    }
}
