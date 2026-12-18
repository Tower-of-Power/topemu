// SPDX-License-Identifier: MPL-2.0
//! Tests of the ELF cartridge (issue #425): the loader on committed LLVM objects and on small
//! relocatable images built here, the queue, the tables and the overblank routine. The host
//! functions and the timing rules are in [`host_calls`].
//!
//! The expected words are derived by hand from header sections 2 and 3: the segment bases, the
//! file-order layout with alignment, the relocation formulas and the T3/T4 encodings of the
//! Armv7-M manual. None was copied from the loader's output.

use alloc::{string::ToString, vec, vec::Vec};

use super::host::{FUNCTIONS, OVERBLANK, symbol};
use super::load::{ElfError, Linked, LoadOptions, Segment, header_ok, link};
use super::queue::{CAPACITY, Entry, Overflow, Queue};
use super::run::{build_tables, video_type};
use top_state::{MemBlock, MemClass, MemId};

mod host_calls;

pub(super) const RELOC_T0: &[u8] =
    include_bytes!("../../../../../../testroms/a2600/elf/reloc_t0.eo");
pub(super) const RELOC_T1: &[u8] =
    include_bytes!("../../../../../../testroms/a2600/elf/reloc_t1.eo");
pub(super) const EXIDX_T0: &[u8] =
    include_bytes!("../../../../../../testroms/a2600/elf/exidx_t0.eo");
pub(super) const CALLER: &[u8] = include_bytes!("../../../../../../testroms/a2600/elf/caller.eo");
pub(super) const OVERBLANK_SOURCE: &[u8] =
    include_bytes!("../../../../../../testroms/a2600/elf/overblank.ovb");

const TIER0: LoadOptions = LoadOptions { tier1: false };
const TIER1: LoadOptions = LoadOptions { tier1: true };

const TEXT: u32 = 0x0010_0000;
const DATA: u32 = 0x0020_0000;
const RODATA: u32 = 0x0030_0000;

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

// A relocatable image builder -------------------------------------------------------------------

const SHF_WRITE: u32 = 1;
const SHF_ALLOC: u32 = 2;
const SHF_EXEC: u32 = 4;
const AX: u32 = SHF_ALLOC | SHF_EXEC;
const AW: u32 = SHF_ALLOC | SHF_WRITE;

#[derive(Clone)]
struct Sec {
    kind: u32,
    flags: u32,
    align: u32,
    data: Vec<u8>,
    /// Size of a `SHT_NOBITS` section.
    size: u32,
    info: u32,
}

impl Sec {
    fn code(data: &[u8]) -> Self {
        Self {
            kind: 1,
            flags: AX,
            align: 2,
            data: data.to_vec(),
            size: 0,
            info: 0,
        }
    }
    fn data(data: &[u8]) -> Self {
        Self {
            kind: 1,
            flags: AW,
            align: 4,
            data: data.to_vec(),
            size: 0,
            info: 0,
        }
    }
    fn bss(size: u32) -> Self {
        Self {
            kind: 8,
            flags: AW,
            align: 4,
            data: Vec::new(),
            size,
            info: 0,
        }
    }
    fn rodata(data: &[u8]) -> Self {
        Self {
            kind: 1,
            flags: SHF_ALLOC,
            align: 4,
            data: data.to_vec(),
            size: 0,
            info: 0,
        }
    }
    /// A `SHT_REL` section holding `records` for section `target`.
    fn rel(target: u32, records: &[(u32, u32, u32)]) -> Self {
        let mut data = Vec::new();
        for &(offset, symbol, kind) in records {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&(symbol << 8 | kind).to_le_bytes());
        }
        Self {
            kind: 9,
            flags: 0x40,
            align: 4,
            data,
            size: 0,
            info: target,
        }
    }
    /// A `SHT_RELA` section.
    fn rela(target: u32, records: &[(u32, u32, u32, u32)]) -> Self {
        let mut data = Vec::new();
        for &(offset, symbol, kind, addend) in records {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&(symbol << 8 | kind).to_le_bytes());
            data.extend_from_slice(&addend.to_le_bytes());
        }
        Self {
            kind: 4,
            flags: 0x40,
            align: 4,
            data,
            size: 0,
            info: target,
        }
    }
}

