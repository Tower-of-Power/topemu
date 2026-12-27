// SPDX-License-Identifier: MPL-2.0

use super::{CLOCK, GPIO, IRQ, Reset, Spg290, TICKS_PER_SECOND, TIMER, WATCHDOG};

fn write(soc: &mut Spg290, address: u32, value: u32) {
    assert!(soc.write(address, value, u32::MAX));
}

fn ticks(soc: &mut Spg290, count: u32) {
    for _ in 0..count {
        assert_eq!(soc.tick().reset, Reset::None);
    }
}

#[test]
fn clock_switch_keeps_fraction_and_bus_division() {
    let mut soc = Spg290::default();
    assert_eq!(soc.cpu_hz(), 108_000_000);
    ticks(&mut soc, 588);
    write(&mut soc, CLOCK + 4, 1);
    write(&mut soc, CLOCK + 12, 1);
    for _ in 0..1175 {
        assert!(!soc.tick().cpu);
    }
    let edges = soc.tick();
    assert!(edges.cpu && !edges.ahb);
    ticks(&mut soc, 2351);
    assert!(soc.tick().ahb);
    write(&mut soc, CLOCK + 4, 6);
    assert_eq!(soc.cpu_hz(), 67_737_600);
    write(&mut soc, CLOCK + 4, 0);
    write(&mut soc, CLOCK + 0xb8, 15);
    assert_eq!(soc.cpu_hz(), 162_000_000);
    write(&mut soc, CLOCK + 0xb4, 0);
    assert_eq!(soc.cpu_hz(), 0);
}

#[test]
fn timer_and_video_priorities_follow_levels_and_programmed_rank() {
    let mut soc = Spg290::default();
    soc.set_irqs((1 << 8) | (1 << 10) | (1 << 33));
    write(&mut soc, TIMER + 8, 0xffff);
    write(&mut soc, TIMER, 0x8800_0000);
    ticks(&mut soc, 9408);
    assert_eq!(soc.read(IRQ), Some(0x580));
    assert_eq!(soc.read(IRQ + 4), Some(2));
    assert_eq!(soc.vector(), 56);
    write(&mut soc, IRQ + 8, 1);
    assert_eq!(soc.vector(), 55);
    write(&mut soc, IRQ + 20, 7);
    assert_eq!(soc.vector(), 53);
    soc.set_irqs(1 << 33);
    assert_eq!(soc.vector(), 56);
    write(&mut soc, TIMER, 0x0c00_0000);
    assert_eq!(soc.vector(), 30);
    soc.set_irqs(0);
    assert_eq!(soc.vector(), 0);
}

#[test]
fn two_timers_share_one_irq_and_restore_before_reload() {
    let mut soc = Spg290::default();
    for offset in [0, 0x5000] {
        write(&mut soc, TIMER + offset + 8, 0xfffe);
        write(&mut soc, TIMER + offset, 0x8800_0000);
    }
    ticks(&mut soc, 18_815);
    assert_eq!(soc.read(TIMER + 16), Some(65535));
    let mut restored = soc.clone();
    for chip in [&mut soc, &mut restored] {
        ticks(chip, 1);
        assert_eq!(chip.read(TIMER + 16), Some(65534));
        write(chip, TIMER, 0x0400_0000);
        assert_eq!(chip.vector(), 56);
        write(chip, TIMER + 0x5000, 0x0400_0000);
        assert_eq!(chip.vector(), 0);
    }
    assert_eq!(soc, restored);
}

#[test]
fn timer_source_gate_reset_and_illegal_divider() {
    let mut soc = Spg290::default();
    write(&mut soc, TIMER, 0x8000_0000);
    write(&mut soc, CLOCK + 0xe4, 0);
    ticks(&mut soc, 9408);
    assert_eq!(soc.read(TIMER + 16), Some(0));
    write(&mut soc, CLOCK + 0xe4, 256);
    soc.slow_phase = TICKS_PER_SECOND - 32_768;
    ticks(&mut soc, 1);
    assert_eq!(soc.read(TIMER + 16), Some(1));
    write(&mut soc, CLOCK + 0x6c, 2);
    soc.slow_phase = TICKS_PER_SECOND - 32_768;
    ticks(&mut soc, 1);
    assert_eq!(soc.read(TIMER + 16), Some(1));
    write(&mut soc, CLOCK + 0x6c, 0);
    assert_eq!(soc.read(TIMER + 16), Some(0));
    assert!(!soc.write(TIMER, 1, u32::MAX));
}

