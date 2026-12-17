// SPDX-License-Identifier: MPL-2.0
//! The report file ACME writes with `--report`: one row per source line, with
//! the program counter, the bytes and the text.
//!
//! Columns: the line number right-aligned in six, two spaces, the address in
//! four (blank when the line emits nothing), a space, nineteen for the bytes
//! as contiguous hexadecimal, and the source text from column 32.

use super::{
    MAX_BYTES, hex,
    listing::{ListedRow, Listing},
};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};

const SOURCE_BANNER: &str = "; ******** Source: ";

pub(super) fn is_report(text: &str) -> bool {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| line.starts_with(SOURCE_BANNER))
}

pub(super) fn report(text: &str) -> Result<Listing, String> {
    if text.len() > MAX_BYTES {
        return Err("report exceeds the debugger's size limit".to_string());
    }
    let mut out = Listing::default();
    let mut file = None;
    // Labels on a line that has no address belong to the next line that has one.
    let mut waiting: Vec<&str> = Vec::new();
    for raw in text.lines() {
        if let Some(name) = raw.strip_prefix(SOURCE_BANNER) {
            file = Some(out.file_id(name.trim()));
            continue;
        }
        let Some(current) = file else { continue };
        let Some(number) = raw
            .get(..6)
            .and_then(|field| field.trim().parse::<u32>().ok())
        else {
            continue;
        };
        let address = raw.get(8..12).and_then(hex);
        // The field is nineteen columns wide, so the count is small.
        let bytes = raw.get(13..32).map_or(0, |field| {
            u32::try_from(field.trim().len() / 2).unwrap_or(0)
        });
        let source = raw.get(32..).unwrap_or("");
        // A global label starts in the first source column with a letter or an
        // underscore. A line that starts with anything else is a directive, a
        // macro call, a cheap local label or a closing brace, and the symbol
        // list names none of them.
        let mut tokens = source.split_whitespace();
        let label = tokens
            .next()
            .filter(|_| !source.starts_with([' ', '\t', ';']))
            .filter(|token| token.starts_with(|c: char| c.is_alphabetic() || c == '_'))
            .filter(|_| tokens.next() != Some("="));
        if let Some(address) = address {
            for name in waiting.drain(..) {
                out.add_label(name, address, None);
            }
            if let Some(label) = label {
                out.add_label(label, address, None);
            }
            if bytes != 0 {
                out.rows.push(ListedRow {
                    file: current,
                    line: number,
                    real: address,
                    bus: None,
                    len: bytes,
                });
            }
        } else if let Some(label) = label {
            waiting.push(label);
        }
    }
    Ok(out)
}
