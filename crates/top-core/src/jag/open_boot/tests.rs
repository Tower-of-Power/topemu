// SPDX-License-Identifier: MPL-2.0
//! Deterministic media-free tests for the TopEmu open Jaguar boot ROM
//! (`firmware/jag-open`), verifying catalogue identity and the full hardware
//! hand-over contract in `docs/specs/jag/cartridge-handoff.md` and
//! `firmware/jag-open/README.md`.

use alloc::{format, sync::Arc, vec};
use core::num::NonZeroU64;

use sha1::Sha1;
use sha2::{Digest as _, Sha256};
use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span, jag::JagSample};
use top_time::{JagStandard, Time};

use super::{IMAGE_LEN, OPEN_BOOT_SHA1, image};
use crate::{
    Play, RunOutcome, System,
    jag::{
        Board, BootError, Cartridge, CartridgeFormat, Console, Executable, ExecutionProfile,
        Expansion, Firmware, Jag, JagOptions, Profile, Role, sideload,
    },
};

const CART_LEN: usize = 0x2_0000;
const CART_BASE: u32 = 0x0080_0000;
const DEFAULT_ENTRY: u32 = 0x0080_2000;
const RESULT_BASE: usize = 0x10_0000;
const JTOK: [u8; 4] = 0x4A54_4F4B_u32.to_be_bytes();
const SENTINEL: [u8; 4] = 0x5807_A5C3_u32.to_be_bytes();
const RASTER_WHITE: u16 = 0x88FF;

/// One 64-system-clock-aligned slice (~2 ms, ~65 half-lines), small enough to
/// catch cartridge entry before `VC` crosses `VI` (`$0207`) again.
const POLL_CLOCKS: u64 = (26_590_906 / 500) & !63;
const FIELD_CLOCKS: u64 = (26_590_906 / 50) & !63;

/// Captures `D0..D7`, `A0..A7`, `SR`, `USP`, vector `$100`, the STOP object at
/// `$1000..$1007`, a PC-relative sentinel word, `INT1` pending (`$F000E0`) and
/// `JINTCTRL` pending (`$F10020`), then writes `"JTOK"` to `$100000` and loops.
const HANDOFF_CODE: [u8; 92] = [
    0x48, 0xf9, 0xff, 0xff, 0x00, 0x10, 0x00, 0x08, 0x40, 0xf9, 0x00, 0x10, 0x00, 0x48, 0x4e, 0x69,
    0x23, 0xc9, 0x00, 0x10, 0x00, 0x4c, 0x23, 0xf8, 0x01, 0x00, 0x00, 0x10, 0x00, 0x50, 0x23, 0xf8,
    0x10, 0x00, 0x00, 0x10, 0x00, 0x54, 0x23, 0xf8, 0x10, 0x04, 0x00, 0x10, 0x00, 0x58, 0x23, 0xfa,
    0x00, 0x28, 0x00, 0x10, 0x00, 0x5c, 0x33, 0xf9, 0x00, 0xf0, 0x00, 0xe0, 0x00, 0x10, 0x00, 0x60,
    0x33, 0xf9, 0x00, 0xf1, 0x00, 0x20, 0x00, 0x10, 0x00, 0x62, 0x23, 0xfc, 0x4a, 0x54, 0x4f, 0x4b,
    0x00, 0x10, 0x00, 0x00, 0x60, 0xfe, 0x00, 0x00, 0x58, 0x07, 0xa5, 0xc3,
];

/// Installs its own `$100` handler, enables only `INT1 = 1` without touching
/// `VI` or `SR`, verifies no immediate spurious interrupt fires, counts four
/// fields of video interrupts into `$100004`, disables `INT1`, writes `"JTOK"`.
const IRQ_OWN_CODE: [u8; 118] = [
    0x42, 0xb9, 0x00, 0x10, 0x00, 0x04, 0x41, 0xfa, 0x00, 0x56, 0x21, 0xc8, 0x01, 0x00, 0x33, 0xfc,
    0x00, 0x01, 0x00, 0xf0, 0x00, 0xe0, 0x4e, 0x71, 0x4e, 0x71, 0x23, 0xf9, 0x00, 0x10, 0x00, 0x04,
    0x00, 0x10, 0x00, 0x08, 0x70, 0x03, 0x32, 0x39, 0x00, 0xf0, 0x00, 0x06, 0x02, 0x41, 0x07, 0xff,
    0x0c, 0x41, 0x01, 0xf0, 0x65, 0xf0, 0x32, 0x39, 0x00, 0xf0, 0x00, 0x06, 0x02, 0x41, 0x07, 0xff,
    0x0c, 0x41, 0x01, 0xf0, 0x64, 0xf0, 0x51, 0xc8, 0xff, 0xde, 0x33, 0xfc, 0x01, 0x00, 0x00, 0xf0,
    0x00, 0xe0, 0x23, 0xfc, 0x4a, 0x54, 0x4f, 0x4b, 0x00, 0x10, 0x00, 0x00, 0x60, 0xfe, 0x52, 0xb9,
    0x00, 0x10, 0x00, 0x04, 0x33, 0xfc, 0x01, 0x01, 0x00, 0xf0, 0x00, 0xe0, 0x33, 0xfc, 0x00, 0x00,
    0x00, 0xf0, 0x00, 0xe2, 0x4e, 0x73,
];