#[test]
fn capture_compare_and_pwm_edges() {
    let mut soc = Spg290::default();
    for (offset, mode) in [
        (0, 0x4800_0000),
        (0x1000, 0x8000_0000),
        (0x2000, 0xc000_0000),
    ] {
        write(&mut soc, TIMER + offset + 4, mode);
        write(&mut soc, TIMER + offset + 8, 0xfffe);
        write(&mut soc, TIMER + offset + 12, 0xffff);
        write(&mut soc, TIMER + offset, 0x8800_0000);
    }
    assert_eq!(soc.output(2), Some(true));
    soc.capture(0, true);
    assert_eq!(soc.read(TIMER + 12), Some(0xfffe));
    assert_eq!(soc.vector(), 56);
    write(&mut soc, TIMER, 0x0400_0000);
    assert_eq!(soc.vector(), 0);
    ticks(&mut soc, 9408);
    assert_eq!((soc.output(1), soc.output(2)), (Some(true), Some(false)));
    assert_eq!(soc.vector(), 56);
    ticks(&mut soc, 9408);
    assert_eq!((soc.output(1), soc.output(2)), (Some(false), Some(true)));
}

#[test]
fn watchdog_service_expiry_and_bad_key_have_distinct_causes() {
    let mut soc = Spg290::default();
    write(&mut soc, WATCHDOG + 4, 2);
    write(&mut soc, WATCHDOG, 0x8000_0000);
    for _ in 0..2 {
        write(&mut soc, WATCHDOG + 8, 0xa123_4565);
        soc.slow_phase = TICKS_PER_SECOND - 32_768;
        ticks(&mut soc, 1);
    }
    soc.slow_phase = TICKS_PER_SECOND - 32_768;
    assert_eq!(soc.tick().reset, Reset::System);
    assert_eq!(soc.read(CLOCK + 0xe8), Some(2));
    write(&mut soc, CLOCK + 0xe8, 2);
    write(&mut soc, WATCHDOG + 8, 0xa123_4560);
    assert_eq!(soc.tick().reset, Reset::System);
    assert_eq!(soc.read(CLOCK + 0xe8), Some(1));
}

#[test]
fn csi_edges_latch_separately_and_masked_write_cannot_clear_other_lanes() {
    let mut soc = Spg290::default();
    write(&mut soc, GPIO + 0x24, u32::MAX);
    assert_eq!(soc.read(GPIO + 0x24), Some(0x1fff_1fff));
    write(&mut soc, GPIO + 0x84, 0x0202);
    soc.set_inputs(0, 2);
    assert_eq!(soc.vector(), 28);
    assert_eq!(soc.read(GPIO + 0x68), Some(2));
    soc.set_inputs(0, 0);
    assert!(soc.write(GPIO + 0x84, u32::MAX, 0xff << 16));
    assert_eq!(soc.read(GPIO + 0x84), Some(0x0200_0202));
    assert_eq!(soc.vector(), 28);
    assert!(soc.write(GPIO + 0x84, u32::MAX, 0xff << 24));
    assert_eq!(soc.vector(), 0);
    let before = soc.clone();
    assert!(!soc.write(GPIO + 0x68, 0, u32::MAX));
    assert!(!soc.write(TIMER + 2, 0, u32::MAX));
    assert_eq!(soc, before);
}

#[test]
fn system_reset_preserves_external_pin_levels_without_retriggering_edges() {
    let mut soc = Spg290::default();
    soc.set_inputs(7, 2);
    soc.capture(0, true);
    write(&mut soc, CLOCK, 0x47);
    assert_eq!(soc.tick().reset, Reset::System);
    assert_eq!(soc.read(GPIO + 0x64), Some(7));
    assert_eq!(soc.read(GPIO + 0x68), Some(2));
    write(&mut soc, GPIO + 0x84, 2);
    write(&mut soc, TIMER + 4, 0x4800_0000);
    write(&mut soc, TIMER, 0x8800_0000);
    soc.set_inputs(7, 2);
    soc.capture(0, true);
    assert_eq!(soc.vector(), 0);
    soc.capture(0, false);
    soc.capture(0, true);
    assert_eq!(soc.vector(), 56);
}

#[test]
fn zero_duty_pwm_starts_at_the_same_level_as_reload() {
    for (mode, level) in [(0xc000_0000, false), (0xc200_0000, true)] {
        let mut soc = Spg290::default();
        write(&mut soc, TIMER + 4, mode);
        write(&mut soc, TIMER + 8, 0xffff);
        write(&mut soc, TIMER + 12, 0xffff);
        write(&mut soc, TIMER, 0x8000_0000);
        assert_eq!(soc.output(0), Some(level));
        ticks(&mut soc, 9408);
        assert_eq!(soc.output(0), Some(level));
    }
}

mod audio;
mod cd;
mod layers;
mod video;
