// SPDX-License-Identifier: MPL-2.0
//! CDL-guided ca65 source export for Atari Lynx media (`#440`).
//!
//! A BLL payload has a fixed DRAM load address, so its original bytes can be
//! decoded with DRAM coverage. The physical CDL records opcode and operand
//! fetches. Subroutine entries and jump targets come from the static edges of
//! those instructions. A serial cartridge read has no corresponding CPU
//! execution address: ROM coverage identifies data reads, and the original
//! container and physical ROM pages are emitted in file order as bytes.
//!
//! Each export includes an ld65 configuration in comments prefixed by
//! `; ld65 | `. The BLL segments also match `testroms/lynx/bll.cfg` for the
//! mailbox fixture. The assembler dialect follows the
//! [ca65 user's guide](https://cc65.github.io/doc/ca65.html).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::fmt::Write as _;
use top_core::cartridge::lynx::{Bank, BankKind};

use crate::{
    listing::Cpu,
    m65sc02::{self, Flow, Mode, Profile, Row},
    symbols::Symbols,
};

macro_rules! put {
    ($out:expr, $($arg:tt)*) => {
        $out.write_fmt(format_args!($($arg)*))
            .expect("a string takes any text")
    };
}

// Physical CdlFlags wire bits from top-host-api (top-probe has no host API dependency).
const CODE: u8 = 1 << 0;
const OPERAND: u8 = 1 << 1;
const DATA: u8 = (1 << 2) | (1 << 3);
const MODIFIED_CODE: u8 = 1 << 6;
const BYTES_PER_ROW: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportError {
    /// The coverage length differs from the payload length.
    InvalidCoverage,
    /// The BLL header, address range, or ROM bank layout is inconsistent.
    InvalidLayout,
}

struct Segment {
    name: &'static str,
    start: u16,
    len: usize,
}

fn source_header(profile: Profile, segments: &[Segment]) -> String {
    let mut out = String::from(
        "; TopEmu Atari Lynx CDL export\n\
         ; Copy the lines after the ld65 comment prefix to export.cfg.\n\
         ; ca65 -o export.obj export.s\n\
         ; ld65 -C export.cfg -o export.bin export.obj\n\
         ; ld65 | MEMORY {\n",
    );
    for &Segment { name, start, len } in segments.iter().filter(|region| region.len != 0) {
        put!(
            out,
            "; ld65 |   {name}: start = ${start:04X}, size = ${len:X}, file = %O;\n"
        );
    }
    out.push_str("; ld65 | }\n; ld65 | SEGMENTS {\n");
    for region in segments.iter().filter(|region| region.len != 0) {
        let name = region.name;
        put!(out, "; ld65 |   {name}: load = {name}, type = ro;\n");
    }
    out.push_str("; ld65 | }\n\n");
    out.push_str(if profile.has_bit_ops() {
        "    .pc02 ; 65SC02 with Rockwell bit instructions\n"
    } else {
        "    .setcpu \"65SC02\"\n"
    });
    out
}

fn segment(out: &mut String, name: &str) {
    put!(out, "\n    .segment \"{name}\"\n");
}

fn byte_row(out: &mut String, bytes: &[u8], comment: &str) {
    out.push_str("    .byte ");
    for (index, byte) in bytes.iter().enumerate() {
        if index != 0 {
            out.push_str(", ");
        }
        put!(out, "${byte:02X}");
    }
    if !comment.is_empty() {
        put!(out, " ; {comment}");
    }
    out.push('\n');
}

fn plain_bytes(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.chunks(BYTES_PER_ROW) {
        byte_row(out, chunk, "");
    }
}

fn data_comment(flags: u8) -> &'static str {
    if flags & MODIFIED_CODE != 0 {
        "modified code"
    } else if flags & DATA != 0 {
        "data"
    } else if flags & (CODE | OPERAND) != 0 {
        "overlapping or incomplete code"
    } else {
        "unreached"
    }
}

#[derive(Clone, Copy)]
struct Bll<'a> {
    load: u16,
    bytes: &'a [u8],
    flags: &'a [u8],
    profile: Profile,
}