/// Enables `INT1 = 1` without installing `$100` so the boot ROM's resident
/// DRAM handler services four fields of video interrupts, then writes `"JTOK"`.
const IRQ_DEFAULT_CODE: [u8; 66] = [
    0x33, 0xfc, 0x00, 0x01, 0x00, 0xf0, 0x00, 0xe0, 0x70, 0x03, 0x32, 0x39, 0x00, 0xf0, 0x00, 0x06,
    0x02, 0x41, 0x07, 0xff, 0x0c, 0x41, 0x01, 0xf0, 0x65, 0xf0, 0x32, 0x39, 0x00, 0xf0, 0x00, 0x06,
    0x02, 0x41, 0x07, 0xff, 0x0c, 0x41, 0x01, 0xf0, 0x64, 0xf0, 0x51, 0xc8, 0xff, 0xde, 0x33, 0xfc,
    0x01, 0x00, 0x00, 0xf0, 0x00, 0xe0, 0x23, 0xfc, 0x4a, 0x54, 0x4f, 0x4b, 0x00, 0x10, 0x00, 0x00,
    0x60, 0xfe,
];

/// Writes only a 16×32 CRY white (`$88FF`) bitmap object list and `OLP`.
const RASTER_CODE: [u8; 122] = [
    0x41, 0xf9, 0x00, 0x01, 0x00, 0x00, 0x30, 0x3c, 0x00, 0xff, 0x22, 0x3c, 0x88, 0xff, 0x88, 0xff,
    0x20, 0xc1, 0x51, 0xc8, 0xff, 0xfc, 0x42, 0xb8, 0x20, 0x10, 0x21, 0xfc, 0x00, 0x00, 0x00, 0x04,
    0x20, 0x14, 0x61, 0x18, 0x23, 0xfc, 0x20, 0x00, 0x00, 0x00, 0x00, 0xf0, 0x00, 0x20, 0x23, 0xfc,
    0x4a, 0x54, 0x4f, 0x4b, 0x00, 0x10, 0x00, 0x00, 0x61, 0x02, 0x60, 0xfc, 0x30, 0x39, 0x00, 0xf0,
    0x00, 0x06, 0x02, 0x40, 0x07, 0xff, 0x0c, 0x40, 0x01, 0xf0, 0x65, 0xf0, 0x30, 0x39, 0x00, 0xf0,
    0x00, 0x06, 0x02, 0x40, 0x07, 0xff, 0x0c, 0x40, 0x01, 0xf0, 0x64, 0xf0, 0x41, 0xf8, 0x20, 0x00,
    0x20, 0xfc, 0x01, 0x00, 0x00, 0x04, 0x20, 0xfc, 0x02, 0x08, 0x05, 0x30, 0x20, 0xfc, 0x00, 0x00,
    0x00, 0x00, 0x20, 0xbc, 0x40, 0x10, 0xc0, 0x10, 0x4e, 0x75,
];

/// Writes alternating stereo sample pairs to `LTXD`/`RTXD` without touching
/// `SCLK`, `SMODE` or `JOYSTICK`.
const TONE_CODE: [u8; 44] = [
    0x23, 0xfc, 0x4a, 0x54, 0x4f, 0x4b, 0x00, 0x10, 0x00, 0x00, 0x30, 0x3c, 0x40, 0x00, 0x32, 0x3c,
    0xc0, 0x00, 0x33, 0xc0, 0x00, 0xf1, 0xa1, 0x4a, 0x33, 0xc1, 0x00, 0xf1, 0xa1, 0x4e, 0x34, 0x3c,
    0x00, 0xff, 0x51, 0xca, 0xff, 0xfe, 0x44, 0x40, 0x44, 0x41, 0x60, 0xe6,
];

/// Triggers the resident illegal-instruction fault handler (`BG = $0080`).
const FAULT_CODE: [u8; 2] = [0x4a, 0xfc];

