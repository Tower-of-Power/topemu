// SPDX-License-Identifier: MPL-2.0
//! Symbol table at the end of a Macro Assembler AS (`asl -L`) listing.
//!
//! # Format
//!
//! 1. The table starts with a `Symbol Table (* = unused):` heading, in lower
//!    case in older builds, and a dashed rule. It ends with an `N symbols`
//!    count. Everything outside is source, macro or statistics text and is
//!    ignored. High confidence: \[1]\[2]\[3].
//! 2. Each entry is `NAME : VALUE S |`, one or more to a line. A `*` before the
//!    name marks an unused symbol. A symbol of a section is `NAME[SECTION]`.
//!    High confidence: \[1]\[2].
//! 3. `S` is the segment: `C` for code and `-` for a typeless constant such as
//!    an `EQU`. Other letters name the data, bit and I/O spaces of other
//!    processors. High confidence for `C` and `-`: \[1]\[2]\[3].
//! 4. Integers are hexadecimal without a prefix. Intel targets add a leading
//!    zero before a letter. Constants can also be negative, floating point or
//!    text. Newer builds quote and escape text, older builds print it bare.
//!    High confidence: \[2]\[3].
//! 5. A label placed at a negative address is printed sign-extended to 32 or
//!    64 bits, e.g. `FFFFFFFFFFFF8000`. High confidence: \[2]\[3].
//! 6. A page break inside the table is a form feed, the page header and an
//!    optional title, closed by blank lines. High confidence: \[2]\[3].
//! 7. Nameless `+` and `-` labels appear as `__FORWn` and `__BACKn`. High
//!    confidence: \[2]\[3].
//!
//! # What is imported
//!
//! Only code labels. A constant says nothing about an address, and nameless
//! labels would hide a real one. `NAME[SECTION]` becomes `SECTION.NAME`. The
//! table does not say which processor a label was assembled for, so a listing
//! that also contains a Z80 driver gives both processors' labels to a window
//! at a low address.
//!
//! A `$` or `0x` prefix or an `h` suffix is accepted on a code value, although
//! the builds examined print none. The entry count must agree with the footer,
//! so a cut-off table is refused. A narrow `PAGE` width breaks entries across
//! lines, which is refused too, as is any name outside ASCII letters, digits,
//! `_`, `$` and `.`. Localized headings are not recognised.
//!
//! # References
//!
//! - \[1] Alfred Arnold, *Macro Assembler AS User's Manual*, "Format of the
//!   Listing", "Symbol Conventions" and appendix on predefined symbols:
//!   <http://john.ccac.rwth-aachen.de:8000/as/>
//! - \[2] Output of AS 1.42 Beta build 318 (`tools/build-ngp-asl.sh`) for
//!   synthetic 68000 and Z80 sources.
//! - \[3] Shape of the listings of AS builds from 89 onwards in the test inputs of
//!   `vladikcomper/md-modules@afa9c18dd296bbde237533a66af336b8ab64d460`. None
//!   of their contents are reproduced here.

use super::qualified::{MAX_ENTRIES, Row, address, valid_name};
use alloc::{borrow::Cow, format, string::String, vec::Vec};

const HEADING: &str = "symbol table (* = unused):";

struct Entry<'a> {
    name: &'a str,
    value: &'a str,
    segment: u8,
}

/// Code labels in table order, and the number of other entries.
pub(super) fn parse<'a>(origin: &str, text: &'a str) -> Result<(Vec<Row<'a>>, usize), String> {
    let mut lines = text.lines().enumerate();
    if !lines.any(|(_, line)| line.trim().eq_ignore_ascii_case(HEADING)) {
        return Err(format!("{origin}: no AS symbol table"));
    }
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut header = false;
    for (index, raw) in lines {
        let error = |message: &str| format!("{origin}:{}: {message}", index + 1);
        if raw.starts_with('\x0c') {
            header = true;
            continue;
        }
        // Trimming would also remove some control characters.
        if raw.chars().any(|c| c.is_control() && c != '\t') {
            return Err(error("invalid control character"));
        }
        let line = raw.trim();
        if line.is_empty() {
            header = false;
            continue;
        }
        if header || line.bytes().all(|c| c == b'-') {
            continue;
        }
        if let Some(count) = footer(line) {
            if count.parse::<usize>() != Ok(rows.len() + skipped) {
                return Err(error("symbol count does not match the table"));
            }
            return Ok((rows, skipped));
        }
        let mut rest = line;
        while !rest.is_empty() {
            let (entry, tail) = entry(rest).map_err(error)?;
            rest = tail;
            if rows.len() + skipped == MAX_ENTRIES {
                return Err(error("too many symbols"));
            }
            // Entries that are not imported follow the same naming rule.
            let name = label(entry.name).ok_or_else(|| error("invalid label"))?;
            if entry.segment != b'C' || nameless(entry.name) {
                skipped += 1;
                continue;
            }
            rows.push(Row {
                line: index + 1,
                name,
                address: address(entry.value).map_err(error)?,
            });
        }
    }
    Err(format!("{origin}: the AS symbol table has no end"))
}

/// The digits of an `N symbols` line.
fn footer(line: &str) -> Option<&str> {
    let (count, word) = line.split_once(' ')?;
    (matches!(word, "symbol" | "symbols")
        && !count.is_empty()
        && count.bytes().all(|c| c.is_ascii_digit()))
    .then_some(count)
}

/// Split the first entry from the rest of its line.
fn entry(text: &str) -> Result<(Entry<'_>, &str), &'static str> {
    let text = text.strip_prefix('*').unwrap_or(text);
    let (name, rest) = text.split_once(" :").ok_or("expected a symbol entry")?;
    let rest = rest.trim_start();
    // Text can itself contain what looks like the end of an entry.
    let text_end = quoted(rest).ok_or("unterminated text")?;
    rest.match_indices(" |")
        .filter(|(end, _)| *end >= text_end)
        .find_map(|(end, bar)| {
            let (value, segment) = rest[..end].rsplit_once(' ')?;
            let &[segment] = segment.as_bytes() else {
                return None;
            };
            (segment == b'-' || segment.is_ascii_uppercase()).then(|| {
                let entry = Entry {
                    name,
                    value: value.trim_end(),
                    segment,
                };
                (entry, rest[end + bar.len()..].trim_start())
            })
        })
        .ok_or("expected a value, segment and `|`")
}

/// Bytes of a leading quoted constant: zero without an opening quote, `None`
/// without a closing one.
fn quoted(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    let Some((_, quote @ ('"' | '\''))) = chars.next() else {
        return Some(0);
    };
    let mut escaped = false;
    for (at, c) in chars {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(at + 1);
        }
    }
    None
}

fn nameless(name: &str) -> bool {
    name.split_at_checked(6).is_some_and(|(prefix, number)| {
        (prefix.eq_ignore_ascii_case("__FORW") || prefix.eq_ignore_ascii_case("__BACK"))
            && !number.is_empty()
            && number.bytes().all(|c| c.is_ascii_digit())
    })
}

fn label(name: &str) -> Option<Cow<'_, str>> {
    let Some((name, section)) = name.strip_suffix(']').and_then(|n| n.split_once('[')) else {
        return valid_name(name).then_some(Cow::Borrowed(name));
    };
    if !valid_name(name) || !valid_name(section) {
        return None;
    }
    let full = format!("{section}.{name}");
    valid_name(&full).then_some(Cow::Owned(full))
}
