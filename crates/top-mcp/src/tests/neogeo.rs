// SPDX-License-Identifier: MPL-2.0
//! End-to-end MCP tests against real Neo Geo AES, MVS and Neo Geo CD sessions
//! with synthetic project-authored firmware and cartridges:
//! - Passive cartridge banks, protection and board state, including slot changes.
//! - Side-effect-free LSPC animation counter readback (`video.lspc` and
//!   `session.info`) while preserving MMIO refusal at `0x3c0006`.
//! - Rolling `m68k` instruction trace (`trace.enable` / `trace.get` /
//!   `trace.disable`) with and without registers, across stepped execution,
//!   ring-buffer wrap, and deterministic parity vs an untraced twin.

mod ghidra;
mod provenance;
mod vasm;

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use serde_json::{Value, json};
use top_core::{
    neogeo::{
        Board as NeoBoard, CartRamProfile, Cartridge, Firmware as NeoFirmware, ProtectionKind,
    },
    ngcd::{
        Board as NgcdBoard, Firmware as NgcdFirmware, Profile as NgcdProfile, Region as NgcdRegion,
        SYSTEM_ROM_LEN, ZOOM_ROM_LEN,
    },
};
use top_host_api::{CoreSession, Ym2610VgmCapture};
use top_session::{NeoGeoSession, NgcdSession};

use super::{call, machine::TestMachine as NeoMachine};
use crate::{LoadRequest, Machine, Opener, Result, Server, ToolError, VgmExport};

fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (i, word) in code.iter().enumerate() {
        out[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
    }
}

fn uses_sound_driver(system: &str) -> bool {
    matches!(
        system,
        "aes-chain"
            | "mvs-chain"
            | "aes-adpcm"
            | "mvs-adpcm"
            | "aes-fetch"
            | "mvs-fetch"
            | "shared-fetch"
    )
}

