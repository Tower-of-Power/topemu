// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_6502::DebugRegister;
use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent, Reservation};
use top_time::{DomainId, NesTimebase, NesTimingProfile, Time};

use super::*;
use crate::{Inspect, Play, Rewind, RuleMatch, RunOutcome, StopSite, System, TableKind};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

/// Edit the machine behind its bus, at the current cut.
pub(super) fn tamper<T>(system: &mut System<Nes>, op: impl FnOnce(&mut NesMachine) -> T) -> T {
    system.access(&owner::KEY).with_auxiliary(op)
}

/// Build a synthetic 16 KiB NROM-128 iNES 1.0 image from authored 6502 code placed at `$C000`.
/// Zero copyrighted bytes.
fn make_nrom128(
    code_at_c000: &[u8],
    nmi_vector: u16,
    reset_vector: u16,
    irq_vector: u16,
    vertical_mirror: bool,
    with_chr_rom: bool,
) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384]; // NOP fill
    prg[..code_at_c000.len()].copy_from_slice(code_at_c000);
    let write_vec = |buf: &mut [u8], addr: u16, target: u16| {
        let off = usize::from(addr - 0xc000);
        let [lo, hi] = target.to_le_bytes();
        buf[off] = lo;
        buf[off + 1] = hi;
    };
    write_vec(&mut prg, 0xfffa, nmi_vector);
    write_vec(&mut prg, 0xfffc, reset_vector);
    write_vec(&mut prg, 0xfffe, irq_vector);

    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1; // 1 x 16 KiB PRG-ROM
    header[5] = u8::from(with_chr_rom); // 0 = CHR-RAM, 1 = 8 KiB CHR-ROM
    header[6] = u8::from(vertical_mirror);

    let mut image = Vec::with_capacity(16 + prg.len() + if with_chr_rom { 8_192 } else { 0 });
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    if with_chr_rom {
        let mut chr = vec![0u8; 8_192];
        for (i, byte) in chr.iter_mut().enumerate() {
            *byte = u8::try_from(i & 0xff).unwrap_or(0);
        }
        image.extend_from_slice(&chr);
    }
    image
}

/// Build an NROM-256 (32 KiB PRG-ROM) iNES 1.0 image with code at `$8000` and `$C000`.
fn make_nrom256(code_at_8000: &[u8], upper_code: &[u8], reset_vector: u16) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 32_768];
    prg[..code_at_8000.len()].copy_from_slice(code_at_8000);
    prg[16_384..16_384 + upper_code.len()].copy_from_slice(upper_code);
    let [lo, hi] = reset_vector.to_le_bytes();
    prg[0x7ffc] = lo;
    prg[0x7ffd] = hi;
    let mut image = Vec::with_capacity(16 + 32_768 + 8_192);
    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 2; // 32 KiB PRG-ROM
    header[5] = 1; // 8 KiB CHR-ROM
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image.extend_from_slice(&vec![0x5a_u8; 8_192]);
    image
}

fn run_to(sys: &mut System<Nes>, target: u64) {
    let mut slot = sys.slot();
    assert_eq!(
        sys.run_until(&mut Play, Time::nes(target), &mut slot),
        RunOutcome::Reached(Time::nes(target))
    );
}

#[test]
fn timebase_constants_and_bounds_cover_all_profiles() {
    assert_eq!(DomainId::Nes as u8, 12);
    assert_eq!(NesTimebase::NTSC.cpu_ticks(), 24);
    assert_eq!(NesTimebase::NTSC.ppu_dot_ticks(), 8);
    assert_eq!(NesTimebase::NTSC.apu_ticks(), 48);
    assert_eq!(NesTimebase::NTSC.full_frame_ticks(), 714_736);
    assert_eq!(NesTimebase::NTSC.short_frame_ticks(), Some(714_728));
    assert_eq!(NesTimebase::PAL.cpu_ticks(), 32);
    assert_eq!(NesTimebase::PAL.ppu_dot_ticks(), 10);
    assert_eq!(NesTimebase::PAL.full_frame_ticks(), 1_063_920);
    assert_eq!(NesTimebase::PAL.short_frame_ticks(), None);
    assert_eq!(NesTimebase::DENDY.cpu_ticks(), 30);
    assert_eq!(NesTimebase::DENDY.vblank_start_line(), 291);
    assert_eq!(
        NesTimebase::NTSC.reference_bounds(Time::md(0), Time::nes(24)),
        None
    );
    assert_eq!(
        NesTimebase::NTSC.reference_bounds(Time::nes(24), Time::nes(8)),
        None
    );
    assert_eq!(
        NesTimebase::NTSC.reference_bounds(Time::nes(0), Time::nes(NesTimebase::HORIZON)),
        None
    );
}