struct Sym {
    name: &'static str,
    value: u32,
    info: u8,
    shndx: u16,
}

/// A global Thumb function symbol.
fn func(name: &'static str, value: u32, shndx: u16) -> Sym {
    Sym {
        name,
        value,
        info: 0x12,
        shndx,
    }
}

/// A global untyped symbol.
fn plain(name: &'static str, value: u32, shndx: u16) -> Sym {
    Sym {
        name,
        value,
        info: 0x10,
        shndx,
    }
}

struct Obj {
    secs: Vec<Sec>,
    syms: Vec<Sym>,
    symtab: bool,
    unterminated: bool,
}

impl Obj {
    fn new(secs: Vec<Sec>, syms: Vec<Sym>) -> Self {
        Self {
            secs,
            syms,
            symtab: true,
            unterminated: false,
        }
    }

    /// The smallest loadable image: `elf_main` is `BX LR` in section 1.
    fn minimal() -> Self {
        Self::new(vec![Sec::code(&[0x70, 0x47])], vec![func("elf_main", 1, 1)])
    }

    fn bytes(&self) -> Vec<u8> {
        let count = self.secs.len() as u32;
        let mut strings = vec![0_u8];
        let mut table = vec![0_u8; 16];
        for sym in &self.syms {
            let name = strings.len() as u32;
            strings.extend_from_slice(sym.name.as_bytes());
            strings.push(0);
            table.extend_from_slice(&name.to_le_bytes());
            table.extend_from_slice(&sym.value.to_le_bytes());
            table.extend_from_slice(&[0; 4]);
            table.push(sym.info);
            table.push(0);
            table.extend_from_slice(&sym.shndx.to_le_bytes());
        }
        if self.unterminated {
            *strings.last_mut().unwrap() = b'x';
        }
        let mut out = vec![0_u8; 52];
        let mut headers: Vec<[u32; 10]> = vec![[0; 10]];
        let mut place = |out: &mut Vec<u8>,
                         kind: u32,
                         flags: u32,
                         data: &[u8],
                         size: u32,
                         align: u32,
                         link: u32,
                         info: u32| {
            while out.len() % 4 != 0 {
                out.push(0);
            }
            let offset = out.len() as u32;
            out.extend_from_slice(data);
            let size = if kind == 8 { size } else { data.len() as u32 };
            headers.push([0, kind, flags, 0, offset, size, link, info, align, 0]);
        };
        for sec in &self.secs {
            place(
                &mut out, sec.kind, sec.flags, &sec.data, sec.size, sec.align, 0, sec.info,
            );
        }
        place(&mut out, 3, 0, &strings, 0, 1, 0, 0);
        if self.symtab {
            place(&mut out, 2, 0, &table, 0, 4, count + 1, 1);
        }
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let shoff = out.len() as u32;
        for header in &headers {
            for field in header {
                out.extend_from_slice(&field.to_le_bytes());
            }
        }
        out[..16].copy_from_slice(b"\x7fELF\x01\x01\x01\0\0\0\0\0\0\0\0\0");
        out[16..18].copy_from_slice(&1_u16.to_le_bytes());
        out[18..20].copy_from_slice(&40_u16.to_le_bytes());
        out[20..24].copy_from_slice(&1_u32.to_le_bytes());
        out[32..36].copy_from_slice(&shoff.to_le_bytes());
        out[40..42].copy_from_slice(&52_u16.to_le_bytes());
        out[46..48].copy_from_slice(&40_u16.to_le_bytes());
        out[48..50].copy_from_slice(&(headers.len() as u16).to_le_bytes());
        out
    }

    fn link(&self) -> Result<Linked, ElfError> {
        link(&self.bytes(), TIER1)
    }
}

// The committed objects --------------------------------------------------------------------------