impl<'a> Bll<'a> {
    fn offset(self, pc: u16) -> Option<usize> {
        let offset = usize::from(pc.checked_sub(self.load)?);
        (offset < self.bytes.len()).then_some(offset)
    }

    fn pc(self, offset: usize) -> u16 {
        let offset = u16::try_from(offset).expect("validated BLL address range");
        self.load + offset
    }

    fn row(self, offset: usize) -> Option<Row<'a>> {
        if self.flags[offset] & (CODE | OPERAND | DATA | MODIFIED_CODE) != CODE {
            return None;
        }
        let row = m65sc02::decode(self.pc(offset), &self.bytes[offset..], self.profile)?;
        let operands = &self.flags[offset + 1..offset + row.bytes.len()];
        operands
            .iter()
            .all(|flag| flag & (CODE | OPERAND | DATA | MODIFIED_CODE) == OPERAND)
            .then_some(row)
    }

    fn labels(self, symbols: &Symbols) -> BTreeMap<u16, Vec<String>> {
        let mut labels: BTreeMap<u16, Vec<String>> = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut suffix = 2;
        for symbol in symbols.entries(Cpu::M65sc02) {
            let Ok(pc) = u16::try_from(symbol.address) else {
                continue;
            };
            if self.offset(pc).is_none() {
                continue;
            }
            // Prefix even unmodified names to avoid registers, mnemonics and
            // ca65 keywords, and keep imported and generated names disjoint.
            let mut base = String::from("sym_");
            base.extend(
                symbol.name.chars().take(40).map(
                    |ch| {
                        if ch.is_ascii_alphanumeric() { ch } else { '_' }
                    },
                ),
            );
            let mut label = base.clone();
            while !used.insert(label.to_ascii_lowercase()) {
                label = format!("{base}_{suffix}");
                suffix += 1;
            }
            labels.entry(pc).or_default().push(label);
        }
        labels
            .entry(self.load)
            .or_insert_with(|| alloc::vec![String::from("entry")]);
        for row in (0..self.bytes.len()).filter_map(|offset| self.row(offset)) {
            if let Some(target) = row.target.filter(|pc| self.offset(*pc).is_some()) {
                let name = if row.flow == Flow::Call { "sub" } else { "loc" };
                labels
                    .entry(target)
                    .or_insert_with(|| alloc::vec![format!("{name}_{target:04X}")]);
            }
        }
        labels
    }

    fn write(self, out: &mut String, labels: &BTreeMap<u16, Vec<String>>) {
        let mut offset = 0;
        while offset < self.bytes.len() {
            if let Some(names) = labels.get(&self.pc(offset)) {
                for name in names {
                    put!(out, "{name}:\n");
                }
            }
            if let Some(row) = self.row(offset).filter(|row| {
                !(1..row.bytes.len()).any(|n| labels.contains_key(&self.pc(offset + n)))
            }) {
                write_instruction(out, &row, labels);
                offset += row.bytes.len();
            } else {
                let comment = data_comment(self.flags[offset]);
                let end = (offset + 1..self.bytes.len().min(offset + BYTES_PER_ROW))
                    .find(|&n| {
                        self.flags[n] & CODE != 0
                            || data_comment(self.flags[n]) != comment
                            || labels.contains_key(&self.pc(n))
                    })
                    .unwrap_or(self.bytes.len().min(offset + BYTES_PER_ROW));
                byte_row(out, &self.bytes[offset..end], comment);
                offset = end;
            }
        }
    }
}