#[test]
fn power_on_ram_patterns_are_deterministic_and_preserved_on_warm_reset() {
    let rom = make_nrom128(&[0x4c, 0x00, 0xc0], 0xc000, 0xc000, 0xc000, false, false);

    let mut cfg_zero = NesConfig::ntsc();
    cfg_zero.ram_pattern = PowerOnRamPattern::AllZero;
    let sys_zero = System::<Nes>::nes_power_on(cfg_zero, &rom, INSTANCE).unwrap();
    assert_eq!(sys_zero.peek_cpu(0x0000), 0x00);
    assert_eq!(sys_zero.peek_cpu(0x07ff), 0x00);

    let mut cfg_ff = NesConfig::ntsc();
    cfg_ff.ram_pattern = PowerOnRamPattern::AllFf;
    let sys_ff = System::<Nes>::nes_power_on(cfg_ff, &rom, INSTANCE).unwrap();
    assert_eq!(sys_ff.peek_cpu(0x0000), 0xff);
    assert_eq!(sys_ff.peek_cpu(0x07ff), 0xff);

    let mut cfg_alt = NesConfig::ntsc();
    cfg_alt.ram_pattern = PowerOnRamPattern::Alternating4Bytes;
    let sys_alt = System::<Nes>::nes_power_on(cfg_alt, &rom, INSTANCE).unwrap();
    assert_eq!(sys_alt.peek_cpu(0x0000), 0x00);
    assert_eq!(sys_alt.peek_cpu(0x0003), 0x00);
    assert_eq!(sys_alt.peek_cpu(0x0004), 0xff);
    assert_eq!(sys_alt.peek_cpu(0x0007), 0xff);

    let mut cfg_det = NesConfig::ntsc();
    cfg_det.ram_pattern = PowerOnRamPattern::DeterministicPattern(0x1234_5678_9abc_def0);
    let mut sys_a = System::<Nes>::nes_power_on(cfg_det, &rom, INSTANCE).unwrap();
    let sys_b = System::<Nes>::nes_power_on(cfg_det, &rom, INSTANCE).unwrap();
    for addr in 0..0x0800u16 {
        assert_eq!(sys_a.peek_cpu(addr), sys_b.peek_cpu(addr));
    }
    let sample_byte = sys_a.peek_cpu(0x0123);
    run_to(&mut sys_a, 240);
    sys_a.nes_reset();
    assert_eq!(sys_a.peek_cpu(0x0123), sample_byte);
}

#[test]
fn nrom_validation_accepts_valid_images_and_refuses_foreign_and_malformed() {
    let rom128 = make_nrom128(&[0x4c, 0x00, 0xc0], 0xc000, 0xc000, 0xc000, true, true);
    let cart128 = NromCart::from_ines(&rom128, NromPrgRamPolicy::HeaderOnly).unwrap();
    assert_eq!(cart128.prg_len(), 16_384);
    assert_eq!(cart128.mirroring(), Mirroring::Vertical);
    assert!(!cart128.has_chr_ram());
    assert_eq!(cart128.peek_prg(0x8000), cart128.peek_prg(0xc000));
    assert_eq!(cart128.peek_prg(0x6000), None);

    let rom256 = make_nrom256(&[0xa9, 0x42], &[0xa9, 0x99], 0x8000);
    let cart256 = NromCart::from_ines(&rom256, NromPrgRamPolicy::Always8KiB).unwrap();
    assert_eq!(cart256.prg_len(), 32_768);
    assert_eq!(cart256.peek_prg(0x8001), Some(0x42));
    assert_eq!(cart256.peek_prg(0xc001), Some(0x99));
    assert_eq!(cart256.prg_ram_len(), 8_192);

    // Too short & invalid magic.
    assert_eq!(
        NromCart::from_ines(&[0u8; 8], NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::TooShort)
    );
    let mut bad_magic = rom128.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        NromCart::from_ines(&bad_magic, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::InvalidMagic)
    );

    // Non-zero mapper refused.
    let mut mmc1 = rom128.clone();
    mmc1[6] |= 0x10;
    assert_eq!(
        NromCart::from_ines(&mmc1, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::UnsupportedMapper { mapper: 1 })
    );

    // Trainer refused.
    let mut trainer = rom128.clone();
    trainer[6] |= 0x04;
    assert_eq!(
        NromCart::from_ines(&trainer, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::TrainerNotSupported)
    );

    // Vs. System & PlayChoice-10 refused.
    let mut vs = rom128.clone();
    vs[7] = 0x01;
    assert_eq!(
        NromCart::from_ines(&vs, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::UnsupportedConsole { kind: 1 })
    );
    let mut pc10 = rom128.clone();
    pc10[7] = 0x02;
    assert_eq!(
        NromCart::from_ines(&pc10, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::UnsupportedConsole { kind: 2 })
    );

    // Truncated and oversized refused.
    assert!(matches!(
        NromCart::from_ines(&rom128[..rom128.len() - 1], NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::TruncatedImage { .. })
    ));
    let mut oversized = rom128;
    oversized.push(0x00);
    assert!(matches!(
        NromCart::from_ines(&oversized, NromPrgRamPolicy::HeaderOnly).err(),
        Some(NromLoadError::OversizedImage { .. })
    ));
}