fn build_cart(
    first_byte: u8,
    width_bytes: [u8; 4],
    entry: u32,
    flags: u32,
    code: &[u8],
) -> Cartridge {
    let mut rom = vec![0xff; CART_LEN];
    rom[0] = first_byte;
    rom[0x400..0x404].copy_from_slice(&width_bytes);
    rom[0x404..0x408].copy_from_slice(&entry.to_be_bytes());
    rom[0x408..0x40c].copy_from_slice(&flags.to_be_bytes());
    if entry >= CART_BASE && entry & 1 == 0 {
        let offset = usize::try_from(entry - CART_BASE).expect("cartridge offset fits usize");
        if offset
            .checked_add(code.len())
            .is_some_and(|end| end <= rom.len())
        {
            rom[offset..offset + code.len()].copy_from_slice(code);
        }
    }
    Cartridge::parse(&rom, CartridgeFormat::J64).expect("synthetic cartridge must parse")
}

fn short_cart(code: &[u8]) -> Cartridge {
    build_cart(0xff, [0x04; 4], DEFAULT_ENTRY, 1, code)
}

fn power_on(
    cartridge: Option<Cartridge>,
    standard: JagStandard,
    execution: ExecutionProfile,
) -> System<Jag> {
    let firmware = Firmware::synthetic_topemu(standard);
    System::jag_power_on_with_options(
        firmware,
        cartridge,
        Arc::from([]),
        0,
        NonZeroU64::MIN,
        JagOptions {
            execution,
            ..Default::default()
        },
    )
    .expect("TopEmu open boot ROM power-on must succeed")
}

fn run_to(system: &mut System<Jag>, edge: u64) -> u64 {
    let mut recovery = system.slot();
    let cut = Time::jag(edge);
    match system.run_until(&mut Play, cut, &mut recovery) {
        RunOutcome::Reached(reached) if reached.edge >= cut.edge => reached.edge,
        other => panic!("unexpected run outcome for {cut:?}: {other:?}"),
    }
}

fn run_until_jtok(system: &mut System<Jag>, step_clocks: u64, max_steps: u64) -> Option<u64> {
    let step = step_clocks * system.jag_timebase().system_period().get();
    for n in 1..=max_steps {
        let reached = run_to(system, n * step);
        if system.jag_dram()[RESULT_BASE..RESULT_BASE + 4] == JTOK {
            return Some(reached);
        }
    }
    None
}

fn be_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn be_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

fn assert_handoff_cpu_and_dram(system: &System<Jag>, entry: u32) {
    let dram = system.jag_dram();
    for d in 0..8 {
        assert_eq!(be_u32(dram, RESULT_BASE + 8 + d * 4), 0, "D{d} must be 0");
    }
    assert_eq!(
        be_u32(dram, RESULT_BASE + 8 + 32),
        entry,
        "A0 must be entry"
    );
    for a in 1..7 {
        assert_eq!(
            be_u32(dram, RESULT_BASE + 8 + 32 + a * 4),
            0,
            "A{a} must be 0"
        );
    }
    assert_eq!(
        be_u32(dram, RESULT_BASE + 8 + 60),
        0x4000,
        "SSP must be $4000"
    );
    assert_eq!(be_u16(dram, RESULT_BASE + 0x48), 0x2000, "SR must be $2000");
    assert_eq!(be_u32(dram, RESULT_BASE + 0x4c), 0, "USP must be 0");
    let vec100 = be_u32(dram, RESULT_BASE + 0x50);
    assert!(
        (0x0400..0x0800).contains(&vec100),
        "vector $100 must point into resident DRAM: ${vec100:08X}"
    );
    assert_eq!(be_u32(dram, RESULT_BASE + 0x54), 0, "STOP object high long");
    assert_eq!(be_u32(dram, RESULT_BASE + 0x58), 4, "STOP object low long");
    assert_eq!(&dram[RESULT_BASE + 0x5c..RESULT_BASE + 0x60], &SENTINEL);
    assert_eq!(
        be_u16(dram, RESULT_BASE + 0x60),
        0,
        "INT1 pending must be 0 at cartridge entry"
    );
    assert_eq!(
        be_u16(dram, RESULT_BASE + 0x62),
        0,
        "JINTCTRL pending must be 0 at cartridge entry"
    );

    // DRAM layout contract outside the test's own `$100000..$100064` mailbox.
    for vector in 0..256 {
        let target = be_u32(dram, vector * 4);
        assert!(
            (0x0400..0x0800).contains(&target),
            "vector {vector} points outside resident block: ${target:08X}"
        );
    }
    assert!(dram[0x0400..0x0800].iter().any(|&byte| byte != 0));
    assert!(dram[0x0800..0x1000].iter().all(|&byte| byte == 0));
    assert_eq!(&dram[0x1000..0x1008], &[0, 0, 0, 0, 0, 0, 0, 4]);
    assert!(dram[0x1008..RESULT_BASE].iter().all(|&byte| byte == 0));
    assert!(dram[RESULT_BASE + 0x64..].iter().all(|&byte| byte == 0));
}