#[test]
fn tier0_object_links_into_the_fixed_segment_map() {
    let linked = link(RELOC_T0, TIER0).unwrap();
    // Layout by hand (header section 2.1): the empty .text at 0, .text.main (12 bytes, align 4)
    // at 0, .text.helper at 12, .text.init (align 2) at 16. Symbols: elf_main 0 + 1, helper 12 + 1,
    // `first` 16 + 1, `second` 16 + 3. One page each, zero padded.
    assert_eq!(linked.entry, TEXT | 1);
    assert_eq!(linked.preinit, 1);
    assert_eq!(linked.init, [TEXT + 0x11, TEXT + 0x13, 0]);
    assert_eq!(linked.text.len(), 4096);
    assert_eq!(linked.rodata.len(), 4096);
    assert_eq!(linked.data.len(), 4096);
    // BL to vcsNop2 (slot 18, $1048 | 1) at place $0010_0002 with the in-place addend -4:
    // $1048 - 4 - $100002 = -1,044,414, which is $1F01042 in 25 bits. S = 1, I1 = 1, I2 = 1,
    // imm10 = $301, imm11 = $021, so J1 = J2 = 1 and the halfwords are F701 and F821.
    assert_eq!(linked.text[2..6], [0x01, 0xf7, 0x21, 0xf8]);
    // BL helper at +6: $10000C - 4 - $100006 = +2: imm11 = 1, J1 = J2 = 1 (S = 0).
    assert_eq!(linked.text[6..10], [0x00, 0xf0, 0x01, 0xf8]);
    // .data (28 bytes) at 0, the pre-init array at 28, the init array at 32, bss at 48.
    let data = &linked.data;
    assert_eq!(
        word(data, 0),
        TEXT + 0x0d,
        "ABS32 to a Thumb function keeps bit 0"
    );
    assert_eq!(
        word(data, 4),
        0x1001,
        "ABS32 to vcsLda2: slot 0 of the stub page, bit 0 set"
    );
    assert_eq!(
        word(data, 8),
        RODATA + 8,
        "ABS32 plus the in-place addend 8"
    );
    assert_eq!(word(data, 12), 0, "a weak undefined symbol resolves to 0");
    assert_eq!(
        word(data, 16),
        0x0040_0200,
        "ReverseByte sits at +$200 of the tables page"
    );
    assert_eq!(
        word(data, 20),
        (RODATA).wrapping_sub(DATA + 20),
        "REL32: S + A - P"
    );
    assert_eq!(
        word(data, 24),
        DATA + 48,
        "bss follows the arrays, aligned to 16"
    );
    assert_eq!(word(data, 28), TEXT + 0x11, "TARGET1 in .preinit_array");
    assert_eq!(word(data, 32), TEXT + 0x13, "TARGET1 in .init_array");
    assert_eq!(word(data, 36), 0);
    assert!(
        data[48..48 + 40].iter().all(|&b| b == 0),
        "bss is zero filled"
    );
    assert_eq!(word(&linked.rodata, 0), 0x1111_1111);
    assert_eq!(word(&linked.rodata, 8), 0x3333_3333);
}

#[test]
fn tier1_object_applies_movw_movt_and_wide_branches() {
    let linked = link(RELOC_T1, TIER1).unwrap();
    // `main` is the entry when there is no `elf_main`.
    assert_eq!(linked.entry, TEXT | 1);
    let text = &linked.text;
    // target = $0020_0004: MOVW r0, #$0004 and MOVT r0, #$0020 (encoding T3: imm4:i:imm3:imm8).
    assert_eq!(text[0..4], [0x40, 0xf2, 0x04, 0x00]);
    assert_eq!(text[4..8], [0xc0, 0xf2, 0x20, 0x00]);
    // vcsLda2 = $1001: MOVW r1, #$1001 (imm4 = 1, imm8 = 1) and MOVT r1, #0.
    assert_eq!(text[8..12], [0x41, 0xf2, 0x01, 0x01]);
    assert_eq!(text[12..16], [0xc0, 0xf2, 0x00, 0x01]);
    // B.W vcsJmp3 (slot 17, $1044) at +16: $1044 - 4 - $100010 = -1,044,432 (encoding T4).
    assert_eq!(text[16..20], [0x01, 0xf7, 0x18, 0xb8]);
    // B.W far at +20: far is at +26, so $10001A - 4 - $100014 = +2.
    assert_eq!(text[20..24], [0x00, 0xf0, 0x01, 0xb8]);
}

