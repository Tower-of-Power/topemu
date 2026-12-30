// SPDX-License-Identifier: MPL-2.0
//! Symbol files of `ConvSym`, the symbol converter of the Mega Drive debugger
//! and error handler: its text log (`convsym in out -output log`) and its
//! binary `DEB2` table (`-output deb2`, the default).
//!
//! # Text log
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
//! # `DEB2` table
//!
//! All fields are big-endian and unsigned.
//!
//! | Part | Offset | Size | Content |
//! | --- | --- | --- | --- |
//! | Header | `$00` | 2 | `$DEB2` |
//! | | `$02` | 2 | Code table, counted from `$02` |
//! | | `$04` | 4 each | One pointer per 64 KiB block, up to the code table. Zero: no symbols |
//! | Code table | `+0` | 2 | Code, right-aligned |
//! | | `+2` | 1 | Code length in bits |
//! | | `+3` | 1 | Character |
//! | Block | `+0` | 2 | Heap, counted from the block |
//! | | `+2` | 4 each | Low 16 bits of the address, then the name counted from the heap |
//!
//! The block number gives address bits 16 and up. Except as noted, confidence
//! is high and the source is the format description \[2].
//!
//! 1. **Block pointers count from `$04`**, the start of their table. The
//!    description \[2] says that each counts from its own location, but the
//!    writer \[3] and the 68000 reader \[4] agree on `$04`, and only that
//!    reading decodes the sample tables of the `ConvSym` test suite \[5]. The
//!    description also prints `$06` for the second pointer, which is at `$08`.
//! 2. There are at most 256 blocks, so an address has 24 bits: \[3].
//! 3. Code records are sorted by code, then by length. `$FFFF` ends the
//!    table: \[3]\[4].
//! 4. The codes are a complete Huffman code of 1 to 16 bits, so a 16-bit code
//!    can also be `$FFFF`. The end mark is the word after the record that
//!    completes the code: \[3]\[5]. Before version 2.10, `ConvSym` could write
//!    codes of more than 16 bits, which its debugger cannot decode: \[6].
//! 5. A name is a run of codes, highest bit first, up to the code for the
//!    character 0. It starts on a byte boundary: \[3]\[4].
//! 6. The addresses of a block ascend, because the debugger searches them by
//!    halves: \[4]. `ConvSym` keeps one label per address: \[3].
//! 7. Blocks and names are in address order. Unused bytes between them and at
//!    the end are zero: \[3]\[5].
//!
//! This reader requires all of that. A table with shared or reordered names,
//! an incomplete code or data after the last name is an error. No byte is
//! decoded for two names, so the work is linear in the size of the file.
//! `ConvSym` truncates the heap pointer of a block with 16,384 symbols \[3], and
//! such a block is an error too.
//!
//! # References
//!
//! All from vladikcomper, `md-modules`, commit
//! `afa9c18dd296bbde237533a66af336b8ab64d460`:
//! <https://github.com/vladikcomper/md-modules/tree/afa9c18dd296bbde237533a66af336b8ab64d460>
//!
//! - \[1] `utils/convsym/README.md`, "`log` format", "`log` output format" and
//!   "Offsets conversion options".
//! - \[2] `utils/convsym/docs/DEB2_Format.txt`, "Debug Information version 2.0
//!   format".
//! - \[3] `utils/convsym/src/output/DEB2.cpp:48-210` and
//!   `utils/lib/Huffman.hpp:78-166`.
//! - \[4] `modules/core/Symbols.asm:41-214`.
//! - \[5] `utils/convsym/tests/output-expected.tar.xz`, the `.deb2` files.
//! - \[6] `utils/convsym/CHANGES.md`, version 2.10.

use super::qualified::{MAX_ENTRIES, MAX_NAME, Row, address, valid_name};
use alloc::{borrow::Cow, format, string::String, vec, vec::Vec};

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

/// Byte offset and description of the first defect in a `DEB2` table.
type Fault = (usize, &'static str);

/// Labels in address order.
pub(super) fn parse_deb2(origin: &str, data: &[u8]) -> Result<Vec<Row<'static>>, String> {
    deb2_rows(data).map_err(|(at, message)| format!("{origin}: {message} at byte {at:#x}"))
}

