// SPDX-License-Identifier: MPL-2.0
//! Bit-exact parity tests comparing `SnesAvStage` Play fast path (`&mut ()`)
//! against the reference clock-by-clock slow path (`ForceSlow`).

use core::num::NonZeroU64;
use top_core::{
    System,
    snes::{
        Board, DebugObserver, DebugRequest, Snes, SnesAvStage, StopOutcome,
        board::PowerOnPolicy,
        cart::{GsuRevision, Mapper},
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

    let mut fast_stage = SnesAvStage::new();
    let mut slow_stage = SnesAvStage::new();
    let mut slow_obs = ForceSlow;

    for idx in 0..fields {
        assert!(matches!(
            fast_stage.run_field(&mut fast_sys, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(_)
        ));
        assert!(matches!(
            slow_stage.run_field(&mut slow_sys, DebugRequest::default(), &mut slow_obs),
            StopOutcome::Reached(_)
        ));
        let fast_pub = fast_stage.finish(&fast_sys).unwrap();
        let slow_pub = slow_stage.finish(&slow_sys).unwrap();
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
            positional_bytes(&fast_sys),
            positional_bytes(&slow_sys),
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