fn assert_handoff_devices(system: &System<Jag>, standard: JagStandard, memcon1: u16) {
    let jag = &system.machine.sys;
    let board = &jag.board;

    assert!(board.state.overlay_done);
    assert_eq!(jag.bus.state.memcon1, memcon1);
    assert_eq!(jag.bus.state.memcon2, 0x35cc);

    let expected_clk2 = match standard {
        JagStandard::Ntsc => 0x00b5,
        JagStandard::Pal => 0x00e2,
    };
    assert_eq!(board.jerry.chip.clocks(), [1, expected_clk2, 0x0004]);

    let raster = &board.tom.raster;
    let region_regs: &[(u16, u16, u16)] = &[
        (0x28, 0x06c1, 0x06c1), // VMODE
        (0x2a, 0x0000, 0x0000), // BORD1
        (0x2c, 0x0000, 0x0000), // BORD2
        (0x2e, 0x034c, 0x0352), // HP
        (0x30, 0x06b1, 0x06af), // HBB
        (0x32, 0x007d, 0x009e), // HBE
        (0x34, 0x06cd, 0x06d5), // HS
        (0x36, 0x028b, 0x0259), // HVS
        (0x38, 0x00cb, 0x00cb), // HDB1
        (0x3a, 0x00cb, 0x00cb), // HDB2
        (0x3c, 0x0681, 0x0681), // HDE
        (0x3e, 0x020b, 0x026f), // VP
        (0x40, 0x01f4, 0x0258), // VBB
        (0x42, 0x0018, 0x0022), // VBE
        (0x44, 0x0205, 0x026a), // VS
        (0x46, 0x0026, 0x0026), // VDB
        (0x48, 0x07ff, 0x07ff), // VDE ($FFFF masked to 11 bits by Tom)
        (0x4a, 0x01ff, 0x0265), // VEB
        (0x4c, 0x0006, 0x0006), // VEE
        (0x4e, 0x0207, 0x0207), // VI
        (0x54, 0x030e, 0x0313), // HEQ
        (0x58, 0x0000, 0x0000), // BG
    ];
    assert!(board.tom.video_setup_seen);
    for &(offset, ntsc, pal) in region_regs {
        let expected = match standard {
            JagStandard::Ntsc => ntsc,
            JagStandard::Pal => pal,
        };
        assert_eq!(
            raster.register(offset),
            Some(expected),
            "Tom register ${offset:02X} mismatch ({standard:?})"
        );
    }
    assert!((0..=u8::MAX).all(|index| raster.clut(index) == 0));
    assert_eq!(board.op.engine.olp(), 0x1000);
    assert!(!board.op.engine.object_flag());

    assert_eq!(board.tom.int1(), (0, 0));
    assert_eq!(board.jerry.chip.int_ctrl(), (0, 0));
    assert_eq!(board.state.ipl.level, 0);
    assert!(!board.state.dint);
    assert!(!board.gpu.running());
    assert_eq!(board.gpu.flags(), 0);
    assert_eq!(board.gpu.read_local(0xf0_210c), Some(7));
    assert!(!board.gpu.debug_irq_pending());
    assert!(board.gpu_ram.bytes().iter().all(|&byte| byte == 0));
    assert!(!board.jerry.dsp.running());
    assert_eq!(board.jerry.dsp.flags(), 0);
    assert_eq!(board.jerry.dsp.read_local(0xf1_a10c), Some(5));
    assert!(!board.jerry.dsp.debug_irq_pending());
    assert!(board.jerry.ram.bytes().iter().all(|&byte| byte == 0));
    assert_eq!(system.jag_blitter_status(), 0x805);
    assert_eq!(system.jag_blitter_unsupported(), None);

    let period = system.jag_timebase().system_period().get();
    let (sclk, smode, half_period) = board.jerry.chip.serial_debug(period);
    assert_eq!((sclk, smode, half_period), (0x13, 0x15, Some(20 * period)));
    for timer_reg in [0x0036, 0x0038, 0x003a, 0x003c] {
        assert_eq!(
            board.jerry.chip.read(timer_reg, system.cut().edge, period),
            Some(0),
            "Jerry timer register ${timer_reg:04X} must be 0"
        );
    }
    assert_eq!(board.ports.view(standard).0, 0x8107);
}

fn assert_handoff_state(system: &System<Jag>, standard: JagStandard, entry: u32, memcon1: u16) {
    assert_handoff_cpu_and_dram(system, entry);
    assert_handoff_devices(system, standard, memcon1);
}

#[derive(Default)]
struct PixelAudit {
    total: usize,
    non_black: usize,
    white: usize,
}

impl FrameSink for PixelAudit {
    fn wants_pixels(&self) -> bool {
        true
    }

    fn span(&mut self, _span: Span, codes: &[PixelCode]) {
        for &code in codes {
            self.total += 1;
            match JagSample::decode(code) {
                Some(JagSample::Blank | JagSample::Cry16(0) | JagSample::Rgb([0, 0, 0])) => {}
                Some(JagSample::Cry16(RASTER_WHITE)) => {
                    self.non_black += 1;
                    self.white += 1;
                }
                _ => self.non_black += 1,
            }
        }
    }
}