fn cartridge_firmware(board: NeoBoard, system: &str) -> NeoFirmware {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(
        &mut bios,
        0x100,
        &[
            0x5279, 0x0010, 0x0004, // ADDQ.W #1,$100004.l
            0x13fc, 0x0000, 0x003a, 0x0013, // MOVE.B #0,$3A0013.l (cartridge vectors)
            0x4ef9, 0x0000, 0x0120, // JMP $000120.l
        ],
    );
    if system == "sound" {
        words(
            &mut bios,
            0x10e,
            &[
                0x13fc, 0x0031, 0x0032, 0x0000, // MOVE.B #$31,$320000.l (guest command)
                0x4ef9, 0x0000, 0x0120, // JMP $000120.l
            ],
        );
    }
    if system == "analysis" {
        words(
            &mut bios,
            0x10e,
            &[
                0x13fc, 0, 0x3a, 0x1b, // select M1 on MVS
                0x4ef9, 0, 0x122,
            ],
        );
    }
    NeoFirmware::new(
        board,
        bios.into_boxed_slice(),
        board.has_system_pair().then(|| {
            match system {
                _ if uses_sound_driver(system) => provenance::driver(system),
                // Stop the pre-switch SM1 path. A ROM full of NOPs spends
                // the entire analysis budget before the selected M1 roots.
                "analysis" => vec![0x76; 0x2_0000],
                _ => vec![0; 0x2_0000],
            }
            .into_boxed_slice()
        }),
        board
            .has_system_pair()
            .then(|| vec![0; 0x2_0000].into_boxed_slice()),
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap()
}

fn synthetic_cartridge_session(board: NeoBoard, system: &str) -> NeoGeoSession {
    let firmware = cartridge_firmware(board, system);
    let cart = synthetic_cartridge(board, system);
    NeoGeoSession::boot(board, firmware, Some(cart)).unwrap()
}

fn synthetic_cartridge(board: NeoBoard, system: &str) -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    words(
        &mut p,
        0x120,
        &[
            0x46fc, 0x2700, // MOVE #$2700,SR
            0x33fc, 0x0200, 0x003c, 0x0006, // MOVE.W #$0200,$3C0006.l (animation_speed = 2)
            0x7000, // MOVEQ #0,D0
            0x41f9, 0x0010, 0x0000, // LEA $100000.l,A0
            0x5280, // loop ($134): ADDQ.L #1,D0
            0x3080, // MOVE.W D0,(A0)
            0x13c0, 0x0030, 0x0001, // MOVE.B D0,$300001.l (kick watchdog)
            0x60f4, // BRA.S $134
        ],
    );
    let mut sprites = vec![0; 0x100];
    if board == NeoBoard::Mvs {
        program_lspc(&mut p);
        // Pixel (15, 15) of either tile after the two-tile C mask.
        sprites[60] = 0x80;
        sprites[188] = 0x80;
    }
    let mut fix = vec![0; 0x2_0000];
    if system == "historical" {
        historical_program(&mut p, &mut sprites, &mut fix);
    } else if uses_sound_driver(system) {
        words(&mut p, 0x120, &provenance::MAIN);
    } else if system == "neo-edges" {
        program_edges(&mut p);
    }
    if system == "writers" {
        words(
            &mut p,
            0x120,
            &[
                0x33fc, 3, 0x3c, 4, // modulo +3
                0x33fc, 0x7ffe, 0x3c, 0, 0x33fc, 0xabcd, 0x3c, 2, 0x13fc, 0x42, 0x3d,
                2, // mirrored even byte, duplicated
                0x13fc, 0x77, 0x3c, 3, // ignored
                0x33fc, 0x87fc, 0x3c, 0, 0x33fc, 0x1234, 0x3c, 2, 0x33fc, 0x5678, 0x3c, 2, 0x33fc,
                0xffff, 0x3c, 2, // outside fast VRAM
                0x33fc, 0x1122, 0x40, 0x22, 0x13fc, 0x33, 0x60, 0x2023, // mirrored low lane
                0x13fc, 0, 0x3a, 0x0f, 0x13fc, 0x55, 0x40, 0x22, // bank 1 high lane
                0x13fc, 0, 0x3a, 0x1f, 0x60fe,
            ],
        );
    }
    if system == "analysis" {
        analysis_program(&mut p);
    }
    if system == "video-pages" {
        words(
            &mut p,
            0x120,
            &[
                0x303c, 255, // MOVE.W #255,D0
                0x33fc, 1, 0x40, 0, // 256 writes at $124
                0x51c8, 0xfff6, // DBRA D0,$124
                0x33fc, 2, 0x40, 2, // one write at $130
                0x4e72, 0x2700,
            ],
        );
    }
    if system == "symbols" {
        program_banks(&mut p);
    }
    let samples = match system {
        "shared-fetch" => vec![0x37; 0x104],
        "aes-fetch" | "mvs-fetch" => vec![0x37; 0x400],
        _ => vec![0; 0x100],
    };
    Cartridge {
        p: p.into_boxed_slice(),
        s: fix.into_boxed_slice(),
        m1: synthetic_z80(system).into_boxed_slice(),
        va: samples.clone().into_boxed_slice(),
        vb: (system != "shared-fetch").then(|| samples.into_boxed_slice()),
        c: sprites.into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn analysis_program(p: &mut [u8]) {
    p.fill(0);
    words(p, 4, &[0, 0x200]);
    words(p, 8, &[0xc0, 0x100, 0xc2, 0x100]); // BIOS and its first mirror
    words(p, 0xfc, &[0, 0x300]);
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    for (slot, target) in [
        (0x122, 0x200),
        (0x128, 0x280),
        (0x12e, 0x290),
        (0x134, 0x2a0),
    ] {
        words(p, slot, &[0x4ef9, 0, target]);
        words(p, usize::from(target), &[0x4e75]);
    }
    words(p, 0x182, &[0x10, 0x400]); // outside the cartridge windows
    words(
        p,
        0x200,
        &[
            0x1039, 0x30, 0, 0x1039, 0x30, 1, // P1 and DIP
            0x1039, 0x32, 0, 0x13fc, 0x37, 0x32, 0, // reply, command
            0x33fc, 0x7000, 0x3c, 0, 0x33fc, 0x13, 0x3c, 2, // FIX map
            0x33fc, 0x0020, 0x3c, 0, 0x33fc, 0x24, 0x3c, 2, // sprite
            0x33fc, 0x1234, 0x40, 0x10, 0x4e72, 0x2700,
        ],
    );
    words(p, 0x280, &[0x13fc, 0x52, 0x32, 0, 0x4e75]); // static only
    words(p, 0x300, &[0x4e73]);
}

fn program_edges(p: &mut [u8]) {
    words(
        p,
        0x120,
        &[
            0x41f9, 0, 0x140, 0x4e90, // LEA $140,A0 / JSR (A0)
            0x4e40, 0x4e72, 0x2700, // TRAP #0 / STOP
        ],
    );
    words(p, 0x140, &[0x4e75]); // RTS
    words(p, 0x80, &[0, 0x150]); // trap vector
    words(p, 0x150, &[0x4e73]); // RTE
}

fn program_banks(p: &mut Vec<u8>) {
    p.resize(0x30_0000, 0);
    words(
        p,
        0x120,
        &[
            0x4eb9, 0x20, 0, // JSR $200000
            0x13fc, 1, 0x2f, 0xffff, // switch to bank 1
            0x4ef9, 0x20, 0, // JMP $200000
        ],
    );
    words(p, 0x10_0000, &[0x7001, 0x4e75]);
    words(p, 0x20_0000, &[0x7002, 0x60fe]);
}

fn synthetic_z80(system: &str) -> Vec<u8> {
    if system == "video-pages" {
        return vec![0x76; 0x1_0000];
    }
    if uses_sound_driver(system) {
        return provenance::driver(system);
    }
    let mut z80 = vec![0; 0x1_0000];
    z80[..4].copy_from_slice(&[0x3e, 0x00, 0x76, 0x18]);
    if system == "analysis" {
        z80.fill(0x76);
        z80[0x66..0x72]
            .copy_from_slice(&[0xdb, 0, 0xd3, 4, 0xd3, 5, 0xdb, 8, 0xd3, 12, 0xed, 0x45]);
    }
    if system == "neo-edges" {
        z80[..9].copy_from_slice(&[0x31, 0xfe, 0xff, 0xdd, 0x21, 0x10, 0, 0xdd, 0xe9]); // JP (IX)
        z80[0x10..0x16].copy_from_slice(&[0xfd, 0x21, 0x20, 0, 0xfd, 0xe9]); // JP (IY)
        z80[0x20..0x22].copy_from_slice(&[0xff, 0x76]); // RST $38 / HALT
        z80[0x38] = 0xc9;
    }
    if system == "mirror" {
        // Select bank 6 over the same physical bytes as bank 2 on a 64 KiB M1.
        z80[..7].copy_from_slice(&[0x3e, 6, 0xdb, 0x0b, 0xc3, 0, 0x80]);
        z80[0x8000..0x8003].copy_from_slice(&[0x3c, 0x18, 0xfd]);
    } else if system == "symbols" {
        z80.resize(0x4_0000, 0);
        z80[..19].copy_from_slice(&[
            0x3e, 0x20, 0xdb, 0x08, // $F000 -> $10000
            0x3e, 0x12, 0xdb, 0x09, // $E000 -> $12000
            0x3e, 0x0a, 0xdb, 0x0a, // $C000 -> $14000
            0x3e, 0x06, 0xdb, 0x0b, // $8000 -> $18000
            0xc3, 0x00, 0x80, // JP $8000
        ]);
        z80[0x1_8000..0x1_8003].copy_from_slice(&[0x3c, 0x18, 0xfd]);
    } else if system == "sound" {
        z80[..13].copy_from_slice(&[
            0x31, 0xfe, 0xff, // LD SP,$FFFE
            0x3e, 0x08, 0xd3, 0x04, // select SSG A volume
            0x3e, 0x0b, 0xd3, 0x05, // set volume 11
            0xd3, 0x08, // enable command NMIs
        ]);
        z80[13..15].copy_from_slice(&[0x18, 0xfe]); // JR *
        z80[0x66..0x6e].copy_from_slice(&[
            0xdb, 0x00, // IN A,($00)
            0x3c, 0x2f, // INC A / CPL
            0xd3, 0x0c, // OUT ($0C),A
            0xed, 0x45, // RETN
        ]);
    } else if system == "vgm" {
        // Select the address before capture. Only an injected NMI writes data.
        z80[..11].copy_from_slice(&[
            0x31, 0xfe, 0xff, // LD SP,$FFFE
            0x3e, 0x08, 0xd3, 0x04, // select SSG A volume
            0xd3, 0x08, // enable command NMIs
            0x18, 0xfe, // JR *
        ]);
        z80[0x66..0x74].copy_from_slice(&[
            0xdb, 0x00, // read command
            0xd3, 0x07, // wrong bank, ignored
            0xd3, 0x05, // use the preselected address
            0x3e, 0x01, 0xd3, 0x06, // select bank B register 1
            0xd3, 0x07, // write 1
            0xed, 0x45, // RETN
        ]);
    }
    z80
}

// The MVS guest sets up two chained strips, a FIX cell and one pen in each
// palette bank. Only the guest touches ports. The tools see a stopped frame.
fn program_lspc(p: &mut [u8]) {
    let mut code = vec![0x46fc, 0x2700]; // Mask interrupts.
    for (address, value) in [
        (0x8001, 0x0fba),
        (0x8201, 0xf801),
        (0x8401, 508 << 7),
        (0x8002, 0x0700),
        (0x8202, 0x0040),
        (0x8402, 0x1234),
        (0x0080, 0x000d),
        (0x0081, 0x23ab),
        (0x70a3, 0xc123),
    ] {
        code.extend([0x33fc, address, 0x003c, 0x0000]); // VRAM address
        code.extend([0x33fc, value, 0x003c, 0x0002]); // VRAM data
    }
    code.extend([
        0x33fc, 0xcf00, 0x0040, 0x0022, // bank 0, palette 1, pen 1
        0x13fc, 0, 0x003a, 0x000f, // select bank 1
        0x33fc, 0x20f0, 0x0040, 0x0022, // bank 1, palette 1, pen 1
        0x33fc, 0x8abc, 0x0040, 0x0462, // bank 1, palette 35, pen 1
        0x13fc, 0, 0x003a, 0x0011, // shadow on
        0x60fe, // BRA.S *
    ]);
    words(p, 0x120, &code);
}

fn synthetic_mvs_stores() -> NeoGeoSession {
    let mut m1 = vec![0x31; 0x1_0000];
    m1[0xffff] = 0x32;
    mvs_with_m1(m1)
}

fn mvs_with_m1(m1: Vec<u8>) -> NeoGeoSession {
    let firmware = NeoFirmware::new(
        NeoBoard::Mvs,
        vec![0; 0x2_0000].into_boxed_slice(),
        Some(vec![0x76; 0x2_0000].into_boxed_slice()),
        Some(vec![0; 0x2_0000].into_boxed_slice()),
        vec![0; 0x1_0000].into_boxed_slice(),
    )
    .unwrap();
    let mut cart = Cartridge {
        p: vec![0; 0x10_0000].into_boxed_slice(),
        m1: m1.into_boxed_slice(),
        va: vec![0xa0; 0x300].into_boxed_slice(),
        vb: Some(vec![0xb0; 0x200].into_boxed_slice()),
        cart_ram: CartRamProfile::Ram8K,
        protection: ProtectionKind::Pvc,
        ..Cartridge::default()
    };
    cart.va[0x2ff] = 0xaf;
    cart.vb.as_mut().unwrap()[0x1ff] = 0xbf;
    NeoGeoSession::boot(NeoBoard::Mvs, firmware, Some(cart)).unwrap()
}

fn synthetic_ngcd_session() -> NgcdSession {
    ngcd_with_program(&[
        0x46fc, 0x2700, // MOVE #$2700,SR
        0x33fc, 0x0300, 0x003c, 0x0006, // MOVE.W #$0300,$3C0006.l (animation_speed = 3)
        0x7000, // MOVEQ #0,D0
        0x5280, // loop ($c0010e): ADDQ.L #1,D0
        0x33c0, 0x0010, 0x0000, // MOVE.W D0,$100000.l
        0x60f6, // BRA.S $c0010e
    ])
}

fn ngcd_firmware(code: &[u16]) -> (NgcdProfile, NgcdFirmware) {
    let mut system = vec![0; SYSTEM_ROM_LEN];
    system[..8].copy_from_slice(&[0x00, 0x10, 0xd0, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(&mut system, 0x100, code);
    let firmware =
        NgcdFirmware::from_normalized(system.into(), vec![0; ZOOM_ROM_LEN].into()).unwrap();
    let profile = NgcdProfile {
        board: NgcdBoard::EarlyTop,
        region: NgcdRegion::Japan,
    };
    (profile, firmware)
}

fn ngcd_with_program(code: &[u16]) -> NgcdSession {
    let (profile, firmware) = ngcd_firmware(code);
    NgcdSession::boot(profile, firmware, None, Box::default(), None).unwrap()
}

fn ngcd_load_program() -> NgcdSession {
    let mut code = vec![0x4ef9, 0, 0x400]; // JMP to program RAM
    code.resize((0x564 - 0x100) / 2, 0);
    code.extend([
        0x13fc, 0, 0xff, 0x121, // request sprite bus
        0x33fc, 0xabcd, 0xe0, 4, // upload
        0x4e75,
    ]);
    let mut session = ngcd_with_program(&code);
    let probe = session.probe().unwrap();
    let ram = top_host_api::AddressSpace(2);
    let mut caller = [0; 22];
    words(
        &mut caller,
        0,
        &[
            0x207c, 0, 0x800, // MOVEA.L #list,A0
            0x4eb9, 0xc0, 0x564, // JSR BIOSF_LOADFILEX
            0x33fc, 0xabcd, 0xe0, 4, // identical direct upload after RTS
            0x60fe,
        ],
    );
    probe.edit_memory(ram, 0x400, &caller).unwrap();
    probe
        .edit_memory(ram, 0x800, b"ICON.SPR\0\0\0\0\0\x04\0")
        .unwrap();
    session
}

fn ngcd_edge_program() -> NgcdSession {
    let mut session = ngcd_with_program(&[
        0x41f9, 0, 0x410, 0x43f9, 0, 0x420, // A0 and A1 target distinct returns
        0x33fc, 0x4e75, 0, 0x410, 0x33fc, 0x4e75, 0, 0x420, 0x33fc, 0x4ed0, 0, 0x400, 0x4eb9, 0,
        0x400, // JMP (A0)
        0x33fc, 0x4ed1, 0, 0x400, 0x4eb9, 0, 0x400, // replace with JMP (A1)
        0x13fc, 1, 0xff, 0x0183, 0x4e72, 0x2700, // release Z80, STOP
    ]);
    let mut sound = [0; 0x21];
    sound[..4].copy_from_slice(&[0x21, 0x10, 0, 0xe9]); // LD HL,$10 / JP (HL)
    sound[0x10..0x1b].copy_from_slice(&[
        0x3e, 0xe9, 0x32, 3, 0, // reinstall identical JP (HL) at $0003
        0x21, 0x20, 0, 0xc3, 3, 0, // LD HL,$20 / JP $0003
    ]);
    sound[0x20] = 0x76;
    session
        .probe()
        .unwrap()
        .edit_memory(top_host_api::AddressSpace(8), 0, &sound)
        .unwrap();
    session
}

fn ngcd_overlay_program() -> NgcdSession {
    let mut session = ngcd_with_program(&[
        0x33fc, 0x7001, 0, 0x0400, // MOVEQ #1,D0
        0x33fc, 0x4e75, 0, 0x0402, // RTS
        0x4eb9, 0, 0x0400, // JSR into program RAM
        0x33fc, 0x7002, 0xff, 0x006c, // replace MOVEQ via DMA fill
        0x33fc, 0, 0xff, 0x0064, 0x33fc, 0x0400, 0xff, 0x0066, 0x33fc, 1, 0xff, 0x0072, 0x33fc,
        0xffcd, 0xff, 0x007e, 0x13fc, 0x40, 0xff, 0x0061, 0x4eb9, 0, 0x0400, // JSR again
        0x13fc, 1, 0xff, 0x0183, // release Z80
        0x60fe,
    ]);
    // INC A. Replace the first two instructions with DEC A and HALT.
    session
        .probe()
        .unwrap()
        .edit_memory(
            top_host_api::AddressSpace(8),
            0,
            &[
                0x3c, 0x3e, 0x3d, 0x32, 0, 0, 0x3e, 0x76, 0x32, 1, 0, 0xdb, 8, 0xdb, 9, 0xdb, 10,
                0xdb, 11, // no M1 bank ports on CD
                0xd3, 4, 0xc3, 0, 0,
            ],
        )
        .unwrap();
    session
        .symbols()
        .add_map("overlay.map", "m68k 400 LiveProgram")
        .unwrap();
    session
}

fn synthetic_ngcd_dma() -> NgcdSession {
    let mut code = vec![
        0x13fc, 0x0d, 0xff, 0x0105, // fix upload, low three bits
        0x13fc, 0x06, 0xff, 0x01a1, // sprite bank 2
        0x13fc, 0x03, 0xff, 0x01a3, // PCM bank 1
        0x13fc, 0, 0x3a, 0x0013, // program RAM vectors
    ];
    // Request all buses, then release sprite (alternate strobe) and Z80.
    for slot in [0x121, 0x123, 0x127, 0x129, 0x131, 0x147] {
        code.extend([0x13fc, 0, 0xff, slot]);
    }
    code.extend([
        0x33fc, 0x0800, 0xff, 0x0066, // destination in program RAM
        0x33fc, 9, 0xff, 0x0072, // programmed iterations
        0x33fc, 0xffc5, 0xff, 0x007e, // decoder copy
    ]);
    // Fill the ring with unarmed starts so paging can exercise real eviction.
    for _ in 0..top_host_api::MAX_NEO_BUS_RECORDS {
        code.extend([0x13fc, 0x40, 0xff, 0x0061]);
    }
    code.extend([0x13fc, 1, 0xff, 0x0101]); // select IFCTRL
    for byte in [2, 5, 0, 0x34, 0x12, 0] {
        // Enable output, set DBC=5 and DAC=$1234, then trigger.
        code.extend([0x13fc, byte, 0xff, 0x0103]);
    }
    code.extend([0x13fc, 0x40, 0xff, 0x0061, 0x60fe]); // start and loop
    ngcd_with_program(&code)
}

// Release the sound CPU, make two nested calls and then exchange mailbox
// traffic. The inner call changes SP outside of a transfer and writes the
// VRAM data port twice, eight CPU cycles apart.
fn ngcd_logs() -> NgcdSession {
    let mut session = ngcd_with_program(&[
        0x13fc, 1, 0x00ff, 0x0183, // release Z80
        0x6110, // $108: BSR.S $11a
        0x5280, // $10a: ADDQ.L #1,D0
        0x13c0, 0x0032, 0x0000, // post command
        0x1239, 0x0032, 0x0000, // read reply
        0x60f0, // BRA.S $10a
        0x6102, 0x4e75, // $11a: BSR.S $11e / RTS
        0x2f00, 0x201f, // push and pop D0
        0x43f9, 0x003c, 0x0002, // LEA $3c0002,A1
        0x3280, 0x3280, 0x4e75, // MOVE.W D0,(A1) twice / RTS
    ]);
    // IN A,($00) / OUT ($0c),A / JR back
    session
        .probe()
        .unwrap()
        .edit_memory(
            top_host_api::AddressSpace(8),
            0,
            &[0xdb, 0, 0xd3, 0x0c, 0x18, 0xfa],
        )
        .unwrap();
    session
}

struct NeoOpener;

impl Opener for NeoOpener {
    fn open(&mut self, request: &LoadRequest) -> Result<Box<dyn Machine>> {
        match request.system.as_deref() {
            Some("mvs-stores") => Ok(Box::new(NeoMachine {
                system: "Neo Geo",
                core: RefCell::new(synthetic_mvs_stores()),
                audio: Vec::new(),
                cut_of: NeoGeoSession::cut,
                digests_of: NeoGeoSession::digests,
            })),
            Some(
                system @ ("neogeo" | "neo-edges" | "mvs" | "sound" | "vgm" | "claimed"
                | "aes-chain" | "mvs-chain" | "aes-adpcm" | "mvs-adpcm" | "aes-fetch"
                | "mvs-fetch" | "shared-fetch"),
            ) => {
                let board = if matches!(system, "mvs" | "mvs-chain" | "mvs-adpcm" | "mvs-fetch") {
                    NeoBoard::Mvs
                } else {
                    NeoBoard::Aes
                };
                let mut core = synthetic_cartridge_session(board, system);
                if system == "claimed" {
                    core.enter_integrity_claim(top_session::IntegrityClaim::Verify)
                        .unwrap();
                }
                Ok(Box::new(NeoMachine {
                    system: "Neo Geo",
                    core: RefCell::new(core),
                    audio: Vec::new(),
                    cut_of: NeoGeoSession::cut,
                    digests_of: NeoGeoSession::digests,
                }))
            }
            Some(
                system @ ("ngcd" | "cd-chain" | "cd-adpcm" | "cd-fetch" | "ngcd-dma" | "ngcd-logs"
                | "ngcd-edges" | "ngcd-load" | "ngcd-overlays" | "ngcd-dense"
                | "ngcd-writers" | "ngcd-pixel"),
            ) => Ok(Box::new(NeoMachine {
                system: "Neo Geo CD",
                core: RefCell::new(match system {
                    "cd-chain" => provenance::cd(),
                    "cd-adpcm" => provenance::cd_adpcm(),
                    "cd-fetch" => provenance::cd_fetch(),
                    "ngcd-dma" => synthetic_ngcd_dma(),
                    "ngcd-logs" => ngcd_logs(),
                    "ngcd-overlays" => ngcd_overlay_program(),
                    "ngcd-dense" => ngcd_with_program(&[
                        0x33fc, 0x7002, 0xff, 0x006c, // DMA fill value
                        0x33fc, 0, 0xff, 0x0064, 0x33fc, 0x0400, 0xff, 0x0066, // PRG:$400
                        0x33fc, 150, 0xff, 0x0072, // 300 contiguous bytes
                        0x33fc, 0xffcd, 0xff, 0x007e, 0x13fc, 0x40, 0xff, 0x0061, 0x60fe,
                    ]),
                    "ngcd-load" => ngcd_load_program(),
                    "ngcd-edges" => ngcd_edge_program(),
                    "ngcd-pixel" => ngcd_with_program(&[
                        0x13fc, 1, 0xff, 0x119, // enable video
                        0x33fc, 0x40, 0xff, 0x64, 0x33fc, 0x1ffe, 0xff, 0x66, 0x33fc, 0x1234, 0xff,
                        0x6c, 0x33fc, 1, 0xff, 0x72, 0x33fc, 0xffcd, 0xff, 0x7e, 0x13fc, 0x40,
                        0xff, 0x61, 0x60fe,
                    ]),
                    "ngcd-writers" => ngcd_with_program(&[
                        0x33fc, 0x8501, 0x3c, 0, 0x33fc, 0x6767, 0x3c, 2, 0x13fc, 0x35, 0x40, 3,
                        0x13fc, 0, 0x3a, 0xf, 0x33fc, 0x40, 0xff, 0x64, 0x33fc, 2, 0xff, 0x66,
                        0x33fc, 0xabcd, 0xff, 0x6c, 0x33fc, 1, 0xff, 0x72, 0x33fc, 0xffcd, 0xff,
                        0x7e, 0x13fc, 0x40, 0xff, 0x61, 0x60fe,
                    ]),
                    _ => synthetic_ngcd_session(),
                }),
                audio: Vec::new(),
                cut_of: NgcdSession::cut,
                digests_of: NgcdSession::digests,
            })),
            other => Err(ToolError(format!("Unexpected test system `{other:?}`."))),
        }
    }
}

fn open_neo_session(server: &mut Server, system: &str, name: &str) {
    call(
        server,
        "session.open",
        json!({"path": name, "system": system, "name": name}),
    )
    .unwrap();
}

fn logs_server(board: &str) -> Server {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, board, "logs");
    server
}

fn collectors(server: &mut Server) -> [bool; 5] {
    server
        .session()
        .unwrap()
        .probe(|p| {
            Ok([
                p.neo_events_tracking().unwrap(),
                p.neo_bus_tracking().unwrap(),
                p.neo_faults_tracking().unwrap(),
                p.md_profiler_enabled().unwrap(),
                p.armed(),
            ])
        })
        .unwrap()
}

#[test]
fn neo_logs_keep_reads_passive_and_controls_independent() {
    for board in ["neogeo", "mvs", "ngcd"] {
        let mut server = logs_server(board);
        let before = saved_state(&mut server, "logs");
        let cut = server.session().unwrap().machine.cut();
        let tools = [
            ("debug.events", json!({})),
            ("debug.events", json!({"stream":"bus"})),
            ("debug.faults", json!({})),
            ("debug.profile", json!({})),
        ];
        for (i, (tool, mut args)) in tools.into_iter().enumerate() {
            let view = call(&mut server, tool, args.clone()).unwrap();
            assert_eq!(view["enabled"], false);
            assert!(view["epoch"].is_null());
            assert_eq!(view["cut"], cut.edge);
            if tool == "debug.profile" {
                assert_eq!(view["address_qualification"], "logical_only");
            } else {
                assert!(view.get("missing_cartridge_events").is_none());
            }
            args["action"] = json!("clear");
            assert!(call(&mut server, tool, args.clone()).is_err());
            assert_eq!(collectors(&mut server), [false; 5]);
            args["action"] = json!("enable");
            let on = call(&mut server, tool, args.clone()).unwrap();
            let mut expected = [false; 5];
            expected[i] = true;
            expected[4] = true;
            assert_eq!(collectors(&mut server), expected);
            args["action"] = json!("clear");
            let clear = call(&mut server, tool, args.clone()).unwrap();
            assert_eq!(clear["enabled"], true);
            assert_ne!(clear["epoch"], on["epoch"]);
            args["action"] = json!("disable");
            let off = call(&mut server, tool, args).unwrap();
            assert_eq!(off["enabled"], false);
            assert_eq!(collectors(&mut server), [false; 5]);
        }
        let history = call(&mut server, "debug.call_history", json!({})).unwrap();
        assert_eq!(history["anchored"], false);
        assert!(
            history["note"]
                .as_str()
                .unwrap()
                .contains("No observed run")
        );
        assert_eq!(history["records"], json!([]));
        assert_eq!(collectors(&mut server), [false; 5]);
        assert_eq!(server.session().unwrap().machine.cut(), cut);
        assert_same_state(&before, &saved_state(&mut server, "logs"));
    }
}

#[test]
fn neo_logs_reject_invalid_requests_before_mutation_and_require_admission() {
    let mut server = logs_server("ngcd");
    for (tool, args) in [
        ("debug.events", json!({"action":"enable","stream":"other"})),
        ("debug.events", json!({"action":"enable","category":"oops"})),
        (
            "debug.events",
            json!({"action":"enable","stream":"bus","line":0}),
        ),
        ("debug.events", json!({"action":"enable","limit":65})),
        ("debug.faults", json!({"action":"enable","kind":"unknown"})),
        (
            "debug.profile",
            json!({"action":"enable","table":"unknown"}),
        ),
        ("debug.profile", json!({"action":"enable","cpu":"sh2"})),
        ("debug.profile", json!({"action":"enable","limit":0})),
        ("debug.call_history", json!({"action":"enable"})),
        ("debug.call_history", json!({"cpu":"sh2"})),
    ] {
        assert!(call(&mut server, tool, args).is_err());
        assert_eq!(collectors(&mut server), [false; 5]);
    }
    let mut claimed = logs_server("claimed");
    let mut other = super::open();
    for tool in [
        "debug.events",
        "debug.faults",
        "debug.profile",
        "debug.call_history",
    ] {
        for args in [json!({}), json!({"action":"enable"})] {
            if tool == "debug.call_history" && args.get("action").is_some() {
                continue;
            }
            assert!(
                call(&mut claimed, tool, args.clone())
                    .unwrap_err()
                    .contains("No debugger probe")
            );
            assert!(
                call(&mut other, tool, args)
                    .unwrap_err()
                    .contains("Neo Geo")
            );
        }
    }
    let enabled = other
        .session()
        .unwrap()
        .probe(|p| Ok(p.md_profiler_enabled()))
        .unwrap();
    assert_eq!(enabled, Some(false));
}

#[test]
fn neo_logs_page_dma_with_sector_provenance_after_ring_eviction() {
    let mut server = logs_server("ngcd-dma");
    call(
        &mut server,
        "debug.events",
        json!({"stream":"bus","action":"enable"}),
    )
    .unwrap();
    call(&mut server, "debug.events", json!({"action":"enable"})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let (bus, raster) = server
        .session()
        .unwrap()
        .probe(|p| Ok((p.neo_bus_view()?, p.neo_events_view()?)))
        .unwrap();
    let cut = server.session().unwrap().machine.cut();
    assert!(bus.dropped_dma > 0);
    let args = json!({"stream":"bus","category":"dma","limit":1});
    let first = call(&mut server, "debug.events", args.clone()).unwrap();
    assert_eq!(first["dma"]["dropped"], bus.dropped_dma);
    assert_eq!(first["dma"]["next"], 1);
    assert_eq!(first["dma"]["records"][0]["seq"], bus.dma[0].seq);
    assert!(first.get("mailbox").is_none());
    let last = bus.dma.last().unwrap();
    let mut tail = args;
    tail["from"] = json!(bus.dma.len() - 1);
    let page = call(&mut server, "debug.events", tail).unwrap();
    assert_eq!(page["epoch"], bus.epoch);
    assert_eq!(page["gaps"], bus.gaps);
    assert!(page["dma"]["next"].is_null());
    let record = &page["dma"]["records"][0];
    assert_eq!(record["seq"], last.seq);
    assert_eq!(record["words"], last.words);
    assert_eq!(record["source_lba"], json!(last.source_lba));
    assert_eq!(record["source_last_lba"], json!(last.source_last_lba));
    assert_eq!(record["parked_ticks"], json!(last.parked_ticks));
    let state = call(&mut server, "ngcd.state", json!({"limit":1})).unwrap();
    assert_eq!(record, &state["history"]["records"][0]);
    let event = raster
        .events
        .iter()
        .find(|e| matches!(e.kind, top_host_api::NeoEventKind::Dma { .. }))
        .unwrap();
    let page = call(
        &mut server,
        "debug.events",
        json!({
            "category":"dma", "field":event.beam.field, "line":event.beam.line,
        }),
    )
    .unwrap();
    assert_eq!(page["records"][0]["seq"], event.seq);
    assert_eq!(page["records"][0]["dot"], event.beam.dot);
    assert_eq!(page["records"][0]["line"], event.beam.line);
    assert_eq!(page["records"][0]["at"], event.at.edge);
    let empty = call(
        &mut server,
        "debug.events",
        json!({"category":"dma","field":event.beam.field+1}),
    )
    .unwrap();
    assert_eq!(empty["matched"], 0);
    assert_eq!(server.session().unwrap().machine.cut(), cut);
}

#[test]
fn neo_logs_match_mailbox_delays_and_fault_evidence() {
    use top_host_api::{NeoFaultKind, NeoMailboxKind};

    let mut server = logs_server("ngcd-logs");
    call(
        &mut server,
        "debug.events",
        json!({"stream":"bus","action":"enable"}),
    )
    .unwrap();
    call(&mut server, "debug.faults", json!({"action":"enable"})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let (bus, faults) = server
        .session()
        .unwrap()
        .probe(|p| Ok((p.neo_bus_view()?, p.neo_faults_view()?)))
        .unwrap();
    let (index, msg, delay) = bus
        .mailbox
        .iter()
        .enumerate()
        .find_map(|(i, m)| {
            if let NeoMailboxKind::CommandRead {
                delay_ticks: Some(delay),
                ..
            } = m.kind
            {
                Some((i, m, delay))
            } else {
                None
            }
        })
        .unwrap();
    let page = call(
        &mut server,
        "debug.events",
        json!({
            "stream":"bus","category":"mailbox","from":index,"limit":1,
        }),
    )
    .unwrap();
    assert_eq!(page["mailbox"]["dropped"], bus.dropped_mailbox);
    assert_eq!(page["mailbox"]["records"][0]["seq"], msg.seq);
    assert_eq!(page["mailbox"]["records"][0]["delay_ticks"], delay);
    assert_eq!(
        page["totals"]["commands_dropped"],
        bus.totals.commands_dropped
    );

    let spacing = faults
        .found
        .iter()
        .find(|f| f.kind == NeoFaultKind::VramSpacing)
        .unwrap();
    let args = json!({"kind":spacing.kind.id()});
    let view = call(&mut server, "debug.faults", args.clone()).unwrap();
    assert_eq!(view["matched"], 1);
    assert_eq!(view["gaps"], faults.gaps);
    let row = &view["records"][0];
    assert_eq!(row["rule"], "data_to_next");
    assert_eq!(row["cpu"], "m68k");
    assert_eq!(row["measured"], spacing.measured);
    assert_eq!(row["bound"], 12);
    assert_eq!(row["worst"], spacing.worst);
    assert_eq!(row["pc"], json!(spacing.pc));
    assert_eq!(row["count"], spacing.count);
    for (i, kind) in NeoFaultKind::ALL.iter().enumerate() {
        assert_eq!(view["detectors"][i]["kind"], kind.id());
        assert_eq!(view["detectors"][i]["evidence"], kind.evidence());
    }
    call(
        &mut server,
        "debug.events",
        json!({"stream":"bus","action":"disable"}),
    )
    .unwrap();
    assert_eq!(collectors(&mut server), [false, false, true, false, true]);
    assert_eq!(call(&mut server, "debug.faults", args).unwrap(), view);
    let clear = call(&mut server, "debug.faults", json!({"action":"clear"})).unwrap();
    assert_eq!(clear["matched"], 0);
}

#[test]
fn neo_logs_match_both_cpu_profiles_and_nested_call_history() {
    let mut server = logs_server("ngcd-logs");
    call(&mut server, "debug.profile", json!({"action":"enable"})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let cut = server.session().unwrap().machine.cut();
    let state = saved_state(&mut server, "logs");
    let (profile, history) = server
        .session()
        .unwrap()
        .probe(|p| {
            Ok((
                p.md_profiler_view()?,
                p.call_history(top_session::NEO_M68K).unwrap(),
            ))
        })
        .unwrap();
    let view = call(&mut server, "debug.profile", json!({"limit":1})).unwrap();
    assert_eq!(view["through"], profile.through.unwrap().edge);
    assert_eq!(view["gaps"], profile.gaps);
    for (name, data) in [("m68k", &profile.m68k), ("z80", &profile.z80)] {
        let cpu = &view[name];
        assert!(data.total.executions > 0);
        assert_eq!(cpu["total"]["executions"], data.total.executions);
        assert_eq!(cpu["total"]["ticks"], data.total.ticks);
        assert_eq!(cpu["records"][0]["pc"], data.pcs[0].address.pc);
        assert_eq!(cpu["records"][0]["cost"]["ticks"], data.pcs[0].cost.ticks);
        assert_eq!(
            cpu["loss"]["stack_discontinuities"],
            data.loss.stack_discontinuities
        );
        assert_eq!(cpu["loss"]["dropped_events"], data.loss.dropped_events);
        assert_eq!(
            cpu["loss"]["omitted_pcs"]["ticks"],
            data.loss.omitted_pcs.ticks
        );
    }
    let tree = call(
        &mut server,
        "debug.profile",
        json!({"table":"calls","cpu":"m68k"}),
    )
    .unwrap();
    assert!(tree.get("z80").is_none());
    let nodes = &profile.m68k.calls.nodes;
    let inner = nodes
        .iter()
        .position(|node| node.entry.pc == 0xc0_011e)
        .unwrap();
    let parent = nodes[inner].parent.unwrap();
    assert_eq!(tree["m68k"]["records"][inner]["parent"], parent);
    assert_eq!(tree["m68k"]["records"][parent]["pc"], 0xc0_011a);
    let funcs = call(&mut server, "debug.profile", json!({"table":"functions"})).unwrap();
    let first = &profile.m68k.functions[0];
    assert_eq!(
        funcs["m68k"]["records"][0]["approximate_self"]["ticks"],
        first.approximate_self.ticks
    );
    assert_eq!(
        funcs["m68k"]["records"][0]["inclusive_cost"]["ticks"],
        first.inclusive_cost.ticks
    );

    let args = json!({"cpu":"m68k","limit":2});
    let calls = call(&mut server, "debug.call_history", args.clone()).unwrap();
    assert_eq!(calls["anchored"], true);
    assert!(history.approximate);
    assert_eq!(calls["approximate"], history.approximate);
    assert_eq!(calls["matched"], history.events.len());
    assert_eq!(calls["next"], 2);
    for (i, (boundary, _)) in history.events.iter().take(2).enumerate() {
        assert_eq!(calls["records"][i]["kind"], "call");
        assert_eq!(calls["records"][i]["pc"], boundary.pc);
        assert_eq!(calls["records"][i]["at"], boundary.at);
        assert_eq!(calls["records"][i]["level"]["sp"], boundary.level.sp);
    }
    let returns = call(&mut server, "debug.call_history", json!({"from":2})).unwrap();
    assert_eq!(returns["records"][0]["kind"], "return");
    let empty = call(&mut server, "debug.call_history", json!({"cpu":"z80"})).unwrap();
    assert_eq!(empty["anchored"], true);
    assert_eq!(empty["records"], json!([]));
    assert_eq!(server.session().unwrap().machine.cut(), cut);
    assert_same_state(&state, &saved_state(&mut server, "logs"));
    call(&mut server, "debug.profile", json!({"action":"disable"})).unwrap();
    assert_eq!(
        call(&mut server, "debug.call_history", args).unwrap(),
        calls
    );
    assert_eq!(collectors(&mut server), [false; 5]);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let gap = call(&mut server, "debug.call_history", json!({})).unwrap();
    assert_eq!(gap["anchored"], false);
    assert_eq!(gap["matched"], 0);
}

#[test]
fn ngcd_state_refuses_cartridges_and_invalid_page_sizes() {
    let mut server = Server::new(Box::new(NeoOpener));
    for system in ["neogeo", "mvs"] {
        open_neo_session(&mut server, system, system);
        let error = call(&mut server, "ngcd.state", json!({"session": system})).unwrap_err();
        assert!(error.contains("Neo Geo CD"));
    }
    open_neo_session(&mut server, "ngcd", "cd");
    for limit in [0, 65] {
        assert!(
            call(
                &mut server,
                "ngcd.state",
                json!({"session": "cd", "limit": limit})
            )
            .is_err()
        );
    }
}

#[test]
fn ngcd_state_pages_decoder_dma_and_keeps_current_latches_without_history() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "ngcd-dma", "cd");
    let initial = call(&mut server, "ngcd.state", json!({})).unwrap();
    assert_eq!(initial["drive"]["status"], "no_disc");
    assert_eq!(initial["drive"]["tray_open"], false);
    assert!(initial["drive"]["inserted"].is_null());
    assert_eq!(initial["history"]["available"], false);
    assert_eq!(initial["vector_source"], "system_rom");
    for key in ["upload_area", "sprite_bank", "pcm_bank"] {
        assert_eq!(initial[key], 0);
    }
    server
        .session()
        .unwrap()
        .probe(|probe| Ok(probe.set_neo_bus(true)?))
        .unwrap();
    let empty = call(&mut server, "ngcd.state", json!({})).unwrap();
    assert_eq!(empty["history"]["available"], true);
    assert_eq!(empty["history"]["retained"], 0);
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    let page = call(&mut server, "ngcd.state", json!({"limit": 1})).unwrap();
    assert_eq!(
        call(&mut server, "ngcd.state", json!({"limit": 1})).unwrap(),
        page
    );
    assert_eq!(page["upload_area"], 5);
    assert_eq!(page["sprite_bank"], 2);
    assert_eq!(page["pcm_bank"], 1);
    assert_eq!(page["vector_source"], "program_ram");
    assert_eq!(
        page["bus_requests"],
        json!({"sprite":false,"pcm":true,"z80":false,"fix":true})
    );
    assert_eq!(page["decoder"]["ar"], 7);
    assert_eq!(
        page["decoder"]["transfer"],
        json!({"dac":0x123a,"dbc":0,"armed":false,"end":true})
    );
    assert_eq!(page["dma"]["held"], false);
    assert!(page["dma"]["release_edge"].is_null());
    let history = &page["history"];
    assert_eq!(history["dropped_dma"], 1);
    assert_eq!(history["gaps"], 0);
    assert_eq!(history["next"], 1);
    assert_eq!(history["records"].as_array().unwrap().len(), 1);
    let applied = &history["records"][0];
    assert_eq!(applied["outcome"], "applied");
    assert_eq!(
        applied["source"],
        json!({"kind":"decoder","dac":0x1234,"dbc":5})
    );
    assert_eq!(applied["target"], "program");
    assert_eq!(applied["programmed"], 9);
    assert_eq!(applied["words"], 3);
    assert!(applied["hold_ticks"].as_u64().unwrap() > 0);
    let older = call(&mut server, "ngcd.state", json!({"from": 1, "limit": 1})).unwrap();
    let rejected = &older["history"]["records"][0];
    assert_eq!(rejected["outcome"], "unarmed");
    assert_eq!(rejected["words"], 0);
    assert_eq!(rejected["hold_ticks"], 0);
    assert_eq!(older["cut"], page["cut"]);
    server
        .session()
        .unwrap()
        .probe(|probe| Ok(probe.set_neo_bus(false)?))
        .unwrap();
    let off = call(&mut server, "ngcd.state", json!({})).unwrap();
    assert_eq!(off["history"]["available"], false);
    for key in ["cut", "decoder", "bus_requests", "dma", "irq"] {
        assert_eq!(off[key], page[key]);
    }
}

#[test]
fn mcp_neo_keeps_native_physical_listings_live_and_after_cdl_stop() {
    for system in ["neogeo", "mvs", "ngcd"] {
        let mut server = Server::new(Box::new(NeoOpener));
        open_neo_session(&mut server, system, "test");
        call(&mut server, "cdl.start", json!({})).unwrap();
        call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
        let status = call(&mut server, "run.status", json!({})).unwrap();
        let live = call(&mut server, "disasm.export", json!({"format": "asm"})).unwrap();
        assert_eq!(live["dialect"], "listing");
        let text = live["listing"].as_str().unwrap();
        assert!(text.contains("; block ") && text.contains("physical byte offsets"));
        assert!(
            text.lines()
                .any(|line| line.contains("BRA") && line.ends_with("<PC-relative unresolved>"))
        );
        call(&mut server, "cdl.stop", json!({})).unwrap();
        let stopped = call(&mut server, "disasm.export", json!({"format": "asm"})).unwrap();
        assert_eq!(live, stopped);
        assert_eq!(call(&mut server, "run.status", json!({})).unwrap(), status);
    }
}

#[test]
fn mcp_neogeo_lists_and_reads_read_only_stores_at_both_boundaries() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "mvs-stores", "mvs");
    let before = call(&mut server, "session.info", json!({})).unwrap();
    let list = call(&mut server, "memory.list", json!({})).unwrap();
    let rows = list["memories"].as_array().unwrap();
    assert_eq!(rows[2]["name"], "Work RAM");
    assert_eq!(rows[2]["writable"], true);
    for (id, name, size, first, last) in [
        (13, "M1 ROM", 0x1_0000, 0x31, 0x32),
        (14, "Board SM1 ROM", 0x2_0000, 0x76, 0x76),
        (15, "ADPCM-A ROM (V_A)", 0x300, 0xa0, 0xaf),
        (16, "ADPCM-B ROM (V_B)", 0x200, 0xb0, 0xbf),
        (17, "Cart RAM", 8192, 0, 0),
        (18, "PVC RAM", 8192, 0, 0),
    ] {
        let row = &rows[id];
        assert_eq!(row["name"], name);
        assert_eq!(row["size"], size);
        assert_eq!(row["writable"], false);
        let handle = row["handle"].as_str().unwrap();
        for (memory, address, byte) in [(name, 0, first), (handle, size - 1, last)] {
            let read = call(
                &mut server,
                "memory.read",
                json!({"memory":memory,"address":address,"length":1}),
            )
            .unwrap();
            assert_eq!(read["memory"], name);
            assert_eq!(read["bytes"], json!([byte]));
        }
        let past = call(
            &mut server,
            "memory.read",
            json!({"memory":name,"address":size,"length":1}),
        )
        .unwrap_err();
        assert!(past.contains("past the end"), "{past}");
        let write = call(
            &mut server,
            "memory.write",
            json!({"memory":name,"address":0,"bytes":[255]}),
        )
        .unwrap_err();
        assert!(write.contains("did not accept the write"), "{write}");
    }
    assert_eq!(
        call(&mut server, "session.info", json!({})).unwrap(),
        before
    );

    open_neo_session(&mut server, "neogeo", "aes");
    let list = call(&mut server, "memory.list", json!({"session":"aes"})).unwrap();
    for id in [14usize, 17, 18] {
        let row = &list["memories"][id];
        assert_eq!(row["size"], 0);
        let past = call(
            &mut server,
            "memory.read",
            json!({"session":"aes","memory":row["name"],"address":0,"length":1}),
        )
        .unwrap_err();
        assert!(past.contains("past the end"), "{past}");
    }
}

// Run entirely from the board ROM so a switch to an empty slot is safe.
fn two_slot(second: Option<ProtectionKind>, program: &[u16]) -> NeoGeoSession {
    use std::num::NonZeroU64;
    use top_core::neogeo::{BoardVariant, CabinetBoot, CardBoot, FixBank, LinkProfile, NeoGeo};

    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    words(
        &mut bios,
        0x100,
        &[
            0x13fc, 0x0001, 0x0038, 0x0021, // select slot 1 with Q5 still low
            0x13fc, 0x0000, 0x003a, 0x000f, // palette bank 1
        ],
    );
    words(&mut bios, 0x110, program);
    words(&mut bios, 0x110 + 2 * program.len(), &[0x60fe]);
    let firmware = NeoFirmware::new(
        NeoBoard::Mvs,
        bios.into(),
        Some(vec![0; 0x2_0000].into()),
        Some(vec![0; 0x2_0000].into()),
        vec![0; 0x1_0000].into(),
    )
    .unwrap();
    let first = Cartridge {
        p: vec![0; 0x10_0000].into(),
        m1: vec![0; 0x1_0000].into(),
        link: LinkProfile::Linkable,
        ..Cartridge::default()
    };
    // After slot selection the Z80 runs this M1 even with Q5 low.
    // LD BC,$1B08 / IN A,(C) / HALT selects bank 27 for the $F000 window.
    let mut m1 = vec![0; 0x2_0000];
    m1[..6].copy_from_slice(&[0x01, 0x08, 0x1b, 0xed, 0x78, 0x76]);
    let second = second.map(|protection| Cartridge {
        p: vec![0; 0x30_0000].into(),
        m1: m1.into(),
        fix_bank: FixBank::PerLine,
        protection,
        ..Cartridge::default()
    });
    let variant = BoardVariant::Mv2F;
    let system = NeoGeo::boot_slots(
        variant,
        firmware,
        &[Some(first), second],
        &CabinetBoot::for_variant(variant),
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    NeoGeoSession::from_neogeo_system(system)
}

struct CartOpener(Option<NeoGeoSession>);

impl Opener for CartOpener {
    fn open(&mut self, _: &LoadRequest) -> Result<Box<dyn Machine>> {
        Ok(Box::new(NeoMachine {
            system: "Neo Geo",
            core: RefCell::new(self.0.take().unwrap()),
            audio: Vec::new(),
            cut_of: NeoGeoSession::cut,
            digests_of: NeoGeoSession::digests,
        }))
    }
}

fn open_cart(core: NeoGeoSession) -> Server {
    let mut server = Server::new(Box::new(CartOpener(Some(core))));
    open_neo_session(&mut server, "neogeo", "cart");
    server
}

#[path = "../../../top-session/tests/support/neogeo_audio.rs"]
mod audio_fixture;

#[test]
fn neogeo_watch_pcm_matches_uninterrupted_fields() {
    fn capture(watch: bool) -> Vec<[i16; 2]> {
        let mut server = open_cart(audio_fixture::boot());
        if watch {
            call(
                &mut server,
                "watch.create",
                json!({"cpu":"m68k", "address":0x10_0000, "length":2, "access":"write", "break":false}),
            )
            .unwrap();
        }
        for field in 0..audio_fixture::FIELDS {
            let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
            assert_eq!(run["frames"], 1);
            assert!(run["breakpoint_hit"].is_null());
            if watch {
                let log = call(&mut server, "watch.list", json!({})).unwrap();
                let events = log["events"].as_array().unwrap();
                assert!(events.iter().filter(|hit| hit["frame"] == field).count() >= 10);
            }
        }
        let audio = &server.session().unwrap().audio;
        assert_eq!(audio.native_rate_hz, Some(48_000.0));
        audio.slice_ms(None, None).unwrap()
    }

    audio_fixture::assert_watch_parity(capture);
}

fn session_view(server: &mut Server) -> top_host_api::NeoSystemDebug {
    server
        .session()
        .unwrap()
        .probe(|probe| {
            probe
                .neogeo_ext()
                .unwrap()
                .neogeo_system_view()
                .map_err(Into::into)
        })
        .unwrap()
}

fn inspect_twice(server: &mut Server) -> Value {
    let before = server.session().unwrap().machine.save_state().unwrap();
    let view = session_view(server);
    let banks = call(server, "neogeo.banks", json!({})).unwrap();
    let system = call(server, "neogeo.system", json!({})).unwrap();
    assert_eq!(banks, call(server, "neogeo.banks", json!({})).unwrap());
    assert_eq!(system, call(server, "neogeo.system", json!({})).unwrap());
    assert_eq!(session_view(server), view);
    let machine = &mut server.session().unwrap().machine;
    assert_eq!(machine.cut(), view.cut);
    assert!(machine.save_state().unwrap() == before, "state changed");

    for (key, value) in banks.as_object().unwrap() {
        assert_eq!(&system[key], value, "{key}");
    }
    assert_eq!(banks["masterClock"], view.cut.edge);
    assert_eq!(banks["tick_hz"], view.tick_hz);
    assert_eq!(banks["latch_bits"], view.latch_irq.latch_bits);
    assert_eq!(banks["q1_vectors_latch"], view.latch_irq.cartridge_vectors);
    assert_eq!(
        banks["q5_source_latch"],
        view.latch_irq.latch_bits & 0x20 != 0
    );
    assert_eq!(banks["board"], view.board_name);
    assert_eq!(banks["active_slot"], view.banks.active_slot);
    assert_eq!(banks["slot_count"], view.banks.slot_count);
    assert_eq!(banks["cartridge_present"], view.banks.cartridge_present);
    assert_eq!(banks["p_bank"], view.banks.p_bank);
    assert_eq!(banks["p_bank_base"], view.banks.p_bank_base);
    assert_eq!(banks["z80_banks"], json!(view.banks.z80_banks));
    assert_eq!(
        banks["z80_fixed_source"],
        if view.banks.z80_source_cartridge {
            "M1"
        } else {
            "SM1"
        }
    );
    assert_eq!(banks["link_status"], json!(view.banks.link_status));
    assert_eq!(banks["protection"]["chip"], view.protection.chip);
    assert_eq!(banks["fix_bank"], view.banks.fix_bank);
    assert_eq!(system["irq"]["level"], view.latch_irq.irq_level);
    assert_eq!(system["watchdog_due"], view.latch_irq.watchdog_due);
    assert_eq!(system["memory_card"]["inserted"], view.card.inserted);
    if let Some(dips) = view.dips {
        assert_eq!(system["dips"]["raw"], dips.raw);
        assert_eq!(system["rtc"]["second"], view.rtc.unwrap().second);
        assert_eq!(
            system["backup_ram"]["signature_present"],
            view.backup.unwrap().signature_present
        );
    }
    system
}

#[test]
fn mcp_neogeo_aes_latches_are_distinct_from_fix_routing() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "neogeo", "aes");
    let boot = inspect_twice(&mut server);
    assert_eq!(boot["slot_count"], 1);
    assert_eq!(boot["cartridge_present"], true);
    assert_eq!(boot["q1_vectors_latch"], false);
    assert_eq!(boot["q5_source_latch"], false);
    assert_eq!(boot["fix_source"], "cartridge");
    assert_eq!(boot["z80_fixed_source"], "M1");
    assert_eq!(boot["z80_windows"], json!([0xf000, 0xe000, 0xc000, 0x8000]));
    assert_eq!(boot["z80_banks"], json!([30, 14, 6, 2]));
    for key in ["dips", "rtc", "backup_ram"] {
        assert_eq!(boot.get(key), Some(&Value::Null));
    }
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    assert_eq!(inspect_twice(&mut server)["q1_vectors_latch"], true);
}

#[test]
fn mcp_neogeo_mvs_tracks_unequal_and_empty_slots() {
    for second in [Some(ProtectionKind::None), None] {
        let mut server = open_cart(two_slot(second, &[0x33fc, 1, 0x002f, 0xfff0]));
        let first = inspect_twice(&mut server);
        assert_eq!(first["slot_count"], 2);
        assert_eq!(first["active_slot"], 0);
        assert_eq!(first["z80_fixed_source"], "SM1");
        assert_eq!(first["p_bank_base"], 0);
        assert!(first["link_status"].is_number());
        call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
        let switched = inspect_twice(&mut server);
        assert_eq!(switched["active_slot"], 1);
        assert_eq!(switched["cartridge_present"], second.is_some());
        assert_eq!(switched["q5_source_latch"], false);
        assert_eq!(switched["z80_fixed_source"], "M1");
        assert_eq!(switched["fix_source"], "board");
        assert_eq!(switched["palette_bank"], 1);
        assert!(switched["link_status"].is_null());
        if second.is_some() {
            assert_eq!(switched["z80_banks"], json!([27, 14, 6, 2]));
            assert_eq!(switched["p_bank"], 1);
            assert_eq!(switched["p_bank_base"], 0x20_0000);
            assert_eq!(switched["fix_bank"], "Per line");
        } else {
            assert_eq!(switched["protection"]["fields"], json!({}));
        }
    }
}

fn inspect_protected(kind: ProtectionKind, program: &[u16]) -> Value {
    let mut server = open_cart(two_slot(Some(kind), program));
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    inspect_twice(&mut server)
}

#[test]
fn mcp_neogeo_protection_reads_preserve_rng_serial_and_pvc_registers() {
    let sma = inspect_protected(
        ProtectionKind::SmaKof99,
        &[
            0x3039, 0x002f, 0xfff8, // consume one RNG word
            0x33fc, 0x4000, 0x002f, 0xfff0, // SMA bank index 1
        ],
    );
    assert_eq!(sma["p_bank"], 0);
    assert_eq!(sma["p_bank_base"], 0x20_0000);
    let fields = &sma["protection"]["fields"];
    assert_eq!(fields["rng"], 0x468a);
    assert_eq!(fields["bank_index"], 1);
    assert_eq!(fields["bank_base"], sma["p_bank_base"]);
    assert_eq!(fields["plain_latch_active"], false);

    let serial = inspect_protected(
        ProtectionKind::MslugxSerial,
        &[0x33fc, 1, 0x002f, 0xffe2, 0x3039, 0x002f, 0xffe8],
    );
    let fields = &serial["protection"]["fields"];
    assert_eq!(fields["command"], 1);
    assert_eq!(fields["counter"], 1);
    assert_eq!(fields["workram_hack_fired"], false);

    let pvc = inspect_protected(
        ProtectionKind::Pvc,
        &[
            0x33fc, 0xfabc, 0x002f, 0xffe0, 0x33fc, 0x0234, 0x002f, 0xfff2,
        ],
    );
    let fields = &pvc["protection"]["fields"];
    assert_eq!(fields["unpack_input"], 0xfabc);
    assert_eq!(fields["bank_regs"], json!([0, 0xa0, 2, 0x34]));
    assert_eq!(fields["bank_base"], 0x12_3400);
    assert_eq!(pvc["p_bank_base"], fields["bank_base"]);
}

#[test]
fn mcp_neogeo_cartridge_tools_refuse_cd_and_closed_debugger_gate() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "ngcd", "cd");
    open_neo_session(&mut server, "claimed", "verified");
    for tool in ["neogeo.banks", "neogeo.system", DRIVER_TOOL] {
        let error = call(&mut server, tool, json!({"session": "cd"})).unwrap_err();
        assert!(error.contains("Neo Geo CD") && error.contains("AES/MVS"));
        let error = call(&mut server, tool, json!({"session": "verified"})).unwrap_err();
        assert!(error.contains("No debugger probe"));
    }
}

