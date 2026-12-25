// SPDX-License-Identifier: MPL-2.0
//! Bit-exact parity tests comparing `SnesAvStage` Play fast path (`&mut ()`)
//! against the reference clock-by-clock slow path (`ForceSlow`). A console with
//! an armed external latch takes the reference loop either way; there the pair
//! compares a quiet run, which skips the per-edge observer hooks, with one that
//! calls them.
//!
//! Every second field of the fast console carries profiling hooks, as a field
//! that the performance panel samples does.

use core::{cell::Cell, num::NonZeroU64};
use top_core::{
    System,
    profile::{Hooks, Stage},
    snes::{
        Board, BootMode, BusBeat, DebugObserver, DebugRequest, IplRequest, NecBoardSpec, NecBusMap,
        NecChip, NecDataEncoding, NecFirmwareInput, NecProgramEncoding, Snes, SnesAvStage,
        SnesDebugExt, SnesExt, SnesGunInput, SnesInputExt, SnesPeripheral, SnesStateExt, SpcCycle,
        StopOutcome,
        board::PowerOnPolicy,
        cart::{GsuRevision, Mapper},
        nec_pack_program_word, snes_nec_digest_firmware_pair,
    },
};
use top_time::Time;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const LOROM: Mapper = Mapper::LoRom {
    lower_rom: true,
    full_sram: false,
};

/// Guaranteed non-noop observer that forces `SnesAvStage` through `run_snes_with_hooks`.
struct ForceSlow;

impl DebugObserver for ForceSlow {}

/// Counts the work of one field, by stage.
#[derive(Clone, Copy)]
struct Work<'a>(&'a [Cell<u64>; Stage::ALL.len()]);

impl Hooks for Work<'_> {
    type Guard = ();

    fn scope(self, _: Stage) {}

    fn work(self, stage: Stage, count: u64) {
        let total = &self.0[stage as usize];
        total.set(total.get() + count);
    }
}

fn positional_bytes(sys: &System<Snes>) -> Vec<u8> {
    let mut scratch = sys.state_scratch();
    let mut buf = vec![0; sys.snes_positional_len()];
    sys.save_snes_positional(&mut buf, &mut scratch).unwrap();
    buf
}

fn push_write(code: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    code.extend([0xa9, value, 0x8d, lo, hi]);
}

fn push_wait_port(code: &mut Vec<u8>, port: u8, value: u8) {
    code.extend([0xa9, value, 0xcd, port, 0x21, 0xd0, 0xfb]);
}

fn push_ipl_cmd(code: &mut Vec<u8>, addr: u16, mode: u8, cmd: u8) {
    let [lo, hi] = addr.to_le_bytes();
    for (reg, byte) in [(0x2142, lo), (0x2143, hi), (0x2141, mode), (0x2140, cmd)] {
        push_write(code, reg, byte);
    }
    push_wait_port(code, 0x40, cmd);
}

fn push_upload(code: &mut Vec<u8>, addr: u16, cmd: u8, data: &[u8]) -> u8 {
    push_ipl_cmd(code, addr, 1, cmd);
    for (idx, &byte) in (0..=u8::MAX).cycle().zip(data) {
        push_write(code, 0x2141, byte);
        push_write(code, 0x2140, idx);
        push_wait_port(code, 0x40, idx);
    }
    u8::try_from(data.len() % 256)
        .unwrap()
        .wrapping_add(1)
        .max(1)
}

fn dsp_write(driver: &mut Vec<u8>, reg: u8, val: u8) {
    driver.extend([0x8f, reg, 0xf2, 0x8f, val, 0xf3]);
}

fn build_apu_setup(code: &mut Vec<u8>) {
    push_wait_port(code, 0x40, 0xaa);
    push_wait_port(code, 0x41, 0xbb);
    let sample = [0x93, 0x13, 0x57, 0x75, 0x31, 0xec, 0xa8, 0x8a, 0xce];
    let [lo, hi] = 0x0500u16.to_le_bytes();
    let next = push_upload(code, 0x0400, 0xcc, &[lo, hi, lo, hi]);
    let next = push_upload(code, 0x0500, next, &sample);
    let mut driver = Vec::new();
    dsp_write(&mut driver, 0x6c, 0x60);
    dsp_write(&mut driver, 0x0c, 0x70);
    dsp_write(&mut driver, 0x1c, 0x70);
    dsp_write(&mut driver, 0x5d, 0x04);
    dsp_write(&mut driver, 0x5c, 0x00);
    for (reg, val) in [
        (0, 0x30),
        (1, 0x1b),
        (2, 0x00),
        (3, 0x10),
        (4, 0x00),
        (5, 0x00),
        (7, 0x60),
    ] {
        dsp_write(&mut driver, reg, val);
    }
    dsp_write(&mut driver, 0x6c, 0x20);
    dsp_write(&mut driver, 0x4c, 0x01);
    driver.extend([0x8f, 0xa5, 0xf4, 0xab, 0x10, 0x2f, 0xfc]);
    let next = push_upload(code, 0x0200, next, &driver);
    push_ipl_cmd(code, 0x0200, 0, next);
    push_wait_port(code, 0x40, 0xa5);
}

