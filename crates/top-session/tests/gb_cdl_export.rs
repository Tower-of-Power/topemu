// SPDX-License-Identifier: MPL-2.0
//! Integration and RGBDS 1.0.4 round-trip tests for Game Boy CDL-guided
//! disassembly export (`#844`, M-GB DBG-9).

use core::num::NonZeroU64;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

use top_core::gb::GbConfig;
use top_host_api::{CdlConfig, DebugError, GB_SM83_MASK, Probe, Time};
use top_probe::{
    gb as probe_gb,
    gb_export::{BANK_LEN, CDL_CODE, CDL_OPERAND, export_rgbds},
    gb_symbols::GbSymbols,
};
use top_session::GbSession;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

static RUNS: AtomicUsize = AtomicUsize::new(0);

fn finalize_header(rom: &mut [u8], cgb_flag: u8, cart_type: u8, rom_code: u8, ram_size_code: u8) {
    rom[0x0143] = cgb_flag;
    rom[0x0147] = cart_type;
    rom[0x0148] = rom_code;
    rom[0x0149] = ram_size_code;
    rom[0x014d] = rom[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let mut global = 0u16;
    for (idx, &byte) in rom.iter().enumerate() {
        if idx != 0x014e && idx != 0x014f {
            global = global.wrapping_add(u16::from(byte));
        }
    }
    let [hi, lo] = global.to_be_bytes();
    rom[0x014e] = hi;
    rom[0x014f] = lo;
}

/// Build a 4-bank (64 KiB) MBC1 project-authored test ROM covering ROM0,
/// bank-switched ROMX banks 1 and 2, data reads, CB opcodes, I/O/WRAM/HRAM
/// accesses, and an unexplored bank 3.
fn build_project_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 4 * BANK_LEN];
    // Entry point at $0100: NOP; JP $0150
    rom[0x0100..0x0104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);

    // $0150 (Main): exercise I/O, WRAM, HRAM, ROM0 helper, and MBC1 banks 1 & 2.
    let main: &[u8] = &[
        0x3e, 0x91, // $0150: LD A, $91
        0xe0, 0x40, // $0152: LDH [$FF40], A (rLCDC)
        0x3e, 0x2a, // $0154: LD A, $2A
        0xea, 0x00, 0xc0, // $0156: LD [$C000], A (wCounter)
        0x3e, 0x55, // $0159: LD A, $55
        0xe0, 0x80, // $015B: LDH [$FF80], A (hTemp)
        0xcd, 0x78, 0x01, // $015D: CALL $0178 (Bank0Helper)
        0x3e, 0x01, // $0160: LD A, $01
        0xea, 0x00, 0x20, // $0162: LD [$2000], A (MBC1 -> bank 1)
        0xcd, 0x00, 0x40, // $0165: CALL $4000
        0x3e, 0x02, // $0168: LD A, $02
        0xea, 0x00, 0x20, // $016A: LD [$2000], A (MBC1 -> bank 2)
        0xcd, 0x00, 0x40, // $016D: CALL $4000
        0x18, 0xfe, // $0170: JR $0170
    ];
    rom[0x0150..0x0150 + main.len()].copy_from_slice(main);

    // $0178 (Bank0Helper): ROM data read, [hl+]/[hl-], ldh [c], ALU, and CB ops.
    let helper: &[u8] = &[
        0xfa, 0x90, 0x01, // $0178: LD A, [$0190] (Bank0Table)
        0x0e, 0x80, // $017B: LD C, $80
        0xf2, // $017D: LDH A, [C]
        0xe2, // $017E: LDH [C], A
        0x21, 0x10, 0xc0, // $017F: LD HL, $C010
        0x22, // $0182: LD [HL+], A
        0x3a, // $0183: LD A, [HL-]
        0xc6, 0x03, // $0184: ADD A, $03
        0xd6, 0x01, // $0186: SUB $01
        0xa8, // $0188: XOR B
        0xcb, 0x7f, // $0189: BIT 7, A
        0xcb, 0x37, // $018B: SWAP A
        0xc9, // $018D: RET
    ];
    rom[0x0178..0x0178 + helper.len()].copy_from_slice(helper);
    rom[0x0190..0x0194].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);

    // Bank 1 ($4000): ROMX data read, CB rotate/bit ops, forward JR over NOP.
    let bank1: &[u8] = &[
        0xfa, 0x10, 0x40, // $4000: LD A, [$4010] (Bank1Data)
        0xcb, 0x07, // $4003: RLC A
        0xcb, 0x87, // $4005: RES 0, A
        0xcb, 0xcf, // $4007: SET 1, A
        0x20, 0x01, // $4009: JR NZ, $400C
        0x00, // $400B: NOP (skipped -> unexplored)
        0xc9, // $400C: RET
    ];
    rom[0x4000..0x4000 + bank1.len()].copy_from_slice(bank1);
    rom[0x4010..0x4012].copy_from_slice(&[0x5a, 0xa5]);

    // Bank 2 ($8000 -> $4000): backward intra-bank loop + cross-bank call to ROM0.
    let bank2: &[u8] = &[
        0x06, 0x03, // $4000: LD B, $03
        0x05, // $4002: DEC B
        0x20, 0xfd, // $4003: JR NZ, $4002
        0xcd, 0x78, 0x01, // $4005: CALL $0178 (Bank0Helper)
        0xc9, // $4008: RET
    ];
    rom[0x8000..0x8000 + bank2.len()].copy_from_slice(bank2);

    // Bank 3 ($C000..$10000): unexplored constant fill (`ds 16384, $FF`).
    rom[3 * BANK_LEN..4 * BANK_LEN].fill(0xff);

    finalize_header(&mut rom, 0x00, 0x01, 0x01, 0x00);
    rom
}