const DRIVER_TOOL: &str = "neogeo.driver_fingerprint";

#[test]
fn mcp_driver_session_and_manifest_agree_without_moving_either_cut() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "sound", "target");
    open_neo_session(&mut server, "sound", "twin");
    open_neo_session(&mut server, "mvs-stores", "other");
    let active = server.target_handle().unwrap();
    let before = ["target", "twin", "other"].map(|name| saved_state(&mut server, name));
    let scratch = super::native::Scratch::new("driver");
    let path = scratch.0.join("twin.json");
    let exported = call(
        &mut server,
        DRIVER_TOOL,
        json!({"session":"twin", "path":path}),
    )
    .unwrap();
    assert_eq!(exported["length"], 0x6000);
    assert_eq!(exported["algorithm_revision"], 1);
    assert_eq!(exported["window_bytes"], 16);
    assert_eq!(exported["comparisons"], json!([]));
    assert!(exported.get("window_sha256").is_none());
    let result = call(
        &mut server,
        DRIVER_TOOL,
        json!({
            "session":"target", "reference_sessions":["twin","other"], "manifests":[path]
        }),
    )
    .unwrap();
    let rows = &result["comparisons"];
    assert_eq!(rows[0]["session"], "twin");
    assert_eq!(rows[2]["manifest"], json!(path));
    for row in [&rows[0], &rows[2]] {
        assert_eq!(row["classification"], "exact_match");
        assert_eq!(row["sha256"], result["sha256"]);
        assert_eq!(row["shared_windows"], result["distinct_windows"]);
        assert_eq!(row["overlap_score"], 1.0);
    }
    assert_eq!(rows[1]["classification"], "unknown");
    assert_eq!(rows[1]["overlap_score"], 0.0);
    let partial = call(
        &mut server,
        DRIVER_TOOL,
        json!({
            "session":"target", "length":110, "manifests":[path]
        }),
    )
    .unwrap();
    assert_eq!(partial["comparisons"][0]["classification"], "similar");
    assert_eq!(partial["comparisons"][0]["overlap_score"], 1.0);
    assert_eq!(server.target_handle().unwrap(), active);
    for (name, state) in ["target", "twin", "other"].into_iter().zip(before) {
        assert_same_state(&state, &saved_state(&mut server, name));
        let banks = call(&mut server, "neogeo.banks", json!({"session":name})).unwrap();
        assert_eq!(banks["masterClock"], result["masterClock"]);
    }
}