fn build_rom_with(
    setup_video: impl FnOnce(&mut Vec<u8>, &mut [u8]),
    setup_tail: impl FnOnce(&mut Vec<u8>, &mut [u8]),
) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    let mut code = vec![0x78, 0xd8, 0xe2, 0x30]; // SEI / CLD / SEP #$30
    for (reg, val) in [(0x2100, 0x80), (0x4200, 0), (0x420c, 0), (0x420d, 0)] {
        push_write(&mut code, reg, val);
    }
    setup_video(&mut code, &mut rom);
    build_apu_setup(&mut code);
    setup_tail(&mut code, &mut rom);
    push_write(&mut code, 0x2100, 0x0f);
    code.extend([0xee, 0x01, 0x01, 0x80, 0xfb]); // INC $0101 / BRA -5
    rom[..code.len()].copy_from_slice(&code);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    rom.into_boxed_slice()
}

fn setup_mode1_dma(code: &mut Vec<u8>, _rom: &mut [u8]) {
    for (reg, val) in [
        (0x2115, 0x80),
        (0x2116, 0),
        (0x2117, 0),
        (0x4300, 0x09),
        (0x4301, 0x18),
        (0x4302, 0xff),
        (0x4303, 0xff),
        (0x4304, 0),
        (0x4305, 0),
        (0x4306, 0x08),
        (0x420b, 1),
        (0x2116, 0),
        (0x2117, 0),
        (0x2105, 1),
        (0x2107, 4),
        (0x210b, 0),
        (0x2121, 0),
        (0x212c, 1),
        (0x2133, 0),
    ] {
        push_write(code, reg, val);
    }
    for color in [0x0000u16, 0x03e0, 0x7c00] {
        for b in color.to_le_bytes() {
            push_write(code, 0x2122, b);
        }
    }
    for row in 0..8 {
        push_write(code, 0x2118, if row < 4 { 0xaa } else { 0x55 });
        push_write(code, 0x2119, if row < 4 { 0x55 } else { 0xaa });
    }
}

