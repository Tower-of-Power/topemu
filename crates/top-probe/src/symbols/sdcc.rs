// SPDX-License-Identifier: MPL-2.0
//! SDCC toolchain debug sidecars for the Z80: `sdld -j` `NoICE` (`.noi`) and
//! `sdld -y` SDCDB (`.cdb`). The Neo Geo sound CPU's tools (ngdevkit) write both.
//!
//! # Formats
//!
//! 1. A `.noi` file is text. Each symbol is one `DEF name 0xHEX` record, the
//!    value in upper-case hexadecimal. A trailing `LOAD image.ihx` record names the
//!    linked image. Other record words are skipped. Confidence: high, read from
//!    the files `sdasz80 -j` and `sdld -j` of the pinned toolchain write for
//!    `testroms/neogeo/sound.s` (SDCC 4.4.0, see `testroms/neogeo/README.md`) [1].
//! 2. The linker adds records that are not program names, and the importer drops
//!    them:
//!    - `s_AREA` and `l_AREA`, the start and length of each linker area. They
//!      are recognised by the upper-case area name after the prefix.
//!    - Names with a `$` (`A$module$line`, `G$...`) and names that start with `.`
//!      (`.__.ABS.`). These are line markers and linker constants.
//!    - `module.N` with decimal `N`, a symbol that marks line `N` of the module.
//!
//!    Every other name is kept, **including assembler constants** (`.equ`): a
//!    `.noi` file does not say which names are addresses, so a constant such as
//!    `PORT_CMD 0x0` is a name at address 0 like a label would be. Values above
//!    `$FFFF` are no Z80 addresses and are counted in a warning, not imported.
//!    The same limit holds for the `SjASMPlus` importer of the Mega Drive.
//! 3. A `.cdb` file is text with one record per line, a letter and a colon first.
//!    Only line records matter here: `L:A$module$line:HEX` for a line of
//!    assembly and `L:C$file$line$block$level:HEX` for a line of C, the address
//!    in upper-case hexadecimal. Confidence: **high for assembly** (observed, [1]),
//!    **medium for C**. The installed pinned toolchain cannot compile C (its
//!    `sdcc` stops with "cannot execute `cc1`"), so the C record shape rests on the
//!    SDCC debugging chapter [2] and on a hand-written sample in the tests, not on
//!    a compiler run. Function
//!    records (`G$`, `XG$`, `XF$`), the module and symbol records (`M:`, `F:`,
//!    `S:`) and the linker's `.__.$$$.` end marker carry no line and are skipped.
//! 4. A line marker names a module, not a file, for assembly. The importer records
//!    the file as `module.s`, the ngdevkit convention; a module whose source has
//!    another name shows "Source file unavailable" and keeps its addresses. A C
//!    record names the source by its base name, which the host looks up beside the
//!    sidecar.
//! 5. Rows are instruction starts. A row covers the bytes up to the next row
//!    address, at most [`MAX_ROW_BYTES`], so a line of C that compiled to several
//!    instructions covers all of them. When two line records share an address
//!    (an empty statement before the next one) the later record wins.
//!    The last row of a program covers one byte.
//! 6. Both files hold only post-link addresses in the 16-bit Z80 space. The Neo
//!    Geo's Z80 map is not the Mega Drive's, so a name is never flagged for lying
//!    outside Mega Drive RAM ([`super::Symbols::neo_geo`]). A name is the address the
//!    CPU sees; a bank number is not part of either file.
//!
//! # Unknowns
//!
//! The shape of C line records is the one assumption above
//! ([U-2443](../../../../docs/unknowns/U-2443-neogeo-sdcc-c-line-records.md)). It is
//! checked as soon as an installed toolchain can compile C and emit a real `.cdb`.
//!
//! # References
//!
//! - [1] First-hand output of `z80-neogeo-ihx-sdasz80 -alosjy` and
//!   `z80-neogeo-ihx-sdld -n -i -m -j -y` on `testroms/neogeo/sound.s`; the files
//!   are the fixtures `crates/top-probe/tests/fixtures/neo/sound.{noi,cdb}`.
//! - [2] SDCC 4.4.0 user guide, "Debugging" and the SDCDB file description
//!   (<https://sdcc.sourceforge.net/doc/sdccman.pdf>).
use super::{SourceLines, TextSymbol, source::MAX_ROWS};
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Largest `.noi` or `.cdb` file the importer reads.
pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;
const MAX_NAME: usize = 4096;
/// A row covers at most this many bytes. A Z80 instruction is at most four.
const MAX_ROW_BYTES: u32 = 32;
const Z80_END: u32 = 0xffff;

fn records(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(i, line)| {
        let line = line.trim();
        (!line.is_empty()).then_some((i + 1, line))
    })
}

/// Whether the text opens like an SDCC `NoICE` file.
pub(super) fn detect_noi(text: &str) -> bool {
    records(text)
        .next()
        .is_some_and(|(_, line)| line.starts_with("DEF ") && line.split_whitespace().count() == 3)
}