#[test]
fn mcp_driver_uses_physical_m1_and_bounds_ranges_before_reading() {
    use sha2::{Digest, Sha256};

    let mut server = open_cart(mvs_with_m1((1..=64).collect()));
    let cut = session_view(&mut server).cut;
    let prefix = call(&mut server, DRIVER_TOOL, json!({})).unwrap();
    assert_eq!(prefix["length"], 64);
    assert_eq!(prefix["distinct_windows"], 49);
    let tail = call(&mut server, DRIVER_TOOL, json!({"offset":"$30"})).unwrap();
    assert_eq!(tail["offset"], 48);
    assert_eq!(tail["length"], 16);
    assert_eq!(tail["distinct_windows"], 1);
    let expected: Vec<u8> = (49..=64).collect();
    assert_eq!(
        tail["sha256"],
        crate::inspect::hex(&Sha256::digest(expected))
    );
    for args in [
        json!({"offset":64}),
        json!({"offset":u64::MAX}),
        json!({"length":0}),
        json!({"offset":63, "length":2}),
        json!({"length":u64::MAX}),
        json!({"reference_sessions":["missing"]}),
        json!({"reference_sessions":vec!["cart";17]}),
    ] {
        assert!(call(&mut server, DRIVER_TOOL, args).is_err());
    }
    assert_eq!(session_view(&mut server).cut, cut);
}

#[test]
fn mcp_driver_refuses_empty_m1_empty_slot_and_unrelated_sessions() {
    let mut server = open_cart(mvs_with_m1(Vec::new()));
    assert!(
        call(&mut server, DRIVER_TOOL, json!({}))
            .unwrap_err()
            .contains("M1 ROM")
    );
    let mut slots = open_cart(two_slot(None, &[]));
    let padded = call(
        &mut slots,
        DRIVER_TOOL,
        json!({"reference_sessions":["cart"]}),
    )
    .unwrap();
    assert_eq!(padded["distinct_windows"], 0);
    assert_eq!(padded["comparisons"][0]["classification"], "unknown");
    call(&mut slots, "run.step_frames", json!({"frames":1})).unwrap();
    assert!(
        call(&mut slots, DRIVER_TOOL, json!({}))
            .unwrap_err()
            .contains("M1 ROM")
    );
    assert!(
        call(&mut super::open(), DRIVER_TOOL, json!({}))
            .unwrap_err()
            .contains("AES/MVS")
    );
}

#[test]
fn mcp_driver_replaces_a_manifest_without_truncating_an_open_baseline() {
    let mut server = open_cart(mvs_with_m1((1..=64).collect()));
    let scratch = super::native::Scratch::new("driver-replace");
    let path = scratch.0.join("baseline.json");
    let original = call(&mut server, DRIVER_TOOL, json!({"path":path})).unwrap();
    let reader = std::fs::File::open(&path).unwrap();
    let updated = call(
        &mut server,
        DRIVER_TOOL,
        json!({"path":path, "manifests":[path], "length":48}),
    )
    .unwrap();
    let prior: Value = serde_json::from_reader(reader).unwrap();
    assert_eq!(prior["sha256"], original["sha256"]);
    assert_eq!(updated["comparisons"][0]["sha256"], original["sha256"]);
    assert_ne!(updated["sha256"], original["sha256"]);
    let current = call(&mut server, DRIVER_TOOL, json!({"manifests":[path]})).unwrap();
    assert_eq!(current["comparisons"][0]["sha256"], updated["sha256"]);
    let directory = scratch.0.join("directory");
    std::fs::create_dir(&directory).unwrap();
    assert!(call(&mut server, DRIVER_TOOL, json!({"path":directory})).is_err());
    assert!(directory.is_dir());
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 2);
}

#[test]
fn mcp_driver_rejects_bad_manifests_and_inaccessible_references() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "claimed", "verified");
    open_neo_session(&mut server, "ngcd", "cd");
    open_neo_session(&mut server, "sound", "cart");
    let scratch = super::native::Scratch::new("driver-invalid");
    let path = scratch.0.join("ref.json");
    for name in ["cd", "verified"] {
        assert!(
            call(
                &mut server,
                DRIVER_TOOL,
                json!({"reference_sessions":[name], "path":path})
            )
            .is_err()
        );
        assert!(!path.exists());
    }
    call(&mut server, DRIVER_TOOL, json!({"path":path})).unwrap();
    let good: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let count = good["distinct_windows"].as_u64().unwrap();
    for (key, bad) in [
        ("algorithm_revision", json!(2)),
        ("offset", json!(u64::MAX)),
        ("length", json!(16)),
        ("sha256", json!("bad")),
        ("distinct_windows", json!(count + 1)),
        (
            "window_sha256",
            json!("0".repeat(usize::try_from(count).unwrap() * 64)),
        ),
    ] {
        let mut manifest = good.clone();
        manifest[key] = bad;
        std::fs::write(&path, manifest.to_string()).unwrap();
        assert!(
            call(&mut server, DRIVER_TOOL, json!({"manifests":[path]})).is_err(),
            "{key}"
        );
    }
}

#[test]
fn neo_geo_z80_does_not_expose_mega_drive_sound_ram() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "neogeo", "aes");
    let cut = server.session().unwrap().machine.cut();
    let error = call(&mut server, "md.dump_z80_driver", json!({})).unwrap_err();
    assert!(error.contains("does not support"), "{error}");
    assert_eq!(server.session().unwrap().machine.cut(), cut);
}

#[test]
fn mcp_neogeo_lspc_counters_readback_is_passive_and_preserves_mmio_refusal() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "neogeo", "aes");
    open_neo_session(&mut server, "neogeo", "aes_ref");
    open_neo_session(&mut server, "ngcd", "cd");

    let initial = call(&mut server, "video.lspc", json!({"session": "aes"})).unwrap();
    assert_eq!(
        (
            initial["animation"].as_u64(),
            initial["animation_divider"].as_u64(),
            initial["animation_speed"].as_u64(),
        ),
        (Some(0), Some(0), Some(0))
    );

    for (want_anim, want_div, want_speed) in [(1u64, 2u64, 2u64), (1, 1, 2), (1, 0, 2), (2, 2, 2)] {
        let step_inspected = call(
            &mut server,
            "run.step_frames",
            json!({"session": "aes", "frames": 1}),
        )
        .unwrap();
        let step_ref = call(
            &mut server,
            "run.step_frames",
            json!({"session": "aes_ref", "frames": 1}),
        )
        .unwrap();

        let lspc = call(&mut server, "video.lspc", json!({"session": "aes"})).unwrap();
        let again = call(&mut server, "video.lspc", json!({"session": "aes"})).unwrap();
        let info = call(&mut server, "session.info", json!({"session": "aes"})).unwrap();
        assert_eq!(lspc, again, "passive readback is idempotent");
        assert_eq!(info["lspc"], lspc, "session.info mirrors video.lspc");
        assert_eq!(lspc["animation"], want_anim);
        assert_eq!(lspc["animation_divider"], want_div);
        assert_eq!(lspc["animation_speed"], want_speed);
        assert_eq!(lspc["substitution_disabled"], false);
        assert_eq!(lspc["mode_read"].as_u64().unwrap() & 7, want_anim);

        // cpu.read_memory MUST still refuse MMIO at 0x3c0006.
        let mmio_err = call(
            &mut server,
            "cpu.read_memory",
            json!({"session": "aes", "cpu": "m68k", "address": "0x3c0006", "length": 2}),
        )
        .unwrap_err();
        assert!(
            mmio_err.contains("0x3c0006") && mmio_err.contains("side effects"),
            "unexpected MMIO error: {mmio_err}"
        );
        assert_eq!(step_inspected["digests"], step_ref["digests"]);
    }

    let regs_inspected = call(
        &mut server,
        "cpu.registers",
        json!({"session": "aes", "cpu": "m68k"}),
    )
    .unwrap();
    let regs_reference = call(
        &mut server,
        "cpu.registers",
        json!({"session": "aes_ref", "cpu": "m68k"}),
    )
    .unwrap();
    assert_eq!(
        (&regs_inspected["d0"], &regs_inspected["pc"]),
        (&regs_reference["d0"], &regs_reference["pc"])
    );

    // Neo Geo CD also exposes passive LSPC counters; non-Neo-Geo systems refuse it.
    call(
        &mut server,
        "run.step_frames",
        json!({"session": "cd", "frames": 1}),
    )
    .unwrap();
    let cd = call(&mut server, "video.lspc", json!({"session": "cd"})).unwrap();
    assert_eq!(
        (
            &cd["animation"],
            &cd["animation_divider"],
            &cd["animation_speed"]
        ),
        (&json!(1), &json!(3), &json!(3))
    );

    let mut fake = super::open();
    assert!(call(&mut fake, "video.lspc", json!({})).is_err());
    assert!(
        call(&mut fake, "session.info", json!({}))
            .unwrap()
            .get("lspc")
            .is_none()
    );
}

#[test]
fn lspc_pages_are_passive_on_aes_mvs_and_cd() {
    let mut server = Server::new(Box::new(NeoOpener));
    for (system, name, source) in [
        ("neogeo", "aes", "s"),
        ("mvs", "cabinet", "sfix"),
        ("ngcd", "cd", "cd"),
    ] {
        open_neo_session(&mut server, system, name);
        let args = json!({"session": name});
        let before = call(&mut server, "run.status", args.clone()).unwrap();
        let counters = call(&mut server, "video.lspc", args.clone()).unwrap();
        let info = call(&mut server, "lspc.inspect", args.clone()).unwrap();
        assert_eq!(info["counters"], counters);
        assert_eq!(info["fix_source"], source);
        assert_eq!(info["line_limit"], 96);
        let sprites = call(
            &mut server,
            "lspc.sprites",
            json!({"session": name, "start": 381}),
        )
        .unwrap();
        let strip = &sprites["strips"][0];
        assert_eq!(strip["index"], 381);
        assert_eq!(strip["rows"].as_array().unwrap().len(), 32);
        let fix = call(
            &mut server,
            "lspc.fix",
            json!({"session": name, "column": 38, "row": 30}),
        )
        .unwrap();
        assert_eq!(fix["fix_source"], source);
        let cells = fix["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[1]["column"], 39);
        assert_eq!(cells[1]["row"], 30);
        assert_eq!(cells[3]["row"], 31);
        for bank in 0..=1 {
            let pens = call(
                &mut server,
                "lspc.palette",
                json!({"session": name, "bank": bank, "start": 4095}),
            )
            .unwrap();
            assert_eq!(pens["bank"], bank);
            assert_eq!(pens["count"], 1);
            assert_eq!(pens["entries"][0]["pen"], 15);
        }
        assert_eq!(
            call(&mut server, "lspc.inspect", args.clone()).unwrap(),
            info
        );
        assert_eq!(call(&mut server, "run.status", args).unwrap(), before);
    }
}

#[test]
fn lspc_mvs_decodes_a_page_starting_inside_a_chain_and_both_palette_banks() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "mvs", "cabinet");
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    let info = call(&mut server, "lspc.inspect", json!({"line": 0})).unwrap();
    assert_eq!(info["kept"], json!([1, 2]));
    assert_eq!(info["line_counts"][0], 2);
    let sprites = call(&mut server, "lspc.sprites", json!({"start": 2})).unwrap();
    let strip = &sprites["strips"][0];
    assert_eq!(strip["chain_from"], 1);
    assert_eq!(strip["scb2"], 0x0700);
    assert_eq!(strip["scb3"], 0x40);
    assert_eq!(strip["scb4"], 0x1234);
    assert_eq!(strip["x"], 12);
    assert_eq!(strip["y"], 16);
    assert_eq!(strip["v_shrink"], 0xba);
    let tile = &strip["rows"][0];
    assert_eq!(tile["scb1"], json!([0x000d, 0x23ab]));
    assert_eq!(tile["programmed"], 0xa000d);
    assert_eq!(
        tile["fetched"],
        0xa0008 | sprites["animation"].as_u64().unwrap()
    );
    assert_eq!(tile["horizontal_flip"], true);
    assert_eq!(tile["vertical_flip"], true);
    let fix = call(
        &mut server,
        "lspc.fix",
        json!({"x": 5, "y": 3, "width": 1, "height": 1}),
    )
    .unwrap();
    assert_eq!(
        fix["cells"],
        json!([{"column":5, "row":3, "word":0xc123, "tile":0x123, "palette":12, "bank":0}])
    );
    let active = call(
        &mut server,
        "lspc.palette",
        json!({"start": 17, "count": 1}),
    )
    .unwrap();
    assert_eq!(active["bank"], 1);
    assert_eq!(active["shadow"], true);
    assert_eq!(active["entries"][0]["rgb"], json!([0, 127, 0]));
    let other = call(
        &mut server,
        "lspc.palette",
        json!({"bank": 0, "start": 17, "count": 1}),
    )
    .unwrap();
    assert_eq!(
        other["entries"][0],
        json!({
            "index":17, "palette":1, "pen":1, "word":0xcf00, "dark":true,
            "rgb5":[31,0,0], "rgb":[95,0,0],
        })
    );
    assert_eq!(call(&mut server, "run.status", json!({})).unwrap(), before);
}

#[test]
fn lspc_rejects_invalid_pages_and_unrelated_sessions() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "ngcd", "cd");
    for (tool, args) in [
        ("lspc.inspect", json!({"line": 224})),
        ("lspc.sprites", json!({"start": 0})),
        ("lspc.sprites", json!({"start": 381, "count": 2})),
        ("lspc.sprites", json!({"count": 9})),
        ("lspc.fix", json!({"column": 39, "width": 2})),
        ("lspc.fix", json!({"row": 32})),
        ("lspc.fix", json!({"height": 0})),
        ("lspc.palette", json!({"bank": 2})),
        ("lspc.palette", json!({"start": 4095, "count": 2})),
        ("lspc.palette", json!({"count": 257})),
        ("lspc.palette", json!({"start": u64::MAX})),
    ] {
        assert!(call(&mut server, tool, args).is_err(), "{tool}");
    }
    let mut fake = super::open();
    for tool in ["lspc.inspect", "lspc.sprites", "lspc.fix", "lspc.palette"] {
        assert!(
            call(&mut fake, tool, json!({}))
                .unwrap_err()
                .contains("does not support")
        );
    }
}

#[test]
fn mcp_neogeo_m68k_trace_stepped_execution_and_registers() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "neogeo", "aes");
    open_neo_session(&mut server, "ngcd", "cd");

    let enabled = call(
        &mut server,
        "trace.enable",
        json!({"session": "aes", "cpu": "m68k", "length": 32, "registers": true}),
    )
    .unwrap();
    assert_eq!(enabled, json!({"enabled": true, "length": 32}));

    let stepped = call(
        &mut server,
        "run.step",
        json!({"session": "aes", "cpu": "m68k", "mode": "instruction", "count": 13}),
    )
    .unwrap();
    assert_eq!(stepped["completed"], true);

    let trace = call(
        &mut server,
        "trace.get",
        json!({"session": "aes", "cpu": "m68k", "limit": 32}),
    )
    .unwrap();
    let entries = trace["entries"].as_array().unwrap();
    // Each 68000 `StepUnit::Instruction` commits at `T + 1`, so the next
    // instruction has already opened at `T` (13 retired + 1 opened = 14 entries).
    assert_eq!(entries.len(), 14);
    assert_eq!(trace["lines"].as_array().unwrap().len(), 14);
    let pcs: Vec<u64> = entries.iter().map(|e| e["pc"].as_u64().unwrap()).collect();
    assert_eq!(
        pcs,
        [
            0xc0_0100, 0xc0_0106, 0xc0_010e, 0x120, 0x124, 0x12c, 0x12e, 0x134, 0x136, 0x138,
            0x13e, 0x134, 0x136, 0x138,
        ]
    );
    assert!(entries.windows(2).all(|pair| {
        pair[0]["seq"].as_u64().unwrap() < pair[1]["seq"].as_u64().unwrap()
            && pair[0]["masterClock"].as_u64().unwrap() < pair[1]["masterClock"].as_u64().unwrap()
    }));
    for entry in entries {
        assert_eq!(entry["cpu"], "m68k");
        assert_eq!(entry["masterClock"], entry["cycle"]);
        assert!(entry["text"].is_string());
        let regs = entry["registers"].as_object().unwrap();
        for key in [
            "d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5",
            "a6", "a7", "sr",
        ] {
            assert!(regs.contains_key(key), "missing register {key}");
        }
    }
    assert_eq!(entries[0]["context"]["store"], 1);
    assert_eq!(entries[3]["context"]["store"], 0x100);
    assert_eq!(entries[3]["context"]["logical_start"], "128");
    assert_eq!(entries[3]["context"]["physical_start"], "128");
    assert_eq!(entries[3]["context"]["slot"], "0");
    assert_ne!(entries[0]["context_id"], entries[3]["context_id"]);
    assert_eq!(entries[7]["registers"]["d0"], 0);
    assert_eq!(entries[7]["registers"]["a0"], 0x10_0000);
    assert_eq!(entries[7]["registers"]["a7"], 0x10_f300);
    assert_eq!(
        entries[7]["registers"]["sr"].as_u64().unwrap() & 0x2700,
        0x2700
    );
    assert_eq!(entries[8]["registers"]["d0"], 1);
    assert_eq!(entries[12]["registers"]["d0"], 2);

    // Neo Geo CD shares the same m68k trace + registers path over MCP.
    call(
        &mut server,
        "trace.enable",
        json!({"session": "cd", "cpu": "m68k", "length": 16, "registers": true}),
    )
    .unwrap();
    call(
        &mut server,
        "run.step",
        json!({"session": "cd", "cpu": "m68k", "mode": "instruction", "count": 5}),
    )
    .unwrap();
    let cd_trace = call(
        &mut server,
        "trace.get",
        json!({"session": "cd", "cpu": "m68k", "limit": 16}),
    )
    .unwrap();
    let cd_entries = cd_trace["entries"].as_array().unwrap();
    assert_eq!(cd_entries.len(), 6);
    assert_eq!(cd_entries[3]["pc"], 0xc0_010e);
    assert_eq!(cd_entries[3]["registers"]["d0"], 0);
    assert_eq!(cd_entries[4]["pc"], 0xc0_0110);
    assert_eq!(cd_entries[4]["registers"]["d0"], 1);
    assert_eq!(cd_entries[5]["pc"], 0xc0_0116);
    assert_eq!(cd_entries[5]["registers"]["d0"], 1);
}

#[test]
fn mcp_neogeo_m68k_trace_wrap_disable_and_deterministic_parity() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "neogeo", "traced");
    open_neo_session(&mut server, "neogeo", "plain");

    // 1. Ring-buffer wrap with registers: false on frame 1.
    call(
        &mut server,
        "trace.enable",
        json!({"session": "traced", "cpu": "m68k", "length": 8, "registers": false}),
    )
    .unwrap();
    let traced_first = call(
        &mut server,
        "run.step_frames",
        json!({"session": "traced", "frames": 1}),
    )
    .unwrap();
    let plain_first = call(
        &mut server,
        "run.step_frames",
        json!({"session": "plain", "frames": 1}),
    )
    .unwrap();
    assert_eq!(traced_first["digests"], plain_first["digests"]);

    let wrapped = call(
        &mut server,
        "trace.get",
        json!({"session": "traced", "cpu": "m68k", "limit": 8}),
    )
    .unwrap();
    let entries = wrapped["entries"].as_array().unwrap();
    assert_eq!(wrapped["returned"], 8);
    assert_eq!(wrapped["retained"], 8);
    let total = wrapped["total_recorded"].as_u64().unwrap();
    assert!(total > 8);
    assert_eq!(wrapped["dropped"], total - 8);
    assert!(entries.iter().all(|e| e["registers"] == Value::Null));
    assert!(entries.windows(2).all(|pair| {
        pair[0]["seq"].as_u64().unwrap() + 1 == pair[1]["seq"].as_u64().unwrap()
            && pair[0]["masterClock"].as_u64().unwrap() < pair[1]["masterClock"].as_u64().unwrap()
    }));

    // 2. Deterministic parity with registers: true on frame 2, then trace.disable.
    call(
        &mut server,
        "trace.enable",
        json!({"session": "traced", "cpu": "m68k", "length": 16, "registers": true}),
    )
    .unwrap();
    let traced_second = call(
        &mut server,
        "run.step_frames",
        json!({"session": "traced", "frames": 1}),
    )
    .unwrap();
    let plain_second = call(
        &mut server,
        "run.step_frames",
        json!({"session": "plain", "frames": 1}),
    )
    .unwrap();
    assert_eq!(traced_second["digests"], plain_second["digests"]);
    assert_eq!(
        traced_second["status"]["masterClock"],
        plain_second["status"]["masterClock"]
    );

    let with_regs = call(
        &mut server,
        "trace.get",
        json!({"session": "traced", "cpu": "m68k", "limit": 16}),
    )
    .unwrap();
    assert_eq!(with_regs["entries"].as_array().unwrap().len(), 16);
    assert!(
        with_regs["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["registers"].is_object())
    );

    call(&mut server, "trace.disable", json!({"session": "traced"})).unwrap();
    assert!(
        call(&mut server, "trace.get", json!({"session": "traced"}))
            .unwrap_err()
            .contains("trace.enable")
    );

    let regs_traced = call(
        &mut server,
        "cpu.registers",
        json!({"session": "traced", "cpu": "m68k"}),
    )
    .unwrap();
    let regs_plain = call(
        &mut server,
        "cpu.registers",
        json!({"session": "plain", "cpu": "m68k"}),
    )
    .unwrap();
    assert_eq!(
        (&regs_traced["d0"], &regs_traced["pc"]),
        (&regs_plain["d0"], &regs_plain["pc"])
    );
}