#[test]
fn nes001_reset_resets_ppu_while_famicom_keeps_ppu_running() {
    let rom = make_nrom128(&[0x4c, 0x00, 0xc0], 0xc000, 0xc000, 0xc000, false, false);
    let past_warmup = NesTimebase::NTSC.full_frame_ticks();

    let mut nes001 =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::Nes001), &rom, INSTANCE)
            .unwrap();
    run_to(&mut nes001, past_warmup);
    assert!(nes001.raster_position().frame >= 1);
    nes001.nes_reset();
    assert_eq!(nes001.raster_position().line, 0);
    assert_eq!(nes001.raster_position().dot, 0);
    assert_eq!(nes001.raster_position().frame, 0);

    let mut famicom =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::FamicomRf), &rom, INSTANCE)
            .unwrap();
    run_to(&mut famicom, past_warmup);
    let before = famicom.raster_position();
    assert!(before.frame >= 1);
    famicom.nes_reset();
    assert_eq!(famicom.raster_position(), before);
}

#[test]
fn ppu_warmup_inhibits_ctrl_mask_scroll_addr_until_first_prerender() {
    // Write $2000 = $80, $2001 = $18, $2005 = $12, $2006 = $20 immediately after reset,
    // then spin in place. During warm-up those writes must be ignored while I/O latch updates.
    // After warm-up, jump via a flag in $00 to re-write $2000 = $80 and $2006 = $21/$34.
    let code: &[u8] = &[
        0xa9, 0x80, 0x8d, 0x00, 0x20, // LDA #$80; STA $2000 (inhibited)
        0xa9, 0x18, 0x8d, 0x01, 0x20, // LDA #$18; STA $2001 (inhibited)
        0xa9, 0x12, 0x8d, 0x05, 0x20, // LDA #$12; STA $2005 (inhibited, w stays 0)
        0xa9, 0x21, 0x8d, 0x06, 0x20, // LDA #$21; STA $2006 (inhibited)
        0x4c, 0x14, 0xc0, // JMP $C014 (spin)
    ];
    let rom = make_nrom128(code, 0xc014, 0xc000, 0xc014, false, false);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    run_to(&mut sys, 24 * 40);
    // Warm-up still active on line 0: PPUCTRL/PPUMASK/w unaffected, I/O latch captured $21.
    assert_eq!(sys.peek_cpu(0x2000), 0x21);
    assert!(sys.machine().ppu.state.in_warm_up());
    assert_eq!(sys.machine().ppu.state.ctrl, 0x00);
    assert_eq!(sys.machine().ppu.state.mask, 0x00);
    assert!(!sys.machine().ppu.state.write_toggle());

    // Advance past first pre-render dot 0 (261 * 341 * 8 = 712,008 ticks).
    run_to(&mut sys, 712_016);
    assert!(!sys.machine().ppu.state.in_warm_up());
}