fn write_instruction(out: &mut String, row: &Row<'_>, labels: &BTreeMap<u16, Vec<String>>) {
    let target = row
        .target
        .and_then(|pc| labels.get(&pc))
        .and_then(|names| names.first());
    // BRK's fetched padding isn't emitted by ca65. Keep external relative
    // targets raw as well, including branches that wrap the CPU address space.
    if !row.documented
        || row.flow == Flow::Break
        || (matches!(row.mode, Mode::Relative | Mode::ZeroPageRelative) && target.is_none())
    {
        byte_row(out, row.bytes, &row.text);
        return;
    }
    let mnemonic = row.mnemonic;
    match (row.mode, target) {
        (Mode::Relative, Some(label)) => put!(out, "    {mnemonic} {label}\n"),
        (Mode::ZeroPageRelative, Some(label)) => {
            put!(out, "    {mnemonic} ${:02X}, {label}\n", row.bytes[1]);
        }
        (Mode::Absolute, Some(label)) => put!(out, "    {mnemonic} a:{label}\n"),
        (Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY, _) if row.bytes[2] == 0 => {
            // Leading zeroes alone do not keep ca65 from choosing a shorter mode.
            let operand = &row.text[mnemonic.len() + 1..];
            put!(out, "    {mnemonic} a:{operand}\n");
        }
        _ => put!(out, "    {}\n", row.text),
    }
}

/// Export the original BLL header, loadable payload and any trailing bytes.
/// Coverage starts at the payload's CPU load address.
///
/// # Errors
/// Returns an error if the header or address range is inconsistent or coverage
/// does not have one flag byte per payload byte.
pub fn export_bll(
    header: &[u8],
    payload: &[u8],
    trailer: &[u8],
    flags: &[u8],
    load: u16,
    profile: Profile,
    symbols: &Symbols,
) -> Result<String, ExportError> {
    if flags.len() != payload.len() {
        return Err(ExportError::InvalidCoverage);
    }
    if header.len() != 10
        || payload.is_empty()
        || payload.len() > 0xfc00_usize.saturating_sub(usize::from(load))
    {
        return Err(ExportError::InvalidLayout);
    }
    let total =
        u16::try_from(header.len() + payload.len()).map_err(|_| ExportError::InvalidLayout)?;
    let [load_hi, load_lo] = load.to_be_bytes();
    let [len_hi, len_lo] = total.to_be_bytes();
    if header
        != [
            0x80, 0x08, load_hi, load_lo, len_hi, len_lo, b'B', b'S', b'9', b'3',
        ]
    {
        return Err(ExportError::InvalidLayout);
    }
    let segments = [
        Segment {
            name: "BLLHDR",
            start: 0,
            len: header.len(),
        },
        Segment {
            name: "PAYLOAD",
            start: load,
            len: payload.len(),
        },
        Segment {
            name: "BLLTAIL",
            start: 0,
            len: trailer.len(),
        },
    ];
    let mut out = source_header(profile, &segments);
    segment(&mut out, "BLLHDR");
    plain_bytes(&mut out, header);
    segment(&mut out, "PAYLOAD");
    let bll = Bll {
        load,
        bytes: payload,
        flags,
        profile,
    };
    bll.write(&mut out, &bll.labels(symbols));
    if !trailer.is_empty() {
        segment(&mut out, "BLLTAIL");
        plain_bytes(&mut out, trailer);
    }
    Ok(out)
}

fn write_rom_pages(
    out: &mut String,
    rom: &[u8],
    flags: &[u8],
    banks: [Bank; 4],
    offsets: [usize; 4],
) -> Result<(), ExportError> {
    let mut order = [0, 1, 2, 3];
    order.sort_unstable_by_key(|&bank| offsets[bank]);
    let mut next = 0;
    for bank in order {
        let spec = banks[bank];
        if spec.kind != BankKind::Rom || next == rom.len() {
            continue;
        }
        let start = offsets[bank];
        let page_size = usize::from(spec.page_size);
        if start != next || page_size == 0 {
            return Err(ExportError::InvalidLayout);
        }
        let end = start.saturating_add(spec.capacity()).min(rom.len());
        let pages = rom[start..end].chunks(page_size);
        let coverage = flags[start..end].chunks(page_size);
        for (page, (bytes, flags)) in pages.zip(coverage).enumerate() {
            let offset = start + page * page_size;
            put!(
                out,
                "\n; Bank {bank}, page ${page:02X}, ROM offset ${offset:06X}\n"
            );
            for (row, flags) in bytes.chunks(BYTES_PER_ROW).zip(flags.chunks(BYTES_PER_ROW)) {
                let comment = if flags.iter().any(|flag| flag & DATA != 0) {
                    "contains cartridge data reads or writes"
                } else {
                    "unreached"
                };
                byte_row(out, row, comment);
            }
        }
        next = end;
    }
    if next != rom.len() {
        return Err(ExportError::InvalidLayout);
    }
    Ok(())
}