#[test]
fn movw_and_movt_need_tier_one() {
    assert_eq!(
        link(RELOC_T1, TIER0),
        Err(ElfError::UnsupportedRelocation(47))
    );
}

#[test]
fn unwind_tables_are_ignored() {
    // .ARM.exidx is SHT_ARM_EXIDX with an R_ARM_PREL31 relocation against text.
    let linked = link(EXIDX_T0, TIER0).unwrap();
    assert_eq!(linked.entry, TEXT | 1);
}

#[test]
fn the_overblank_routine_is_the_assembled_source() {
    assert_eq!(OVERBLANK_SOURCE, OVERBLANK);
}

// Typed errors ------------------------------------------------------------------------------------

#[test]
fn the_minimal_image_links() {
    let linked = Obj::minimal().link().unwrap();
    assert_eq!(linked.entry, TEXT | 1);
    assert_eq!(linked.text[..2], [0x70, 0x47]);
    assert!(linked.init.is_empty());
}

#[test]
fn only_the_hardware_header_is_accepted() {
    let good = Obj::minimal().bytes();
    assert!(header_ok(&good));
    assert_eq!(link(&[], TIER1), Err(ElfError::NotElf));
    assert_eq!(link(&[0x7f, b'E'], TIER1), Err(ElfError::NotElf));
    for (at, value) in [
        (0, 0x00), // the magic
        (4, 2),    // ELFCLASS64
        (5, 2),    // big endian
        (6, 2),    // ident version
        (16, 2),   // ET_EXEC
        (18, 3),   // EM_386
        (20, 2),   // e_version
    ] {
        let mut bytes = good.clone();
        bytes[at] = value;
        assert_eq!(link(&bytes, TIER1), Err(ElfError::NotElf), "byte {at}");
        assert!(!header_ok(&bytes));
    }
    // A header that is cut short.
    assert_eq!(link(&good[..20], TIER1), Err(ElfError::Truncated));
}

#[test]
fn offsets_past_the_file_are_truncated() {
    let good = Obj::minimal().bytes();
    for len in [good.len() - 1, good.len() - 40, 60] {
        assert_eq!(link(&good[..len], TIER1), Err(ElfError::Truncated), "{len}");
    }
    let mut unterminated = Obj::minimal();
    unterminated.unterminated = true;
    assert_eq!(unterminated.link(), Err(ElfError::Truncated));
    // A section whose size reaches past the end of the file.
    let mut bytes = good;
    let shoff = word(&bytes, 32) as usize;
    // Section 1 is the code section; its size field is at +20 of its header.
    bytes[shoff + 40 + 20..shoff + 40 + 24].copy_from_slice(&0x1000_0000_u32.to_le_bytes());
    assert_eq!(link(&bytes, TIER1), Err(ElfError::Truncated));
}

#[test]
fn a_symbol_table_is_required() {
    let mut obj = Obj::minimal();
    obj.symtab = false;
    assert_eq!(obj.link(), Err(ElfError::NoSymbolTable));
}

