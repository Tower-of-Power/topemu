// SPDX-License-Identifier: MPL-2.0
//! The listing file 64tass writes with `--list`. Its rows carry no source line
//! number, so it places labels but not lines. Each row prints the offset in the
//! output (the address the `*` assignments gave), the program counter the
//! `.logical` blocks gave, the bytes and the source text, separated by tabs.

use super::{MAX_BYTES, hex, listing::Listing};
use alloc::string::{String, ToString};

pub(super) fn is_listing(text: &str) -> bool {
    text.lines()
        .take(8)
        .any(|line| line.starts_with("; 64tass ") && line.contains("listing file"))
}

pub(super) fn listing(text: &str) -> Result<Listing, String> {
    if text.len() > MAX_BYTES {
        return Err("listing exceeds the debugger's size limit".to_string());
    }
    let mut out = Listing::default();
    for line in text.lines() {
        // `.` marks code, `>` data, `=` an assignment.
        let Some(offset) = line.strip_prefix(['.', '>']) else {
            continue;
        };
        let mut fields = offset.split('\t');
        let (Some(offset), Some(pc)) = (fields.next().and_then(hex), fields.next().and_then(hex))
        else {
            continue;
        };
        let bytes = fields.next().unwrap_or("");
        let source = fields.next_back().unwrap_or("");
        if !bytes.trim().is_empty() {
            out.origins.push(offset);
        }
        // A label starts in the first source column.
        let label = source
            .split_whitespace()
            .next()
            .filter(|_| !source.starts_with([' ', '\t', ';']))
            .filter(|token| token.starts_with(|c: char| c.is_alphabetic() || c == '_'));
        if let Some(label) = label {
            out.add_label(label.trim_end_matches(':'), offset, Some(pc));
        }
    }
    Ok(out)
}