#[derive(Default)]
struct StereoBounds {
    min: [i16; 2],
    max: [i16; 2],
    frames: usize,
}

impl AudioSink for StereoBounds {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.frames += batch.frames.len();
        for &[left, right] in batch.frames {
            self.min[0] = self.min[0].min(left);
            self.max[0] = self.max[0].max(left);
            self.min[1] = self.min[1].min(right);
            self.max[1] = self.max[1].max(right);
        }
    }
}

#[test]
fn bundled_image_matches_pinned_digests_and_header() {
    let rom = image();
    assert_eq!(rom.len(), IMAGE_LEN);
    let sha256 = format!("{:x}", Sha256::digest(&rom));
    let pinned = include_str!("../../../../../firmware/jag-open/sha256");
    assert_eq!(pinned.split_whitespace().next(), Some(sha256.as_str()));
    assert_eq!(format!("{:x}", Sha1::digest(&rom)), OPEN_BOOT_SHA1);

    assert_eq!(be_u32(&rom, 0), 0x0000_4000);
    let reset_pc = be_u32(&rom, 4);
    assert!((0x00e0_0000..0x00e2_0000).contains(&reset_pc));
    assert!(rom[8..0x34].starts_with(b"TopEmu open boot ROM for Jaguar, version 3"));
    assert!(rom[super::PROGRAM.len()..].iter().all(|&byte| byte == 0xff));
}

#[test]
fn catalogue_resolution_and_identity_contract() {
    let bundled = image();
    let other = vec![0xff; IMAGE_LEN];
    let cart = Profile::default();
    let cd = Profile {
        board: Board::Cd,
        ..cart
    };

    for supplied in [None, Some(bundled.as_slice())] {
        assert!(matches!(
            Firmware::resolve(
                cart,
                Console::TopEmu,
                Expansion::Retail,
                supplied,
                None,
                None
            ),
            Err(BootError::Image {
                role: Role::Wave,
                found: None,
                ..
            })
        ));
    }
    assert!(matches!(
        Firmware::resolve(
            cart,
            Console::TopEmu,
            Expansion::Retail,
            Some(&other),
            None,
            None,
        ),
        Err(BootError::Image {
            role: Role::Console,
            expected_sha1: Some(OPEN_BOOT_SHA1),
            found: Some((IMAGE_LEN, _)),
            ..
        })
    ));

    for (profile, console, expansion, bytes) in [
        (
            cart,
            Console::Open,
            Expansion::Retail,
            Some(bundled.as_slice()),
        ),
        (cd, Console::TopEmu, Expansion::Retail, None),
        (cd, Console::TopEmu, Expansion::Developer, None),
        (cart, Console::TopEmu, Expansion::Developer, None),
    ] {
        assert!(matches!(
            Firmware::resolve(profile, console, expansion, bytes, None, None),
            Err(BootError::Pairing { .. })
        ));
    }

    let topemu_fw = Firmware::synthetic_topemu(JagStandard::Ntsc);
    assert!(!sideload::development(Console::TopEmu));
    assert!(!JagOptions::cd_override_available(&topemu_fw));

    let cartridge = short_cart(&HANDOFF_CODE);
    let topemu_sys = power_on(
        Some(cartridge.clone()),
        JagStandard::Ntsc,
        ExecutionProfile::Exact,
    );
    assert!(topemu_sys.jag_uses_open_boot());
    assert_eq!(topemu_sys.jag_red_boot_screen_diagnostic(), None);

    let mut retail_fw = Firmware::synthetic(&bundled);
    retail_fw.console_class = Console::SeriesK;
    let retail_sys =
        System::jag_power_on_cartridge(retail_fw, Some(cartridge.clone()), 0, NonZeroU64::MIN)
            .unwrap();
    assert!(!retail_sys.jag_uses_open_boot());
    assert!(retail_sys.jag_red_boot_screen_diagnostic().is_some());

    let mut open_same_bytes = Firmware::synthetic_topemu(JagStandard::Ntsc);
    open_same_bytes.console_class = Console::Open;
    let open_sys = System::jag_power_on_cartridge(
        open_same_bytes,
        Some(cartridge.clone()),
        0,
        NonZeroU64::MIN,
    )
    .unwrap();
    let play_sys = power_on(Some(cartridge), JagStandard::Ntsc, ExecutionProfile::Play);

    let id_topemu = topemu_sys.jag_state_identity();
    let id_retail = retail_sys.jag_state_identity();
    let id_open = open_sys.jag_state_identity();
    let id_play = play_sys.jag_state_identity();
    assert_ne!(id_topemu.0, id_retail.0);
    assert_ne!(id_topemu.0, id_open.0);
    assert_ne!(id_retail.0, id_open.0);
    assert_ne!(id_topemu.0, id_play.0);
    assert_ne!(id_topemu.1, id_play.1);
}