#[test]
fn lspc_hit_test_is_a_passive_native_snapshot_on_each_board() {
    let mut server = Server::new(Box::new(NeoOpener));
    for (system, name, source, store) in [
        ("neogeo", "aes", "s", "s"),
        ("mvs", "cabinet", "sfix", "sfix"),
        ("ngcd", "cd", "cd", "fix_ram"),
    ] {
        open_neo_session(&mut server, system, name);
        let args = json!({"session": name});
        let before = call(&mut server, "run.status", args.clone()).unwrap();
        let point = json!({"session":name, "x":319, "y":223});
        let hit = call(&mut server, "lspc.hit_test", point.clone()).unwrap();
        assert_eq!(hit["mode"], "snapshot");
        assert_eq!(hit["masterClock"], before["masterClock"]);
        assert_eq!(hit["logical_y"], 239);
        assert_eq!(hit["fix_source"], source);
        assert_eq!(hit["winner"], "backdrop");
        assert_eq!(hit["winner_index"], 0);
        let fix = &hit["candidates"][1];
        assert_eq!(fix["store"], store);
        assert_eq!(fix["cell"]["address"], 0x74fd);
        assert_eq!(
            fix["physical"],
            json!({"tile_base":0,"tile_bytes":32,"byte":15,"nibble":1})
        );
        assert_eq!(hit, call(&mut server, "lspc.hit_test", point).unwrap());
        assert_eq!(before, call(&mut server, "run.status", args).unwrap());
    }
}

#[test]
fn lspc_hit_test_follows_mvs_chain_and_transparent_sfix() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "mvs", "cabinet");
    call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    let before = call(&mut server, "run.status", json!({})).unwrap();
    let hit = call(
        &mut server,
        "lspc.hit_test",
        json!({"x":12,"y":0,"mode":"snapshot"}),
    )
    .unwrap();
    assert_eq!(hit["winner"], "sprite");
    assert_eq!(hit["winner_index"], 1);
    let s = &hit["candidates"][1];
    assert_eq!(s["strip"], 2);
    assert_eq!(
        s["controls"]["scb4"],
        json!({"address":0x8402,"word":0x1234})
    );
    assert_eq!(
        s["chain_from"]["scb2"],
        json!({"address":0x8001,"word":0x0fba})
    );
    assert_eq!(
        s["scb1"],
        json!({"addresses":[128,129],"words":[13,0x23ab]})
    );
    assert_eq!(s["l0"]["offset"], 0xba00);
    assert_eq!(s["programmed"], 0xa000d);
    let fetched = 0xa0008 | hit["counters"]["animation"].as_u64().unwrap();
    assert_eq!(s["fetched"], fetched);
    let base = (fetched & 1) * 128;
    assert_eq!(s["physical"]["tile_base"], base);
    assert_eq!(
        s["physical"]["planes"],
        json!([base + 60, base + 62, base + 61, base + 63])
    );
    assert_eq!(s["physical"]["bit"], 7);
    assert_eq!(
        s["color"],
        json!({"bank":1,"index":0x231,"palette":35,"pen":1,"word":0x8abc,"dark":true})
    );
    let fix = &hit["candidates"][2];
    assert_eq!(fix["store"], "sfix");
    assert_eq!(fix["transparent"], true);
    assert_eq!(before, call(&mut server, "run.status", json!({})).unwrap());
}

#[test]
fn lspc_hit_test_refuses_invalid_coordinates_modes_and_other_systems() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "ngcd", "cd");
    for args in [
        json!({"x":0}),
        json!({"y":0}),
        json!({"x":320,"y":0}),
        json!({"x":0,"y":224}),
        json!({"x":0,"y":u64::MAX}),
        json!({"x":0,"y":0,"mode":"future"}),
    ] {
        assert!(call(&mut server, "lspc.hit_test", args).is_err());
    }
    assert!(
        call(&mut super::open(), "lspc.hit_test", json!({"x":0,"y":0}))
            .unwrap_err()
            .contains("does not support")
    );
}

fn saved_state(server: &mut Server, name: &str) -> Vec<u8> {
    let handle = server.resolve_session(name).unwrap();
    server
        .session_mut(&handle)
        .unwrap()
        .machine
        .save_state()
        .unwrap()
}

// Report the first differing offset without dumping both states into the CI log.
fn assert_same_state(left: &[u8], right: &[u8]) {
    assert_eq!(left.len(), right.len());
    let mismatch = left.iter().zip(right).position(|(a, b)| a != b);
    assert_eq!(mismatch, None);
}

#[test]
fn ym2610_inspection_preserves_twin_state_and_digests_on_aes_mvs_and_cd() {
    for system in ["sound", "mvs", "ngcd"] {
        let mut server = Server::new(Box::new(NeoOpener));
        open_neo_session(&mut server, system, "observed");
        open_neo_session(&mut server, system, "plain");
        let args = json!({"session": "observed"});
        for _ in 0..2 {
            let view = call(&mut server, "ym2610.inspect", args.clone()).unwrap();
            assert_eq!(
                view,
                call(&mut server, "ym2610.inspect", args.clone()).unwrap()
            );
            assert_eq!(view["fm_channels"].as_array().unwrap().len(), 4);
            assert_eq!(
                view["fm_channels"][0]["operators"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            assert_eq!(view["ssg"]["channels"].as_array().unwrap().len(), 3);
            assert!(view["timer_a"]["running"].is_boolean());
            assert!(view["timer_b"]["counter"].is_number());
            assert_eq!(view["adpcm_a"]["voices"].as_array().unwrap().len(), 6);
            assert_eq!(view["has_adpcm_b"], system != "ngcd");
            assert_eq!(view["adpcm_b"].is_object(), system != "ngcd");
            if system == "ngcd" {
                assert_eq!(view.get("adpcm_b"), Some(&Value::Null));
            }
            let step = call(&mut server, "run.step_frames", args.clone()).unwrap();
            let plain = call(&mut server, "run.step_frames", json!({"session":"plain"})).unwrap();
            assert!(step["digests"]["aud1"].is_string());
            assert!(step["digests"]["vid2"].is_string());
            assert_eq!(step["digests"], plain["digests"]);
            assert_eq!(
                step["status"]["masterClock"],
                plain["status"]["masterClock"]
            );
            assert_same_state(
                &saved_state(&mut server, "observed"),
                &saved_state(&mut server, "plain"),
            );
        }
    }
}

fn m68k_position(server: &mut Server) -> (Value, Value) {
    let regs = call(server, "cpu.registers", json!({"cpu": "m68k"})).unwrap();
    (regs["pc"].clone(), regs["d0"].clone())
}

#[test]
fn ym2610_host_command_waits_for_a_step_and_release_resumes_the_guest() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "sound", "aes");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let guest = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    assert_eq!(guest["selected_bank"], 0);
    assert_eq!(guest["selected_reg"], 8);
    assert_eq!(guest["ssg"]["channels"][0]["volume"], 11);
    assert_eq!(guest["player"]["nmi_enabled"], true);
    assert_eq!(guest["player"]["command"], 0x31);
    assert_eq!(guest["player"]["reply"], 0xcd);
    assert_eq!(guest["player"]["recent_commands"], json!([]));

    call(&mut server, "ym2610.hold_68000", json!({"held":true})).unwrap();
    // Allow an in-flight bus cycle to settle before measuring the parked CPU.
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let parked = m68k_position(&mut server);
    let before = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    call(
        &mut server,
        "ym2610.send_command",
        json!({"command":"0x2a"}),
    )
    .unwrap();
    let posted = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    assert_eq!(posted["tick"], before["tick"]);
    assert_eq!(posted["player"]["hold_68000"], true);
    assert_eq!(posted["player"]["command"], 0x2a);
    assert_eq!(posted["player"]["reply"], 0xcd);
    assert_eq!(
        posted["player"]["recent_commands"],
        json!([{
            "source": "host", "command": 0x2a, "tick": before["tick"], "reply_before": 0xcd
        }])
    );
    assert_eq!(
        posted,
        call(&mut server, "ym2610.inspect", json!({})).unwrap()
    );
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let reply = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    assert_eq!(reply["player"]["reply"], 0xd4);
    assert_eq!(m68k_position(&mut server), parked);

    call(&mut server, "ym2610.hold_68000", json!({"held":false})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    assert_ne!(m68k_position(&mut server).1, parked.1);
}

#[test]
fn ym2610_reset_clears_the_sound_side_and_keeps_the_hold_and_history() {
    for system in ["sound", "ngcd"] {
        let mut server = Server::new(Box::new(NeoOpener));
        open_neo_session(&mut server, system, "test");
        call(&mut server, "run.step_frames", json!({})).unwrap();
        call(&mut server, "ym2610.hold_68000", json!({"held":true})).unwrap();
        call(&mut server, "ym2610.send_command", json!({"command":255})).unwrap();
        let before = call(&mut server, "ym2610.inspect", json!({})).unwrap();
        assert_eq!(before["player"]["command"], 255);
        let position = m68k_position(&mut server);
        call(&mut server, "ym2610.reset_sound", json!({})).unwrap();
        let reset = call(&mut server, "ym2610.inspect", json!({})).unwrap();
        assert_eq!(reset["tick"], before["tick"]);
        assert_eq!(m68k_position(&mut server), position);
        let player = &reset["player"];
        assert_eq!(player["hold_68000"], true);
        assert_eq!(player["command"], 0);
        assert_eq!(player["reply"], 0);
        assert_eq!(player["nmi_enabled"], false);
        assert_eq!(player["z80_released"], true);
        assert_eq!(
            player["recent_commands"],
            before["player"]["recent_commands"]
        );
        assert_eq!(reset["ssg"]["channels"][0]["volume"], 0);
    }
}

#[test]
fn ym2610_rejects_bad_commands_atomically_and_respects_the_probe_gate() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "sound", "aes");
    call(&mut server, "ym2610.send_command", json!({"command":0})).unwrap();
    let before = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    let state = saved_state(&mut server, "aes");
    for command in [
        json!(-1),
        json!(256),
        json!("0x100"),
        json!(1.5),
        Value::Null,
    ] {
        assert!(
            call(
                &mut server,
                "ym2610.send_command",
                json!({"command":command})
            )
            .is_err()
        );
    }
    assert!(call(&mut server, "ym2610.hold_68000", json!({})).is_err());
    assert_eq!(
        before,
        call(&mut server, "ym2610.inspect", json!({})).unwrap()
    );
    assert_same_state(&state, &saved_state(&mut server, "aes"));

    let mut claimed = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut claimed, "claimed", "verified");
    let mut other = super::open();
    for (tool, args) in [
        ("ym2610.inspect", json!({})),
        ("ym2610.send_command", json!({"command":77})),
        ("ym2610.hold_68000", json!({"held":true})),
        ("ym2610.reset_sound", json!({})),
    ] {
        assert!(
            call(&mut claimed, tool, args.clone())
                .unwrap_err()
                .contains("No debugger probe")
        );
        assert!(
            call(&mut other, tool, args)
                .unwrap_err()
                .contains("does not support")
        );
    }
}

fn vgm(server: &mut Server, action: &str) -> Value {
    call(server, "ym2610.vgm", json!({"action":action})).unwrap()
}

#[test]
fn ym2610_vgm_pages_preselected_writes_and_freezes_the_stopped_log() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "vgm", "aes");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let selected = call(&mut server, "ym2610.inspect", json!({})).unwrap();
    assert_eq!(selected["selected_reg"], 8);
    let start = vgm(&mut server, "start");
    assert_eq!(start["tick"], selected["tick"]);
    assert_eq!(start["duration_ticks"], 0);
    assert_eq!(start["recording"], true);
    call(&mut server, "ym2610.send_command", json!({"command":11})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();

    let before = call(&mut server, "run.status", json!({})).unwrap();
    let state = saved_state(&mut server, "aes");
    let status = vgm(&mut server, "status");
    assert_eq!(status["write_count"], 2);
    assert_eq!(status["dropped"], 0);
    assert_eq!(
        status["duration_ticks"],
        status["tick"].as_u64().unwrap() - start["tick"].as_u64().unwrap()
    );
    let first = call(
        &mut server,
        "ym2610.vgm",
        json!({"action":"writes","limit":1}),
    )
    .unwrap();
    assert_eq!(first["writes"].as_array().unwrap().len(), 1);
    assert_eq!(first["next_offset"], 1);
    let second = call(
        &mut server,
        "ym2610.vgm",
        json!({"action":"writes","offset":1}),
    )
    .unwrap();
    assert_eq!(second["writes"].as_array().unwrap().len(), 1);
    assert_eq!(second.get("next_offset"), Some(&Value::Null));
    let a = &first["writes"][0];
    let b = &second["writes"][0];
    assert_eq!(a, &json!({"tick":a["tick"],"bank":0,"reg":8,"value":11}));
    assert_eq!(b, &json!({"tick":b["tick"],"bank":1,"reg":1,"value":1}));
    assert!(a["tick"].as_u64().unwrap() < b["tick"].as_u64().unwrap());
    assert!(b["tick"].as_u64().unwrap() < status["duration_ticks"].as_u64().unwrap());
    assert_eq!(before, call(&mut server, "run.status", json!({})).unwrap());
    assert_same_state(&state, &saved_state(&mut server, "aes"));

    let stop = vgm(&mut server, "stop");
    assert_eq!(stop["recording"], false);
    assert_eq!(stop["duration_ticks"], status["duration_ticks"]);
    call(&mut server, "ym2610.send_command", json!({"command":2})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let stopped = vgm(&mut server, "stop");
    assert_eq!(stopped["duration_ticks"], stop["duration_ticks"]);
    assert_eq!(vgm(&mut server, "writes")["writes"], json!([a, b]));
    assert_eq!(vgm(&mut server, "start")["write_count"], 0);
    assert_eq!(vgm(&mut server, "clear")["available"], false);
    assert_eq!(vgm(&mut server, "writes")["writes"], json!([]));
}

#[test]
fn ym2610_vgm_load_discards_capture_on_aes_mvs_and_cd() {
    for system in ["sound", "mvs", "ngcd"] {
        let mut server = Server::new(Box::new(NeoOpener));
        open_neo_session(&mut server, system, "test");
        let idle = vgm(&mut server, "status");
        assert_eq!(idle["available"], false);
        assert_eq!(idle["has_adpcm_b"], system != "ngcd");
        call(&mut server, "state.save", json!({})).unwrap();
        let start = vgm(&mut server, "start");
        assert_eq!(start["available"], true);
        assert_eq!(start["chip_hz"], idle["chip_hz"]);
        call(&mut server, "run.step_frames", json!({})).unwrap();
        let live = vgm(&mut server, "writes");
        assert!(live["duration_ticks"].as_u64().unwrap() > 0);
        if system == "sound" {
            assert_eq!(live["write_count"], 1);
            vgm(&mut server, "stop");
        }
        call(&mut server, "state.load", json!({})).unwrap();
        assert_eq!(vgm(&mut server, "status"), idle);
        assert_eq!(vgm(&mut server, "writes")["writes"], json!([]));
    }
}

#[test]
fn ym2610_vgm_rejects_invalid_requests_before_mutation_and_obeys_admission() {
    let mut server = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut server, "sound", "aes");
    vgm(&mut server, "start");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let live = vgm(&mut server, "writes");
    for args in [
        json!({}),
        json!({"action":"export"}),
        json!({"action":"clear","offset":0}),
        json!({"action":"start","limit":1}),
        json!({"action":"writes","offset":-1}),
        json!({"action":"writes","limit":0}),
        json!({"action":"writes","limit":1025}),
    ] {
        assert!(call(&mut server, "ym2610.vgm", args).is_err());
    }
    assert_eq!(live, vgm(&mut server, "writes"));

    let mut claimed = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut claimed, "claimed", "verified");
    let mut other = super::open();
    for action in ["start", "status", "writes", "stop", "clear"] {
        let args = json!({"action":action});
        assert!(
            call(&mut claimed, "ym2610.vgm", args.clone())
                .unwrap_err()
                .contains("No debugger probe")
        );
        assert!(
            call(&mut other, "ym2610.vgm", args)
                .unwrap_err()
                .contains("does not support")
        );
    }
}

type ExportCalls = Rc<RefCell<Vec<(Ym2610VgmCapture, PathBuf)>>>;

/// A server whose exporter records its arguments and writes nothing.
fn exporting_server() -> (Server, ExportCalls) {
    let calls = ExportCalls::default();
    let seen = Rc::clone(&calls);
    let server = Server::new(Box::new(NeoOpener)).with_ym2610_vgm_exporter(Box::new(
        move |capture: &Ym2610VgmCapture, path: &Path| {
            seen.borrow_mut().push((capture.clone(), path.to_owned()));
            Ok(VgmExport {
                bytes: 321,
                samples: 735,
            })
        },
    ));
    (server, calls)
}

fn export(server: &mut Server, path: &Path) -> std::result::Result<Value, String> {
    call(
        server,
        "ym2610.vgm",
        json!({"action":"export","path":path.to_str().unwrap()}),
    )
}

#[test]
fn ym2610_vgm_export_hands_the_retained_log_to_the_host() {
    let (mut server, calls) = exporting_server();
    open_neo_session(&mut server, "vgm", "aes");
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let path = std::env::temp_dir().join(format!("top-mcp-{}.VGZ", std::process::id()));
    assert!(
        export(&mut server, &path)
            .unwrap_err()
            .contains("no YM2610 capture")
    );

    vgm(&mut server, "start");
    call(&mut server, "ym2610.send_command", json!({"command":11})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let stopped = vgm(&mut server, "stop");
    let state = saved_state(&mut server, "aes");
    let result = export(&mut server, &path).unwrap();
    assert_eq!(result["bytes"], 321);
    assert_eq!(result["samples"], 735);
    assert_eq!(result["truncated"], false);
    for key in [
        "board",
        "tick",
        "recording",
        "write_count",
        "duration_ticks",
        "tick_hz",
        "chip_hz",
    ] {
        assert_eq!(result[key], stopped[key], "{key}");
    }
    {
        let calls = calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0.writes.len(), 2);
        assert_eq!(calls[0].1, path);
    }
    assert_eq!(vgm(&mut server, "status"), stopped);
    assert_same_state(&state, &saved_state(&mut server, "aes"));
}

#[test]
fn ym2610_vgm_export_refuses_a_missing_encoder_bad_paths_and_claims() {
    let folder = std::env::temp_dir();
    let good = folder.join("top-mcp-refused.vgm");
    let mut plain = Server::new(Box::new(NeoOpener));
    open_neo_session(&mut plain, "sound", "aes");
    vgm(&mut plain, "start");
    assert!(
        export(&mut plain, &good)
            .unwrap_err()
            .contains("export is unavailable")
    );
    assert_eq!(vgm(&mut plain, "status")["recording"], true);

    let (mut server, calls) = exporting_server();
    open_neo_session(&mut server, "sound", "aes");
    vgm(&mut server, "start");
    let mut folder_name = folder.join("top-mcp-new.vgm").into_os_string();
    folder_name.push("/");
    for path in [
        PathBuf::new(),
        PathBuf::from(" "),
        folder.clone(),
        PathBuf::from(folder_name),
        folder.join("top-mcp-missing-folder").join("a.vgm"),
        folder.join("top-mcp-refused.wav"),
        folder.join("top-mcp-refused"),
    ] {
        assert!(export(&mut server, &path).is_err(), "{}", path.display());
    }
    let good_text = good.to_str().unwrap();
    for args in [
        json!({"action":"export"}),
        json!({"action":"export","path":good_text,"limit":1}),
        json!({"action":"clear","path":good_text}),
    ] {
        assert!(call(&mut server, "ym2610.vgm", args).is_err());
    }
    assert_eq!(vgm(&mut server, "status")["recording"], true);

    open_neo_session(&mut server, "claimed", "verified");
    assert!(
        export(&mut server, &good)
            .unwrap_err()
            .contains("No debugger probe")
    );
    assert!(calls.borrow().is_empty());
}