struct RgbdsTools {
    rgbasm: PathBuf,
    rgblink: PathBuf,
    rgbfix: PathBuf,
}

fn find_rgbds() -> Option<RgbdsTools> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("TOP_RGBDS") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/opt/top-rgbds-1.0.4/bin"));
    }
    for dir in dirs {
        let tools = RgbdsTools {
            rgbasm: dir.join("rgbasm"),
            rgblink: dir.join("rgblink"),
            rgbfix: dir.join("rgbfix"),
        };
        if tools.rgbasm.is_file() && tools.rgblink.is_file() && tools.rgbfix.is_file() {
            return Some(tools);
        }
    }
    let path_tools = RgbdsTools {
        rgbasm: PathBuf::from("rgbasm"),
        rgblink: PathBuf::from("rgblink"),
        rgbfix: PathBuf::from("rgbfix"),
    };
    let ok = Command::new(&path_tools.rgbasm)
        .arg("-V")
        .output()
        .is_ok_and(|out| out.status.success())
        && Command::new(&path_tools.rgblink)
            .arg("-V")
            .output()
            .is_ok_and(|out| out.status.success())
        && Command::new(&path_tools.rgbfix)
            .arg("-V")
            .output()
            .is_ok_and(|out| out.status.success());
    ok.then_some(path_tools)
}

fn reassemble_rgbds(name: &str, source: &str, tiny: bool, run_rgbfix: bool) -> Option<Vec<u8>> {
    let tools = find_rgbds()?;
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("gb_cdl_export_{name}_{run}"));
    fs::create_dir_all(&dir).unwrap();
    let asm_path = dir.join(format!("{name}.asm"));
    let obj_path = dir.join(format!("{name}.o"));
    let rom_path = dir.join(format!("{name}.gb"));
    fs::write(&asm_path, source).unwrap();

    let asm_out = Command::new(&tools.rgbasm)
        .arg("-Wall")
        .arg("-o")
        .arg(&obj_path)
        .arg(&asm_path)
        .output()
        .unwrap();
    assert!(
        asm_out.status.success(),
        "rgbasm failed:\n{}\n{}",
        String::from_utf8_lossy(&asm_out.stdout),
        String::from_utf8_lossy(&asm_out.stderr)
    );
    assert!(
        asm_out.stderr.is_empty(),
        "rgbasm emitted warnings:\n{}",
        String::from_utf8_lossy(&asm_out.stderr)
    );

    let mut link_cmd = Command::new(&tools.rgblink);
    if tiny {
        link_cmd.arg("-x");
    }
    let link_out = link_cmd
        .arg("-o")
        .arg(&rom_path)
        .arg(&obj_path)
        .output()
        .unwrap();
    assert!(
        link_out.status.success(),
        "rgblink failed:\n{}\n{}",
        String::from_utf8_lossy(&link_out.stdout),
        String::from_utf8_lossy(&link_out.stderr)
    );

    if run_rgbfix {
        let fix_out = Command::new(&tools.rgbfix)
            .args(["-f", "hg"])
            .arg(&rom_path)
            .output()
            .unwrap();
        assert!(
            fix_out.status.success(),
            "rgbfix failed:\n{}",
            String::from_utf8_lossy(&fix_out.stderr)
        );
    }

    let rebuilt = fs::read(&rom_path).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    Some(rebuilt)
}