#[test]
fn handoff_full_hardware_register_and_memory_contract_ntsc_and_pal() {
    let cart = short_cart(&HANDOFF_CODE);
    for standard in [JagStandard::Ntsc, JagStandard::Pal] {
        let mut exact = power_on(Some(cart.clone()), standard, ExecutionProfile::Exact);
        let mut play = power_on(Some(cart.clone()), standard, ExecutionProfile::Play);

        let exact_end = run_until_jtok(&mut exact, POLL_CLOCKS, 150)
            .unwrap_or_else(|| panic!("handoff ({standard:?}, Exact) did not reach JTOK"));
        assert!(
            run_until_jtok(&mut play, POLL_CLOCKS, 150).is_some(),
            "handoff ({standard:?}, Play) did not reach JTOK"
        );

        assert_handoff_state(&exact, standard, DEFAULT_ENTRY, 0x1865);
        assert_handoff_state(&play, standard, DEFAULT_ENTRY, 0x1865);
        assert_eq!(
            play.jag_dram()[RESULT_BASE..RESULT_BASE + 0x64],
            exact.jag_dram()[RESULT_BASE..RESULT_BASE + 0x64],
            "Exact and Play hand-over capture diverged ({standard:?})"
        );

        // With OLP pointing at the STOP object, the display emits only black/blank.
        let field = FIELD_CLOCKS * exact.jag_timebase().system_period().get();
        let mut audit = PixelAudit::default();
        let mut recovery = exact.slot();
        let cut = Time::jag(exact_end + 2 * field);
        assert!(matches!(
            exact.jag_run_until_av(&mut Play, cut, &mut recovery, &mut audit, &mut ()),
            RunOutcome::Reached(reached) if reached.edge >= cut.edge
        ));
        assert!(audit.total > 0);
        assert_eq!(
            audit.non_black, 0,
            "STOP-only handoff emitted {} non-black pixels ({standard:?})",
            audit.non_black
        );
    }
}

#[test]
fn memcon1_width_speed_table_alternate_entry_and_startup_block_ignored() {
    let cases = [
        ([0x00, 0x00, 0x00, 0x00], 0x1861),
        ([0x02, 0x02, 0x02, 0x02], 0x1863),
        ([0x04, 0x04, 0x04, 0x04], 0x1865),
        ([0x0c, 0x04, 0x04, 0x04], 0x186d),
        ([0x1e, 0x1e, 0x1e, 0x1e], 0x187f),
        ([0xff, 0xff, 0xff, 0xff], 0x187f),
    ];
    for (width_bytes, expected_memcon1) in cases {
        let cart = build_cart(0xff, width_bytes, DEFAULT_ENTRY, 1, &HANDOFF_CODE);
        let mut sys = power_on(Some(cart), JagStandard::Ntsc, ExecutionProfile::Play);
        assert!(
            run_until_jtok(&mut sys, POLL_CLOCKS, 150).is_some(),
            "width {width_bytes:02X?} did not reach JTOK"
        );
        assert_handoff_state(&sys, JagStandard::Ntsc, DEFAULT_ENTRY, expected_memcon1);
    }

    let alt_entry = 0x0081_2340;
    let cart = build_cart(0xff, [0x04; 4], alt_entry, 1, &HANDOFF_CODE);
    let mut sys = power_on(Some(cart), JagStandard::Ntsc, ExecutionProfile::Play);
    assert!(run_until_jtok(&mut sys, POLL_CLOCKS, 150).is_some());
    assert_handoff_state(&sys, JagStandard::Ntsc, alt_entry, 0x1865);

    // Altered `$F6` startup block and short `$F8` first byte with a valid entry
    // must both start: the open ROM runs no startup-block authentication.
    for first_byte in [0xf6, 0xf8] {
        let cart = build_cart(first_byte, [0x04; 4], DEFAULT_ENTRY, 1, &HANDOFF_CODE);
        let mut sys = power_on(Some(cart), JagStandard::Ntsc, ExecutionProfile::Play);
        assert!(
            run_until_jtok(&mut sys, POLL_CLOCKS, 150).is_some(),
            "first byte ${first_byte:02X} with valid entry should start"
        );
        assert_handoff_state(&sys, JagStandard::Ntsc, DEFAULT_ENTRY, 0x1865);
    }
}

