// SPDX-License-Identifier: MPL-2.0
//! Session integration tests for SNES symbol and source-line importers
//! (`WLA-DX`, `asar`, `ld65`, Calypsi `ELF`/`DWARF`, and `SPC700`, issue #965).

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{Board, Snes, SnesExt, board::PowerOnPolicy, cart::Mapper},
};
use top_host_api::{
    DebugError, Probe, SourceView, StopDetail,
    snes::{ARAM, CPU, LOGICAL, ROM, SMP, SMP_LOGICAL, WRAM},
};
use top_session::{
    SnesDebugSession,
    snes_symbols::{
        EM_65816, ImportErrorKind, SnesCpu, SnesImporter, SnesSymbolKind, SymbolDiagnostic,
        SymbolDiagnosticKind,
    },
};

const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn boot_lorom(program: &[u8]) -> SnesDebugSession {
    let mut rom = vec![0u8; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let system = System::<Snes>::snes_boot(
        Board::default(),
        LOROM,
        rom.into_boxed_slice(),
        0x2000,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    SnesDebugSession::new(system)
}

/// Minimal 65C816 `LoROM` program at `$00:8000`:
/// `$8000`: `LDA #$42` (2 bytes)
/// `$8002`: `STA $0010` (3 bytes)
/// `$8005`: `NOP` (1 byte)
/// `$8006`: `BRA $8005` (2 bytes, branch target `$00:8005`)
const TINY_SCPU_PROGRAM: &[u8] = &[
    0xa9, 0x42, // $00:8000: LDA #$42
    0x8d, 0x10, 0x00, // $00:8002: STA $0010
    0xea, // $00:8005: NOP
    0x80, 0xfd, // $00:8006: BRA $8005
];

/// Pinned `wla-dx a8880e7` (`wlalink` v5.25a) 65816 fixture matching `TINY_SCPU_PROGRAM`.
const WLA_SCPU_SYM: &str = "\
; synthetic fixture matching pinned wla-dx a8880e7 (wlalink v5.25a)
[information]
version 3
wlasymbol true

[labels]
00:8000 entry_point
00:8005 spin_loop
7e:0010 scratch_byte

[definitions]
00000005 _sizeof_entry_point

[source files v2]
0001:0001 12345678 src/boot.asm
0001:0002 87654321 src/absent.inc

[addr-to-line mapping v2]
00000000 00:0000 8000 0001:0001:00000002
00000002 00:0002 8002 0001:0001:00000003
00000005 00:0005 8005 0001:0001:00000004
00000006 00:0006 8006 0001:0001:00000005
00000008 00:0008 8008 0001:0001:00000000
";

/// Pinned `wla-dx a8880e7` (`wla-spc700` v10.9a + `wlalink` v5.25a) SPC700 fixture.
const WLA_SPC_SYM: &str = "\
; synthetic fixture matching pinned wla-dx a8880e7 (wla-spc700 v10.9a)
[information]
version 3
wlasymbol true

[labels]
00:0200 spc_main
00:0204 spc_wait
00:ffc0 ipl_boot

[definitions]
00000004 _sizeof_spc_main

[source files v2]
0001:0001 d9a1b7ee src/spc_driver.asm

[addr-to-line mapping v2]
00000000 00:0000 0200 0001:0001:00000002
00000004 00:0004 0204 0001:0001:00000003
00000006 00:0006 0206 0001:0001:00000000
";

/// Pinned `cc65 V2.19` `ld65 --dbgfile` version-2 fixture with `LoROM` + banked segment.
const LD65_SCPU_DBG: &str = "\
version\tmajor=2,minor=0
file\tid=0,name=\"src/game.c\",size=128,mtime=0x6B2818C0,mod=0
file\tid=1,name=\"src/game.s\",size=256,mtime=0x6B2818C0,mod=0
file\tid=2,name=\"src/bank1.s\",size=64,mtime=0x6B2818C0,mod=0
seg\tid=0,name=\"CODE\",start=0x008000,size=0x0008,addrsize=absolute,type=ro,oname=\"game.sfc\",ooffs=0
seg\tid=1,name=\"BANK1\",start=0x8000,bank=1,size=0x0010,addrsize=absolute,type=ro,oname=\"game.sfc\",ooffs=32768
scope\tid=0,name=\"\",mod=0
scope\tid=1,name=\"stage\",mod=0,parent=0
span\tid=0,seg=0,start=0,size=5
span\tid=1,seg=0,start=5,size=3
span\tid=2,seg=1,start=2,size=4
sym\tid=0,name=\"start\",addrsize=absolute,scope=0,val=0x8000,seg=0,type=lab
sym\tid=1,name=\"@spin\",addrsize=absolute,parent=0,val=0x8005,seg=0,type=lab
sym\tid=2,name=\"update\",addrsize=absolute,scope=1,val=0x8002,seg=1,type=lab
sym\tid=3,name=\"PPU_INIDISP\",addrsize=absolute,scope=0,val=0x2100,type=equ
line\tid=0,file=0,line=10,type=1,span=0
line\tid=1,file=1,line=3,span=0
line\tid=2,file=0,line=11,type=1,span=1
line\tid=3,file=2,line=20,span=2
";

const ASAR_SYM: &str = "\
; asar --symbols=nocash fixture
00:8000 asar_entry
008005 asar_spin
C00040 asar_hirom
7E0010 asar_scratch
";

fn write_shdrs(buf: &mut Vec<u8>, shdrs: &[[u32; 10]]) {
    for shdr in shdrs {
        for word in shdr {
            buf.extend_from_slice(&word.to_le_bytes());
        }
    }
}

fn write_elf32_ehdr(image: &mut [u8], shoff: u32, shnum: u16, shstrndx: u16) {
    image[0..4].copy_from_slice(b"\x7fELF");
    image[4] = 1;
    image[5] = 1;
    image[6] = 1;
    image[16..18].copy_from_slice(&2u16.to_le_bytes());
    image[18..20].copy_from_slice(&EM_65816.to_le_bytes());
    image[20..24].copy_from_slice(&1u32.to_le_bytes());
    image[24..28].copy_from_slice(&0x0000_8000u32.to_le_bytes());
    image[32..36].copy_from_slice(&shoff.to_le_bytes());
    image[40..42].copy_from_slice(&52u16.to_le_bytes());
    image[46..48].copy_from_slice(&40u16.to_le_bytes());
    image[48..50].copy_from_slice(&shnum.to_le_bytes());
    image[50..52].copy_from_slice(&shstrndx.to_le_bytes());
}

fn push_cstr(table: &mut Vec<u8>, text: &str) -> u32 {
    let off = u32::try_from(table.len()).unwrap();
    table.extend_from_slice(text.as_bytes());
    table.push(0);
    off
}

fn build_calypsi_dwarf(truncate_dwarf: bool) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let debug_abbrev = vec![0x01, 0x11, 0x00, 0x10, 0x17, 0x1b, 0x08, 0x00, 0x00, 0x00];
    let mut cu_body = Vec::new();
    cu_body.extend_from_slice(&4u16.to_le_bytes());
    cu_body.extend_from_slice(&0u32.to_le_bytes());
    cu_body.push(4);
    cu_body.push(1);
    cu_body.extend_from_slice(&0u32.to_le_bytes());
    cu_body.extend_from_slice(b"/work/snes\0");
    let mut debug_info = Vec::new();
    debug_info.extend_from_slice(&u32::try_from(cu_body.len()).unwrap().to_le_bytes());
    debug_info.extend_from_slice(&cu_body);

    let mut hdr = vec![1, 1, 1, 0xfb, 14, 13];
    hdr.extend_from_slice(&[0, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 1]);
    hdr.extend_from_slice(b"\0main.c\0");
    hdr.extend_from_slice(&[0, 0, 0, 0]);
    let mut ops = Vec::new();
    ops.extend_from_slice(&[0x00, 0x05, 0x02]);
    ops.extend_from_slice(&0x0000_8000u32.to_le_bytes());
    ops.extend_from_slice(&[0x03, 6, 0x05, 3, 0x01]); // line 7, col 3 @ $8000
    ops.extend_from_slice(&[0x02, 5, 0x03, 1, 0x05, 7, 0x01]); // line 8, col 7 @ $8005
    ops.extend_from_slice(&[0x02, 3, 0x00, 0x01, 0x01]); // end @ $8008

    let mut line_body = Vec::new();
    line_body.extend_from_slice(&4u16.to_le_bytes());
    line_body.extend_from_slice(&u32::try_from(hdr.len()).unwrap().to_le_bytes());
    line_body.extend_from_slice(&hdr);
    line_body.extend_from_slice(&ops);
    let mut debug_line = Vec::new();
    debug_line.extend_from_slice(&u32::try_from(line_body.len()).unwrap().to_le_bytes());
    debug_line.extend_from_slice(&line_body);
    if truncate_dwarf {
        debug_line.truncate(12);
    }
    (debug_abbrev, debug_info, debug_line)
}

fn build_calypsi_elf(truncate_dwarf: bool) -> Vec<u8> {
    let mut shstrtab = vec![0u8];
    let sh_text = push_cstr(&mut shstrtab, ".text");
    let strtab_name = push_cstr(&mut shstrtab, ".strtab");
    let sh_symtab = push_cstr(&mut shstrtab, ".symtab");
    let sh_abbrev = push_cstr(&mut shstrtab, ".debug_abbrev");
    let sh_info = push_cstr(&mut shstrtab, ".debug_info");
    let sh_line = push_cstr(&mut shstrtab, ".debug_line");
    let sh_shstrtab = push_cstr(&mut shstrtab, ".shstrtab");

    let mut strtab = vec![0u8];
    let sym_main = push_cstr(&mut strtab, "c_entry");
    let sym_var = push_cstr(&mut strtab, "c_state");
    let mut symtab = Vec::new();
    for (name, value, size, info, shndx) in [
        (0u32, 0u32, 0u32, 0u8, 0u16),
        (sym_main, 0x0000_8000, 8, 0x12, 1),
        (sym_var, 0x0000_8005, 3, 0x11, 1),
    ] {
        symtab.extend_from_slice(&name.to_le_bytes());
        symtab.extend_from_slice(&value.to_le_bytes());
        symtab.extend_from_slice(&size.to_le_bytes());
        symtab.push(info);
        symtab.push(0);
        symtab.extend_from_slice(&shndx.to_le_bytes());
    }
    let (debug_abbrev, debug_info, debug_line) = build_calypsi_dwarf(truncate_dwarf);

    let mut image = vec![0u8; 52];
    let mut place = |data: &[u8]| -> (u32, u32) {
        while image.len() % 4 != 0 {
            image.push(0);
        }
        let off = u32::try_from(image.len()).unwrap();
        image.extend_from_slice(data);
        (off, u32::try_from(data.len()).unwrap())
    };
    let (text_off, text_sz) = place(TINY_SCPU_PROGRAM);
    let (str_off, str_sz) = place(&strtab);
    let (sym_off, sym_sz) = place(&symtab);
    let (abbr_off, abbr_sz) = place(&debug_abbrev);
    let (info_off, info_sz) = place(&debug_info);
    let (line_off, line_sz) = place(&debug_line);
    let (shstr_off, shstr_sz) = place(&shstrtab);
    while image.len() % 4 != 0 {
        image.push(0);
    }
    let shoff = u32::try_from(image.len()).unwrap();
    let shdrs: [[u32; 10]; 8] = [
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [sh_text, 1, 6, 0x0000_8000, text_off, text_sz, 0, 0, 1, 0],
        [strtab_name, 3, 0, 0, str_off, str_sz, 0, 0, 1, 0],
        [sh_symtab, 2, 0, 0, sym_off, sym_sz, 2, 1, 4, 16],
        [sh_abbrev, 1, 0, 0, abbr_off, abbr_sz, 0, 0, 1, 0],
        [sh_info, 1, 0, 0, info_off, info_sz, 0, 0, 1, 0],
        [sh_line, 1, 0, 0, line_off, line_sz, 0, 0, 1, 0],
        [sh_shstrtab, 3, 0, 0, shstr_off, shstr_sz, 0, 0, 1, 0],
    ];
    write_shdrs(&mut image, &shdrs);
    write_elf32_ehdr(&mut image, shoff, 8, 7);
    image
}

#[test]
fn wla_and_spc700_partitioning_listing_and_label_breakpoints() {
    let mut session = boot_lorom(TINY_SCPU_PROGRAM);
    let wla = session.add_wla_symbols("game.sym", WLA_SCPU_SYM).unwrap();
    assert_eq!(wla.symbols_added, 3);
    assert_eq!(wla.lines_added, 4);

    let spc = session.add_spc700_symbols("spc.sym", WLA_SPC_SYM).unwrap();
    assert_eq!(spc.symbols_added, 3);
    assert_eq!(spc.lines_added, 2);

    // Loading symbols never attaches an observer or alters emulation.
    assert!(!session.is_observing());

    // Strict S-CPU vs SPC700 separation across Probe APIs.
    assert_eq!(
        session.symbol_at(CPU, 0x00_8002, None),
        Some(("entry_point".into(), 2))
    );
    assert_eq!(
        session.symbol_at(SMP, 0x00_8002, None),
        Some(("spc_wait".into(), 0x8002 - 0x0204))
    );
    assert_eq!(session.symbol_at(SMP, 0x01_8002, None), None);
    assert_eq!(
        session.symbol_at(SMP, 0x0202, None),
        Some(("spc_main".into(), 2))
    );
    assert_eq!(session.symbol_at(CPU, 0x0202, None), None);
    assert_eq!(
        session.space_symbol(WRAM, 0x10),
        Some(("scratch_byte".into(), 0))
    );
    assert_eq!(
        session.space_symbol(SMP_LOGICAL, 0x0204),
        Some(("spc_wait".into(), 0))
    );
    assert_eq!(
        session.space_symbol(ARAM, 0x0204),
        Some(("spc_wait".into(), 0))
    );
    assert_eq!(session.space_symbol(LOGICAL, 0x0204), None);

    // Listing carries resolved labels and relative branch targets.
    let rows = session.listing(CPU, 0x00_8000, 4).unwrap();
    assert_eq!(rows[0].label, Some(("entry_point".into(), 0)));
    assert_eq!(rows[2].label, Some(("spin_loop".into(), 0)));
    assert_eq!(rows[3].target, Some(("spin_loop".into(), 0)));

    // Label breakpoints target the qualified processor and halt execution cleanly.
    let bp_id = session.break_at_label("scpu:spin_loop").unwrap();
    let stop = session
        .run_until(Time::snes_master(20_000))
        .unwrap()
        .expect("should hit spin_loop breakpoint");
    assert!(stop.stops.iter().any(|hit| {
        hit.rule_id == bp_id
            && hit.source == CPU
            && hit.detail == StopDetail::Instruction { pc: 0x00_8005 }
            && hit
                .location
                .as_ref()
                .is_some_and(|loc| loc.label == Some(("spin_loop".into(), 0)))
    }));
    let loc = session.location(CPU).unwrap();
    assert_eq!(loc.pc, 0x00_8005);
    assert_eq!(loc.label, Some(("spin_loop".into(), 0)));

    // Unknown label is refused cleanly.
    assert_eq!(
        session.break_at_label("nonexistent_label"),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn missing_sources_emit_typed_diagnostics_and_source_view_excerpt() {
    let mut session = boot_lorom(TINY_SCPU_PROGRAM);
    let _ = session.add_wla_symbols("game.sym", WLA_SCPU_SYM).unwrap();
    let _ = session.add_spc700_symbols("spc.sym", WLA_SPC_SYM).unwrap();

    let boot_src = "; header\nentry_point:\n    lda #$42\n    sta $0010\nspin_loop:\n    nop\n    bra spin_loop\n";
    let mut resolver = |path: &str, _comp_dir: Option<&str>, _limit: usize| match path {
        "src/boot.asm" => Ok(String::from(boot_src)),
        other => Err(format!("missing source on disk: {other}")),
    };
    let diags = session.load_symbol_sources(&mut resolver);
    assert_eq!(diags.len(), 2);
    assert!(diags.iter().all(SymbolDiagnostic::is_missing_source));
    assert!(
        diags
            .iter()
            .any(|d| d.missing_source_path() == Some("src/absent.inc"))
    );
    assert!(
        diags
            .iter()
            .any(|d| d.missing_source_path() == Some("src/spc_driver.asm"))
    );

    // Present S-CPU source renders an excerpt with interleaved disassembly.
    let view = session.source_view(CPU, Some(0x00_8000), true).unwrap();
    match view {
        SourceView::Excerpt {
            file,
            current_line,
            lines,
            diagnostic,
        } => {
            assert_eq!(file, "src/boot.asm");
            assert_eq!(current_line, 2);
            assert_eq!(diagnostic, None);
            assert!(lines.iter().any(|r| r.line == 2 && !r.listing.is_empty()));
        }
        SourceView::Unavailable(msg) => panic!("expected SourceView::Excerpt, got {msg}"),
    }

    // Missing SPC700 source surfaces its diagnostic inside SourceView without panicking.
    let spc_view = session.source_view(SMP, Some(0x0200), false).unwrap();
    match spc_view {
        SourceView::Excerpt {
            file,
            current_line,
            lines,
            diagnostic,
        } => {
            assert_eq!(file, "src/spc_driver.asm");
            assert_eq!(current_line, 2);
            assert!(lines.is_empty());
            assert!(diagnostic.as_deref().is_some_and(|d| d.contains("missing")));
        }
        SourceView::Unavailable(msg) => panic!("expected SourceView::Excerpt, got {msg}"),
    }
}

#[test]
fn ld65_asar_and_calypsi_importers_work_in_snes_session() {
    // 1. ld65 .dbg (cc65 V2.19 format) with bank relocation & ROM offset lookup.
    let mut ld65_session = boot_lorom(TINY_SCPU_PROGRAM);
    let rep = ld65_session
        .add_ld65_debug("game.dbg", LD65_SCPU_DBG)
        .unwrap();
    assert_eq!(rep.symbols_added, 3);
    assert_eq!(rep.definitions_added, 1);
    assert_eq!(
        ld65_session.symbol_at(CPU, 0x00_8005, None),
        Some(("start:@spin".into(), 0))
    );
    assert_eq!(
        ld65_session.symbol_at(CPU, 0x01_8002, None),
        Some(("stage::update".into(), 0))
    );
    assert_eq!(
        ld65_session.space_symbol(ROM, 0x8002),
        Some(("stage::update".into(), 0))
    );
    assert_eq!(
        ld65_session
            .symbols()
            .line_for(SnesCpu::Scpu, 0x00_8001)
            .map(|l| (l.file, l.line)),
        Some(("src/game.c", 10))
    );

    // 2. asar .sym (NO$SNS format).
    let mut asar_session = boot_lorom(TINY_SCPU_PROGRAM);
    let asar_rep = asar_session
        .add_asar_symbols("patch.sym", ASAR_SYM)
        .unwrap();
    assert_eq!(asar_rep.symbols_added, 4);
    assert_eq!(
        asar_session.symbol_at(CPU, 0x00_8005, None),
        Some(("asar_spin".into(), 0))
    );
    assert_eq!(
        asar_session.symbol_at(CPU, 0xc0_0042, None),
        Some(("asar_hirom".into(), 2))
    );
    assert_eq!(
        asar_session.space_symbol(WRAM, 0x10),
        Some(("asar_scratch".into(), 0))
    );

    // 3. Calypsi ELF/DWARF (valid + truncated DWARF fallback).
    let mut elf_session = boot_lorom(TINY_SCPU_PROGRAM);
    let elf = build_calypsi_elf(false);
    let elf_rep = elf_session.add_calypsi_elf("game.elf", &elf).unwrap();
    assert_eq!(elf_rep.symbols_added, 2);
    assert_eq!(elf_rep.lines_added, 2);
    let entry = elf_session
        .symbols()
        .lookup_entry(SnesCpu::Scpu, "c_entry")
        .unwrap();
    assert_eq!(entry.kind, SnesSymbolKind::Function);
    assert_eq!(entry.size, Some(8));
    let line = elf_session
        .symbols()
        .line_for(SnesCpu::Scpu, 0x00_8006)
        .unwrap();
    assert_eq!(line.file, "/work/snes/main.c");
    assert_eq!(line.line, 8);
    assert_eq!(line.column, Some(7));

    let mut bad_elf_session = boot_lorom(TINY_SCPU_PROGRAM);
    let truncated = build_calypsi_elf(true);
    let trunc_rep = bad_elf_session
        .add_calypsi_elf("truncated.elf", &truncated)
        .unwrap();
    assert_eq!(trunc_rep.symbols_added, 2);
    assert_eq!(trunc_rep.lines_added, 0);
    assert!(trunc_rep.diagnostics.iter().any(|d| {
        d.importer == SnesImporter::CalypsiElf
            && matches!(d.kind, SymbolDiagnosticKind::MalformedDwarf { .. })
    }));

    // Malformed ELF rejected with typed ImportError.
    let err = bad_elf_session
        .add_calypsi_elf("junk.elf", b"not elf")
        .unwrap_err();
    assert!(matches!(
        err.kind,
        ImportErrorKind::UnrecognizedFormat { .. }
    ));
}