#[test]
fn ppu_vblank_set_clear_suppression_race_and_nmi_edge() {
    // Spin loop at $C000; NMI handler at $C100 increments $0010 and returns via RTI.
    let mut code = vec![0xea_u8; 0x120];
    // $C000: wait loop; after warm-up we poke $2000 = $80 or run code that enables NMI.
    let main: &[u8] = &[
        0x4c, 0x00, 0xc0, // $C000: JMP $C000
    ];
    code[..main.len()].copy_from_slice(main);
    let nmi: &[u8] = &[
        0xe6, 0x10, // $C100: INC $10
        0x40, // $C102: RTI
    ];
    code[0x100..0x100 + nmi.len()].copy_from_slice(nmi);

    let rom = make_nrom128(&code, 0xc100, 0xc000, 0xc100, false, false);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();

    // Advance just past first VBlank (line 241 dot 1 = 657,456 ticks).
    let vbl_set_tick = (241u64 * 341 + 1) * 8;
    run_to(&mut sys, vbl_set_tick);
    assert!(!sys.raster_position().vblank);
    run_to(&mut sys, vbl_set_tick + 8);
    assert!(sys.raster_position().vblank);

    // Pre-render dot 1 (line 261 dot 1 = 712,016 ticks) clears VBlank.
    let vbl_clear_tick = (261u64 * 341 + 1) * 8;
    run_to(&mut sys, vbl_clear_tick + 8);
    assert!(!sys.raster_position().vblank);
    assert!(!sys.machine().ppu.state.in_warm_up());

    // Enable NMI ($2000 = $80) during active display, then advance across next VBlank -> NMI fires.
    tamper(&mut sys, |m| {
        m.ppu
            .write_reg(0x2000, 0x80, NesTimingProfile::Ntsc, &mut m.cart);
    });
    let next_vbl = sys.next_frame_cut().edge;
    run_to(&mut sys, next_vbl + 24 * 20);
    assert_eq!(sys.peek_cpu(0x0010), 1);

    // Test $2002 dot-0 suppression race directly on PPU register shell.
    let cart = NromCart::from_ines(&rom, NromPrgRamPolicy::HeaderOnly).unwrap();
    let mut ppu = super::ppu_regs::PpuRegs::cold(Mirroring::Horizontal);
    ppu.state.flags = 0; // clear warm-up
    ppu.state.ctrl = 0x80; // enable NMI
    ppu.state.line = 241;
    ppu.state.dot = 0;
    // Execute dot (241, 0): current_dot_position becomes (241, 0).
    let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    let status_dot0 = ppu.read_reg(0x2002, NesTimingProfile::Ntsc, &cart);
    assert_eq!(status_dot0 & 0x80, 0);
    // Next dot (241, 1) and (241, 2) must keep VBlank and NMI suppressed.
    let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    assert!(!ppu.state.vblank());
    assert!(!ppu.state.nmi_low());

    // Test $2000.7 0->1 while VBlank is already set immediately pulls /NMI low.
    let mut cart_mut = cart;
    ppu.state.line = 242;
    ppu.state.dot = 0;
    ppu.state.ctrl = 0x00;
    ppu.state.flags = 1 << 1; // VBlank set, warm-up clear
    assert!(!ppu.state.nmi_low());
    ppu.write_reg(0x2000, 0x80, NesTimingProfile::Ntsc, &mut cart_mut);
    assert!(ppu.state.nmi_low());
    ppu.write_reg(0x2000, 0x00, NesTimingProfile::Ntsc, &mut cart_mut);
    assert!(!ppu.state.nmi_low());
}