#[test]
fn determinism_short_vs_normal_start_and_blank_header() {
    let short = short_cart(&HANDOFF_CODE);
    let mut first = power_on(
        Some(short.clone()),
        JagStandard::Ntsc,
        ExecutionProfile::Play,
    );
    let mut second = power_on(Some(short), JagStandard::Ntsc, ExecutionProfile::Play);
    let short_end = run_until_jtok(&mut first, POLL_CLOCKS, 150).expect("first start");
    let second_end = run_until_jtok(&mut second, POLL_CLOCKS, 150).expect("second start");
    assert_eq!(short_end, second_end);
    assert_eq!(first.jag_dram(), second.jag_dram());
    assert_eq!(
        first.machine.sys.board.gpu_ram.bytes(),
        second.machine.sys.board.gpu_ram.bytes()
    );
    assert_eq!(
        first.machine.sys.board.jerry.ram.bytes(),
        second.machine.sys.board.jerry.ram.bytes()
    );

    // Normal start (`flags = 0`) displays the tower screen for ~1.5 s, reaches
    // entry later than short start, then clears the screen and leaves the same
    // register and RAM hand-over state.
    let normal_cart = build_cart(0xff, [0x04; 4], DEFAULT_ENTRY, 0, &HANDOFF_CODE);
    let mut normal = power_on(Some(normal_cart), JagStandard::Ntsc, ExecutionProfile::Play);
    let period = normal.jag_timebase().system_period().get();
    let mid = run_to(&mut normal, ((26_590_906 / 2) & !63) * period);
    assert_eq!(&normal.jag_dram()[RESULT_BASE..RESULT_BASE + 4], &[0; 4]);
    assert!(
        normal.jag_dram()[0x1_0000..0x1_0f00]
            .iter()
            .any(|&byte| byte != 0),
        "start screen bitmap should be drawn at 0.5 s"
    );
    let mut normal_end = None;
    let step = POLL_CLOCKS * period;
    for n in 1..=700 {
        let reached = run_to(&mut normal, mid + n * step);
        if normal.jag_dram()[RESULT_BASE..RESULT_BASE + 4] == JTOK {
            normal_end = Some(reached);
            break;
        }
    }
    let normal_end = normal_end.expect("normal start did not reach JTOK");
    assert!(
        normal_end > short_end,
        "short start must reach entry earlier"
    );
    assert_handoff_state(&normal, JagStandard::Ntsc, DEFAULT_ENTRY, 0x1865);
    assert_eq!(normal.jag_dram(), first.jag_dram());

    // Blank-header (headerless) cartridge starts at `$802000` with `$1865`.
    let mut headerless = vec![0xff; 0x8_0000 - 0x2000];
    headerless[..HANDOFF_CODE.len()].copy_from_slice(&HANDOFF_CODE);
    let fitted = Executable::headerless(&headerless)
        .expect("headerless image must parse")
        .cartridge()
        .expect("headerless image fits as a cartridge");
    let mut sys = power_on(Some(fitted), JagStandard::Ntsc, ExecutionProfile::Play);
    assert!(run_until_jtok(&mut sys, FIELD_CLOCKS / 2, 220).is_some());
    assert_eq!(sys.machine.sys.bus.state.memcon1, 0x1865);
    assert_eq!(be_u32(sys.jag_dram(), RESULT_BASE + 8 + 32), DEFAULT_ENTRY);
    assert_eq!(be_u16(sys.jag_dram(), RESULT_BASE + 0x48), 0x2000);
    assert_eq!(be_u16(sys.jag_dram(), RESULT_BASE + 0x60), 0);
}

