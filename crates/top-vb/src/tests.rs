// SPDX-License-Identifier: MPL-2.0
//! Each test pins rules of a module header against the documentation.

use alloc::boxed::Box;
use alloc::vec;

use crate::board::Board;
use crate::link::Link;
use crate::map::{self, HardwareRegister, Interrupt, Region, Requests, WaitControl};
use crate::pad::{Pad, button};
use crate::pak::{Pak, PakError};
use crate::timer::Timer;

#[test]
fn address_bits_26_to_24_select_the_region() {
    assert_eq!(map::decode(0x0005_f800), (Region::Vip, 0x05_f800));
    assert_eq!(map::decode(0x0100_0400), (Region::Vsu, 0x400));
    assert_eq!(map::decode(0x0200_0028), (Region::Hardware, 0x28));
    assert_eq!(map::decode(0x0300_0000), (Region::Unmapped, 0));
    assert_eq!(map::decode(0x0400_0000), (Region::Expansion, 0));
    assert_eq!(map::decode(0x0500_ffff), (Region::WorkRam, 0xffff));
    assert_eq!(map::decode(0x0600_0001), (Region::PakRam, 1));
    assert_eq!(map::decode(map::RESET_PC), (Region::PakRom, 0xff_fff0));
}

#[test]
fn board_registers_are_four_bytes_apart_and_repeat() {
    use HardwareRegister as R;
    let order = [
        R::Ccr,
        R::Ccsr,
        R::Cdtr,
        R::Cdrr,
        R::Sdlr,
        R::Sdhr,
        R::Tlr,
        R::Thr,
        R::Tcr,
        R::Wcr,
        R::Scr,
    ];
    for (offset, register) in (0..).step_by(4).zip(order) {
        assert_eq!(map::hardware_register(offset), Some(register));
        assert_eq!(map::hardware_register(offset + 3), Some(register));
        assert_eq!(map::hardware_register(offset + 0x40), Some(register));
    }
    assert_eq!(map::hardware_register(0x2c), None);
    assert_eq!(map::hardware_register(0x3c), None);
}

#[test]
fn interrupt_levels_codes_and_priority() {
    let order = [
        (Interrupt::Pad, 0xfe00),
        (Interrupt::Timer, 0xfe10),
        (Interrupt::Pak, 0xfe20),
        (Interrupt::Link, 0xfe30),
        (Interrupt::Vip, 0xfe40),
    ];
    let mut requests = Requests::default();
    assert_eq!(requests.highest(), None);
    for (level, (source, code)) in (0..).zip(order) {
        assert_eq!(source.level(), level);
        assert_eq!(source.code(), code);
        assert_eq!(source.handler(), 0xffff_0000 | u32::from(code));
        requests.set(source, true);
        assert_eq!(requests.highest(), Some(source));
    }
    requests.set(Interrupt::Vip, false);
    assert_eq!(requests.highest(), Some(Interrupt::Link));
}

#[test]
fn registers_after_reset() {
    let board = Board::new();
    let read = |register| board.read_register(Some(register));
    assert_eq!(read(HardwareRegister::Ccr), 0x6d);
    assert_eq!(read(HardwareRegister::Ccsr), 0xff);
    assert_eq!(read(HardwareRegister::Cdtr), 0);
    assert_eq!(read(HardwareRegister::Cdrr), 0);
    assert_eq!(read(HardwareRegister::Sdlr), 0);
    assert_eq!(read(HardwareRegister::Sdhr), 0);
    assert_eq!(read(HardwareRegister::Tlr), 0xff);
    assert_eq!(read(HardwareRegister::Thr), 0xff);
    assert_eq!(read(HardwareRegister::Tcr), 0xe4);
    assert_eq!(read(HardwareRegister::Wcr), 0xfc);
    assert_eq!(read(HardwareRegister::Scr), 0x4c);
}

#[test]
fn wait_control_selects_one_or_two_waits() {
    let slow = WaitControl { bits: 0 };
    assert_eq!((slow.rom_waits(), slow.expansion_waits()), (2, 2));
    let rom = WaitControl { bits: 1 };
    assert_eq!((rom.rom_waits(), rom.expansion_waits()), (1, 2));
}