fn assert_fields_match(
    board: Board,
    mapper: Mapper,
    rom: Box<[u8]>,
    sram_len: usize,
    fields: usize,
    pad0: Option<u16>,
) {
    let mut fast_sys = System::snes_boot(
        board,
        mapper,
        rom.clone(),
        sram_len,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    let mut slow_sys = System::snes_boot(
        board,
        mapper,
        rom,
        sram_len,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    let _ = fast_sys.snes_pad(0, pad0);
    let _ = slow_sys.snes_pad(0, pad0);
    assert_systems_match(&mut fast_sys, &mut slow_sys, fields);
}

fn assert_systems_match(fast_sys: &mut System<Snes>, slow_sys: &mut System<Snes>, fields: usize) {
    let mut fast_stage = SnesAvStage::new();
    let mut slow_stage = SnesAvStage::new();
    let mut slow_obs = ForceSlow;

    for idx in 0..fields {
        let request = DebugRequest::default;
        let [fast_work, slow_work] =
            core::array::from_fn(|_| core::array::from_fn(|_| Cell::new(0)));
        let fast_run = if idx % 2 == 0 {
            fast_stage.run_field_with_hooks(fast_sys, request(), &mut (), Work(&fast_work))
        } else {
            fast_stage.run_field(fast_sys, request(), &mut ())
        };
        assert!(matches!(fast_run, StopOutcome::Reached(_)));
        let slow_run =
            slow_stage.run_field_with_hooks(slow_sys, request(), &mut slow_obs, Work(&slow_work));
        assert!(matches!(slow_run, StopOutcome::Reached(_)));
        if idx % 2 == 0 {
            assert_eq!(fast_work, slow_work, "field {idx} work");
            assert!(fast_work[Stage::SnesPpu as usize].get() > 0);
        }
        let fast_pub = fast_stage.finish(fast_sys).unwrap();
        let slow_pub = slow_stage.finish(slow_sys).unwrap();
        assert_eq!(fast_pub.video.info, slow_pub.video.info, "field {idx} info");
        assert_eq!(
            fast_pub.video_digest, slow_pub.video_digest,
            "field {idx} video_digest"
        );
        assert_eq!(
            fast_pub.audio_digest, slow_pub.audio_digest,
            "field {idx} audio_digest"
        );
        assert_eq!(fast_pub.audio, slow_pub.audio, "field {idx} pcm slice");
        assert_eq!(
            positional_bytes(fast_sys),
            positional_bytes(slow_sys),
            "field {idx} positional state"
        );
    }
}

#[test]
fn play_fast_matches_slow_lorom_apu_and_dma() {
    let rom = build_rom_with(setup_mode1_dma, |_, _| {});
    assert_fields_match(Board::Ntsc3Chip213, LOROM, rom, 0, 4, Some(0x1234));
}

#[test]
fn play_fast_matches_slow_hdma_mode7_irq_joypad_and_wai() {
    let rom = build_rom_with(
        |code, rom| {
            for (reg, val) in [
                (0x2115, 0x80),
                (0x2116, 0),
                (0x2117, 0),
                (0x2105, 7),
                (0x212c, 1),
                (0x211a, 0),
                (0x2131, 1),
                (0x2132, 0xe5),
            ] {
                push_write(code, reg, val);
            }
            for px in 0..16u8 {
                push_write(code, 0x2119, 1 + (px & 1));
            }
            let table_off = 0x4000usize;
            let mut table = Vec::new();
            table.push(0x80 | 0x40);
            for line in 0..64u8 {
                table.push(8 + (line & 7));
            }
            table.push(0);
            rom[table_off..table_off + table.len()].copy_from_slice(&table);
            let [lo, hi] = (0x8000u16 + 0x4000).to_le_bytes();
            for (reg, val) in [
                (0x4300, 0x00),
                (0x4301, 0x00),
                (0x4302, lo),
                (0x4303, hi),
                (0x4304, 0),
                (0x420c, 1),
            ] {
                push_write(code, reg, val);
            }
            for (reg, val) in [
                (0x4207, 0x80),
                (0x4208, 0x00),
                (0x4209, 0x20),
                (0x420a, 0x00),
                (0x4200, 0xb1),
            ] {
                push_write(code, reg, val);
            }
            rom[0x0500] = 0xad; // LDA $4211 (ack IRQ)
            rom[0x0501] = 0x11;
            rom[0x0502] = 0x42;
            rom[0x0503] = 0x40; // RTI
            rom[0x0510] = 0xad; // LDA $4210 (ack NMI)
            rom[0x0511] = 0x10;
            rom[0x0512] = 0x42;
            rom[0x0513] = 0x40; // RTI
            rom[0x7fea..0x7fec].copy_from_slice(&0x8510u16.to_le_bytes());
            rom[0x7fee..0x7ff0].copy_from_slice(&0x8500u16.to_le_bytes());
        },
        |code, _| {
            code.push(0x58); // CLI
            code.push(0xcb); // WAI
        },
    );
    assert_fields_match(Board::Ntsc3Chip213, LOROM, rom, 0, 4, Some(0x800f));
}

/// The post-DMA interrupt lock lasts one CPU cycle. A CPU asleep in `WAI`
/// completes none, and the lock must still end there.
#[test]
fn nmi_wakes_wai_after_hdma_ran_during_the_sleep() {
    const FIELDS: u8 = 5;
    let mut rom = vec![0u8; 0x8000];
    let mut code = vec![0x78, 0xd8, 0xe2, 0x30]; // SEI / CLD / SEP #$30
    for (reg, val) in [
        (0x2100, 0x0f),
        (0x4300, 0x00),
        (0x4301, 0x26), // WH0
        (0x4302, 0x00),
        (0x4303, 0x90),
        (0x4304, 0x00),
        (0x420c, 0x01),
        (0x4200, 0x80),
    ] {
        push_write(&mut code, reg, val);
    }
    code.extend([0xcb, 0xee, 0x11, 0x00, 0x80, 0xfa]); // WAI / INC $0011 / BRA -6
    rom[..code.len()].copy_from_slice(&code);
    // HDMA table: one byte per line, on more lines than the picture has.
    let mut table = Vec::new();
    for _ in 0..2 {
        table.push(0xff);
        table.extend(0..0x7f_u8);
    }
    table.push(0);
    rom[0x1000..0x1000 + table.len()].copy_from_slice(&table);
    // NMI: INC $0010 / LDA $4210 / RTI, in emulation mode.
    rom[0x0500..0x0507].copy_from_slice(&[0xee, 0x10, 0x00, 0xad, 0x10, 0x42, 0x40]);
    rom[0x7ffa..0x7ffc].copy_from_slice(&0x8500u16.to_le_bytes());
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let boot = || {
        System::snes_boot(
            Board::Ntsc3Chip213,
            LOROM,
            rom.clone().into_boxed_slice(),
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .unwrap()
    };
    let (mut fast, mut slow) = (boot(), boot());
    assert_systems_match(&mut fast, &mut slow, usize::from(FIELDS));
    for sys in [&fast, &slow] {
        assert_eq!(sys.snes_peek(0x7e_0010), Some(FIELDS), "NMIs taken");
        assert_eq!(sys.snes_peek(0x7e_0011), Some(FIELDS), "WAI wake-ups");
    }
}

#[test]
fn play_fast_matches_slow_warm_reset_non_tied_and_apu_tied() {
    let rom = build_rom_with(setup_mode1_dma, |_, _| {});
    // 39_375 is an exact NTSC master/APU tied edge (45_056 * 39_375 == 39_375 * 45_056).
    for reset_master in [25_001u64, 39_375] {
        let mut fast_sys = System::snes_boot(
            Board::Ntsc3Chip213,
            LOROM,
            rom.clone(),
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .unwrap();
        let mut slow_sys = System::snes_boot(
            Board::Ntsc3Chip213,
            LOROM,
            rom.clone(),
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .unwrap();
        assert!(fast_sys.snes_reset_at(Time::snes_master(reset_master)));
        assert!(slow_sys.snes_reset_at(Time::snes_master(reset_master)));

        let mut fast_stage = SnesAvStage::new();
        let mut slow_stage = SnesAvStage::new();
        let mut slow_obs = ForceSlow;
        let target = Time::snes_master(reset_master + 12_000);
        assert_eq!(
            fast_stage.run_to(&mut fast_sys, target, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(target)
        );
        assert_eq!(
            slow_stage.run_to(
                &mut slow_sys,
                target,
                DebugRequest::default(),
                &mut slow_obs
            ),
            StopOutcome::Reached(target)
        );
        let fast_prefix = fast_stage.snapshot_prefix().unwrap();
        let slow_prefix = slow_stage.snapshot_prefix().unwrap();
        assert_eq!(fast_prefix.spanned_reset, slow_prefix.spanned_reset);
        assert!(fast_prefix.spanned_reset);
        let fast_pub = fast_stage.finish(&fast_sys).unwrap();
        let slow_pub = slow_stage.finish(&slow_sys).unwrap();
        assert_eq!(fast_pub.audio, slow_pub.audio, "reset {reset_master} audio");
        assert_eq!(
            fast_pub.video.lines, slow_pub.video.lines,
            "reset {reset_master} video lines"
        );
        assert_eq!(
            positional_bytes(&fast_sys),
            positional_bytes(&slow_sys),
            "reset {reset_master} state"
        );
    }
}

#[test]
fn play_fast_matches_slow_sa1_and_superfx() {
    let mut sa1_rom = vec![0u8; 0x8000];
    let boot = [
        0x78, 0xa9, 0x00, 0x8d, 0x03, 0x22, 0xa9, 0xd1, 0x8d, 0x04, 0x22, 0xa9, 0x00, 0x8d, 0x00,
        0x22, 0x4c, 0x00, 0x80,
    ];
    let worker = [
        0xa9, 1, 0x8d, 0x2a, 0x22, 0xa9, 0x80, 0x8d, 0x27, 0x22, 0xe6, 0, 0xa5, 0, 0x8f, 0x00,
        0x00, 0x40, 0x80, 0xf6,
    ];
    sa1_rom[0x5000..0x5000 + boot.len()].copy_from_slice(&boot);
    sa1_rom[0x5100..0x5100 + worker.len()].copy_from_slice(&worker);
    let mut base_code = vec![0x78, 0xd8, 0xe2, 0x30];
    setup_mode1_dma(&mut base_code, &mut sa1_rom);
    build_apu_setup(&mut base_code);
    push_write(&mut base_code, 0x2100, 0x0f);
    base_code.extend([0xee, 0x01, 0x01, 0x80, 0xfb]);
    sa1_rom[..base_code.len()].copy_from_slice(&base_code);
    sa1_rom[0x7fd5..0x7fda].copy_from_slice(&[0x23, 0x34, 5, 3, 1]);
    sa1_rom[0x7ffc..0x7ffe].copy_from_slice(&0xd000u16.to_le_bytes());
    assert_fields_match(
        Board::Ntsc3Chip213,
        Mapper::Sa1 { battery: false },
        sa1_rom.into_boxed_slice(),
        0x2000,
        3,
        Some(0),
    );

    let gsu_rom = build_rom_with(setup_mode1_dma, |code, _| {
        let mut gsu = [0x01; 32];
        let routine = [
            0xa0, 1, 0x4e, 0xa1, 0, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0x4c, 0xa1, 0, 0x3d,
            0x4c, 0x05, 0xf0, 0x01,
        ];
        gsu[..routine.len()].copy_from_slice(&routine);
        for (reg, byte) in (0x3100..).zip(gsu) {
            push_write(code, reg, byte);
        }
        push_write(code, 0x303a, 8);
        push_write(code, 0x301e, 0);
        push_write(code, 0x301f, 0);
    });
    assert_fields_match(
        Board::Ntsc3Chip213,
        Mapper::SuperFx {
            revision: GsuRevision::Gsu2,
            battery: false,
        },
        gsu_rom,
        0x8000,
        3,
        Some(0),
    );
}

#[test]
fn play_fast_matches_slow_pal_setini_and_mid_field_cuts() {
    let rom = build_rom_with(setup_mode1_dma, |code, _| {
        push_write(code, 0x2133, 0x0c);
    });
    assert_fields_match(Board::Pal3Chip213, LOROM, rom.clone(), 0, 3, Some(0));

    let cuts = [
        Time::snes_master(90_000),
        Time::snes_apu(150_000),
        Time::snes_master(210_000),
        Time::snes_apu(310_000),
        Time::snes_master(360_000),
    ];
    let mut fast_sys = System::snes_boot(
        Board::Ntsc3Chip213,
        LOROM,
        rom.clone(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    let mut slow_sys = System::snes_boot(
        Board::Ntsc3Chip213,
        LOROM,
        rom,
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    let mut fast_stage = SnesAvStage::new();
    let mut slow_stage = SnesAvStage::new();
    let mut slow_obs = ForceSlow;
    for cut in cuts {
        assert!(matches!(
            fast_stage.run_to(&mut fast_sys, cut, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(_)
        ));
        assert!(matches!(
            slow_stage.run_to(&mut slow_sys, cut, DebugRequest::default(), &mut slow_obs),
            StopOutcome::Reached(_)
        ));
        assert_eq!(
            positional_bytes(&fast_sys),
            positional_bytes(&slow_sys),
            "cut {cut:?} state"
        );
    }
    let fast_pub = fast_stage.finish(&fast_sys).unwrap();
    let slow_pub = slow_stage.finish(&slow_sys).unwrap();
    assert_eq!(fast_pub.video_digest, slow_pub.video_digest);
    assert_eq!(fast_pub.audio_digest, slow_pub.audio_digest);
    assert_eq!(fast_pub.audio, slow_pub.audio);
}

fn setup_mode1_multilayer(code: &mut Vec<u8>) {
    for (reg, val) in [
        (0x2115, 0x80),
        (0x2105, 0x09), // Mode 1 + BG3 priority boost
        (0x2107, 0x04), // BG1 map at $0400
        (0x2108, 0x08), // BG2 map at $0800
        (0x2109, 0x0c), // BG3 map at $0C00
        (0x210b, 0x00),
        (0x210c, 0x00),
        (0x2101, 0x00),
        (0x212c, 0x17), // BG1 + BG2 + BG3 + OBJ
        (0x212d, 0x00),
        (0x2130, 0x00),
        (0x2131, 0x00),
        (0x2133, 0x00),
    ] {
        push_write(code, reg, val);
    }
    // Non-zero fine horizontal scroll on all three BGs (BG1=5, BG2=3, BG3=7).
    for (reg, fine) in [(0x210d, 5u8), (0x210f, 3), (0x2111, 7)] {
        push_write(code, reg, fine);
        push_write(code, reg, 0);
    }
    // Tile 1 character data at word $0010..$001F (also populates Mode 7 tile data).
    for (reg, val) in [(0x2116, 0x10), (0x2117, 0x00)] {
        push_write(code, reg, val);
    }
    for row in 0..16u8 {
        push_write(code, 0x2118, row.wrapping_mul(17) ^ 0x5a);
        push_write(code, 0x2119, row.wrapping_mul(31) ^ 0xa5);
    }
    // Map entries (tile 1, distinct palettes and priority bits) for BG1/BG2/BG3.
    for (map_hi, attr) in [(0x04u8, 0x00u8), (0x08, 0x24), (0x0c, 0x20)] {
        push_write(code, 0x2116, 0x00);
        push_write(code, 0x2117, map_hi);
        for _ in 0..32 {
            push_write(code, 0x2118, 0x01);
            push_write(code, 0x2119, attr);
        }
    }
    // CGRAM backdrop, BG palettes, and OBJ palette 4 (eligible for math).
    for (idx, color) in [
        (0x00u8, 0x0421u16),
        (0x01, 0x03e0),
        (0x11, 0x7c00),
        (0x81, 0x001f),
        (0xc1, 0x7fff),
    ] {
        push_write(code, 0x2121, idx);
        for byte in color.to_le_bytes() {
            push_write(code, 0x2122, byte);
        }
    }
    // One visible sprite at (4, 2), tile 1, priority 2, palette 4.
    for (reg, val) in [
        (0x2102, 0x00),
        (0x2103, 0x00),
        (0x2104, 4),
        (0x2104, 2),
        (0x2104, 1),
        (0x2104, 0x28),
    ] {
        push_write(code, reg, val);
    }
}

fn build_mode7_switch_nmi() -> Vec<u8> {
    let mut nmi = vec![
        0x48, // PHA
        0xad, 0x10, 0x42, // LDA $4210 (ack NMI)
        0xe6, 0x00, // INC $00
        0xa5, 0x00, // LDA $00
        0xc9, 0x02, // CMP #$02
        0xd0, 0x00, // BNE skip (patched below)
    ];
    let branch_patch = nmi.len() - 1;
    let body_start = nmi.len();
    for (reg, val) in [
        (0x2105, 0x07u8), // Mode 7
        (0x212c, 0x11),   // BG1 + OBJ
        (0x211a, 0x03),   // H+V flip
        (0x211b, 0x80),
        (0x211b, 0x01), // M7A = $0180
        (0x211c, 0x40),
        (0x211c, 0x00), // M7B = $0040
        (0x211d, 0xc0),
        (0x211d, 0xff), // M7C = -$0040
        (0x211e, 0x00),
        (0x211e, 0x01), // M7D = $0100
        (0x211f, 0x40),
        (0x211f, 0x00), // M7X = 64
        (0x2120, 0x20),
        (0x2120, 0x00), // M7Y = 32
        (0x2130, 0x00), // Fixed-color math
        (0x2131, 0x61), // Half + add on BG1 and backdrop
        (0x2132, 0xe7), // Fixed color RGB(7, 7, 7)
    ] {
        push_write(&mut nmi, reg, val);
    }
    nmi[branch_patch] = u8::try_from(nmi.len() - body_start).unwrap();
    nmi.extend([0x68, 0x40]); // PLA / RTI
    nmi
}

#[test]
fn play_fast_matches_slow_mode1_multilayer_mode7_flip_and_hirom() {
    let mut rom = vec![0u8; 0x1_0000];
    let mut code = vec![0x78, 0xd8, 0xe2, 0x30]; // SEI / CLD / SEP #$30
    for (reg, val) in [(0x2100, 0x80), (0x4200, 0), (0x420c, 0), (0x420d, 0)] {
        push_write(&mut code, reg, val);
    }
    setup_mode1_multilayer(&mut code);
    push_write(&mut code, 0x0000, 0x00);
    push_write(&mut code, 0x2100, 0x0f);
    push_write(&mut code, 0x4200, 0x80); // Enable NMI to switch to Mode 7 on field 2.
    code.extend([0xee, 0x01, 0x01, 0x80, 0xfb]); // INC $0101 / BRA -5
    rom[0x8000..0x8000 + code.len()].copy_from_slice(&code);

    let nmi = build_mode7_switch_nmi();
    rom[0x9000..0x9000 + nmi.len()].copy_from_slice(&nmi);
    rom[0xffea..0xffec].copy_from_slice(&0x9000u16.to_le_bytes());
    rom[0xfffa..0xfffc].copy_from_slice(&0x9000u16.to_le_bytes());
    rom[0xfffc..0xfffe].copy_from_slice(&0x8000u16.to_le_bytes());

    assert_fields_match(
        Board::Ntsc3Chip213,
        Mapper::HiRom,
        rom.into_boxed_slice(),
        0,
        4,
        Some(0),
    );
}

/// DSP-1 on the light fixture. The microprogram publishes a word and loops
/// without the self-poll that the board skips, so every instruction executes.
/// The S-CPU reads the data port while it runs. `reference_loop` arms an external
/// latch on a line that no field has, which keeps the console in that loop.
fn boot_dsp1(reference_loop: bool) -> System<Snes> {
    let rom = build_rom_with(setup_mode1_dma, |code, _| {
        for _ in 0..8 {
            code.extend([0xaf, 0x00, 0x80, 0x30, 0x8d, 0x10, 0x00]); // LDA $308000 / STA $0010
        }
    });
    let chip = NecChip::Dsp1;
    let mut program = vec![0; chip.prog_bytes()];
    // LD DR,#$1234 / NOP / NOP / JMP 0
    let words = [
        (3 << 22) | (0x1234 << 6) | 6,
        0,
        0,
        (2 << 22) | (0x100 << 13),
    ];
    for (slot, word) in program.chunks_exact_mut(3).zip(words) {
        slot.copy_from_slice(&nec_pack_program_word(word));
    }
    let data = vec![0; chip.data_bytes()];
    let pair = snes_nec_digest_firmware_pair("mock", "mock-program", "mock-data", &program, &data);
    let mut sys = System::snes_boot_with_nec_pair(
        Board::Ntsc3Chip213,
        NecBoardSpec {
            chip,
            bus_map: NecBusMap::LoRomUpper,
            mapper: Mapper::LoRom {
                lower_rom: false,
                full_sram: false,
            },
            sram_bytes: 0,
            pcb: None,
        },
        rom,
        &pair,
        NecFirmwareInput::Split {
            program: Some(&program),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&data),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    let _ = sys.snes_pad(0, Some(0));
    if reference_loop {
        assert!(sys.snes_schedule_external_latch(312, 0));
    }
    sys
}

#[test]
fn play_fast_matches_slow_dsp1() {
    let (mut fast, mut slow) = (boot_dsp1(false), boot_dsp1(false));
    assert_systems_match(&mut fast, &mut slow, 4);
    assert_eq!(fast.snes_nec_registers().unwrap().dr, 0x1234);
}

/// The chip accesses run once, before the endless loop of the light fixture.
fn assert_chip_board_matches(
    mapper: Mapper,
    sram_len: usize,
    rom_len: usize,
    chip: impl FnOnce(&mut Vec<u8>),
) {
    let image = build_rom_with(setup_mode1_dma, |code, _| chip(code));
    // The same 32 KiB in every half bank, whichever way the board wires it.
    let rom: Vec<u8> = image.iter().copied().cycle().take(rom_len).collect();
    let board = Board::Ntsc3Chip213;
    assert_fields_match(board, mapper, rom.into(), sram_len, 3, Some(0));
}

fn push_copy(code: &mut Vec<u8>, from: u16, to: u16) {
    let ([from_lo, from_hi], [to_lo, to_hi]) = (from.to_le_bytes(), to.to_le_bytes());
    code.extend([0xad, from_lo, from_hi, 0x8d, to_lo, to_hi]); // LDA from / STA to
}

#[test]
fn play_fast_matches_slow_obc1() {
    for mirrors in [false, true] {
        assert_chip_board_matches(Mapper::Obc1 { mirrors }, 0x2000, 0x1_0000, |code| {
            for (reg, value) in [
                (0x7ff5, 0),
                (0x7ff6, 3),
                (0x7ff0, 0x12),
                (0x7ff1, 0x34),
                (0x7ff2, 0x56),
                (0x7ff3, 0x78),
                (0x7ff4, 0xff),
            ] {
                push_write(code, reg, value);
            }
            for (from, to) in (0x7ff0..0x7ff8).zip(0x0010..) {
                push_copy(code, from, to);
            }
        });
    }
}

#[test]
fn play_fast_matches_slow_sdd1_banks_and_dma_snoop() {
    assert_chip_board_matches(Mapper::Sdd1, 0, 0x20_0000, |code| {
        for (reg, value) in [(0x4806, 1), (0x4807, 0)] {
            push_write(code, reg, value);
        }
        code.extend([0xaf, 0x34, 0x12, 0xe0, 0x8d, 0x10, 0x00]); // LDA $e01234 / STA $0010
        for (reg, value) in [
            (0x2181, 0x00),
            (0x2182, 0x03),
            (0x2183, 0x00),
            (0x4300, 0x08),
            (0x4301, 0x80),
            (0x4302, 0x00),
            (0x4303, 0x20),
            (0x4304, 0xc0),
            (0x4305, 0x40),
            (0x4306, 0x00),
            (0x4800, 0x01),
            (0x4801, 0x01),
            (0x420b, 0x01),
        ] {
            push_write(code, reg, value);
        }
        push_copy(code, 0x4801, 0x0011);
    });
}

#[test]
fn play_fast_matches_slow_spc7110_without_a_clock() {
    assert_chip_board_matches(Mapper::Spc7110 { rtc: false }, 0x2000, 0x20_0000, |code| {
        for (reg, value) in [
            (0x4820, 0x34),
            (0x4821, 0x12),
            (0x4824, 0x07),
            (0x4825, 0x00),
            (0x4831, 0x01),
        ] {
            push_write(code, reg, value);
        }
        for (from, to) in (0x4828..0x4830).zip(0x0010..) {
            push_copy(code, from, to);
        }
        code.extend([0xaf, 0x34, 0x12, 0xd0, 0x8d, 0x18, 0x00]); // LDA $d01234 / STA $0018
    });
}

/// The gun latches the counters while the CPU strobes the ports, reads the
/// counters back and moves bit 7 of `$4201`, which gates the latch.
#[test]
fn play_fast_matches_slow_light_guns() {
    let rom = build_rom_with(setup_mode1_dma, |code, _| {
        push_write(code, 0x2100, 0x0f);
        push_write(code, 0x4200, 1);
        let start = code.len();
        push_write(code, 0x4016, 1);
        push_write(code, 0x4016, 0);
        for (from, to) in (0x213c..0x2140).zip(0x0010..) {
            push_copy(code, from, to);
        }
        code.extend([0xee, 0x20, 0x00]); // INC $0020
        push_copy(code, 0x0020, 0x4201);
        let back = u8::try_from(256 - (code.len() + 2 - start)).unwrap();
        code.extend([0x80, back]); // BRA start
    });
    for kind in [
        SnesPeripheral::SuperScope,
        SnesPeripheral::Justifier,
        SnesPeripheral::DualJustifier,
    ] {
        let boot = || {
            let mut sys = System::snes_boot(
                Board::Ntsc3Chip213,
                LOROM,
                rom.clone(),
                0,
                PowerOnPolicy::Zeroed,
                INSTANCE,
            )
            .unwrap();
            assert!(sys.snes_set_peripheral(1, kind));
            for (secondary, aim) in [(false, [128, 100]), (true, [40, 180])] {
                let input = SnesGunInput {
                    aim: Some(aim),
                    buttons: 1,
                };
                let accepted = sys.snes_gun(secondary, input);
                assert_eq!(
                    accepted,
                    !secondary || kind == SnesPeripheral::DualJustifier
                );
            }
            sys
        };
        assert_systems_match(&mut boot(), &mut boot(), 6);
    }
}

#[test]
fn quiet_reference_run_matches_the_observed_loop() {
    let (mut quiet, mut observed) = (boot_dsp1(true), boot_dsp1(true));
    assert_systems_match(&mut quiet, &mut observed, 4);
    assert_eq!(quiet.snes_nec_registers().unwrap().dr, 0x1234);
}

/// Counts every hook that a quiet run skips.
#[derive(Debug, Default, Eq, PartialEq)]
struct Heard {
    master_edges: u64,
    apu_edges: u64,
    strobes: u64,
    accesses: u64,
    apu_cycles: u64,
    cpu_checks: Cell<u64>,
    apu_checks: Cell<u64>,
    nec_checks: Cell<u64>,
}

impl DebugObserver for Heard {
    fn edge(&mut self, at: Time) {
        if at.domain == top_time::DomainId::SnesMaster {
            self.master_edges += 1;
        } else {
            self.apu_edges += 1;
        }
    }

    fn bus(&mut self, _: BusBeat) {
        self.strobes += 1;
    }

    fn cpu_access(&mut self, _: BusBeat) -> bool {
        self.accesses += 1;
        false
    }

    fn apu_cycle(&mut self, _: Time, _: SpcCycle) {
        self.apu_cycles += 1;
    }

    fn cpu_execute(&self, _: u32) -> bool {
        self.cpu_checks.set(self.cpu_checks.get() + 1);
        false
    }

    fn apu_execute(&self, _: u16) -> bool {
        self.apu_checks.set(self.apu_checks.get() + 1);
        false
    }

    fn nec_execute(&self, _: u16) -> bool {
        self.nec_checks.set(self.nec_checks.get() + 1);
        false
    }
}

/// A tool armed in the middle of a played field must hear everything from that
/// cut on, whatever ran before it.
#[test]
fn an_observer_armed_after_a_quiet_run_hears_every_hook() {
    const CUT: u64 = 150_000;
    const END: u64 = 170_000;
    let listen = |reference_loop: bool, before: &mut dyn DebugObserver| {
        let mut sys = boot_dsp1(reference_loop);
        let mut stage = SnesAvStage::new();
        let mut run = |target, observer: &mut dyn DebugObserver| {
            assert!(matches!(
                stage.run_to(
                    &mut sys,
                    Time::snes_master(target),
                    DebugRequest::default(),
                    observer
                ),
                StopOutcome::Reached(_)
            ));
        };
        run(CUT, before);
        let mut heard = Heard::default();
        run(END, &mut heard);
        heard
    };
    // Without the latch, the quiet part runs in the Play fast path.
    for reference_loop in [false, true] {
        let heard = listen(reference_loop, &mut ());
        assert_eq!(heard, listen(reference_loop, &mut ForceSlow));
        assert_eq!(heard.master_edges, END - CUT);
        for count in [
            heard.apu_edges,
            heard.strobes,
            heard.accesses,
            heard.apu_cycles,
            heard.cpu_checks.get(),
            heard.apu_checks.get(),
            heard.nec_checks.get(),
        ] {
            assert_ne!(count, 0, "{heard:?}");
        }
    }
}