#[test]
fn video_audio_interrupts_and_fault_handler_contracts() {
    for (standard, width) in [
        (JagStandard::Ntsc, 0x00),
        (JagStandard::Ntsc, 0x02),
        (JagStandard::Ntsc, 0x04),
        (JagStandard::Pal, 0x04),
    ] {
        let cart = build_cart(0xff, [width; 4], DEFAULT_ENTRY, 1, &IRQ_OWN_CODE);
        let mut sys = power_on(Some(cart), standard, ExecutionProfile::Play);
        assert!(
            run_until_jtok(&mut sys, FIELD_CLOCKS / 2, 40).is_some(),
            "own IRQ handler failed ({standard:?}, width=${width:02X})"
        );
        assert_eq!(
            be_u32(sys.jag_dram(), RESULT_BASE + 8),
            0,
            "spurious video IRQ fired immediately upon enabling INT1 ({standard:?})"
        );
        assert_eq!(
            be_u32(sys.jag_dram(), RESULT_BASE + 4),
            4,
            "expected one video interrupt per field ({standard:?})"
        );
    }

    for width in [0x00, 0x02, 0x04] {
        let cart = build_cart(0xff, [width; 4], DEFAULT_ENTRY, 1, &IRQ_DEFAULT_CODE);
        let mut sys = power_on(Some(cart), JagStandard::Ntsc, ExecutionProfile::Play);
        assert!(
            run_until_jtok(&mut sys, FIELD_CLOCKS / 2, 40).is_some(),
            "default $100 handler failed for width=${width:02X}"
        );
    }

    let raster_cart = short_cart(&RASTER_CODE);
    for standard in [JagStandard::Ntsc, JagStandard::Pal] {
        let mut sys = power_on(Some(raster_cart.clone()), standard, ExecutionProfile::Play);
        let start = run_until_jtok(&mut sys, FIELD_CLOCKS / 2, 40)
            .unwrap_or_else(|| panic!("raster ({standard:?}) did not reach JTOK"));
        let field = FIELD_CLOCKS * sys.jag_timebase().system_period().get();
        let mut audit = PixelAudit::default();
        let mut recovery = sys.slot();
        let cut = Time::jag(start + 2 * field);
        assert!(matches!(
            sys.jag_run_until_av(&mut Play, cut, &mut recovery, &mut audit, &mut ()),
            RunOutcome::Reached(reached) if reached.edge >= cut.edge
        ));
        assert!(
            audit.white >= 32 * 16,
            "raster ({standard:?}) drew only {} white CRY pixels",
            audit.white
        );
    }

    let tone_cart = short_cart(&TONE_CODE);
    let mut sys = power_on(Some(tone_cart), JagStandard::Ntsc, ExecutionProfile::Play);
    let start = run_until_jtok(&mut sys, FIELD_CLOCKS / 2, 40).expect("tone did not reach JTOK");
    let field = FIELD_CLOCKS * sys.jag_timebase().system_period().get();
    let mut audio = StereoBounds::default();
    let mut recovery = sys.slot();
    let cut = Time::jag(start + field);
    assert!(matches!(
        sys.jag_run_until_av(&mut Play, cut, &mut recovery, &mut (), &mut audio),
        RunOutcome::Reached(reached) if reached.edge >= cut.edge
    ));
    assert!(
        audio.frames > 0
            && audio.min[0] < 0
            && audio.max[0] > 0
            && audio.min[1] < 0
            && audio.max[1] > 0,
        "tone was silent: frames={} min={:?} max={:?}",
        audio.frames,
        audio.min,
        audio.max
    );

    let fault_cart = short_cart(&FAULT_CODE);
    let mut sys = power_on(Some(fault_cart), JagStandard::Ntsc, ExecutionProfile::Play);
    let period = sys.jag_timebase().system_period().get();
    run_to(&mut sys, (8 * FIELD_CLOCKS) * period);
    assert_eq!(
        sys.machine.sys.board.tom.raster.register(0x58),
        Some(0x0080)
    );
}

#[test]
fn refusal_screens_never_execute_cartridge_and_distinguish_causes() {
    let run_refusal = |cartridge: Option<Cartridge>| -> [u8; 32] {
        let mut sys = power_on(cartridge, JagStandard::Ntsc, ExecutionProfile::Play);
        assert!(
            run_until_jtok(&mut sys, FIELD_CLOCKS, 6).is_none(),
            "refused cartridge unexpectedly executed"
        );
        let dram = sys.jag_dram();
        assert_eq!(&dram[RESULT_BASE..RESULT_BASE + 0x64], &[0; 0x64]);
        assert_eq!(sys.machine.sys.bus.state.memcon1, 0x1861);
        assert_eq!(sys.machine.sys.board.tom.raster.clut(1), RASTER_WHITE);
        let bitmap = &dram[0x1_0000..0x1_0f00];
        assert!(bitmap.iter().any(|&byte| byte != 0), "refusal screen blank");
        Sha256::digest(bitmap).into()
    };

    let absent_screen = run_refusal(None);
    let blank_cart = Cartridge::parse(&vec![0xff; CART_LEN], CartridgeFormat::J64).unwrap();
    let blank_screen = run_refusal(Some(blank_cart));
    assert_eq!(absent_screen, blank_screen);

    let odd_screen = run_refusal(Some(build_cart(
        0xff,
        [0x04; 4],
        0x0080_2001,
        1,
        &HANDOFF_CODE,
    )));
    let below_screen = run_refusal(Some(build_cart(
        0xff,
        [0x04; 4],
        0x007f_fffe,
        1,
        &HANDOFF_CODE,
    )));
    let above_screen = run_refusal(Some(build_cart(
        0xff,
        [0x04; 4],
        0x00e0_0000,
        1,
        &HANDOFF_CODE,
    )));
    let empty_entry_screen = run_refusal(Some(build_cart(0xff, [0x04; 4], 0x0081_0000, 1, &[])));
    assert_eq!(odd_screen, below_screen);
    assert_eq!(odd_screen, above_screen);
    assert_eq!(odd_screen, empty_entry_screen);

    let gpu_only_screen = run_refusal(Some(build_cart(0xf8, [0x04; 4], 0x0081_0000, 1, &[])));

    assert_ne!(absent_screen, odd_screen);
    assert_ne!(absent_screen, gpu_only_screen);
    assert_ne!(odd_screen, gpu_only_screen);
}