#[test]
fn work_ram_repeats_every_64_kib() {
    let mut board = Board::new();
    board.write_ram(0x1_0010, 0x5a);
    assert_eq!(board.read_ram(0x10), 0x5a);
    board.reset();
    assert_eq!(board.read_ram(0x10), 0x5a);
}

const SLOW: u32 = 2_000;
const FAST: u32 = 400;

/// A timer loaded with `count` that then takes a TCR write.
fn timer(count: u8, control: u8) -> Timer {
    let mut timer = Timer::RESET;
    timer.write_high(0);
    timer.write_low(count);
    timer.write_control(control);
    timer
}

#[test]
fn timer_counts_at_both_rates() {
    let mut slow = timer(3, 0x01);
    slow.advance(SLOW - 1);
    assert_eq!(slow.read_low(), 3);
    slow.advance(1);
    assert_eq!(slow.read_low(), 2);
    let mut fast = timer(3, 0x11);
    fast.advance(FAST);
    assert_eq!(fast.read_low(), 2);
    let mut stopped = timer(3, 0x10);
    stopped.advance(10 * FAST);
    assert_eq!(stopped.read_low(), 3);
}

#[test]
fn timer_requests_at_zero_and_reloads_after_it() {
    let mut timer = timer(2, 0x19);
    timer.advance(2 * FAST - 1);
    assert!(!timer.interrupt());
    timer.advance(1);
    assert!(timer.interrupt());
    assert_eq!(timer.read_low(), 0);
    assert_eq!(timer.read_control(), 0xff);
    // The clear is refused while an enabled timer stands at zero.
    timer.write_control(0x1d);
    assert!(timer.interrupt());
    timer.advance(FAST);
    assert_eq!(timer.read_low(), 2);
    timer.write_control(0x1d);
    assert!(!timer.interrupt());
    assert_eq!(timer.read_control(), 0xfd);
}

#[test]
fn a_zero_reload_sets_the_status_without_a_request() {
    let mut timer = timer(0, 0x19);
    // The load happened while the interrupt was off.
    assert!(!timer.interrupt());
    timer.advance(5 * FAST);
    assert!(!timer.interrupt());
    assert_eq!(timer.read_control() & 2, 2);
}

#[test]
fn a_register_write_to_zero_requests() {
    let mut timer = timer(5, 0x08);
    timer.write_low(0);
    assert!(timer.interrupt());
    // The timer is disabled, so the status is not set.
    assert_eq!(timer.read_control() & 2, 0);
    timer.write_control(0);
    assert!(!timer.interrupt());
}

#[test]
fn disabling_with_a_clear_keeps_the_status() {
    let mut timer = timer(1, 0x11);
    timer.advance(FAST);
    timer.write_control(0x04);
    assert_eq!(timer.read_control() & 2, 2);
    timer.write_control(0x04);
    assert_eq!(timer.read_control() & 2, 0);
}

#[test]
fn the_fast_rate_switch_counts_once_inside_a_slow_period() {
    let mut late = timer(1, 0x09);
    late.advance(FAST);
    late.write_control(0x19);
    assert_eq!(late.read_low(), 0);
    assert!(late.interrupt());
    let mut early = timer(1, 0x09);
    early.advance(FAST - 1);
    early.write_control(0x19);
    assert_eq!(early.read_low(), 1);
}

#[test]
fn hardware_read_takes_512_microseconds() {
    let mut pad = Pad::RESET;
    let word = button::START | button::SIGNATURE;
    pad.write_control(0x04);
    assert_eq!(pad.read_control(), 0x4e);
    pad.advance(10_239, word);
    // A second start does not restart the read.
    pad.write_control(0x04);
    assert_eq!(pad.read_high(), 0);
    pad.advance(1, word);
    assert_eq!(pad.read_control(), 0x4c);
    assert_eq!((pad.read_high(), pad.read_low()), (0x10, 0x02));
    // The signature bit keeps the standard pad from interrupting.
    assert!(!pad.interrupt());
}

#[test]
fn an_abort_cancels_the_hardware_read() {
    let mut pad = Pad::RESET;
    pad.write_control(0x04);
    pad.write_control(0x01);
    pad.advance(20_000, 0xffff);
    assert_eq!(pad.read_control(), 0x4d);
    assert_eq!(pad.read_high(), 0);
}