#[test]
fn mcp_cartridge_cdl_v2_freezes_the_same_cut_as_v1() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "neogeo"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(
        &mut server,
        "run.step",
        json!({"cpu":"m68k","mode":"instruction","count":13}),
    )
    .unwrap();
    let v1 = call(&mut server, "cdl.get", json!({"offset":0x120,"length":2})).unwrap();
    let summary = call(&mut server, "cdl.export", json!({})).unwrap();
    assert_eq!(v1["bytes"][0]["opcode"], true);
    let live = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    let graph = call(&mut server, "disasm.export", json!({"version":2})).unwrap();
    assert_eq!(live["schema"], "topemu.cdl/2");
    assert_eq!(graph["schema"], "topemu.disassembly/2");
    assert_eq!(live["snapshot"], graph["snapshot"]);
    assert_eq!(live["snapshot"]["producers"].as_array().unwrap().len(), 4);
    let ranges = live["ranges"].as_array().unwrap();
    for (producer, store, start, kind) in [
        (0, 1, "256", "opcode"),   // BIOS
        (0, 2, "4", "write"),      // work RAM
        (0, 256, "288", "opcode"), // cartridge P
        (1, 257, "0", "opcode"),   // M1
        (1, 257, "1", "operand"),
    ] {
        assert!(ranges.iter().any(|r| r["location"]["producer"] == producer
            && r["location"]["store"] == store
            && r["location"]["start"] == start
            && r["kind"] == kind));
    }
    assert!(graph["regions"].as_array().unwrap().iter().any(|r| {
        r["location"]["store"] == 256 && r["location"]["start"] == "288" && r["text"] == "46"
    }));
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    for tool in ["cdl.get", "cdl.export"] {
        assert_eq!(call(&mut server, tool, json!({"version":2})).unwrap(), live);
    }
    assert_eq!(
        call(&mut server, "disasm.export", json!({"version":2})).unwrap(),
        graph
    );
    assert_eq!(
        call(&mut server, "cdl.get", json!({"offset":0x120,"length":2})).unwrap(),
        v1
    );
    assert_eq!(call(&mut server, "cdl.export", json!({})).unwrap(), summary);
    for (producer, store) in [(2, 260), (3, 261)] {
        let empty = call(
            &mut server,
            "cdl.get",
            json!({"version":2,"filter":{"producer":producer,"store":store}}),
        )
        .unwrap();
        assert_eq!(empty["ranges"], json!([]));
    }
    call(&mut server, "cdl.clear", json!({})).unwrap();
    assert!(call(&mut server, "cdl.get", json!({"version":2})).is_err());
}

#[test]
fn mcp_cartridge_cdl_v2_pins_slot_and_protected_bank_at_the_effect() {
    for (chip, value, register, base) in [
        (ProtectionKind::SmaKof99, 0x4000, 0xfff0, 0x20_0000),
        (ProtectionKind::Pvc, 0x0234, 0xfff2, 0x12_3400),
    ] {
        let mut server = open_cart(two_slot(
            Some(chip),
            &[
                0x3039, 0x0020, 0x0010, // read before remap
                0x33fc, value, 0x002f, register, 0x3239, 0x0020,
                0x0010, // same logical address
            ],
        ));
        call(&mut server, "cdl.start", json!({})).unwrap();
        call(&mut server, "run.step_frames", json!({})).unwrap();
        call(&mut server, "cdl.stop", json!({})).unwrap();
        let data = call(
            &mut server,
            "cdl.export",
            json!({"version":2,"filter":{"producer":0,"store":272}}),
        )
        .unwrap();
        let reads = data["ranges"].as_array().unwrap();
        for offset in [0x10_0010, base + 0x10] {
            let start = offset.to_string();
            assert!(reads.iter().any(|r| r["kind"] == "read"
                && r["location"]["start"] == start
                && r["location"]["logical"]["index"] == "2097168"));
        }
        let sound = call(
            &mut server,
            "cdl.get",
            json!({"version":2,"filter":{"producer":1,"store":273}}),
        )
        .unwrap();
        assert!(
            sound["ranges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["location"]["start"] == "0" && r["kind"] == "opcode")
        );
        if chip == ProtectionKind::Pvc {
            let ram = call(
                &mut server,
                "cdl.get",
                json!({"version":2,"filter":{"store":275}}),
            )
            .unwrap();
            assert!(
                ram["ranges"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["location"]["start"] == "8178" && r["kind"] == "write")
            );
        }
    }
}

#[test]
fn cartridge_profile_and_events_expose_the_same_instruction_mapping() {
    let mut server = logs_server("neogeo");
    call(&mut server, "debug.events", json!({"action":"enable"})).unwrap();
    call(&mut server, "debug.profile", json!({"action":"enable"})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let events = call(&mut server, "debug.events", json!({"category":"lspc"})).unwrap();
    let write = &events["records"][0];
    assert_eq!(write["producer_pc"], 0x124);
    assert_eq!(write["producer_context"]["store"], 0x100);
    let profile = call(
        &mut server,
        "debug.profile",
        json!({"cpu":"m68k", "limit":64}),
    )
    .unwrap();
    assert_eq!(profile["address_qualification"], "per_row");
    let row = profile["m68k"]["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["pc"] == 0x124)
        .unwrap();
    assert_eq!(row["context"], write["producer_context"]);
    assert!(row["context_id"].is_number());
}

fn check_overlay(server: &mut Server, image: &Value, cpu: &str, address: u32, bytes: &str) {
    let generation = &image["generation"];
    let select = json!({"cpu":cpu,"segment":image["segment"],"generation":generation});
    let trace = call(server, "trace.get", select.clone()).unwrap();
    let entry = &trace["entries"][0];
    assert_eq!(entry["opcode"], bytes);
    assert_eq!(entry["context"]["ordinal"], *generation);
    assert_eq!(entry["context"]["segment"], image["segment"]);
    let mut args = select;
    args["address"] = address.into();
    let lines = call(server, "cpu.disassemble", args.clone()).unwrap();
    assert_eq!(lines["instructions"][0]["bytes"], bytes);
    args["segment"] = "0".into();
    assert!(call(server, "cpu.disassemble", args).is_err());
    let filter =
        json!({"version":2,"cpu":cpu,"filter":{"store":image["store"],"generation":generation}});
    let cdl = call(server, "cdl.get", filter.clone()).unwrap();
    assert_eq!(cdl, call(server, "cdl.export", filter.clone()).unwrap());
    assert!(
        cdl["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "opcode" && r["location"]["generation"] == *generation)
    );
    let graph = call(server, "disasm.export", filter).unwrap();
    let regions = graph["regions"].as_array().unwrap();
    for (index, byte) in bytes.as_bytes().chunks_exact(2).enumerate() {
        let start = (u64::from(address) + index as u64).to_string();
        assert!(
            regions.iter().any(|r| r["location"]["start"] == start
                && r["text"] == std::str::from_utf8(byte).unwrap())
        );
    }
    let profile = call(server, "debug.profile", json!({"cpu":cpu,"limit":64})).unwrap();
    assert!(
        profile[cpu]["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["pc"] == address && r["context"]["ordinal"] == *generation)
    );
}

fn overlays_at(history: &Value, pc: u32) -> Vec<&Value> {
    let start = pc.to_string();
    history["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["start"].as_str() == Some(start.as_str()))
        .collect()
}

#[test]
fn ngcd_overlay_label_belongs_only_to_the_bios_upload_after_cdl_stop() {
    let mut server = logs_server("ngcd-load");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":12})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let history = call(&mut server, "ngcd.overlays", json!({"store":5})).unwrap();
    let images = overlays_at(&history, 4);
    assert_eq!(images.len(), 2, "{history}");
    assert_eq!(images[0]["label"], "ICON.SPR");
    assert_eq!(images[0]["status"], "superseded");
    assert_eq!(images[0]["sha256"], images[1]["sha256"]);
    assert_eq!(images[1].get("label"), Some(&Value::Null));
    let report = call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
    let links = report["neogeo"]["asset_links"].as_array().unwrap();
    for image in images {
        let link = links
            .iter()
            .find(|link| link["store"] == 5 && link["generation"] == image["generation"])
            .unwrap();
        assert_eq!(link["request_label"], image["label"]);
    }
}

#[test]
fn ngcd_cpu_and_dma_replacements_keep_their_executed_bytes() {
    let mut server = logs_server("ngcd-overlays");
    assert!(call(&mut server, "ngcd.overlays", json!({})).is_err());
    assert_eq!(collectors(&mut server), [false; 5]);
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "trace.enable", json!({"length":1024})).unwrap();
    call(&mut server, "debug.profile", json!({"action":"enable"})).unwrap();
    call(
        &mut server,
        "run.step",
        json!({"cpu":"m68k","mode":"instruction","count":80}),
    )
    .unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let before = call(&mut server, "ngcd.state", json!({})).unwrap();
    for (store, cpu, pc, old, new, writer) in [
        (2, "m68k", 0x400, "7001", "7002", "dma_fill"),
        (8, "z80", 0, "3c", "3d", "cpu_write"),
    ] {
        let args = json!({"store":store,"limit":64});
        let history = call(&mut server, "ngcd.overlays", args.clone()).unwrap();
        assert_eq!(history, call(&mut server, "ngcd.overlays", args).unwrap());
        let images = overlays_at(&history, pc);
        assert_eq!(images.len(), 2, "{history}");
        assert_eq!(images[0]["status"], "superseded");
        assert_eq!(images[1]["status"], "active");
        assert_eq!(images[1]["origin"]["kind"], writer);
        assert_ne!(images[0]["sha256"], images[1]["sha256"]);
        check_overlay(&mut server, images[0], cpu, pc, old);
        check_overlay(&mut server, images[1], cpu, pc, new);
        let live = call(
            &mut server,
            "cpu.disassemble",
            json!({"cpu":cpu,"address":pc,"count":1}),
        )
        .unwrap();
        assert_eq!(live["instructions"][0]["bytes"], new);
    }
    assert_eq!(before, call(&mut server, "ngcd.state", json!({})).unwrap());
    for args in [json!({"limit":0}), json!({"limit":65}), json!({"store":3})] {
        assert!(call(&mut server, "ngcd.overlays", args).is_err());
    }
    assert!(call(&mut logs_server("mvs"), "ngcd.overlays", json!({})).is_err());
}

#[test]
fn ngcd_cdl_marks_the_dma_replacement_of_executed_program_ram() {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":20})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let history = call(&mut server, "ngcd.overlays", json!({"store":2,"limit":64})).unwrap();
    let images = overlays_at(&history, 0x400);
    assert_eq!(images.len(), 2, "{history}");
    let original = call(
        &mut server,
        "cdl.export",
        json!({"version":2,"filter":{"store":2,"generation":images[0]["generation"]}}),
    )
    .unwrap();
    let rows = original["ranges"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "opcode" && r["location"]["start"] == "1024")
    );
    assert!(rows.iter().all(|r| r["kind"] != "modified_code"));

    // The DMA-only export excludes the earlier CPU execution. Both lanes
    // were overwritten, even though the high byte kept the same value.
    let generation = &images[1]["generation"];
    let replacement = call(
        &mut server,
        "cdl.export",
        json!({"version":2,"filter":{"store":2,"generation":generation,"producer":2}}),
    )
    .unwrap();
    let rows = replacement["ranges"].as_array().unwrap();
    for start in ["1024", "1025"] {
        let write = rows
            .iter()
            .find(|r| r["kind"] == "write" && r["location"]["start"] == start)
            .unwrap();
        assert_eq!(write["location"]["generation"], *generation);
        assert_eq!(write["location"]["producer"], 2);
        assert!(
            rows.iter()
                .any(|r| r["kind"] == "modified_code" && r["location"] == write["location"]),
            "{replacement}"
        );
    }
}

#[test]
fn cd_generation_exports_survive_transfer_clear_and_deferred_sound_release() {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "ym2610.provenance", json!({"action":"start"})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"enable"}),
    )
    .unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":20})).unwrap();
    let query = json!({"store":2,"limit":64});
    let history = call(&mut server, "ngcd.overlays", query.clone()).unwrap();
    let image = overlays_at(&history, 0x400)[0];
    let filter = json!({"version":2,"filter":{"store":2,"generation":image["generation"]}});
    let export = |server: &mut Server| call(server, "cdl.export", filter.clone()).unwrap();
    let before = export(&mut server);
    assert!(
        before["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "opcode")
    );
    for action in ["clear", "enable"] {
        call(&mut server, "provenance.control", json!({"action":action})).unwrap();
        assert_eq!(export(&mut server), before);
    }
    let stopped = call(&mut server, "ngcd.overlays", query.clone()).unwrap();
    assert_eq!(stopped["records"], history["records"]);
    call(&mut server, "cdl.stop", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    call(
        &mut server,
        "provenance.control",
        json!({"action":"disable"}),
    )
    .unwrap();
    call(&mut server, "ym2610.provenance", json!({"action":"clear"})).unwrap();
    assert_eq!(call(&mut server, "ngcd.overlays", query).unwrap(), stopped);
    assert_eq!(export(&mut server), before);
}

#[test]
fn ngcd_stopped_history_pages_without_rearming_and_rejects_stale_selectors() {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":20})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let first = call(&mut server, "ngcd.overlays", json!({"store":2,"limit":1})).unwrap();
    assert_eq!(first["next"], 1);
    let next = call(
        &mut server,
        "ngcd.overlays",
        json!({"store":2,"limit":1,"from":first["next"]}),
    )
    .unwrap();
    let image = &first["records"][0];
    assert_ne!(image["generation"], next["records"][0]["generation"]);
    let selected = json!({"cpu":"m68k","address":1024,"segment":image["segment"],"generation":image["generation"]});
    let listing = call(&mut server, "cpu.disassemble", selected.clone()).unwrap();
    assert_eq!(listing["instructions"].as_array().unwrap().len(), 1);
    assert_eq!(listing["instructions"][0]["bytes"], "7001");
    let mut annotated = selected.clone();
    annotated["neo_annotations"] = true.into();
    let historical = call(&mut server, "cpu.disassemble", annotated).unwrap();
    assert_eq!(historical["instructions"][0]["bytes"], "7001");
    assert_eq!(historical["instructions"][0]["annotations"], json!([]));
    let live = call(
        &mut server,
        "cpu.disassemble",
        json!({"cpu":"m68k","address":1024,"count":1,"neo_annotations":true}),
    )
    .unwrap();
    assert_eq!(live["instructions"][0]["bytes"], "7002");
    assert_eq!(
        live["instructions"][0]["annotations"][0]["name"],
        "LiveProgram"
    );
    assert_eq!(collectors(&mut server), [false; 5]);
    assert!(
        call(
            &mut server,
            "cpu.disassemble",
            json!({"address":1024,"generation":image["generation"]})
        )
        .is_err()
    );
    call(&mut server, "cdl.start", json!({})).unwrap();
    assert!(call(&mut server, "cpu.disassemble", selected).is_err());
    assert!(
        call(
            &mut server,
            "cdl.get",
            json!({"version":2,"filter":{"store":2,"generation":image["generation"]}})
        )
        .is_err()
    );
}

#[test]
fn neo_pc_conditions_only_count_matching_instruction_starts() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "neogeo"));
    let bad = call(
        &mut server,
        "breakpoint.create",
        json!({
            "cpu": "m68k", "address": "0x134", "condition": "q1 && lspc.unknown"
        }),
    )
    .unwrap_err();
    assert!(bad.contains("character 6"), "{bad}");
    assert!(
        call(
            &mut server,
            "watchpoint.create",
            json!({
                "cpu": "m68k", "address": "0x100000", "access": "write", "condition": "cd.upload_area"
            })
        )
        .is_err()
    );
    let condition = "m68k.d0 == 2 && p_bank == 0 && q1 && z80.a == 0 && lspc.auto_anim_speed == 2";
    let main = call(
        &mut server,
        "breakpoint.create",
        json!({
            "cpu": "m68k", "address": "0x134", "condition": condition
        }),
    )
    .unwrap();
    let sound = call(&mut server, "breakpoint.create", json!({
        "cpu": "z80", "address": 2,
        "condition": "z80.a == 0 && z80.pc == 2 && z80_bank0 == 30 && z80_bank1 == 14 && z80_bank2 == 6 && z80_bank3 == 2"
    })).unwrap();
    for (point, pc) in [(&sound, 2), (&main, 0x134)] {
        let run = call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
        assert_eq!(run["breakpoint_hit"]["handle"], point["handle"]);
        assert_eq!(run["breakpoint_hit"]["pc"], pc);
        assert_eq!(run["breakpoint_hit"]["hit_count"], 1);
    }
    let list = call(&mut server, "breakpoint.list", json!({})).unwrap();
    let points = list["breakpoints"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["condition"], condition);
    assert_eq!(points[0]["hit_count"], 1);
    assert_eq!(points[0]["armed"], true);
}

#[test]
fn mvs_pc_condition_tracks_slot_and_p_window_at_the_bios_loop() {
    let mut server = open_cart(two_slot(
        Some(ProtectionKind::None),
        &[0x33fc, 1, 0x002f, 0xfff0],
    ));
    let point = call(&mut server, "breakpoint.create", json!({
        "cpu": "m68k", "address": "0xc00118",
        "condition": "slot == 1 && !q1 && p_bank == 1 && p_bank_base == $200000 && z80_bank0 == 27"
    })).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames": 1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["handle"], point["handle"]);
    assert_eq!(run["breakpoint_hit"]["pc"], 0xc0_0118);
    assert_eq!(session_view(&mut server).banks.p_bank, 1);
}

#[test]
fn neo_device_watches_filter_the_effect_and_count_only_true_hits() {
    for (board, address, value, condition) in [
        (
            "sound",
            0x10_0000,
            0x40,
            "value == $40 && m68k.d0 == value && q1 && sound_cmd == $31 && sound_reply == $cd && ym.reg0 == 8 && ym.reg == 8",
        ),
        (
            "mvs",
            0x40_0022,
            0x20f0,
            "pal_bank && lspc.vram_addr == $70a3 && lspc.vram_mod == 0 && slot == 0",
        ),
        (
            "ngcd",
            0x10_0000,
            3,
            "value == 3 && cd.upload_area == 0 && lspc.auto_anim_speed == 3 && !cd.dma_active",
        ),
        (
            "ngcd-dma",
            0xff_007e,
            0xffc5,
            "cd.dma_mode == value && cd.sprite_bank == 2 && cd.pcm_bank == 1 && cd.upload_area == 5",
        ),
    ] {
        let mut server = logs_server(board);
        let point = call(&mut server, "watchpoint.create", json!({
            "cpu":"m68k", "access":"write", "address":address,
            "condition":format!("address == {address} && width == 2 && lanes == 3 && ({condition})")
        })).unwrap();
        let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
        let hit = &run["breakpoint_hit"];
        assert_eq!(hit["handle"], point["handle"], "{board}: {run}");
        assert_eq!(hit["address"], address);
        assert_eq!(hit["value"], value);
        assert_eq!(hit["hit_count"], 1);
    }
}

#[test]
fn cd_pc_and_read_rules_reject_cartridge_names_and_use_live_devices() {
    let mut server = logs_server("ngcd-dma");
    let bad = call(
        &mut server,
        "breakpoint.create",
        json!({
            "cpu":"m68k", "address":"0xc00118", "condition":"1 || p_bank"
        }),
    )
    .unwrap_err();
    assert!(bad.contains("character 5"), "{bad}");
    let point = call(&mut server, "breakpoint.create", json!({
        "cpu":"m68k", "address":"0xc00118",
        "condition":"cd.upload_area == 5 && cd.sprite_bank == 2 && cd.pcm_bank == 1 && !cd.dma_active && m68k.pc == $c00118"
    })).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["handle"], point["handle"]);

    let mut server = logs_server("neogeo");
    let read = call(&mut server, "watchpoint.create", json!({
        "cpu":"m68k", "address":"0x100004", "access":"read", "value":0,
        "condition":"!q1 && address == $100004 && width == 2 && value == 0 && !lspc.auto_anim_speed"
    })).unwrap();
    let run = call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(run["breakpoint_hit"]["handle"], read["handle"]);
    assert_eq!(run["breakpoint_hit"]["value"], 0);
}

fn last_video_byte(server: &mut Server, memory: &str, address: u64) -> Value {
    call(
        server,
        "memory.last_writer",
        json!({"memory": memory, "address": address}),
    )
    .unwrap()
}