/// Whether the text opens like an SDCC SDCDB file.
pub(super) fn detect_cdb(text: &str) -> bool {
    records(text).next().is_some_and(|(_, line)| {
        matches!(
            line.as_bytes(),
            [b'M' | b'F' | b'S' | b'L' | b'T', b':', ..]
        )
    })
}

/// A linker area symbol: `s_` or `l_` and an upper-case area name.
fn linker_area(name: &str) -> bool {
    name.strip_prefix("s_")
        .or_else(|| name.strip_prefix("l_"))
        .is_some_and(|area| !area.is_empty() && !area.bytes().any(|byte| byte.is_ascii_lowercase()))
}

/// A `module.N` marker for line `N`.
fn line_marker(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(module, line)| {
        !module.is_empty() && !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn is_program_name(name: &str) -> bool {
    !name.starts_with('.') && !name.contains('$') && !linker_area(name) && !line_marker(name)
}

/// The names of a `.noi` file, and how many values were no Z80 address.
pub(super) fn noi(text: &str) -> Result<(Vec<TextSymbol<'_>>, usize), String> {
    if text.len() > MAX_BYTES {
        return Err("NoICE file exceeds the debugger's size limit".into());
    }
    let mut entries = Vec::new();
    let mut outside = 0;
    for (line_no, line) in records(text) {
        let error = |message: &str| format!("line {line_no}: {message}");
        let mut fields = line.split_whitespace();
        if fields.next() != Some("DEF") {
            continue;
        }
        let (Some(name), Some(value), None) = (fields.next(), fields.next(), fields.next()) else {
            return Err(error("expected DEF name value"));
        };
        if name.len() > MAX_NAME {
            return Err(error("oversized symbol name"));
        }
        let digits = value
            .strip_prefix("0x")
            .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| error("expected a hexadecimal value"))?;
        let address = u64::from_str_radix(digits, 16).map_err(|_| error("value out of range"))?;
        if !is_program_name(name) {
            continue;
        }
        let Some(address) = u32::try_from(address).ok().filter(|a| *a <= Z80_END) else {
            outside += 1;
            continue;
        };
        if entries.len() == MAX_SYMBOLS {
            return Err(error("too many symbols"));
        }
        entries.push(TextSymbol {
            name,
            address,
            origin: None,
        });
    }
    Ok((entries, outside))
}

/// One line record: its address, file and line.
struct Row {
    address: u32,
    file: String,
    line: u32,
}

fn line_record(id: &str) -> Result<Option<(String, u32)>, &'static str> {
    let mut parts = id.split('$');
    let (kind, first) = (parts.next(), parts.next());
    match kind {
        Some("A") => {
            let module = first.filter(|module| !module.is_empty());
            let line = parts.next().ok_or("expected an assembly line")?;
            let line = line.parse::<u32>().map_err(|_| "invalid source line")?;
            Ok(module
                .zip(Some(line))
                .filter(|(_, line)| *line != 0)
                .map(|(module, line)| (format!("{module}.s"), line)))
        }
        Some("C") => {
            let file = first.filter(|file| !file.is_empty());
            let line = parts.next().ok_or("expected a C line")?;
            let line = line.parse::<u32>().map_err(|_| "invalid source line")?;
            Ok(file
                .zip(Some(line))
                .filter(|(_, line)| *line != 0)
                .map(|(file, line)| (file.to_string(), line)))
        }
        _ => Ok(None),
    }
}

/// The source rows of a `.cdb` file.
pub(super) fn cdb(text: &str) -> Result<SourceLines, String> {
    if text.len() > MAX_BYTES {
        return Err("SDCDB file exceeds the debugger's size limit".into());
    }
    let mut rows = Vec::new();
    for (line_no, line) in records(text) {
        let error = |message: &str| format!("line {line_no}: {message}");
        let Some(record) = line.strip_prefix("L:") else {
            continue;
        };
        let (id, address) = record
            .rsplit_once(':')
            .ok_or_else(|| error("expected L:id:address"))?;
        let Some((file, line)) = line_record(id).map_err(error)? else {
            continue;
        };
        if address.is_empty() || !address.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(error("invalid address"));
        }
        let address = u32::from_str_radix(address, 16)
            .ok()
            .filter(|a| *a <= Z80_END)
            .ok_or_else(|| error("address outside the Z80 space"))?;
        if rows.len() == MAX_ROWS {
            return Err(error("too many source rows"));
        }
        rows.push(Row {
            address,
            file,
            line,
        });
    }
    // The later record of one address wins; a stable sort keeps file order.
    let mut by_address = BTreeMap::new();
    for row in rows {
        by_address.insert(row.address, row);
    }
    let rows: Vec<_> = by_address.into_values().collect();
    let mut lines = SourceLines::z80();
    for (index, row) in rows.iter().enumerate() {
        let len = rows
            .get(index + 1)
            .map_or(1, |next| (next.address - row.address).min(MAX_ROW_BYTES));
        lines.add_listing_row(&row.file, row.line, row.address, len)?;
    }
    Ok(lines)
}