#[test]
fn key_interrupt_needs_a_pad_without_bits_3_to_1() {
    for (word, control, expected) in [
        (0x1000, 0x04, true),
        (0x0010, 0x04, true),
        (0x1001, 0x04, true),
        (0x1000, 0x84, false),
        (0x1002, 0x04, false),
        (0x1008, 0x04, false),
        (0x0001, 0x04, false),
    ] {
        let mut pad = Pad::RESET;
        pad.write_control(control);
        pad.advance(10_240, word);
        assert_eq!(pad.interrupt(), expected, "word {word:#06x}");
        pad.write_control(0x80);
        assert!(!pad.interrupt());
    }
}

#[test]
fn software_read_ends_at_the_sixteenth_bit() {
    let mut pad = Pad::RESET;
    pad.write_control(0x20);
    pad.advance(20, 0x8102);
    for bit in 0..16 {
        assert_eq!(pad.read_high(), 0, "bit {bit}");
        pad.write_control(0x10);
        // The buttons changed after the latch.
        pad.advance(20, 0x0002);
        pad.write_control(0x00);
    }
    assert_eq!((pad.read_high(), pad.read_low()), (0x81, 0x02));
}

#[test]
fn internal_exchange_ends_after_160_microseconds() {
    let mut link = Link::RESET;
    link.write_auxiliary(0x9a);
    link.write_control(0x04);
    assert_eq!(link.read_control(), 0x6f);
    link.advance(3_199);
    assert!(!link.interrupt());
    link.advance(1);
    assert_eq!(link.read_control(), 0x6d);
    assert_eq!(link.read_receive(), 0xff);
    assert!(link.interrupt());
    link.write_control(0x80);
    assert!(!link.interrupt());
}

#[test]
fn external_exchange_waits_until_the_clock_is_switched() {
    let mut link = Link::RESET;
    link.write_control(0x94);
    link.advance(1_000_000);
    assert_eq!(link.read_control(), 0xff);
    link.write_control(0x80);
    link.advance(3_200);
    assert_eq!(link.read_control(), 0xed);
    assert!(!link.interrupt());
}

#[test]
fn the_signal_is_sampled_at_the_end_of_an_exchange() {
    // Level, end signal and written signal; does the interrupt fire?
    for (settings, sample, fires) in [
        (0x1a, 4, true),
        (0x18, 0, false),
        (0x12, 0, false),
        (0x02, 0, true),
        (0x9a, 4, false),
    ] {
        let mut link = Link::RESET;
        link.write_auxiliary(settings);
        assert_eq!(link.read_auxiliary() & 1, (settings >> 1) & 1);
        link.write_control(0x84);
        link.advance(3_200);
        assert_eq!(
            link.read_auxiliary() & 4,
            sample,
            "settings {settings:#04x}"
        );
        assert_eq!(link.interrupt(), fires, "settings {settings:#04x}");
        link.write_auxiliary(settings | 0x80);
        assert!(!link.interrupt());
    }
}

#[test]
fn pak_sizes_mirrors_and_header() {
    let mut rom = vec![0_u8; 0x800].into_boxed_slice();
    let header = 0x800 - 0x220;
    rom[header..header + 4].copy_from_slice(b"TEST");
    rom[header + 25..header + 32].copy_from_slice(b"ZZVABC\x07");
    rom[0x7f0] = 0x42;
    let mut pak = Pak::new(rom, 0x100).expect("sizes are powers of two");
    let parsed = pak.header().expect("the image holds a header");
    assert_eq!(&parsed.title[..4], b"TEST");
    assert_eq!((&parsed.maker, &parsed.game), (b"ZZ", b"VABC"));
    assert_eq!(parsed.version, 7);
    // The reset address falls in the last mirror.
    assert_eq!(pak.read_rom(map::decode(map::RESET_PC).1), 0x42);
    pak.write_ram(0x305, 9);
    assert_eq!(pak.read_ram(5), 9);

    let odd: Box<[u8]> = vec![0; 0x801].into_boxed_slice();
    assert_eq!(Pak::new(odd, 0).err(), Some(PakError::RomSize(0x801)));
    let whole: Box<[u8]> = vec![0; 0x800].into_boxed_slice();
    assert_eq!(Pak::new(whole, 3).err(), Some(PakError::RamSize(3)));
}