#[test]
fn the_entry_must_be_a_thumb_function_in_text() {
    let mut obj = Obj::minimal();
    obj.syms = vec![];
    assert_eq!(obj.link(), Err(ElfError::NoEntry));
    // Bit 0 clear: an Arm-state address.
    let obj = Obj::new(vec![Sec::code(&[0x70, 0x47])], vec![func("elf_main", 0, 1)]);
    assert_eq!(obj.link(), Err(ElfError::NoEntry));
    // In a data section.
    let obj = Obj::new(
        vec![Sec::code(&[0x70, 0x47]), Sec::data(&[0; 4])],
        vec![func("elf_main", 1, 2)],
    );
    assert_eq!(obj.link(), Err(ElfError::NoEntry));
    // Undefined.
    let obj = Obj::new(
        vec![Sec::code(&[0x70, 0x47])],
        vec![plain("elf_main", 0, 0)],
    );
    assert_eq!(obj.link(), Err(ElfError::NoEntry));
    // `main` is accepted and `elf_main` wins when both exist.
    let obj = Obj::new(
        vec![Sec::code(&[0x70, 0x47, 0x70, 0x47])],
        vec![func("main", 1, 1), func("elf_main", 3, 1)],
    );
    assert_eq!(obj.link().unwrap().entry, TEXT + 3);
}

#[test]
fn reserved_section_indices_are_unsupported_symbols() {
    // SHN_COMMON, named by an ABS32 relocation.
    let obj = Obj::new(
        vec![
            Sec::code(&[0x70, 0x47]),
            Sec::data(&[0; 4]),
            Sec::rel(2, &[(0, 2, 2)]),
        ],
        vec![func("elf_main", 1, 1), plain("counter", 4, 0xfff2)],
    );
    assert_eq!(obj.link(), Err(ElfError::UnsupportedSymbol));
    // The same symbol, unreferenced, is ignored.
    let mut obj = obj;
    obj.secs.pop();
    assert!(obj.link().is_ok());
    // A symbol in a section that is not loaded.
    let mut not_loaded = Sec::data(&[0; 4]);
    not_loaded.flags = SHF_WRITE;
    let obj = Obj::new(
        vec![
            Sec::code(&[0x70, 0x47]),
            Sec::data(&[0; 4]),
            not_loaded,
            Sec::rel(2, &[(0, 2, 2)]),
        ],
        vec![func("elf_main", 1, 1), plain("hidden", 0, 3)],
    );
    assert_eq!(obj.link(), Err(ElfError::UnsupportedSymbol));
}

#[test]
fn an_undefined_symbol_that_a_relocation_names_is_an_error() {
    let secs = |records: &[(u32, u32, u32)]| {
        vec![
            Sec::code(&[0x70, 0x47]),
            Sec::data(&[0; 4]),
            Sec::rel(2, records),
        ]
    };
    let syms = || vec![func("elf_main", 1, 1), plain("no_such_function", 0, 0)];
    assert_eq!(
        Obj::new(secs(&[(0, 2, 2)]), syms()).link(),
        Err(ElfError::UnresolvedSymbol("no_such_function".to_string()))
    );
    // Not referenced: ignored.
    assert!(Obj::new(secs(&[]), syms()).link().is_ok());
    // Weak and referenced: resolves to 0.
    let mut weak = syms();
    weak[1].info = 0x20;
    let linked = Obj::new(secs(&[(0, 2, 2)]), weak).link().unwrap();
    assert_eq!(word(&linked.data, 0), 0);
}

#[test]
fn relocation_types_and_places_are_checked() {
    let place = |bytes: &[u8], kind: u32| {
        Obj::new(
            vec![Sec::code(bytes), Sec::rel(1, &[(0, 1, kind)])],
            vec![func("elf_main", 1, 1)],
        )
        .link()
    };
    let bl = [0xff, 0xf7, 0xfe, 0xff, 0x70, 0x47];
    assert!(place(&bl, 10).is_ok());
    // THM_JUMP19 (51), ABS16 (5) and PREL31 (42) on a loaded section.
    for kind in [51, 5, 42] {
        assert_eq!(place(&bl, kind), Err(ElfError::UnsupportedRelocation(kind)));
    }
    // A call whose place is not BL or B.W: BX LR twice, then BLX (encoding T2).
    assert_eq!(
        place(&[0x70, 0x47, 0x70, 0x47], 10),
        Err(ElfError::UnsupportedRelocation(10))
    );
    assert_eq!(
        place(&[0x00, 0xf0, 0x00, 0xc0], 10),
        Err(ElfError::UnsupportedRelocation(10))
    );
    // A relocation whose offset plus four passes the end of its section.
    let off_the_end = Obj::new(
        vec![
            Sec::code(&[0x70, 0x47]),
            Sec::data(&[0; 4]),
            Sec::rel(2, &[(4, 1, 2)]),
        ],
        vec![func("elf_main", 1, 1)],
    );
    assert_eq!(off_the_end.link(), Err(ElfError::RelocationRange));
    // A branch of more than 16 MiB: an absolute symbol at $1000_0000.
    let far = Obj::new(
        vec![Sec::code(&bl), Sec::rel(1, &[(0, 2, 10)])],
        vec![func("elf_main", 1, 1), plain("far", 0x1000_0000, 0xfff1)],
    );
    assert_eq!(far.link(), Err(ElfError::RelocationRange));
}