fn assert_same_rom(rebuilt: &[u8], expected: &[u8]) {
    assert_eq!(rebuilt.len(), expected.len(), "ROM length mismatch");
    let first_diff = rebuilt
        .iter()
        .zip(expected)
        .position(|(got, want)| got != want);
    assert_eq!(first_diff, None, "reassembled ROM differs from original");
}

const PROJECT_SYM: &str = "\
; File generated by rgblink
00:0150 Main
00:0178 Bank0Helper
00:0190 Bank0Table
01:4000 Bank1Entry
01:4010 Bank1Data
02:4000 Bank1Entry
00:0151 InsideInsn
00:0152 ld
00:0154 Local.Invalid
00:C000 wCounter
00:FF40 rLCDC
00:FF80 hTemp
";

const PROJECT_EXPECTED_LINES: &[&str] = &[
    "DEF wCounter         EQU $C000\n",
    "DEF rLCDC            EQU $FF40\n",
    "DEF hTemp            EQU $FF80\n",
    "SECTION \"ROM0\", ROM0[$0000]\n",
    "    jp Main\n",
    "Main:\n",
    "    ldh [rLCDC], a\n",
    "    ld [wCounter], a\n",
    "    ldh [hTemp], a\n",
    "    call Bank0Helper\n",
    "    ld [$2000], a\n",
    "    call $4000\n",
    "Code0_0170:\n    jr Code0_0170\n",
    "Bank0Helper:\n    ld a, [Bank0Table]\n",
    "    ldh a, [c]\n",
    "    ldh [c], a\n",
    "    ld [hl+], a\n",
    "    ld a, [hl-]\n",
    "    bit 7, a\n",
    "    swap a\n",
    "    ret\n",
    "Bank0Table:\n",
    "SECTION \"ROMX_1\", ROMX[$4000], BANK[1]\n",
    "Bank1Entry:\n    ld a, [Bank1Data]\n",
    "    rlc a\n",
    "    res 0, a\n",
    "    set 1, a\n",
    "    jr nz, Code1_400C\n",
    "Code1_400C:\n    ret\n",
    "Bank1Data:\n",
    "SECTION \"ROMX_2\", ROMX[$4000], BANK[2]\n",
    "Code2_4002:\n    dec b\n    jr nz, Code2_4002\n    call Bank0Helper\n    ret\n",
    "SECTION \"ROMX_3\", ROMX[$4000], BANK[3]\n    ; unexplored\n    ds 16384, $FF\n",
];

#[test]
fn session_cdl_export_gating_symbols_and_rgbds_round_trip() {
    let rom = build_project_rom();
    let mut session = GbSession::boot(
        GbConfig::dmg_handover(),
        rom.clone().into_boxed_slice(),
        INSTANCE,
    )
    .unwrap();

    // Detached session refuses export.
    assert_eq!(session.cdl_export_source(), Err(DebugError::Refused));

    // Attached session with CDL disabled reports Unavailable.
    session.attach_debugger().unwrap();
    assert_eq!(session.cdl_export_source(), Err(DebugError::Unavailable));

    session
        .add_symbol_sidecar("project.sym", PROJECT_SYM)
        .unwrap();
    session
        .set_cdl_logging(Some(CdlConfig { cpus: GB_SM83_MASK }))
        .unwrap();
    assert!(
        session
            .debug_run_until(Time::gb(session.cut().edge + 8_000))
            .unwrap()
            .is_none()
    );

    let source = session.cdl_export_source().unwrap();
    // Export is pure and deterministic across repeated calls.
    assert_eq!(source, session.cdl_export_source().unwrap());

    for &expected in PROJECT_EXPECTED_LINES {
        assert!(
            source.contains(expected),
            "{expected:?} missing from exported source:\n{source}"
        );
    }
    for forbidden in ["InsideInsn", "\nld:\n", "Local.Invalid"] {
        assert!(
            !source.contains(forbidden),
            "{forbidden:?} unexpectedly present in exported source"
        );
    }
    assert_eq!(source.matches("Bank1Entry:").count(), 1);

    // Round-trip through RGBDS 1.0.4: rgbasm + rgblink + rgbfix -f hg -> byte-identical ROM.
    if let Some(rebuilt) = reassemble_rgbds("project_rom", &source, false, true) {
        assert_same_rom(&rebuilt, &rom);
    }
}