#[test]
fn ppu_scroll_vram_palette_buffer_and_oam_dma() {
    let rom = make_nrom128(&[0x4c, 0x00, 0xc0], 0xc000, 0xc000, 0xc000, false, false);
    let mut cart = NromCart::from_ines(&rom, NromPrgRamPolicy::HeaderOnly).unwrap();
    let mut ppu = super::ppu_regs::PpuRegs::cold(Mirroring::Horizontal);
    ppu.state.flags = 0; // warm-up complete

    // Write nametable byte at $2F05 = $AB (underneath palette $3F05 mirror).
    ppu.write_reg(0x2006, 0x2f, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2006, 0x05, NesTimingProfile::Ntsc, &mut cart);
    // 3-dot delayed t -> v transfer.
    assert_eq!(ppu.state.v, 0x0000);
    for _ in 0..3 {
        let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    }
    assert_eq!(ppu.state.v, 0x2f05);
    ppu.write_reg(0x2007, 0xab, NesTimingProfile::Ntsc, &mut cart);

    // Write palette $3F10 = $2A -> mirrors to $3F00; write $3F05 = $15.
    ppu.write_reg(0x2006, 0x3f, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2006, 0x10, NesTimingProfile::Ntsc, &mut cart);
    for _ in 0..3 {
        let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    }
    ppu.write_reg(0x2007, 0x2a, NesTimingProfile::Ntsc, &mut cart);
    assert_eq!(ppu.peek_palette(0x00), 0x2a);
    assert_eq!(ppu.peek_palette(0x10), 0x2a);

    ppu.write_reg(0x2006, 0x3f, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2006, 0x05, NesTimingProfile::Ntsc, &mut cart);
    for _ in 0..3 {
        let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    }
    ppu.write_reg(0x2007, 0x15, NesTimingProfile::Ntsc, &mut cart);

    // Reading $3F05 returns palette $15 immediately AND refills read_buffer from underlying $2F05 ($AB)!
    ppu.write_reg(0x2006, 0x3f, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2006, 0x05, NesTimingProfile::Ntsc, &mut cart);
    for _ in 0..10 {
        let _ = ppu.tick_dot(NesTimingProfile::Ntsc);
    }
    let pal_read = ppu.read_reg(0x2007, NesTimingProfile::Ntsc, &cart);
    assert_eq!(pal_read & 0x3f, 0x15);
    assert_eq!(ppu.state.read_buffer, 0xab);

    // OAM attribute byte read masks bits 4:2 (& 0xE3).
    ppu.write_reg(0x2003, 0x02, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2004, 0xff, NesTimingProfile::Ntsc, &mut cart);
    ppu.write_reg(0x2003, 0x02, NesTimingProfile::Ntsc, &mut cart);
    assert_eq!(ppu.read_reg(0x2004, NesTimingProfile::Ntsc, &cart), 0xe3);

    // End-to-end $4014 OAM DMA test via CPU execution (verifies write+read DMA without IneligibleHold).
    let dma_code: &[u8] = &[
        0xa9, 0x55, 0x8d, 0x00, 0x02, // LDA #$55; STA $0200
        0xa9, 0xff, 0x8d, 0x02, 0x02, // LDA #$FF; STA $0202 (sprite 0 attr)
        0xa9, 0x00, 0x8d, 0x03, 0x20, // LDA #$00; STA $2003 (OAMADDR = 0)
        0xa9, 0x02, 0x8d, 0x14, 0x40, // LDA #$02; STA $4014 (OAM DMA page $02)
        0x4c, 0x14, 0xc0, // JMP $C014
    ];
    let dma_rom = make_nrom128(dma_code, 0xc014, 0xc000, 0xc014, false, false);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &dma_rom, INSTANCE).unwrap();
    run_to(&mut sys, 24 * 600);
    assert_eq!(sys.peek_oam(0), 0x55);
    assert_eq!(sys.peek_oam(2), 0xe3);
}

#[test]
fn joypad_strobe_shift_order_open_bus_masks_and_famicom_mic() {
    let mut joy = JoyPortsState::cold();
    let pad1 = JoyButton::A as u8 | JoyButton::Start as u8 | JoyButton::Right as u8;
    let pad2 = JoyButton::Select as u8 | JoyButton::Start as u8 | JoyButton::B as u8;
    joy.set_pad(0, pad1);
    joy.set_pad(1, pad2);
    joy.set_mic(true);

    // Write strobe 1 -> commit on PUT -> write strobe 0 -> commit on PUT.
    joy.write_4016(1);
    joy.commit_out_on_put(NesConsoleProfile::Nes001);
    joy.write_4016(0);
    joy.commit_out_on_put(NesConsoleProfile::Nes001);

    // NES-001 open-bus mask is $E0/$E0.
    let expected = [1, 0, 0, 1, 0, 0, 0, 1, 1, 1];
    for &bit in &expected {
        let val = joy.read_port(0, NesConsoleProfile::Nes001, 0x40);
        assert_eq!(val, 0x40 | bit);
    }

    // NES-101 ($E4/$E0), FamicomRf ($F8/$E0, pad2 has no Select/Start, mic on bit 2).
    assert_eq!(
        joy.peek_port(0, NesConsoleProfile::Nes101, 0xff) & 0xe4,
        0xe4
    );
    joy.write_4016(1);
    joy.commit_out_on_put(NesConsoleProfile::FamicomRf);
    joy.write_4016(0);
    joy.commit_out_on_put(NesConsoleProfile::FamicomRf);
    let fc_p1 = joy.read_port(0, NesConsoleProfile::FamicomRf, 0x00);
    assert_eq!(fc_p1, 0x01 | 0x04); // A=1, mic=1
    // Pad 2 on FamicomRf: A=0, B=1, Select=0 (masked), Start=0 (masked).
    let mut p2_bits = [0u8; 4];
    for slot in &mut p2_bits {
        *slot = joy.read_port(1, NesConsoleProfile::FamicomRf, 0x00) & 1;
    }
    assert_eq!(p2_bits, [0, 1, 0, 0]);
}