#[test]
fn explicit_addends_replace_the_place() {
    // SHT_RELA: S + A with the word in place ignored. elf_main is $0010_0001.
    let obj = Obj::new(
        vec![
            Sec::code(&[0x70, 0x47]),
            Sec::data(&0xdead_u32.to_le_bytes()),
            Sec::rela(2, &[(0, 1, 2, 8)]),
        ],
        vec![func("elf_main", 1, 1)],
    );
    assert_eq!(word(&obj.link().unwrap().data, 0), TEXT + 9);
}

#[test]
fn segments_have_the_capacities_of_the_map() {
    let big = |sec: Sec| {
        Obj::new(
            vec![Sec::code(&[0x70, 0x47]), sec],
            vec![func("elf_main", 1, 1)],
        )
    };
    assert_eq!(
        big(Sec::bss(0x8_0001)).link(),
        Err(ElfError::SegmentTooLarge(Segment::Data))
    );
    assert!(big(Sec::bss(0x8_0000)).link().is_ok());
    assert_eq!(
        big(Sec::rodata(&vec![0; 0x8_0001])).link(),
        Err(ElfError::SegmentTooLarge(Segment::Rodata))
    );
    assert_eq!(
        big(Sec::code(&vec![0; 0x10_0000])).link(),
        Err(ElfError::SegmentTooLarge(Segment::Text))
    );
    // An alignment that pushes the start past the capacity.
    let mut aligned = Sec::code(&[0x70, 0x47]);
    aligned.align = 0x2000_0000;
    assert_eq!(
        big(aligned).link(),
        Err(ElfError::SegmentTooLarge(Segment::Text))
    );
}

#[test]
fn an_init_array_must_hold_whole_pointers() {
    let mut array = Sec::data(&[0; 6]);
    array.kind = 14;
    let obj = Obj::new(
        vec![Sec::code(&[0x70, 0x47]), array],
        vec![func("elf_main", 1, 1)],
    );
    assert_eq!(obj.link(), Err(ElfError::Truncated));
}

// The host table, the tables page and the queue -----------------------------------------------------

#[test]
fn host_symbols_resolve_to_stub_slots_with_bit_zero_set() {
    for (slot, (name, _)) in FUNCTIONS.iter().enumerate() {
        let (value, function) = symbol(name).unwrap();
        assert_eq!(value, (0x1000 + 4 * slot as u32) | 1);
        assert!(function);
        assert_eq!(
            FUNCTIONS.iter().filter(|(other, _)| other == name).count(),
            1,
            "{name:?} is listed once"
        );
    }
    assert_eq!(symbol(b"ColorLookup"), Some((0x0040_0000, false)));
    assert_eq!(symbol(b"ReverseByte"), Some((0x0040_0200, false)));
    for gpio in [&b"ADDR_IDR"[..], b"DATA_IDR", b"DATA_ODR", b"DATA_MODER"] {
        let (value, function) = symbol(gpio).unwrap();
        assert!((0xf000_0000..0xf000_1000).contains(&value));
        assert!(!function);
    }
    assert_eq!(symbol(b"printf"), None);
}

