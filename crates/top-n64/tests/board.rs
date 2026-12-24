// SPDX-License-Identifier: MPL-2.0
//! Memory map, clocks and interface registers.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_n64::ai::Ai;
use top_n64::clock::{MPAL_VIDEO, NTSC_SUBCARRIER, NTSC_VIDEO, PAL_VIDEO, Standard};
use top_n64::map::{PIF_RAM_BASE, PIF_RAM_BYTES, PIF_ROM_BASE, PIF_ROM_BYTES, Region, decode};
use top_n64::mi::{Mi, Source, VERSION, state};
use top_n64::pi::RETAIL_DOMAIN1;
use top_n64::pif::Cic;
use top_n64::vi::{NTSC, PAL};

#[test]
fn regions() {
    let cases = [
        (0x0000_0000, Region::Rdram),
        (0x03ef_ffff, Region::Rdram),
        (0x03f0_0000, Region::RdramRegisters),
        (0x0400_1000, Region::SpMemory),
        (0x0408_0000, Region::SpProgramCounter),
        (0x040b_ffff, Region::SpProgramCounter),
        (0x040c_0000, Region::Unmapped),
        (0x0410_000c, Region::DpCommand),
        (0x0430_0000, Region::Mi),
        (0x0480_0018, Region::Si),
        (0x0490_0000, Region::Unmapped),
        (0x0500_0500, Region::DiskDrive),
        (0x0600_0000, Region::DiskRom),
        (0x0800_0000, Region::CartridgeSave),
        (0x1000_0000, Region::CartridgeRom),
        (0x1fbf_ffff, Region::CartridgeRom),
        (0x1fcf_ffff, Region::PifReserved),
        (0x1fd0_0000, Region::CartridgeBus),
        (0x8000_0000, Region::External),
    ];
    for (address, region) in cases {
        assert_eq!(decode(address), region, "{address:x}");
    }
    let ram_start = PIF_ROM_BASE + PIF_ROM_BYTES as u32;
    assert_eq!(ram_start, PIF_RAM_BASE);
    assert_eq!(decode(ram_start - 1), Region::PifRom);
    assert_eq!(decode(ram_start), Region::PifRam);
    let end = PIF_RAM_BASE + PIF_RAM_BYTES as u32;
    assert_eq!(decode(end - 1), Region::PifRam);
    assert_eq!(decode(end), Region::PifReserved);
}

/// Whether `value` equals `base * factor`, all as fractions.
fn equals(value: (u64, u64), base: (u64, u64), factor: (u64, u64)) -> bool {
    let wide = |a: u64, b: u64, c: u64| u128::from(a) * u128::from(b) * u128::from(c);
    wide(value.0, base.1, factor.1) == wide(base.0, factor.0, value.1)
}

#[test]
fn video_clocks_are_multiples_of_the_subcarrier() {
    assert!(equals(NTSC_VIDEO, NTSC_SUBCARRIER, (136, 10)));
    assert!(equals(PAL_VIDEO, (443_361_875, 100), (112, 10)));
    // The PAL-M subcarrier: 227.25 times 4 500 000 / 286 Hz.
    assert!(equals(MPAL_VIDEO, (22_725 * 45_000, 286), (136, 10)));
    assert_eq!(Standard::Pal.video_clock(), PAL_VIDEO);
}

#[test]
fn field_rates() {
    // Lines per second times lines per field, in millihertz.
    let field = |clock: (u64, u64), h_total: u64, v_total: u64| {
        2000 * clock.0 / (clock.1 * (h_total + 1) * (v_total + 1))
    };
    let ntsc = field(
        NTSC_VIDEO,
        NTSC.h_total.into(),
        NTSC.v_total_interlaced.into(),
    );
    assert_eq!(ntsc, 59_940);
    let pal = field(PAL_VIDEO, PAL.h_total.into(), PAL.v_total_interlaced.into());
    assert_eq!(pal, 50_000);
}

#[test]
fn audio_rate_divides_the_video_clock() {
    let ai = Ai {
        dac_rate: 0xffff_c000 | 0x044f,
        ..Ai::default()
    };
    let (numerator, denominator) = ai.sample_rate(NTSC_VIDEO);
    assert_eq!(numerator / denominator, 44_095);
}

#[test]
fn interrupt_mask_and_line() {
    let mut mi = Mi::default();
    mi.raise(Source::Vi);
    assert!(!mi.line());
    // Source 3 uses bits 6 (clear) and 7 (set).
    mi.write_mask(1 << 7);
    assert_eq!(mi.mask, Source::Vi.bit());
    assert!(mi.line());
    mi.write_mask(1 << 6 | 1 << 7);
    assert!(mi.line());
    mi.lower(Source::Vi);
    assert!(!mi.line());
    mi.raise(Source::Dp);
    mi.write_mask(1 << 6 | 1 << 11);
    assert_eq!(mi.mask, Source::Dp.bit());
    assert!(mi.line());
}

#[test]
fn mips_interface_registers() {
    // N64brew wiki, MIPS Interface: the registers repeat every 16 bytes.
    let mut mi = Mi::default();
    assert_eq!(mi.read(0x0430_0004), VERSION);
    mi.write(0x0430_0010, 1 << 13 | 1 << 10 | 0x15);
    assert_eq!(mi.read(0x0430_0000), state::UPPER | state::EBUS | 0x15);
    mi.write(0, 1 << 12 | 1 << 13 | 1 << 9);
    assert_eq!(mi.mode, state::UPPER);
    // Bit 11 acknowledges the display processor.
    mi.raise(Source::Dp);
    mi.raise(Source::Sp);
    mi.write(8, 0);
    assert_eq!(mi.read(8), 0x21);
    mi.write(0, 1 << 11);
    assert_eq!(mi.read(8), 1);
    mi.write(0xc, 2);
    assert_eq!((mi.read(0xc), mi.line()), (1, true));
}

#[test]
fn every_mask_and_mode_pair() {
    let mut mi = Mi::default();
    for source in 0..6 {
        let (clear, set, flag) = (1 << (2 * source), 2 << (2 * source), 1 << source);
        mi.write(0xc, set);
        assert_eq!(mi.mask, flag);
        mi.write(0xc, set | clear);
        assert_eq!(mi.mask, flag, "both bits change nothing");
        mi.write(0xc, clear);
        assert_eq!(mi.mask, 0);
    }
    for (clear, flag) in [(7, state::REPEAT), (9, state::EBUS), (12, state::UPPER)] {
        mi.write(0, 2 << clear);
        assert_eq!(mi.mode, flag);
        mi.write(0, 3 << clear);
        assert_eq!(mi.mode, flag);
        mi.write(0, 1 << clear);
        assert_eq!(mi.mode, 0);
    }
}

#[test]
fn repeated_writes() {
    // n64-systemtest, src/tests/mi/repeat.rs: one write, `length` bytes less
    // the position of the address in its 8-byte unit.
    let mut mi = Mi::default();
    assert_eq!(mi.take_repeat(0), None);
    for (length, address, bytes) in [(0x80, 0, 0x80), (0x80, 5, 0x7b), (3, 5, 0), (9, 16, 9)] {
        mi.write(0, 0x100 | (length - 1));
        assert_eq!(mi.take_repeat(address), Some(bytes));
        assert_eq!(mi.take_repeat(address), None);
    }
}

#[test]
fn cartridge_domain_and_lockout() {
    assert_eq!(RETAIL_DOMAIN1.page_bytes(), 512);
    assert_eq!(Cic::Nus6105.seed(), 0x91);
    assert!(Cic::Nus6105.has_challenge());
    assert!(!Cic::Nus6102.has_challenge());
}