#[test]
fn exhaustive_512_opcodes_round_trip_through_rgbds() {
    let mut rom = vec![0x00u8; 2 * BANK_LEN];
    let mut flags = vec![0x00u8; rom.len()];
    let mut at = 0x0150;

    let mut emit = |bytes: &[u8]| {
        rom[at..at + bytes.len()].copy_from_slice(bytes);
        flags[at] |= CDL_CODE;
        for byte in 1..bytes.len() {
            flags[at + byte] |= CDL_OPERAND;
        }
        at += bytes.len();
    };

    // Every single base opcode 0x00..=0xFF (except 0xCB prefix).
    for op in 0u8..=u8::MAX {
        if op == 0xcb {
            continue;
        }
        let len = usize::from(probe_gb::instruction_len(op));
        let mut buf = [op, 0x34, 0x12];
        if op == 0x10 {
            buf[1] = 0x00;
        }
        emit(&buf[..len]);
    }
    // Special encodings that must keep exact byte width/values.
    emit(&[0x10, 0x42]); // STOP with non-zero padding byte
    emit(&[0xea, 0x40, 0xff]); // 3-byte LD [$FF40], A (must not shrink to LDH)
    emit(&[0xfa, 0x40, 0xff]); // 3-byte LD A, [$FF40] (must not shrink to LDH)
    emit(&[0xe0, 0x40]); // 2-byte LDH [$FF40], A
    emit(&[0xf0, 0x40]); // 2-byte LDH A, [$FF40]
    emit(&[0xe8, 0x00]); // ADD SP, $00
    emit(&[0xe8, 0x7f]); // ADD SP, $7F
    emit(&[0xe8, 0x80]); // ADD SP, -$80
    emit(&[0xf8, 0x00]); // LD HL, SP+$00
    emit(&[0xf8, 0x7f]); // LD HL, SP+$7F
    emit(&[0xf8, 0x80]); // LD HL, SP-$80

    // Every single CB-prefixed opcode 0xCB 0x00..=0xFF.
    for cb in 0u8..=u8::MAX {
        emit(&[0xcb, cb]);
    }

    finalize_header(&mut rom, 0x00, 0x00, 0x00, 0x00);
    let exported = export_rgbds(&rom, &flags, &GbSymbols::default()).unwrap();
    assert_eq!(exported.banks, 2);
    assert_eq!(exported.code_bytes, at - 0x0150);
    assert!(exported.source.contains("    db $10, $42    ; stop $42\n"));
    assert!(exported.source.contains("    ld [$FF40], a\n"));
    assert!(exported.source.contains("    ld a, [$FF40]\n"));
    assert!(exported.source.contains("    ldh [$FF40], a\n"));
    assert!(exported.source.contains("    ldh a, [$FF40]\n"));
    assert!(exported.source.contains("    add sp, -$80\n"));
    assert!(exported.source.contains("    ld hl, sp-$80\n"));

    if let Some(rebuilt) = reassemble_rgbds("all_512_opcodes", &exported.source, false, true) {
        assert_same_rom(&rebuilt, &rom);
    }
}

#[test]
fn two_bank_rom_resolves_romx_and_preserves_jr_boundary_extremes() {
    let mut rom = vec![0x00u8; 2 * BANK_LEN];
    let mut flags = vec![0x00u8; rom.len()];
    let placements: &[(usize, &[u8])] = &[
        (0x0000, &[0x18, 0x80]),       // JR -128 from $0000 -> $FF82
        (0x0150, &[0xcd, 0x00, 0x40]), // CALL $4000 in 2-bank ROM -> bank 1 label
        (0x3ffe, &[0x18, 0x7f]),       // JR +127 from $3FFE -> $407F
        (0x4000, &[0x18, 0x80]),       // JR -128 from $4000 -> $3F82
        (0x7ffe, &[0x18, 0x7f]),       // JR +127 from $7FFE -> $807F
    ];
    for &(at, bytes) in placements {
        rom[at..at + bytes.len()].copy_from_slice(bytes);
        flags[at] |= CDL_CODE;
        for byte in 1..bytes.len() {
            flags[at + byte] |= CDL_OPERAND;
        }
    }

    finalize_header(&mut rom, 0x00, 0x00, 0x00, 0x00);
    let exported = export_rgbds(&rom, &flags, &GbSymbols::default()).unwrap();
    assert!(exported.source.contains("    call Code1_4000\n"));
    assert!(exported.source.contains("Code1_4000:\n    jr $3F82\n"));
    assert!(exported.source.contains("    jr $FF82\n"));
    assert!(exported.source.contains("    jr $407F\n"));
    assert!(exported.source.contains("    jr $807F\n"));

    if let Some(rebuilt) = reassemble_rgbds("jr_extremes", &exported.source, false, true) {
        assert_same_rom(&rebuilt, &rom);
    }
}