#[test]
fn the_tables_come_from_their_row_maps() {
    let ntsc = build_tables(0);
    let pal = build_tables(1);
    // NTSC hue rows 0..15 -> 0 2 2 3 4 5 6 7 8 9 A B C D 2 2; the low nibble is kept.
    let rows: [u8; 16] = [0, 2, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 2, 2];
    for (hue, mapped) in rows.into_iter().enumerate() {
        for low in 0..16_u8 {
            assert_eq!(ntsc[hue * 16 + usize::from(low)], (mapped << 4) | low);
        }
    }
    // PAL: 0 2 2 4 6 8 A C D B 9 7 5 3 2 2.
    let rows: [u8; 16] = [0, 2, 2, 4, 6, 8, 10, 12, 13, 11, 9, 7, 5, 3, 2, 2];
    for (hue, mapped) in rows.into_iter().enumerate() {
        for low in 0..16_u8 {
            assert_eq!(pal[hue * 16 + usize::from(low)], (mapped << 4) | low);
        }
    }
    // ReverseByte reverses the bit order of its index.
    for (index, reversed) in [
        (0x00, 0x00),
        (0x01, 0x80),
        (0x12, 0x48),
        (0xf0, 0x0f),
        (0xa5, 0xa5),
        (0xff, 0xff),
    ] {
        assert_eq!(ntsc[0x200 + index], reversed);
        assert_eq!(pal[0x200 + index], reversed);
    }
    // PAL and SECAM select the PAL table; every other rate is NTSC (header section 4.1).
    assert_eq!(video_type(161_079_525), 0);
    assert_eq!(video_type(159_610_272), 1);
    assert_eq!(video_type(160_312_500), 1);
}

fn queue() -> Queue {
    Queue::new(MemBlock::new(
        MemId {
            path: [4, 0, 0, 0],
            key: 6,
        },
        MemClass::Volatile,
        super::queue::BLOCK_LEN,
    ))
}

fn drive(address: u16, value: u8, stamp: i128) -> Entry {
    Entry {
        address,
        mask: 0x1fff,
        value,
        release: false,
        stamp,
    }
}

#[test]
fn a_new_entry_at_the_last_address_replaces_it() {
    let mut q = queue();
    q.push(drive(0x1000, 1, 10)).unwrap();
    q.push(drive(0x1001, 2, 20)).unwrap();
    // The address of the last entry: the new one takes everything, the stamp included.
    let replacement = Entry {
        address: 0x1001,
        mask: 0x1000,
        value: 3,
        release: true,
        stamp: 30,
    };
    q.push(replacement).unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(q.get(1), Some(replacement));
    // An entry that matches an older one, not the last, is appended.
    q.push(drive(0x1000, 4, 40)).unwrap();
    assert_eq!(q.len(), 3);
}

#[test]
fn the_ring_wraps_and_holds_sixteen_thousand_entries() {
    let mut q = queue();
    // Alternate two addresses so that no push coalesces.
    for i in 0..CAPACITY {
        q.push(drive(0x1000 + (i % 2) as u16, i as u8, i as i128))
            .unwrap();
    }
    assert_eq!(q.len(), CAPACITY);
    assert_eq!(q.push(drive(0x1000, 0, 0)), Err(Overflow));
    // Pop some, push more across the end of the ring, read everything in order.
    for i in 0..5 {
        assert_eq!(q.pop_front().unwrap().stamp, i);
    }
    for i in CAPACITY..CAPACITY + 5 {
        q.push(drive(0x1000 + (i % 2) as u16, i as u8, i as i128))
            .unwrap();
    }
    assert_eq!(q.len(), CAPACITY);
    for i in 5..CAPACITY + 5 {
        assert_eq!(q.pop_front().unwrap().stamp, i as i128);
    }
    assert!(q.is_empty());
    assert_eq!(q.pop_front(), None);
}

#[test]
fn stamps_keep_their_sign_and_width() {
    let mut q = queue();
    let wide = -(1_i128 << 100) + 12_345;
    q.push(drive(5, 0xee, wide)).unwrap();
    assert_eq!(q.front().unwrap().stamp, wide);
    assert_eq!(q.front().unwrap().value, 0xee);
}
