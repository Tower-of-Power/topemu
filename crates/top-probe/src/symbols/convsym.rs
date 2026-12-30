// SPDX-License-Identifier: MPL-2.0
//! Text symbol log of `ConvSym`, the symbol converter of the Mega Drive
//! debugger and error handler (`convsym in out -output log`).
//!
//! # Format
//!
//! 1. Each line is `OFFSET: LABEL`. The offset is hexadecimal without a
//!    prefix. Spaces and tabs around either field have no meaning. High
//!    confidence, documented: \[1].
//! 2. `ConvSym` applies its `-base`, `-mask` and `-range` options before it
//!    writes the log, so the log holds no trace of them. With the default mask
//!    a 68000 RAM label has 24 bits. High confidence, documented: \[1].
//! 3. The log names neither processor nor segment. High confidence: \[1].
//!
//! This reader takes the default layout only, not one changed by `/fmt`,
//! `/separator` or `/useDecimal`. Three things go beyond the format: `;` and
//! `#` start a comment, a blank line is ignored, and an offset can have a `$`
//! or `0x` prefix or an `h` suffix. Any other line is an error, where
//! `ConvSym` itself would skip it.
//!
//! # References
//!
//! - \[1] vladikcomper, `ConvSym` documentation, "`log` format", "`log` output
//!   format" and "Offsets conversion options":
//!   <https://github.com/vladikcomper/md-modules/blob/afa9c18dd296bbde237533a66af336b8ab64d460/utils/convsym/README.md>

use super::qualified::{MAX_ENTRIES, Row, address, valid_name};
use alloc::{borrow::Cow, format, string::String, vec::Vec};

/// Labels in file order.
pub(super) fn parse_log<'a>(origin: &str, text: &'a str) -> Result<Vec<Row<'a>>, String> {
    let mut rows = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let error = |message: &str| format!("{origin}:{}: {message}", index + 1);
        if raw.chars().any(|c| c.is_control() && c != '\t') {
            return Err(error("invalid control character"));
        }
        let line = raw.split([';', '#']).next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (offset, name) = line
            .split_once(':')
            .ok_or_else(|| error("expected `offset: label`"))?;
        let name = name.trim();
        if !valid_name(name) {
            return Err(error("invalid label"));
        }
        if rows.len() == MAX_ENTRIES {
            return Err(error("too many symbols"));
        }
        rows.push(Row {
            line: index + 1,
            name: Cow::Borrowed(name),
            address: address(offset.trim_end()).map_err(error)?,
        });
    }
    Ok(rows)
}