#[test]
fn cartridge_video_writers_follow_zone_modulo_bank_and_lanes() {
    for board in [NeoBoard::Aes, NeoBoard::Mvs] {
        let mut server = open_cart(synthetic_cartridge_session(board, "writers"));
        assert!(call(&mut server, "lspc.writes", json!({})).is_err());
        call(&mut server, "memory.track_writers", json!({})).unwrap();
        call(&mut server, "run.step_frames", json!({})).unwrap();
        let before = saved_state(&mut server, "cart");
        let page = call(
            &mut server,
            "lspc.writes",
            json!({"region":"vram","limit":2}),
        )
        .unwrap();
        assert_eq!(page["matched"], 4);
        assert_eq!(page["next_offset"], 2);
        let write = &page["writes"][0];
        assert_eq!(write["index"], 0x7ffe);
        assert_eq!(write["producer_pc"], 0x130);
        assert_eq!(write["producer_context"]["store"], 0x100);
        assert_eq!(page["writes"][1]["index"], 1);
        assert_eq!(page["writes"][1]["value"], 0x4242);
        let last = last_video_byte(&mut server, "LSPC VRAM", 0xfffd);
        assert_eq!(last["value"], 0xcd);
        assert_eq!(last["pc"], write["producer_pc"]);
        assert_eq!(last["producer_context"], write["producer_context"]);
        assert_eq!(last["bus_time"], write["bus_time"]);
        assert_eq!(last["covered_through"], page["cut"]);
        let next = call(
            &mut server,
            "lspc.writes",
            json!({"region":"vram","offset":2}),
        )
        .unwrap();
        assert_eq!(next["writes"][0]["index"], 0x87fc);
        assert_eq!(next["writes"][1]["index"], 0x87ff);
        assert!(next["next_offset"].is_null());
        assert_eq!(
            last_video_byte(&mut server, "LSPC VRAM", 0x1_0fff)["value"],
            0x78
        );
        let pens = call(
            &mut server,
            "lspc.writes",
            json!({"bank":0,"start":17,"count":1}),
        )
        .unwrap();
        assert_eq!(pens["matched"], 2);
        assert_eq!(pens["writes"][1]["lanes"], 1);
        let high = last_video_byte(&mut server, "Palette RAM", 0x22);
        let low = last_video_byte(&mut server, "Palette RAM", 0x23);
        assert_eq!(high["value"], 0x11);
        assert_eq!(low["value"], 0x33);
        assert_ne!(high["pc"], low["pc"]);
        let bank = last_video_byte(&mut server, "Palette RAM", 0x2022);
        assert_eq!(bank["lanes"], 2);
        assert_eq!(bank["value"], 0x55);
        assert_eq!(
            last_video_byte(&mut server, "Palette RAM", 0x2023)["known"],
            false
        );
        assert_same_state(&saved_state(&mut server, "cart"), &before);
        call(
            &mut server,
            "memory.track_writers",
            json!({"enabled":false}),
        )
        .unwrap();
        assert!(call(&mut server, "lspc.writes", json!({})).is_err());
    }
}

#[test]
fn cd_video_writers_expose_the_start_opcode_and_dma_origin() {
    let mut server = logs_server("ngcd-writers");
    call(&mut server, "memory.track_writers", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let page = call(&mut server, "lspc.writes", json!({"region":"palette"})).unwrap();
    assert_eq!(page["matched"], 2);
    assert_eq!(page["writes"][0]["value"], 0x3535);
    assert_eq!(page["writes"][0]["lanes"], 3);
    let dma = &page["writes"][1];
    assert_eq!(dma["writer"], "cd_dma");
    assert_eq!(dma["bank"], 1);
    assert_eq!(dma["index"], 1);
    assert_eq!(dma["value"], 0xabcd);
    assert_eq!(dma["producer_pc"], 0xc0_0148);
    assert_eq!(dma["producer_context"]["store"], 3);
    assert_eq!(dma["producer_context"]["physical_start"], "328");
    let last = last_video_byte(&mut server, "Palette RAM", 0x2003);
    assert_eq!(last["origin"], "dma");
    assert_eq!(last["source"], "CD DMA");
    assert_eq!(last["dma_beat"], 0);
    assert_eq!(last["producer_context"], dma["producer_context"]);
    assert_eq!(last["value"], 0xcd);
    let cpu = last_video_byte(&mut server, "LSPC VRAM", 0x1_0a02);
    assert_eq!(cpu["origin"], "instruction");
    assert_eq!(cpu["producer_pc"], 0xc0_0108);
    assert_eq!(cpu["producer_context"]["store"], 3);
    for args in [
        json!({"region":"other"}),
        json!({"region":"vram","bank":0}),
        json!({"bank":2}),
        json!({"region":"palette","start":4095,"count":2}),
        json!({"start":0x8800}),
        json!({"count":0}),
        json!({"limit":257}),
        json!({"limit":0}),
    ] {
        assert!(call(&mut server, "lspc.writes", args).is_err());
    }
}

#[test]
fn neo_annotations_are_additive_and_disambiguate_port_io() {
    let mut server = logs_server("sound");
    let plain = call(
        &mut server,
        "cpu.disassemble",
        json!({"cpu":"z80","address":5,"count":1}),
    )
    .unwrap();
    let annotated = call(
        &mut server,
        "cpu.disassemble",
        json!({"cpu":"z80","address":5,"count":1,"neo_annotations":true}),
    )
    .unwrap();
    let row = &annotated["instructions"][0];
    assert!(plain["instructions"][0].get("annotations").is_none());
    assert_eq!(row["text"], plain["instructions"][0]["text"]);
    assert_eq!(
        row["annotations"],
        json!([{"site":"port","address":4,"name":"YM2610_A0","origin":"builtin"}])
    );
    for args in [
        json!({"cpu":"z80","a6":0}),
        json!({"neo_annotations":false,"a5":0}),
        json!({"a5":"0x100000000"}),
    ] {
        assert!(call(&mut server, "cpu.disassemble", args).is_err());
    }
    for args in [
        json!({"version":2,"neo_annotations":true}),
        json!({"format":"json","A6":0}),
    ] {
        assert!(
            call(&mut server, "disasm.export", args)
                .unwrap_err()
                .contains("format asm")
        );
    }
}

#[test]
fn neo_annotations_use_exact_symbols_and_caller_bases_even_after_stop() {
    let mut core = two_slot(
        Some(ProtectionKind::Pvc),
        &[
            0x302d, 6, // MOVE.W (6,A5),D0
            0x3239, 0x00c0, 0x045c, // MOVE.W $C0045C.L,D1
        ],
    );
    core.symbols()
        .add_map("test.map", "m68k 3c0006 Mode\nm68k c0045a Before")
        .unwrap();
    let mut server = open_cart(core);
    let list = json!({"address":"$C00110","count":2,"neo_annotations":true});
    let direct = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
    assert_eq!(direct["instructions"][0]["annotations"], json!([]));
    assert_eq!(
        direct["instructions"][1]["annotations"][0]["name"],
        "BIOSF_READ_CALENDAR"
    );
    let mut with_base = list;
    with_base["A5"] = "$3C0000".into();
    let annotated = call(&mut server, "cpu.disassemble", with_base).unwrap();
    assert_eq!(
        annotated["instructions"][0]["annotations"],
        json!([{
            "site":"memory","address":0x3c_0006,"name":"Mode","origin":"user",
            "base":"A5","resolution":"inferred"
        }])
    );

    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"format":"asm","a5":"$3c0000"});
    let live = call(&mut server, "disasm.export", args.clone()).unwrap();
    let text = live["listing"].as_str().unwrap();
    assert!(text.contains("inferred A5 $3C0006 user Mode"));
    assert!(text.contains("$C0045C builtin BIOSF_READ_CALENDAR"));
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let plain = call(&mut server, "disasm.export", json!({"format":"asm"})).unwrap();
    assert!(!plain["listing"].as_str().unwrap().contains("inferred"));
    let other = call(
        &mut server,
        "disasm.export",
        json!({"format":"asm","a5":"$10fd90"}),
    )
    .unwrap();
    assert!(
        other["listing"]
            .as_str()
            .unwrap()
            .contains("inferred A5 $10FD96 builtin BIOS_P1CURRENT")
    );
    assert_eq!(live, call(&mut server, "disasm.export", args).unwrap());
}

#[test]
fn cd_names_do_not_leak_into_cartridge_listings() {
    for system in ["ngcd", "neogeo", "mvs"] {
        let mut server = logs_server(system);
        let listing = call(
            &mut server,
            "cpu.disassemble",
            json!({
                "address":"$C00552", "count":1, "neo_annotations":true
            }),
        )
        .unwrap();
        let names = &listing["instructions"][0]["annotations"];
        if system == "ngcd" {
            assert_eq!(names[0]["name"], "BIOSF_LOADFILE");
        } else {
            assert_eq!(names, &json!([]));
        }
    }
}

#[test]
fn stopped_cd_listing_uses_captured_z80_bytes_after_a_ram_edit() {
    let mut server = logs_server("ngcd-logs");
    // Run IN and OUT once, then loop at $0004 (JR -2). A frame can end
    // mid-instruction, when the Z80's already sampled bytes are not editable.
    let setup = call(
        &mut server,
        "memory.write",
        json!({"memory":"Z80 RAM","address":5,"bytes":[0xfe]}),
    )
    .unwrap();
    assert_eq!(setup["verified"], true);
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let options = json!({"format":"asm", "neo_annotations":true});
    let live = call(&mut server, "disasm.export", options.clone()).unwrap();
    let listing = live["listing"].as_str().unwrap();
    assert!(listing.contains("port $00 builtin SOUND_COMMAND"));
    assert!(listing.contains("port $0C builtin SOUND_REPLY"));
    assert!(listing.contains("$FF0183 builtin NGCD_SOUND_RESET"));
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let edit = call(
        &mut server,
        "memory.write",
        json!({"memory":"Z80 RAM","address":0,"bytes":[0,0,0,0]}),
    )
    .unwrap();
    assert_eq!(edit["verified"], true);
    let current = call(
        &mut server,
        "cpu.disassemble",
        json!({"cpu":"z80","address":0,"count":1}),
    )
    .unwrap();
    assert_eq!(current["instructions"][0]["mnemonic"], "NOP");
    assert_eq!(call(&mut server, "disasm.export", options).unwrap(), live);
}

fn observed_targets<'a>(
    page: &'a Value,
    kind: &str,
    store: u16,
    offset: u64,
) -> Vec<(&'a Value, &'a Value)> {
    let regions = page["regions"].as_array().unwrap();
    let location = |endpoint: &Value| {
        let row = regions
            .iter()
            .find(|r| r["id"] == endpoint["region"])
            .unwrap();
        assert_eq!(row["evidence"], "observed");
        let loc = &row["location"];
        assert_eq!(loc["generation"], endpoint["generation"]);
        assert!(loc["logical"]["mapping_revision"].is_string());
        loc
    };
    let start = offset.to_string();
    page["xrefs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["kind"] == kind && x["evidence"] == "observed")
        .map(|x| {
            assert_eq!(x["hits"], "1");
            (location(&x["from"]), location(&x["to"]))
        })
        .filter(|(from, _)| from["store"] == store && from["start"] == start)
        .collect()
}

fn frozen_transfers(server: &mut Server) -> [Value; 2] {
    call(server, "disasm.start", json!({"edges":true})).unwrap();
    call(server, "run.step_frames", json!({"frames":1})).unwrap();
    let args = json!({"version":2,"filter":{"evidence":"observed"},"limit":1024});
    let live = call(server, "disasm.export", args.clone()).unwrap();
    assert_eq!(live["analysis_revision"], "0");
    call(server, "disasm.stop", json!({})).unwrap();
    call(server, "run.step_frames", json!({"frames":1})).unwrap();
    assert_eq!(call(server, "disasm.export", args.clone()).unwrap(), live);
    let status = call(
        server,
        "disasm.analyze",
        json!({"version":2,"max_instructions":2}),
    )
    .unwrap();
    assert_eq!(
        status["stats"]["observed_xrefs"],
        live["xrefs"].as_array().unwrap().len()
    );
    let analyzed = call(server, "disasm.export", args).unwrap();
    assert_eq!(analyzed["analysis_revision"], "1");
    assert_eq!(live["snapshot"], analyzed["snapshot"]);
    [live, analyzed]
}

#[test]
fn neo_v2_keeps_indirect_calls_vectors_index_jumps_and_returns() {
    for page in frozen_transfers(&mut logs_server("neo-edges")) {
        for (kind, store, from, to) in [
            ("call", 0x100, 0x126, 0x140),
            ("return", 0x100, 0x140, 0x128),
            ("call", 0x100, 0x128, 0x150),
            ("return", 0x100, 0x150, 0x12a),
            ("branch", 0x101, 7, 0x10),
            ("branch", 0x101, 0x14, 0x20),
            ("call", 0x101, 0x20, 0x38),
            ("return", 0x101, 0x38, 0x21),
        ] {
            let links = observed_targets(&page, kind, store, from);
            assert_eq!(links.len(), 1, "{kind} at {from:x}: {page}");
            assert_eq!(links[0].1["store"], store);
            assert_eq!(links[0].1["start"], to.to_string());
        }
    }
}

#[test]
fn ngcd_v2_joins_both_ends_to_their_own_installations() {
    let mut server = logs_server("ngcd-edges");
    let pages = frozen_transfers(&mut server);
    for (store, source, targets) in [(2, 0x400, [0x410, 0x420]), (8, 3, [0x10, 0x20])] {
        let history = call(
            &mut server,
            "ngcd.overlays",
            json!({"store":store,"limit":64}),
        )
        .unwrap();
        let images = overlays_at(&history, source);
        assert_eq!(images.len(), 2);
        assert_ne!(images[0]["generation"], images[1]["generation"]);
        for page in &pages {
            let links = observed_targets(page, "branch", store, u64::from(source));
            assert_eq!(links.len(), 2, "{page}");
            for (image, target) in images.iter().zip(targets) {
                let (_, to) = links
                    .iter()
                    .find(|(from, _)| from["generation"] == image["generation"])
                    .unwrap();
                assert_eq!(to["store"], store);
                assert_eq!(to["start"], target.to_string());
                assert_eq!(
                    to["generation"],
                    overlays_at(&history, target)[0]["generation"]
                );
            }
        }
    }
}

fn load_names(server: &mut Server, cpu: &str, scope: &str, input: &str) {
    call(
        server,
        "symbols.load",
        json!({"cpu":cpu, "scope":scope, "format":"map", "input":input}),
    )
    .unwrap();
}

fn instruction(server: &mut Server, cpu: &str, address: &str) -> Value {
    call(
        server,
        "cpu.disassemble",
        json!({"cpu":cpu, "address":address, "count":1}),
    )
    .unwrap()["instructions"][0]
        .clone()
}

#[test]
fn qualified_p_rom_follows_the_fetch_on_both_cartridge_boards() {
    for board in [NeoBoard::Aes, NeoBoard::Mvs] {
        let mut server = open_cart(synthetic_cartridge_session(board, "symbols"));
        call(&mut server, "trace.enable", json!({"length":512})).unwrap();
        call(&mut server, "cdl.start", json!({})).unwrap();
        load_names(
            &mut server,
            "m68k",
            "0:200000",
            "P:100000 First\n0:200002 Return",
        );
        assert_eq!(
            instruction(&mut server, "m68k", "P:100000")["label"],
            "First"
        );
        assert_eq!(
            instruction(&mut server, "m68k", "0:200002")["label"],
            "Return"
        );
        let old = json!({"cpu":"m68k","scope":"0:200000"});
        let exported = call(&mut server, "symbols.export", old.clone()).unwrap();
        call(&mut server, "run.step", json!({"cpu":"m68k","count":40})).unwrap();
        assert!(instruction(&mut server, "m68k", "$200000")["label"].is_null());
        assert!(call(&mut server, "symbols.export", old).is_err());
        assert!(
            call(
                &mut server,
                "symbols.load",
                json!({"cpu":"m68k","scope":"1:200000",
            "format":"json","input":exported["document"]})
            )
            .is_err()
        );
        load_names(&mut server, "m68k", "P:200000", "1:200000 Second");
        for address in ["1:200000", "P:200000", "$200000"] {
            let row = instruction(&mut server, "m68k", address);
            assert_eq!(row["label"], "Second");
            assert_eq!(row["bytes"], "7002");
        }
        let trace = call(&mut server, "trace.get", json!({"cpu":"m68k","limit":512})).unwrap();
        let calls: Vec<_> = trace["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["pc"] == 0x20_0000)
            .collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["label"], "First");
        assert_eq!(calls[1]["label"], "Second");
        let args = json!({"format":"asm"});
        let live = call(&mut server, "disasm.export", args.clone()).unwrap();
        let text = live["listing"].as_str().unwrap();
        assert!(text.contains("PC $200000 user First"));
        assert!(text.contains("PC $200000 user Second"));
        call(&mut server, "cdl.stop", json!({})).unwrap();
        assert_eq!(live, call(&mut server, "disasm.export", args).unwrap());
    }
}

#[test]
fn zmc_port_order_and_window_sizes_select_distinct_m1_symbols() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "symbols"));
    call(&mut server, "trace.enable", json!({"length":1024})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    let cases = [
        ("1E:F000", "20:F000", "M1:10000"),
        ("E:E000", "12:E000", "M1:12000"),
        ("6:C000", "A:C000", "M1:14000"),
        ("2:8000", "6:8000", "M1:18000"),
    ];
    for (old, _, _) in cases {
        load_names(&mut server, "z80", old, &format!("{old} Boot"));
        assert_eq!(instruction(&mut server, "z80", old)["label"], "Boot");
    }
    call(&mut server, "run.step", json!({"cpu":"m68k","count":100})).unwrap();
    for (old, bank, physical) in cases {
        assert!(
            call(
                &mut server,
                "cpu.disassemble",
                json!({"cpu":"z80","address":old})
            )
            .is_err()
        );
        assert!(instruction(&mut server, "z80", bank)["label"].is_null());
        load_names(&mut server, "z80", bank, &format!("{physical} Driver"));
        assert_eq!(instruction(&mut server, "z80", physical)["label"], "Driver");
    }
    let trace = call(&mut server, "trace.get", json!({"cpu":"z80","limit":1024})).unwrap();
    assert!(
        trace["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["pc"] == 0x8000 && row["label"] == "Driver")
    );
    let asm = call(&mut server, "disasm.export", json!({"format":"asm"})).unwrap();
    assert!(
        asm["listing"]
            .as_str()
            .unwrap()
            .contains("PC $8000 user Driver")
    );
}

#[test]
fn mirrored_m1_bytes_do_not_carry_a_name_across_selectors() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "mirror"));
    call(&mut server, "trace.enable", json!({"length":512})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    load_names(&mut server, "z80", "2:8000", "M1:8000 BeforeSwitch");
    call(&mut server, "run.step", json!({"cpu":"m68k","count":40})).unwrap();
    assert!(instruction(&mut server, "z80", "6:8000")["label"].is_null());
    let scope = json!({"cpu":"z80","scope":"6:8000"});
    assert!(call(&mut server, "symbols.export", scope).is_err());
    let trace = call(&mut server, "trace.get", json!({"cpu":"z80","limit":512})).unwrap();
    let entries = trace["entries"].as_array().unwrap();
    assert!(entries.iter().any(|row| row["pc"] == 0x8000));
    assert!(entries.iter().all(|row| row["label"] != "BeforeSwitch"));
    let asm = call(&mut server, "disasm.export", json!({"format":"asm"})).unwrap();
    assert!(!asm["listing"].as_str().unwrap().contains("BeforeSwitch"));
    load_names(&mut server, "z80", "6:8000", "M1:8000 AfterSwitch");
    let asm = call(&mut server, "disasm.export", json!({"format":"asm"})).unwrap();
    assert!(
        asm["listing"]
            .as_str()
            .unwrap()
            .contains("PC $8000 user AfterSwitch")
    );
}

#[test]
fn neo_symbol_rejections_leave_the_original_window_intact() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "symbols"));
    load_names(
        &mut server,
        "m68k",
        "0:200000",
        "0:200000 Start\n0:200002 Same\n0:200004 Same",
    );
    for bad in [
        "P:FFFFF",
        "P:200000",
        "1:200000",
        "0:300000",
        "0:1FFFFF",
        "M1:0",
        "PRG:200000",
        "0:",
        "-0:200000",
        "P:100000:0",
        "P:10000000000000000",
    ] {
        let load = json!({"cpu":"m68k","scope":"0:200000","format":"map",
            "input":format!("0:200000 Replacement\n{bad} Bad")});
        assert!(call(&mut server, "symbols.load", load).is_err(), "{bad}");
    }
    let mut list = json!({"cpu":"m68k","scope":"0:200000","address":"sym:Same","count":1});
    assert!(call(&mut server, "cpu.disassemble", list.clone()).is_err());
    list["address"] = "sym:Start".into();
    assert_eq!(
        call(&mut server, "cpu.disassemble", list).unwrap()["instructions"][0]["label"],
        "Start"
    );
    let mut mirror = logs_server("neogeo");
    assert!(
        call(
            &mut mirror,
            "cpu.disassemble",
            json!({"cpu":"m68k","address":"P:120"})
        )
        .is_err()
    );
    for address in ["0:7FFF", "0:F800", "80:F000", "P:0", "M1:40000"] {
        assert!(
            call(
                &mut server,
                "cpu.disassemble",
                json!({"cpu":"z80","address":address})
            )
            .is_err()
        );
    }
}

fn round_trip_names(server: &mut Server, args: &Value) {
    let exported = call(server, "symbols.export", args.clone()).unwrap();
    let mut reload = args.clone();
    reload["format"] = "json".into();
    reload["input"] = exported["document"].clone();
    call(server, "symbols.load", reload).unwrap();
    assert_eq!(
        call(server, "symbols.export", args.clone()).unwrap(),
        exported
    );
}