/// Export a raw or headered cartridge, using physical ROM offsets from the
/// resolved cartridge geometry. CPU symbols have no physical cartridge address.
///
/// # Errors
/// Returns an error if the header or bank layout is inconsistent or coverage
/// does not have one flag byte per ROM byte.
pub fn export_cartridge(
    header: &[u8],
    rom: &[u8],
    flags: &[u8],
    banks: [Bank; 4],
    offsets: [usize; 4],
    profile: Profile,
) -> Result<String, ExportError> {
    if flags.len() != rom.len() {
        return Err(ExportError::InvalidCoverage);
    }
    if rom.is_empty() || !matches!(header.len(), 0 | 64) {
        return Err(ExportError::InvalidLayout);
    }
    let segments = [
        Segment {
            name: "EXEHDR",
            start: 0,
            len: header.len(),
        },
        Segment {
            name: "BOOTLDR",
            start: 0,
            len: rom.len(),
        },
    ];
    let mut out = source_header(profile, &segments);
    if !header.is_empty() {
        segment(&mut out, "EXEHDR");
        plain_bytes(&mut out, header);
    }
    segment(&mut out, "BOOTLDR");
    out.push_str("    .export __BOOTLDR__\n__BOOTLDR__:\n");
    write_rom_pages(&mut out, rom, flags, banks, offsets)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const LOAD: u16 = 0x0200;

    fn bll_source(payload: &[u8], flags: &[u8], profile: Profile, symbols: &Symbols) -> String {
        let [hi, lo] = u16::try_from(10 + payload.len()).unwrap().to_be_bytes();
        let header = [0x80, 8, 2, 0, hi, lo, b'B', b'S', b'9', b'3'];
        export_bll(
            &header,
            payload,
            &[0xde, 0xad],
            flags,
            LOAD,
            profile,
            symbols,
        )
        .unwrap()
    }

    #[test]
    fn ca65_preserves_absolute_width_and_cmos_opcodes() {
        let bytes = [
            0xad, 0x80, 0, // LDA abs
            0xa5, 0x80, // LDA zp
            0x9e, 0x80, 0, // STZ abs,X
            0x74, 0x80, // STZ zp,X
            0xb9, 0x80, 0,    // LDA abs,Y
            0x1a, // INC A
            0xb2, 0x80, // LDA (zp)
            0x7c, 0x80, 0, // JMP (abs,X)
            0x5c, 0x12, 0x34, // Reserved NOP
            0, 0x42, // BRK plus padding
        ];
        let flags = [
            CODE, OPERAND, OPERAND, CODE, OPERAND, CODE, OPERAND, OPERAND, CODE, OPERAND, CODE,
            OPERAND, OPERAND, CODE, CODE, OPERAND, CODE, OPERAND, OPERAND, CODE, OPERAND, OPERAND,
            CODE, OPERAND,
        ];
        let source = bll_source(&bytes, &flags, Profile::LynxI, &Symbols::default());
        for expected in [
            ".setcpu \"65SC02\"",
            ".segment \"BLLHDR\"\n    .byte $80, $08, $02, $00, $00, $22, $42, $53, $39, $33",
            "PAYLOAD: start = $0200",
            "LDA a:$0080\n    LDA $80",
            "STZ a:$0080,X\n    STZ $80,X",
            "LDA a:$0080,Y",
            "INC A",
            "LDA ($80)",
            "JMP ($0080,X)",
            ".byte $5C, $12, $34 ; NOP $3412",
            ".byte $00, $42 ; BRK",
            ".segment \"BLLTAIL\"\n    .byte $DE, $AD",
        ] {
            assert!(
                source.contains(expected),
                "{expected:?} missing from\n{source}"
            );
        }
    }

    #[test]
    fn rockwell_encoding_is_profile_specific() {
        let bytes = [0x07, 0x80, 0xf7, 0x81, 0x0f, 0x80, 0, 0xff, 0x81, 0xfa];
        let flags = [
            CODE, OPERAND, CODE, OPERAND, CODE, OPERAND, OPERAND, CODE, OPERAND, OPERAND,
        ];
        let source = bll_source(&bytes, &flags, Profile::LynxII, &Symbols::default());
        for expected in [
            ".pc02",
            "RMB0 $80",
            "SMB7 $81",
            "BBR0 $80, loc_0207",
            "loc_0207:\n    BBS7 $81, loc_0204",
        ] {
            assert!(
                source.contains(expected),
                "{expected:?} missing from\n{source}"
            );
        }
        let source = bll_source(&bytes, &flags, Profile::LynxI, &Symbols::default());
        assert!(source.contains(".byte $07 ; NOP"));
        assert!(!source.contains("RMB0"));
    }

    #[test]
    fn symbol_collisions_and_cdl_boundaries_preserve_every_byte() {
        let bytes = [
            0x20, 0x06, 0x02, // JSR $0206
            0x80, 0x02, // BRA into the operand of the LDA at $0206
            0xea, // Unreached
            0xa9, 0x80, // Split at $0207
            0xad, 0x03, 0x04, // Operand at $0209 was also read as data
            0x42, 0xaa, // Two data bytes
            0xa9, // Truncated
        ];
        let flags = [
            CODE,
            OPERAND,
            OPERAND,
            CODE,
            OPERAND,
            0,
            CODE,
            OPERAND,
            CODE,
            OPERAND | DATA,
            OPERAND,
            DATA,
            DATA,
            CODE,
        ];
        let mut symbols = Symbols::default();
        symbols.add_lyxass_symbols(
            "fixture.sym",
            "A = $0200\nlda = $0203\nlocal.name = $0205\nlocal_name = $020B\nloop = $0200\nloop = $0203",
        ).unwrap();
        let source = bll_source(&bytes, &flags, Profile::LynxI, &symbols);
        for expected in [
            "sym_A:\nsym_loop:\n    JSR a:sub_0206",
            "sym_lda:\nsym_loop_3:\n    BRA loc_0207",
            "sym_local_name:\n    .byte $EA ; unreached",
            "sub_0206:\n    .byte $A9",
            "loc_0207:\n    .byte $80",
            ".byte $03 ; data",
            "sym_local_name_2:\n    .byte $42, $AA ; data",
            ".byte $A9 ; overlapping or incomplete code",
        ] {
            assert!(
                source.contains(expected),
                "{expected:?} missing from\n{source}"
            );
        }
        assert!(!source.contains("    LDA"));
    }

    #[test]
    fn cartridge_uses_physical_offsets_and_keeps_a_partial_final_page() {
        let bank = Bank {
            kind: BankKind::Rom,
            blocks: 2,
            page_size: 16,
        };
        let mut rom = vec![0x11; 36];
        rom[32..].fill(0x22);
        let mut flags = vec![0; rom.len()];
        flags[33] = DATA;
        let banks = [bank, Bank::default(), bank, Bank::default()];
        for header in [&[][..], &[0x40; 64][..]] {
            let source =
                export_cartridge(header, &rom, &flags, banks, [32, 0, 0, 0], Profile::LynxI)
                    .unwrap();
            assert_eq!(source.contains(".segment \"EXEHDR\""), !header.is_empty());
            assert!(source.contains("BOOTLDR: start = $0000, size = $24"));
            let first_bank = source.find("Bank 2, page $00, ROM offset $000000").unwrap();
            let next_page = source.find("Bank 2, page $01, ROM offset $000010").unwrap();
            let last_bank = source.find("Bank 0, page $00, ROM offset $000020").unwrap();
            assert!(first_bank < next_page && next_page < last_bank);
            assert!(
                source.ends_with(
                    ".byte $22, $22, $22, $22 ; contains cartridge data reads or writes\n"
                )
            );
        }
    }
}