fn deb2_rows(data: &[u8]) -> Result<Vec<Row<'static>>, Fault> {
    if word(data, 0)? != 0xdeb2 {
        return Err((0, "no DEB2 header"));
    }
    let table = word(data, 2)?
        .checked_sub(2)
        .filter(|size| (4..=0x400).contains(size) && size % 4 == 0)
        .ok_or((2, "invalid code table pointer"))?;
    let (codes, mut end) = Codes::read(data, 4 + table)?;
    let mut rows = Vec::new();
    for (block, pointer) in (4..4 + table).step_by(4).enumerate() {
        let relative = u32::from_be_bytes(bytes(data, pointer)?);
        if relative == 0 {
            continue;
        }
        let start = usize::try_from(relative)
            .ok()
            .and_then(|relative| relative.checked_add(4));
        let start = advance(data, end, start, pointer)?;
        let size = word(data, start)?;
        if size < 6 || size % 4 != 2 {
            return Err((start, "invalid heap pointer"));
        }
        let heap = start
            .checked_add(size)
            .ok_or((start, "invalid heap pointer"))?;
        end = heap;
        let mut last: Option<usize> = None;
        for entry in (start + 2..heap).step_by(4) {
            let offset = word(data, entry)?;
            if last.is_some_and(|last| last >= offset) {
                return Err((entry, "symbol offsets out of order"));
            }
            last = Some(offset);
            let first = heap.checked_add(word(data, entry + 2)?);
            let first = advance(data, end, first, entry + 2)?;
            let (name, after) = codes.name(data, first)?;
            end = after;
            if !valid_name(&name) {
                return Err((first, "invalid label"));
            }
            if rows.len() == MAX_ENTRIES {
                return Err((entry, "too many symbols"));
            }
            rows.push(Row {
                line: rows.len() + 1,
                name: Cow::Owned(name),
                address: ((block << 16) | offset) as u64,
            });
        }
    }
    advance(data, end, Some(data.len()), end)?;
    Ok(rows)
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N], Fault> {
    data.get(at..)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .ok_or((at, "unexpected end of data"))
}

fn word(data: &[u8], at: usize) -> Result<usize, Fault> {
    bytes(data, at).map(|word| usize::from(u16::from_be_bytes(word)))
}

/// Move from the end of one part to the start of the next, which the field at
/// `pointer` names. Going back is an error, and so is a skipped byte that is
/// not zero.
fn advance(data: &[u8], end: usize, to: Option<usize>, pointer: usize) -> Result<usize, Fault> {
    let (to, skipped) = to
        .and_then(|to| Some((to, data.get(end..to)?)))
        .ok_or((pointer, "invalid pointer"))?;
    match skipped.iter().position(|&byte| byte != 0) {
        Some(index) => Err((end + index, "unexpected data")),
        None => Ok(to),
    }
}

/// Code length and character for each possible value of the next 16 bits.
struct Codes(Vec<(u8, u8)>);

impl Codes {
    /// Also returns the offset after the end mark.
    fn read(data: &[u8], mut at: usize) -> Result<(Self, usize), Fault> {
        let mut slots = vec![(0_u8, 0_u8); 1 << 16];
        let mut filled = 0;
        let mut last: Option<(usize, u8)> = None;
        while filled < slots.len() {
            let code = word(data, at)?;
            let [length, character]: [u8; 2] = bytes(data, at + 2)?;
            if !(1..=16).contains(&length) || code >> length != 0 {
                return Err((at, "invalid code or incomplete code table"));
            }
            if last.is_some_and(|last| last >= (code, length)) {
                return Err((at, "codes out of order"));
            }
            last = Some((code, length));
            let width = 1_usize << (16 - length);
            let run = &mut slots[code * width..(code + 1) * width];
            if run.iter().any(|&(taken, _)| taken != 0) {
                return Err((at, "overlapping codes"));
            }
            run.fill((length, character));
            filled += width;
            at += 4;
        }
        if word(data, at)? != 0xffff {
            return Err((at, "no end mark after the code table"));
        }
        Ok((Self(slots), at + 2))
    }

    /// The name that starts at byte `at`, and the offset of the byte after it.
    fn name(&self, data: &[u8], at: usize) -> Result<(String, usize), Fault> {
        let mut name = String::new();
        let mut bit = at * 8;
        loop {
            let window = (0..3).fold(0_usize, |high, index| {
                (high << 8) | usize::from(data.get(bit / 8 + index).copied().unwrap_or(0))
            });
            let (length, character) = self.0[(window >> (8 - bit % 8)) & 0xffff];
            bit += usize::from(length);
            if bit > data.len() * 8 {
                return Err((at, "unterminated name"));
            }
            if character == 0 {
                return Ok((name, bit.div_ceil(8)));
            }
            if name.len() >= MAX_NAME {
                return Err((at, "name too long"));
            }
            name.push(char::from(character));
        }
    }
}