#[test]
fn apu_frame_counter_jitter_irq_window_and_4015_dummy_read() {
    // Verify +3 GET / +4 PUT write delay and 4-step Frame IRQ window (29,828..=29,830).
    let mut apu_get = ApuFrameState::cold();
    apu_get.write_reg(0x4017, 0x00, false); // GET -> +3
    assert_eq!(apu_get.write_delay, 3);

    let mut apu_put = ApuFrameState::cold();
    apu_put.write_reg(0x4017, 0x00, true); // PUT -> +4
    assert_eq!(apu_put.write_delay, 4);

    // Tick apu_get through the 3-cycle write delay + 29,828 cycles -> Frame IRQ sets.
    for _ in 0..3 {
        apu_get.tick_cpu_cycle(false);
    }
    assert_eq!(apu_get.cycle_counter, 0);
    for _ in 0..29_827 {
        apu_get.tick_cpu_cycle(false);
    }
    assert!(!apu_get.frame_irq_flag());
    assert!(!apu_get.irq_asserted());

    apu_get.tick_cpu_cycle(false); // cycle 29,828 (step 3)
    assert!(apu_get.frame_irq_flag());
    assert!(apu_get.irq_asserted());

    // Reading $4015 on step 3 returns bit 6=1 + open-bus bit 5, releases /IRQ,
    // but step 4 (29,829) re-asserts it.
    let status = apu_get.read_status(0x20, false);
    assert_eq!(status, 0x60);
    assert!(!apu_get.irq_asserted());
    apu_get.tick_cpu_cycle(false); // cycle 29,829 (step 4)
    assert!(apu_get.frame_irq_flag());
    assert!(apu_get.irq_asserted());

    // Advance past step 5 (29,830), then read $4015 -> clears flag at next APU cycle.
    apu_get.tick_cpu_cycle(false); // cycle 29,830 (step 5 -> wraps to 0)
    assert!(apu_get.frame_irq_flag());
    let s2 = apu_get.read_status(0x00, false);
    assert_eq!(s2 & 0x40, 0x40);
    assert!(!apu_get.irq_asserted());
    apu_get.tick_cpu_cycle(false); // +1 on GET clears bit 6
    assert!(!apu_get.frame_irq_flag());

    // CPU-level test: dummy read of $4015 via `LDA $3F16,X` with X=$FF (page-cross dummy read at $3F15?
    // No: `LDA $4016,X` with X=$FF has dummy read at $4015 and final read at $4115!).
    let dummy_code: &[u8] = &[
        0xa2, 0xff, // LDX #$FF
        0xbd, 0x16, 0x40, // LDA $4016,X -> dummy read at $4015, final read at $4115
        0x4c, 0x05, 0xc0, // JMP $C005
    ];
    let rom = make_nrom128(dummy_code, 0xc005, 0xc000, 0xc005, false, false);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    // Arm Frame IRQ flag artificially right before executing `LDA $4016,X`.
    run_to(&mut sys, 24 * 7); // reset finishes
    tamper(&mut sys, |m| m.apu.flags |= 0x0c); // frame_irq_flag + frame_irq_line
    assert!(sys.machine().apu.irq_asserted());
    run_to(&mut sys, 24 * 20);
    // Dummy read at $4015 acknowledged Frame IRQ!
    assert!(!sys.machine().apu.irq_asserted());
}