#[test]
fn mvs_slot_change_rejects_the_previous_fixed_p_scope() {
    let mut server = open_cart(two_slot(Some(ProtectionKind::None), &[]));
    let args = json!({"cpu":"m68k", "scope":{
        "producer":0, "store":256, "logical_start":128, "physical_start":128,
        "physical_end":0x10_0000, "segment":"1", "ordinal":"1"
    }});
    let mut load = args.clone();
    load["format"] = "map".into();
    load["input"] = "P:120 SlotZero".into();
    call(&mut server, "symbols.load", load).unwrap();
    round_trip_names(&mut server, &args);
    assert_eq!(
        instruction(&mut server, "m68k", "$120")["label"],
        "SlotZero"
    );
    call(&mut server, "run.step", json!({"cpu":"m68k","count":4})).unwrap();
    assert!(instruction(&mut server, "m68k", "$120")["label"].is_null());
    assert!(call(&mut server, "symbols.export", args).is_err());
    load_names(&mut server, "m68k", "P:120", "P:120 SlotOne");
    assert_eq!(instruction(&mut server, "m68k", "$120")["label"], "SlotOne");
}

#[test]
fn cd_symbol_imports_follow_retained_cpu_and_dma_installations() {
    let mut server = logs_server("ngcd-overlays");
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "trace.enable", json!({"length":1024})).unwrap();
    call(&mut server, "run.step", json!({"cpu":"m68k","count":80})).unwrap();
    for (cpu, store, pc, spec) in [("m68k", 2, 0x400, "PRG:400"), ("z80", 8, 0, "Z80RAM:0")] {
        let history = call(
            &mut server,
            "ngcd.overlays",
            json!({"store":store,"limit":64}),
        )
        .unwrap();
        let images = overlays_at(&history, pc);
        assert_eq!(images.len(), 2);
        for (index, name) in [(1, "Replacement"), (0, "Original")] {
            let image = images[index];
            let select =
                json!({"cpu":cpu,"segment":image["segment"],"generation":image["generation"]});
            let mut list = select.clone();
            list["address"] = spec.into();
            list["count"] = 1.into();
            let before = call(&mut server, "cpu.disassemble", list.clone()).unwrap();
            assert!(before["instructions"][0]["label"].is_null());
            let mut export = select.clone();
            export["scope"] = spec.into();
            let mut load = export.clone();
            load["format"] = "map".into();
            load["input"] = format!("{spec} {name}").into();
            call(&mut server, "symbols.load", load.clone()).unwrap();
            round_trip_names(&mut server, &export);
            load["input"] = "P:0 Wrong".into();
            assert!(call(&mut server, "symbols.load", load).is_err());
            list["address"] = format!("sym:{name}").into();
            let rows = call(&mut server, "cpu.disassemble", list).unwrap();
            assert_eq!(rows["instructions"][0]["label"], name);
            let trace = call(&mut server, "trace.get", select).unwrap();
            assert_eq!(trace["entries"][0]["label"], name);
            assert_eq!(instruction(&mut server, cpu, spec)["label"], "Replacement");
            let asm = call(&mut server, "disasm.export", json!({"format":"asm"})).unwrap();
            let generation = image["generation"].as_str().unwrap();
            let expected = format!("store {store} generation {generation} PC ${pc:X} user {name}");
            assert!(asm["listing"].as_str().unwrap().contains(&expected));
            let graph = call(
                &mut server,
                "disasm.export",
                json!({"version":2,
                "filter":{"store":store,"generation":image["generation"]}}),
            )
            .unwrap();
            assert!(
                graph["regions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["label"] == name)
            );
        }
    }
    let invalid =
        json!({"cpu":"m68k","scope":"PRG:400","format":"map","input":"PRG:400 Unqualified"});
    assert!(call(&mut server, "symbols.load", invalid).is_err());
}

#[test]
fn observed_cd_branches_keep_generation_labels_after_analysis() {
    let mut server = logs_server("ngcd-edges");
    call(&mut server, "disasm.start", json!({"edges":true})).unwrap();
    call(&mut server, "run.step_frames", json!({"frames":1})).unwrap();
    let history = call(&mut server, "ngcd.overlays", json!({"store":2,"limit":64})).unwrap();
    let images = overlays_at(&history, 0x400);
    assert_eq!(images.len(), 2);
    let names = ["OriginalJump", "ReplacementJump"];
    for (image, name) in images.iter().zip(names) {
        call(
            &mut server,
            "symbols.load",
            json!({
                "cpu":"m68k", "scope":"PRG:400", "format":"map",
                "segment":image["segment"], "generation":image["generation"],
                "input":format!("PRG:400 {name}")
            }),
        )
        .unwrap();
    }
    call(&mut server, "disasm.stop", json!({})).unwrap();
    for revision in ["0", "1"] {
        if revision == "1" {
            call(
                &mut server,
                "disasm.analyze",
                json!({"version":2,"max_instructions":2}),
            )
            .unwrap();
        }
        let page = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"filter":{"evidence":"observed"},"limit":1024}),
        )
        .unwrap();
        assert_eq!(page["analysis_revision"], revision);
        let links = observed_targets(&page, "branch", 2, 0x400);
        assert_eq!(links.len(), 2);
        for (image, name) in images.iter().zip(names) {
            let (origin, _) = links
                .iter()
                .find(|(from, _)| from["generation"] == image["generation"])
                .unwrap();
            let regions = page["regions"].as_array().unwrap();
            assert!(
                regions
                    .iter()
                    .any(|r| r["location"] == **origin && r["label"] == name)
            );
        }
    }
}

fn neo_report(server: &mut Server) -> Value {
    call(server, "disasm.start", json!({"edges":true})).unwrap();
    call(server, "run.step_frames", json!({"frames":1})).unwrap();
    call(server, "disasm.stop", json!({})).unwrap();
    let run = |server: &mut Server| {
        call(server, "disasm.analyze", json!({"version":2})).unwrap()["neogeo"].clone()
    };
    let report = run(server);
    assert_eq!(report, run(server));
    report
}

#[test]
fn neo_analysis_follows_the_vector_latch_into_bios_mirrors() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "analysis"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    // Before the second BIOS instruction switches Q1, the reset vector
    // itself lives in the low BIOS overlay. Then P supplies both exceptions.
    for (count, name, targets) in [
        (1, "RESET", &[0xc0_0100][..]),
        (4, "VECTOR", &[0xc0_0100, 0xc2_0100][..]),
    ] {
        call(&mut server, "run.step", json!({"cpu":"m68k","count":count})).unwrap();
        let report = call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
        let roots = report["neogeo"]["roots"].as_array().unwrap();
        for &pc in targets {
            assert!(
                roots.iter().any(|r| r["name"] == name
                    && r["site"]["pc"] == pc
                    && r["site"]["store"] == 1
                    && r["site"]["offset"] == "256"),
                "{roots:?}"
            );
        }
    }
}

#[test]
fn neo_analysis_seeds_cartridge_slots_and_distinguishes_static_from_observed() {
    for board in [NeoBoard::Aes, NeoBoard::Mvs] {
        let mut server = open_cart(synthetic_cartridge_session(board, "analysis"));
        call(&mut server, "memory.track_writers", json!({})).unwrap();
        let report = neo_report(&mut server);
        let roots = report["roots"].as_array().unwrap();
        for (name, pc) in [
            ("USER", 0x122),
            ("PLAYER_START", 0x128),
            ("DEMO_END", 0x12e),
            ("COIN_SOUND", 0x134),
            ("VECTOR", 0x300),
            ("RESET", 0),
            ("NMI", 0x66),
        ] {
            assert!(
                roots
                    .iter()
                    .any(|r| r["name"] == name && r["site"]["pc"] == pc),
                "{name}: {roots:?}"
            );
        }
        assert!(!roots.iter().any(|r| r["name"] == "SECURITY_POINTER"));
        let mmio = report["mmio"].as_array().unwrap();
        for (producer, register, direction) in [
            (0, "REG_P1CNT", "read"),
            (0, "REG_SOUND", "read/write"),
            (0, "REG_VRAMADDR", "write"),
            (0, "REG_VRAMRW", "write"),
            (0, "PALETTE_RAM", "write"),
            (1, "SOUND_COMMAND", "read"),
            (1, "YM2610_A0", "write"),
            (1, "YM2610_D0", "write"),
            (1, "BANK_F000", "read"),
            (1, "SOUND_REPLY", "write"),
        ] {
            let row = mmio
                .iter()
                .find(|r| r["producer"] == producer && r["register"] == register)
                .unwrap_or_else(|| panic!("{board:?} producer {producer} {register}: {mmio:?}"));
            assert_eq!(row["direction"], direction);
            let site = &row["sites"][0];
            assert!(site["pc"].is_number());
            if register == "SOUND_COMMAND" {
                assert_eq!(site["address"], 0);
                assert_eq!(site["pc"], 0x66);
                assert_eq!(site["store"], 257);
            }
            if register == "REG_SOUND" {
                assert_eq!(site["address"], 0x32_0000);
            }
        }
        assert_eq!(
            mmio.iter().any(|r| r["register"] == "REG_DIPSW"),
            board == NeoBoard::Mvs
        );
        let links = report["asset_links"].as_array().unwrap();
        for (asset, value) in [
            ("fix", 0x13),
            ("sprite", 0x24),
            ("palette", 0x1234),
            ("sound_command", 0x37),
        ] {
            assert!(
                links.iter().any(|a| a["asset"] == asset
                    && a["value"] == value
                    && a["evidence"] == "observed"
                    && a["site"]["store"] == 256),
                "{asset}: {links:?}"
            );
        }
        assert!(links.iter().any(|a| a["asset"] == "sound_command"
            && a["value"] == 0x52
            && a["site"]["pc"] == 0x280
            && a["evidence"] == "static_candidate"));
        let page = call(
            &mut server,
            "disasm.export",
            json!({"version":2,"limit":1024}),
        )
        .unwrap();
        assert!(
            page["regions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["location"]["store"] == 256
                    && r["location"]["start"] == "640"
                    && r["evidence"] == "static_reachable")
        );
    }
}

#[test]
fn neo_analysis_scopes_board_roots_and_sites_to_the_selected_cpu() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "analysis"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let result = call(
        &mut server,
        "disasm.analyze",
        json!({"version":2, "cpu":"z80"}),
    )
    .unwrap();
    let board = &result["neogeo"];
    let roots = board["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 9);
    assert!(roots.iter().all(|r| r["site"]["producer"] == 1));
    let mmio = board["mmio"].as_array().unwrap();
    assert!(mmio.iter().all(|r| r["producer"] == 1));
    assert!(
        mmio.iter()
            .any(|r| r["register"] == "BANK_F000" && r["sites"][0]["pc"] == 0x6c)
    );
    assert!(
        board["asset_links"]
            .as_array()
            .unwrap()
            .iter()
            .all(|link| link["site"]["producer"] == 1)
    );
}

#[test]
fn neo_analysis_preserves_cd_installations_and_dma_without_cartridge_roots() {
    let mut server = logs_server("ngcd-overlays");
    let report = neo_report(&mut server);
    assert_eq!(report["board"], "cd");
    let roots = report["roots"].as_array().unwrap();
    assert!(roots.iter().all(|r| r["evidence"] == "observed"));
    for (name, pc) in [("PROGRAM_RAM", 0x400), ("Z80_RAM", 0)] {
        let versions: std::collections::BTreeSet<_> = roots
            .iter()
            .filter(|r| r["name"] == name && r["site"]["pc"] == pc)
            .map(|r| r["site"]["generation"].as_str().unwrap())
            .collect();
        assert_eq!(versions.len(), 2, "{roots:?}");
        let args = json!({"version":2,"filter":{"store":if pc == 0 {8} else {2},"generation":versions.first()}});
        let filtered = call(&mut server, "disasm.analyze", args).unwrap();
        let selected = filtered["neogeo"]["roots"].as_array().unwrap();
        assert!(!selected.is_empty());
        assert!(
            selected
                .iter()
                .all(|r| r["site"]["generation"] == *versions.first().unwrap())
        );
    }
    let mmio = report["mmio"].as_array().unwrap();
    assert!(mmio.iter().any(|r| {
        r["register"] == "YM2610_A0"
            && r["sites"].as_array().unwrap().iter().any(|site| {
                site["evidence"] == "observed" && site["store"] == 8 && site["pc"] == 19
            })
    }));
    assert!(
        !mmio
            .iter()
            .any(|r| r["register"].as_str().unwrap().starts_with("BANK_"))
    );
    assert!(
        mmio.iter()
            .any(|r| r["register"] == "NGCD_DMA_CONTROL" && r["direction"] == "write")
    );
    assert!(
        report["asset_links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["writer"] == "dma_fill"
                && a["store"] == 2
                && a["start"] == "1024"
                && a["pc"].is_number())
    );
}

#[test]
fn oversized_qualified_table_truncates_bindings_without_losing_the_cut() {
    use std::fmt::Write;
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "symbols"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    let mut input = String::new();
    for index in 0..=32_768 {
        writeln!(input, "0:{:X} Label{index}", 0x21_0000 + index * 2).unwrap();
    }
    load_names(&mut server, "m68k", "0:200000", &input);
    call(&mut server, "run.step_frames", json!({})).unwrap();
    let stopped = call(&mut server, "cdl.stop", json!({})).unwrap();
    assert_eq!(stopped["omitted_labels"], 1);
    let page = call(&mut server, "cdl.get", json!({"version":2})).unwrap();
    assert!(
        page["snapshot"]["losses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|loss| loss["reason"] == "overflow"
                && loss["unit"] == "label"
                && loss["count"] == "1")
    );
}

#[test]
fn neo_user_seed_supplies_an_uncaptured_mapping_revision() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "analysis"));
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let mut args = json!({"version":2, "entry_points":[{
        "producer":0, "store":256, "generation":"1", "offset":0x280,
        "logical":0x280, "mapping_revision":"0"
    }]});
    for start in [None, Some(0x100), Some(0x280)] {
        if let Some(start) = start {
            args["windows"] = json!([{
                "producer":0, "store":256, "generation":"1", "mapping_revision":"0",
                "logical_start":start, "physical_start":start, "logical_end":start+16
            }]);
        }
        let result = call(&mut server, "disasm.analyze", args.clone()).unwrap();
        assert_eq!(result["stats"]["seeds_rejected"], 0);
        let page = call(
            &mut server,
            "disasm.export",
            json!({"version":2, "filter":{"store":256, "evidence":"user"}}),
        )
        .unwrap();
        assert!(
            page["regions"].as_array().unwrap().iter().any(|r| {
                r["location"]["start"] == "640"
                    && r["location"]["logical"]["mapping_revision"] == "0"
                    && r["evidence"] == "user"
            }),
            "{page}"
        );
    }
}

#[test]
fn neo_video_filter_reaches_a_later_page_before_counting_omissions() {
    let mut server = open_cart(synthetic_cartridge_session(NeoBoard::Aes, "video-pages"));
    call(&mut server, "memory.track_writers", json!({})).unwrap();
    call(&mut server, "cdl.start", json!({})).unwrap();
    call(&mut server, "run.step_frames", json!({})).unwrap();
    call(&mut server, "cdl.stop", json!({})).unwrap();
    let all = call(&mut server, "disasm.analyze", json!({"version":2})).unwrap();
    let board = &all["neogeo"];
    assert_eq!(board["video"]["matched"], 257);
    assert_eq!(board["asset_links"].as_array().unwrap().len(), 256);
    assert_eq!(board["truncated"], true);
    let filtered = call(
        &mut server,
        "disasm.analyze",
        json!({
            "version":2, "filter":{"store":256, "generation":"1","start":"304","end":"312"}
        }),
    )
    .unwrap();
    let selected = &filtered["neogeo"];
    assert_eq!(selected["video"]["matched"], 1);
    assert_eq!(selected["omitted"], 0);
    assert_eq!(selected["truncated"], false);
    let row = &selected["asset_links"][0];
    assert_eq!(row["asset"], "palette");
    assert_eq!(row["index"], 1);
    assert_eq!(row["value"], 2);
    assert_eq!(row["site"]["pc"], 0x130);
}

#[test]
fn historical_cartridge_pixels_join_both_layers_to_physical_instructions() {
    for board in [NeoBoard::Aes, NeoBoard::Mvs] {
        let mut server = open_cart(synthetic_cartridge_session(board, "historical"));
        let tool = "lspc.hit_test";
        let point = json!({"mode":"historical","x":0,"y":0});
        let off = call(&mut server, tool, point.clone()).unwrap();
        assert_eq!(off["status"], "capture_off");
        assert!(off["winner"].is_null());
        call(&mut server, "memory.track_writers", json!({})).unwrap();
        assert_eq!(
            call(&mut server, tool, point.clone()).unwrap()["status"],
            "no_retained_publication"
        );
        call(&mut server, "run.step_frames", json!({})).unwrap();
        let before = saved_state(&mut server, "cart");
        let sprite = call(&mut server, tool, point).unwrap();
        assert_eq!(sprite["winner"], "sprite");
        assert_eq!(sprite["pixel"]["store"], "c");
        assert_eq!(
            sprite["pixel"]["physical"]["planes"],
            json!([64, 66, 65, 67])
        );
        assert!(sprite["preparation"].as_u64().unwrap() < sprite["publication"].as_u64().unwrap());
        for (i, address) in [0x40, 0x41, 0x8001, 0x8201, 0x8401].into_iter().enumerate() {
            let word = &sprite["vram"][i];
            assert_eq!(word["index"], address);
            assert_eq!(word["missing_lanes"], 0);
            let producer = &word["writers"][0];
            assert_eq!(producer["producer_pc"], 0x130 + 16 * i);
            assert_eq!(producer["producer_context"]["store"], 0x100);
            assert_eq!(producer["producer_context"]["physical_start"], "128");
            assert_eq!(producer["producer_offset"], 0x130 + 16 * i);
        }
        assert_eq!(sprite["palette"]["word"], 0xabcd);
        assert_eq!(sprite["palette"]["writers"][0]["producer_pc"], 0x188);
        let fix = call(&mut server, tool, json!({"mode":"history","x":16,"y":0})).unwrap();
        assert_eq!(fix["mode"], "historical");
        assert_eq!(fix["winner"], "fix");
        assert_eq!(fix["pixel"]["store"], "s");
        assert_eq!(fix["pixel"]["physical"]["byte"], 48);
        assert_eq!(fix["vram"][0]["index"], 0x7042);
        assert_eq!(fix["vram"][0]["writers"][0]["producer_pc"], 0x180);
        assert_eq!(
            fix["vram"][0]["writers"][0]["producer_context"]["store"],
            0x100
        );
        assert_eq!(fix["palette"]["word"], 0x4567);
        assert_eq!(fix["palette"]["writers"][0]["producer_pc"], 0x190);
        assert_eq!(
            fix["palette"]["writers"][0]["producer_context"]["store"],
            0x100
        );
        assert_same_state(&saved_state(&mut server, "cart"), &before);
    }
}

#[test]
fn historical_cd_palette_exposes_dma_and_capture_gaps() {
    for record in [false, true] {
        let mut server = logs_server("ngcd-pixel");
        call(&mut server, "memory.track_writers", json!({})).unwrap();
        if record {
            call(
                &mut server,
                "provenance.control",
                json!({"action":"enable"}),
            )
            .unwrap();
        }
        call(&mut server, "run.step_frames", json!({})).unwrap();
        let hit = call(
            &mut server,
            "lspc.hit_test",
            json!({"x":0,"y":0,"mode":"history"}),
        )
        .unwrap();
        assert_eq!(hit["winner"], "backdrop");
        assert_eq!(hit["palette"]["word"], 0x1234);
        let dma = &hit["palette"]["writers"][0];
        assert_eq!(dma["writer"], "cd_dma");
        assert_eq!(dma["dma_beat"], 0);
        assert_eq!(dma["producer_pc"], 0xc0_0130);
        assert_eq!(hit["provenance_capture"], record);
        if record {
            let lane = &hit["cd"]["palette"][0];
            assert_eq!(lane["store"], 4);
            assert_eq!(lane["transfer"]["seq"], "0");
            assert!(lane["generation"]["ordinal"].is_string());
            assert_eq!(
                lane["generation"],
                lane["transfer"]["destination"]["generation"]
            );
        } else {
            assert!(hit["cd"].is_null());
        }
    }
}

fn historical_program(p: &mut [u8], sprites: &mut [u8], fix: &mut [u8]) {
    let mut code = vec![0x13fc, 0, 0x3a, 0x1b]; // cartridge S
    for (address, value) in [
        (0x40, 0),
        (0x41, 0x0100),
        (0x8001, 0x0fff),
        (0x8201, 0xf801),
        (0x8401, 0),
        (0x7042, 0x2001),
    ] {
        code.extend([0x33fc, address, 0x3c, 0, 0x33fc, value, 0x3c, 2]);
    }
    code.extend([
        0x33fc, 0xabcd, 0x40, 0x22, 0x33fc, 0x4567, 0x40, 0x44, 0x60fe,
    ]);
    words(p, 0x120, &code);
    sprites[64] = 1;
    fix[48] = 2;
}
