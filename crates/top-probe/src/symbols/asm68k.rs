// SPDX-License-Identifier: MPL-2.0
//! SN Systems ASM68K 2.53 fixed-column text listing (limited label import).
//!
//! The public 2.53 listing report [1] describes an eight-digit hex address,
//! followed by a fixed-width field for emitted data, then the original source
//! after column 34 (one-based). A colon-terminated label in the source
//! field can share a row with an instruction or data directive. Confidence:
//! single-source report with public examples. The fixture is synthetic.
//!
//! These rows supply explicit global labels with listing-file provenance.
//! Local scope, binary symbols and source-file coordinates remain unspecified.
//!
//! - [1] `Orangy_Tang`, “Asm68k listing file format” (SN Systems SN 68k 2.53):
//!   <https://www.reddit.com/r/EmuDev/comments/kmcshl/asm68k_listing_file_format/>

use super::TextSymbol;
use alloc::{format, string::String, vec::Vec};

const SOURCE_COLUMN: usize = 34;
const DETECTION_ROWS: usize = 16;
const MAX_ROWS: usize = 262_144;
const MAX_LABELS: usize = 65_536;
const MAX_NAME: usize = 4096;

fn address(line: &str) -> Option<u32> {
    let prefix = line.get(..8)?;
    if !prefix.bytes().all(|byte| byte.is_ascii_hexdigit()) || line.as_bytes().get(8) != Some(&b' ')
    {
        return None;
    }
    u32::from_str_radix(prefix, 16).ok()
}

pub(super) fn detect(text: &str) -> bool {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .take(DETECTION_ROWS)
        .any(|line| address(line).is_some())
}

pub(super) fn parse(text: &str) -> Result<Vec<TextSymbol<'_>>, String> {
    if text.len() > super::vasm::MAX_LISTING_BYTES {
        return Err("listing exceeds the debugger's size limit".into());
    }
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if index == MAX_ROWS {
            return Err("too many ASM68K listing rows".into());
        }
        let Some(address) = address(line) else {
            continue;
        };
        if line.as_bytes().get(9) == Some(&b'=') {
            continue;
        }
        let Some(source) = line.get(SOURCE_COLUMN..) else {
            continue;
        };
        let Some(name) = source
            .split_whitespace()
            .next()
            .and_then(|token| token.strip_suffix(':'))
        else {
            continue;
        };
        let mut bytes = name.bytes();
        if !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
        {
            continue;
        }
        if name.len() > MAX_NAME || entries.len() == MAX_LABELS {
            return Err(format!("line {}: ASM68K label limit exceeded", index + 1));
        }
        entries.push(TextSymbol {
            name,
            address: address & 0x00ff_ffff,
            origin: None,
        });
    }
    Ok(entries)
}