#[test]
fn peeks_are_strictly_side_effect_free_and_split_restore_matches_uninterrupted() {
    let code: &[u8] = &[
        0xad, 0x02, 0x20, // LDA $2002
        0xad, 0x15, 0x40, // LDA $4015
        0xad, 0x16, 0x40, // LDA $4016
        0x4c, 0x00, 0xc0, // JMP $C000
    ];
    let rom = make_nrom128(code, 0xc000, 0xc000, 0xc000, false, false);

    // Uninterrupted run to a mid-CPU-cycle tick past VBlank.
    let target = (241u64 * 341 + 10) * 8 + 5;
    let split = (241u64 * 341 + 2) * 8 + 13; // sub-cycle cut between sample and effect!

    let mut uninterrupted = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    run_to(&mut uninterrupted, target);
    let (mut scratch_u, mut cache_u) = uninterrupted.hash_tools();
    let hash_u = uninterrupted
        .state_hash(&mut scratch_u, &mut cache_u)
        .unwrap();

    // Split + Core1Snapshot encode/decode/restore + side-effect-free peeks at the split.
    let mut split_sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    run_to(&mut split_sys, split);

    let (mut scratch_s, mut cache_s) = split_sys.hash_tools();
    let before_peek = split_sys.state_hash(&mut scratch_s, &mut cache_s).unwrap();
    let _ = split_sys.peek_cpu(0x2002);
    let _ = split_sys.peek_cpu(0x2007);
    let _ = split_sys.peek_cpu(0x4015);
    let _ = split_sys.peek_cpu(0x4016);
    let _ = split_sys.peek_cpu(0x4017);
    let _ = split_sys.peek_ppu(0x2000);
    let _ = split_sys.peek_oam(0);
    let _ = split_sys.peek_palette(0);
    let after_peek = split_sys.state_hash(&mut scratch_s, &mut cache_s).unwrap();
    assert_eq!(before_peek, after_peek);

    let snap = split_sys.nes_capture_core1_snapshot().unwrap();
    let encoded = snap.encode();
    let decoded = Core1Snapshot::decode(&encoded).unwrap();
    assert_eq!(snap.digest(), decoded.digest());

    // Corrupted checksum is rejected atomically.
    let mut corrupt = encoded;
    corrupt[10] ^= 0x01;
    assert_eq!(
        Core1Snapshot::decode(&corrupt),
        Err(Core1SnapshotError::ChecksumMismatch)
    );

    // Restore into a fresh machine and continue to `target`.
    let mut restored = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    restored.nes_restore_core1_snapshot(&decoded).unwrap();
    run_to(&mut restored, target);
    let (mut scratch_r, mut cache_r) = restored.hash_tools();
    let hash_r = restored.state_hash(&mut scratch_r, &mut cache_r).unwrap();
    assert_eq!(hash_u, hash_r);
}

#[derive(Clone, Default)]
struct Read2002Observer {
    stop_on_before: bool,
    stop_on_after: bool,
    after_2002_events: Vec<(u64, u32)>,
}

impl Rewind for Read2002Observer {
    type Mark = usize;

    fn mark(&mut self) -> Self::Mark {
        self.after_2002_events.len()
    }

    fn rewind(&mut self, &mark: &Self::Mark) {
        self.after_2002_events.truncate(mark);
    }
}

impl Observer for Read2002Observer {
    type Reason = Vec<RuleMatch<&'static str>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn reserve(&mut self, _: u16, _: &Reservation) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        match *event {
            ProbeEvent::Before {
                addr: 0x2002,
                kind: CycleKind::Read,
                ..
            } if self.stop_on_before && !resumed => Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: "before-$2002",
            }]),
            ProbeEvent::After {
                addr: 0x2002,
                kind: CycleKind::Read,
                data,
                at,
                ..
            } => {
                self.after_2002_events.push((at, data));
                if self.stop_on_after {
                    Flow::Stop(vec![RuleMatch {
                        rule_id: 2,
                        reason: "after-$2002",
                    }])
                } else {
                    Flow::Continue
                }
            }
            _ => Flow::Continue,
        }
    }
}

#[test]
fn stop_and_resume_around_2002_read_publishes_once_without_duplication() {
    // Wait until after VBlank sets, then perform ONE `LDA $2002; STA $00; JMP self`.
    let code: &[u8] = &[
        0xad, 0x02, 0x20, // $C000: LDA $2002
        0x85, 0x00, // $C003: STA $00
        0x4c, 0x05, 0xc0, // $C005: JMP $C005
    ];
    let rom = make_nrom128(code, 0xc005, 0xc000, 0xc005, false, false);
    let target = 24 * 30;

    // Baseline uninterrupted run.
    let mut baseline = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    tamper(&mut baseline, |m| m.ppu.state.flags = 1 << 1); // VBlank = 1 before $2002 read
    let mut base_exec = Inspect::trace(Read2002Observer::default(), TableKind::Exact);
    let mut base_slot = baseline.slot();
    assert_eq!(
        baseline.run_until(&mut base_exec, Time::nes(target), &mut base_slot),
        RunOutcome::Reached(Time::nes(target))
    );
    assert_eq!(base_exec.obs.after_2002_events.len(), 1);
    assert_eq!(baseline.peek_cpu(0x0000) & 0x80, 0x80);
    let (mut bs, mut bc) = baseline.hash_tools();
    let base_hash = baseline.state_hash(&mut bs, &mut bc).unwrap();

    // Stop on `Before` $2002 read, verify VBlank is STILL set at the stop cut, then resume.
    for (stop_before, stop_after) in [(true, false), (false, true)] {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        tamper(&mut sys, |m| m.ppu.state.flags = 1 << 1);
        let mut exec = Inspect::trace(
            Read2002Observer {
                stop_on_before: stop_before,
                stop_on_after: stop_after,
                after_2002_events: Vec::new(),
            },
            TableKind::Exact,
        );
        exec.stopping = true;
        let mut rec = sys.slot();
        let mut eq = sys.slot();
        let mut ws = NesFrameWorkspace {
            recovery: &mut rec,
            equality: &mut eq,
        };
        let first = sys.run_stoppable(&mut exec, Time::nes(target), &mut ws);
        let stops = match first {
            RunOutcome::Stopped { cut, stops } => {
                assert!(cut.edge < target);
                if stop_before {
                    // Pre-effect stop: $2002 has NOT been read yet, VBlank is still set!
                    assert!(sys.raster_position().vblank);
                    assert!(exec.obs.after_2002_events.is_empty());
                } else {
                    // Post-effect stop: $2002 was read ONCE and VBlank cleared once!
                    assert!(!sys.raster_position().vblank);
                    assert_eq!(exec.obs.after_2002_events.len(), 1);
                }
                stops
            }
            other => panic!("expected stop, got {other:?}"),
        };
        exec.resume.replace(&stops);
        let second = sys.run_stoppable(&mut exec, Time::nes(target), &mut ws);
        assert_eq!(second, RunOutcome::Reached(Time::nes(target)));
        assert_eq!(exec.obs.after_2002_events, base_exec.obs.after_2002_events);
        assert_eq!(sys.peek_cpu(0x0000), baseline.peek_cpu(0x0000));
        let (mut ss, mut sc) = sys.hash_tools();
        assert_eq!(sys.state_hash(&mut ss, &mut sc).unwrap(), base_hash);
    }
}

#[test]
fn widened_line_start_u16_and_field_end_work_on_dendy_scanline_291() {
    let rom = make_nrom128(&[0x4c, 0x00, 0xc0], 0xc000, 0xc000, 0xc000, false, false);
    let mut sys = System::<Nes>::nes_power_on(NesConfig::dendy(), &rom, INSTANCE).unwrap();
    let mut exec = Inspect::trace(Read2002Observer::default(), TableKind::Exact);
    exec.stopping = true;
    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let horizon = Time::nes(NesTimebase::DENDY.full_frame_ticks());
    let run = sys.nes_run_frame_stoppable(
        &mut exec,
        horizon,
        &mut ws,
        Some((
            291,
            RuleMatch {
                rule_id: 10,
                reason: "dendy-vblank-line",
            },
        )),
        Some(RuleMatch {
            rule_id: 11,
            reason: "field-end",
        }),
    );
    match run.outcome {
        RunOutcome::Stopped { stops, .. } => {
            assert!(
                stops
                    .iter()
                    .any(|s| s.site == StopSite::LineStart { raster: 291 })
            );
        }
        other => panic!("expected LineStart(291) stop, got {other:?}"),
    }
    // Resume to Dendy FieldEnd at (291, 1).
    let run2 = sys.nes_run_frame_stoppable(
        &mut exec,
        horizon,
        &mut ws,
        None,
        Some(RuleMatch {
            rule_id: 11,
            reason: "field-end",
        }),
    );
    assert!(run2.frame_cut);
    match run2.outcome {
        RunOutcome::Stopped { stops, .. } => {
            assert!(stops.iter().any(|s| s.site == StopSite::FieldEnd));
        }
        other => panic!("expected FieldEnd stop, got {other:?}"),
    }
}

#[test]
fn debug_poke_redirects_reset_entry_for_nestest_c000() {
    let rom = make_nrom128(
        &[0xa9, 0x77, 0x4c, 0x02, 0xc0],
        0xc000,
        0xc002,
        0xc000,
        false,
        false,
    );
    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    // Run 7 reset cycles + 1 tick so reset vector completes and first opcode fetch is granted.
    run_to(&mut sys, 24 * 7 + 1);
    assert!(sys.cpu_between_instructions());
    sys.nes_debug_poke(DebugRegister::Pc, 0xc000).unwrap();
    run_to(&mut sys, 24 * 10);
    assert_eq!(sys.registers().a, 0x77);
}
