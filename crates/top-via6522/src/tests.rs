// SPDX-License-Identifier: MPL-2.0
//! Tests from the manufacturers' sheets, with own values.

use super::*;

const SHIFT_IN_CLOCK: u8 = 0x08;
const SHIFT_IN_EXTERNAL: u8 = 0x0C;
const SHIFT_FREE_RUN: u8 = 0x10;
const SHIFT_OUT_TIMER: u8 = 0x14;
const SHIFT_OUT_CLOCK: u8 = 0x18;
const SHIFT_OUT_EXTERNAL: u8 = 0x1C;

fn start_timer1(via: &mut Via, count: u16) {
    let [low, high] = count.to_le_bytes();
    via.write(Register::T1CounterLow, low);
    via.write(Register::T1CounterHigh, high);
}

fn start_timer2(via: &mut Via, count: u16) {
    let [low, high] = count.to_le_bytes();
    via.write(Register::T2CounterLow, low);
    via.write(Register::T2CounterHigh, high);
}

/// Clocks until `flag` rises, at most `limit`.
fn clocks_until(via: &mut Via, flag: u8, limit: u32) -> Option<u32> {
    (1..=limit).find(|_| {
        via.clock();
        via.flags & flag != 0
    })
}

#[test]
fn every_select_value_has_its_register() {
    assert_eq!(Register::from_select(0x1D), Register::Flags);
    assert_eq!(Register::from_select(0x0F), Register::PortAQuiet);
    let mut via = Via::new();
    via.write(Register::from_select(2), 0x5A);
    via.write(Register::from_select(3), 0xA5);
    assert_eq!(via.direction, [0xA5, 0x5A]);
}

#[test]
fn a_port_mixes_outputs_and_inputs() {
    let mut via = Via::new();
    via.write(Register::DirectionA, 0xF0);
    via.write(Register::PortA, 0xA5);
    via.set_port(PORT_A, 0x3C);
    assert_eq!(via.read(Register::PortA), 0xAC);
    assert_eq!(via.pins(PORT_A), 0xAC);
    assert_eq!(via.driven(PORT_A), 0xF0);
}

#[test]
fn a_latched_port_keeps_the_levels_of_the_edge() {
    let mut via = Via::new();
    via.set_port(PORT_A, 0x11);
    via.write(Register::Auxiliary, ACR_LATCH_A);
    via.set_port(PORT_A, 0x22);
    assert_eq!(via.read(Register::PortA), 0x11);
    via.set_ca1(false);
    via.set_port(PORT_A, 0x33);
    assert_eq!(via.read(Register::PortA), 0x22);
    via.write(Register::Auxiliary, 0);
    assert_eq!(via.read(Register::PortA), 0x33);
}

#[test]
fn timer_1_flags_once_and_loads_its_latch() {
    let mut via = Via::new();
    start_timer1(&mut via, 3);
    let mut seen = [0; 7];
    let mut flags = [false; 7];
    for (value, flag) in seen.iter_mut().zip(&mut flags) {
        via.clock();
        *value = via.timer1.counter;
        *flag = via.flags & IFR_T1 != 0;
    }
    assert_eq!(seen, [3, 2, 1, 0, 0xFFFF, 3, 2]);
    assert_eq!(flags, [false, false, false, false, true, true, true]);
    let _ = via.read(Register::T1CounterLow);
    assert_eq!(clocks_until(&mut via, IFR_T1, 1000), None);
}

#[test]
fn timer_1_repeats_and_drives_pb7() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, ACR_T1_FREE_RUN | ACR_T1_PB7);
    start_timer1(&mut via, 8);
    assert_eq!(via.pins(PORT_B) & 0x80, 0);
    assert_eq!(via.driven(PORT_B), 0x80);
    for level in [0x80, 0, 0x80] {
        assert_eq!(clocks_until(&mut via, IFR_T1, 100), Some(10));
        assert_eq!(via.pins(PORT_B) & 0x80, level);
        // The latch decides the period after this one.
        via.write(Register::T1LatchHigh, 0);
        assert_eq!(via.flags, 0);
    }
}

#[test]
fn timer_2_flags_once_and_counts_on() {
    let mut via = Via::new();
    start_timer2(&mut via, 0x0102);
    assert_eq!(clocks_until(&mut via, IFR_T2, 1000), Some(0x104));
    via.clock();
    assert_eq!(via.peek(Register::T2CounterLow), 0xFE);
    assert_eq!(via.read(Register::T2CounterHigh), 0xFF);
    assert_eq!(via.flags, IFR_T2);
    let _ = via.read(Register::T2CounterLow);
    assert_eq!(clocks_until(&mut via, IFR_T2, 0x2_0000), None);
}

#[test]
fn timer_2_counts_pulses() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, ACR_T2_PULSES);
    start_timer2(&mut via, 3);
    via.run(50);
    assert_eq!(via.timer2.counter, 3);
    for left in [2, 1, 0] {
        assert_eq!(via.flags, 0);
        via.set_port(PORT_B, 0xBF);
        via.run(5);
        via.set_port(PORT_B, 0xFF);
        via.run(5);
        assert_eq!(via.timer2.counter, left);
    }
    assert_eq!(via.flags, IFR_T2);
}

#[test]
fn flags_and_enables_make_the_interrupt() {
    let mut via = Via::new();
    via.set_ca1(false);
    assert_eq!(via.peek(Register::Flags), IFR_CA1);
    via.write(Register::Enables, IFR_ANY | IFR_CA1 | IFR_T1);
    assert!(via.interrupt());
    assert_eq!(via.peek(Register::Flags), IFR_ANY | IFR_CA1);
    via.write(Register::Enables, IFR_CA1);
    assert!(!via.interrupt());
    assert_eq!(via.read(Register::Enables), IFR_ANY | IFR_T1);
    via.write(Register::Flags, IFR_ANY | IFR_CA1);
    assert_eq!(via.flags, 0);
}

#[test]
fn control_lines_answer_to_the_selected_edge() {
    let mut via = Via::new();
    // CB2 rising and independent, CB1 rising, CA2 falling, CA1 falling.
    via.write(Register::Peripheral, 0x70);
    via.set_cb1(false);
    via.set_cb2(false);
    assert_eq!(via.flags, 0);
    via.set_cb1(true);
    via.set_cb2(true);
    via.set_ca2(false);
    assert_eq!(via.flags, IFR_CB1 | IFR_CB2 | IFR_CA2);
    let _ = via.read(Register::PortAQuiet);
    assert_eq!(via.flags, IFR_CB1 | IFR_CB2 | IFR_CA2);
    let _ = via.read(Register::PortA);
    let _ = via.read(Register::PortB);
    assert_eq!(via.flags, IFR_CB2);
}

#[test]
fn handshake_and_pulse_outputs() {
    let mut via = Via::new();
    assert_eq!((via.ca2(), via.cb2()), (None, None));
    // CB2 pulse output, CA2 handshake output.
    via.write(Register::Peripheral, 0xA8);
    let _ = via.read(Register::PortA);
    let _ = via.read(Register::PortB);
    assert_eq!((via.ca2(), via.cb2()), (Some(false), Some(true)));
    via.write(Register::PortB, 0);
    assert_eq!(via.cb2(), Some(false));
    via.clock();
    assert_eq!((via.ca2(), via.cb2()), (Some(false), Some(true)));
    via.set_ca1(false);
    assert_eq!(via.ca2(), Some(true));
    // Fixed levels.
    via.write(Register::Peripheral, 0xCE);
    assert_eq!((via.ca2(), via.cb2()), (Some(true), Some(false)));
}

#[test]
fn the_shift_register_sends_at_the_clock_rate() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, SHIFT_OUT_CLOCK);
    via.write(Register::Shift, 0xB2);
    let mut sent = 0_u8;
    let mut clock = true;
    let mut edges = 0;
    for step in 1..=17 {
        assert_eq!(via.flags & IFR_SHIFT, 0);
        via.clock();
        let level = via.cb1().expect("the chip drives the clock");
        assert_eq!(level == clock, step == 1);
        edges += u32::from(level != clock);
        if level && !clock {
            sent = (sent << 1) | u8::from(via.cb2() == Some(true));
        }
        clock = level;
    }
    assert_eq!((edges, sent), (16, 0xB2));
    assert_eq!(via.flags & IFR_SHIFT, IFR_SHIFT);
    // The byte went round.
    assert_eq!(via.peek(Register::Shift), 0xB2);
    via.run(40);
    assert_eq!(via.cb1(), Some(true));
    let _ = via.read(Register::Shift);
    assert_eq!(clocks_until(&mut via, IFR_SHIFT, 100), Some(17));
}

#[test]
fn the_shift_register_receives_at_the_clock_rate() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, SHIFT_IN_CLOCK);
    let _ = via.read(Register::Shift);
    let mut pattern = 0x6D_u8;
    let mut clocks = 0;
    while via.flags & IFR_SHIFT == 0 {
        if via.cb1() == Some(false) {
            via.set_cb2(pattern & 0x80 != 0);
            pattern <<= 1;
        }
        via.clock();
        clocks += 1;
    }
    assert_eq!(clocks, 18);
    assert_eq!(via.read(Register::Shift), 0x6D);
}

#[test]
fn timer_2_clocks_the_shift_register() {
    let mut via = Via::new();
    via.write(Register::T2CounterLow, 6);
    via.write(Register::Auxiliary, SHIFT_OUT_TIMER);
    via.write(Register::T2CounterHigh, 0);
    via.write(Register::Shift, 0x0F);
    // The first pass comes with the time-out, the others 8 clocks apart.
    assert_eq!(clocks_until(&mut via, IFR_T2, 100), Some(8));
    assert_eq!(via.cb1(), Some(false));
    assert_eq!(clocks_until(&mut via, IFR_SHIFT, 1000), Some(15 * 8));
}

#[test]
fn free_run_sends_without_a_flag() {
    let mut via = Via::new();
    via.write(Register::T2CounterLow, 0);
    via.write(Register::Auxiliary, SHIFT_FREE_RUN);
    via.write(Register::T2CounterHigh, 0);
    via.write(Register::Shift, 0x01);
    via.run(2 * 16);
    assert_eq!(via.peek(Register::Shift), 0x01);
    via.run(4);
    assert_eq!(via.peek(Register::Shift), 0x02);
    assert_eq!(via.flags & IFR_SHIFT, 0);
}

#[test]
fn an_external_clock_shifts_and_flags_at_once() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, SHIFT_IN_EXTERNAL);
    let _ = via.read(Register::Shift);
    for byte in [0xC5_u8, 0x3A] {
        for bit in (0..8).rev() {
            assert_eq!(via.flags & IFR_SHIFT, 0);
            via.set_cb1(false);
            via.set_cb2((byte >> bit) & 1 != 0);
            via.set_cb1(true);
        }
        assert_eq!(via.flags & IFR_SHIFT, IFR_SHIFT);
        assert_eq!(via.read(Register::Shift), byte);
    }

    via.write(Register::Auxiliary, SHIFT_OUT_EXTERNAL);
    via.write(Register::Shift, 0x96);
    let mut sent = 0_u8;
    for _ in 0..8 {
        assert_eq!(via.flags & IFR_SHIFT, 0);
        via.set_cb1(false);
        sent = (sent << 1) | u8::from(via.cb2() == Some(true));
        via.set_cb1(true);
    }
    assert_eq!((sent, via.flags & IFR_SHIFT), (0x96, IFR_SHIFT));
}

#[test]
fn a_partial_transfer_starts_again_after_an_access() {
    let mut via = Via::new();
    via.write(Register::Auxiliary, SHIFT_IN_EXTERNAL);
    let pulse = |via: &mut Via| {
        via.set_cb1(false);
        via.set_cb1(true);
    };
    (0..5).for_each(|_| pulse(&mut via));
    let _ = via.read(Register::Shift);
    (0..7).for_each(|_| pulse(&mut via));
    assert_eq!(via.flags & IFR_SHIFT, 0);
    pulse(&mut via);
    assert_eq!(via.flags & IFR_SHIFT, IFR_SHIFT);
}

#[test]
fn reset_leaves_the_timers_and_the_shift_register() {
    let mut via = Via::new();
    start_timer1(&mut via, 0x1234);
    via.write(Register::Shift, 0x77);
    via.write(Register::DirectionB, 0xFF);
    via.write(Register::Enables, 0xFF);
    via.set_ca1(false);
    assert!(via.interrupt());
    via.reset();
    assert!(!via.interrupt());
    assert_eq!(via.driven(PORT_B), 0);
    assert_eq!(via.timer1.latch, 0x1234);
    assert_eq!(via.peek(Register::Shift), 0x77);
    assert_eq!(clocks_until(&mut via, IFR_T1, 0x2000), None);
}

/// A small linear congruential sequence; the values only need to vary.
fn next(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
    *seed >> 16
}

#[test]
fn a_run_equals_single_clocks() {
    let mut seed = 0x6522;
    let mut single = Via::new();
    let mut fast = Via::new();
    for _ in 0..4_000 {
        let value = next(&mut seed).to_le_bytes()[0];
        let select = next(&mut seed).to_le_bytes()[0];
        for via in [&mut single, &mut fast] {
            match select % 24 {
                16 => via.set_port(PORT_B, value),
                17 => via.set_cb1(value & 1 != 0),
                18 => via.set_cb2(value & 1 != 0),
                19 => via.set_ca1(value & 1 != 0),
                20..=22 => {
                    let _ = via.read(Register::from_select(value));
                }
                // Short timer periods, so that time-outs happen.
                5 | 7 | 9 => via.write(Register::from_select(select % 24), value & 1),
                select => via.write(Register::from_select(select), value),
            }
        }
        let clocks = next(&mut seed) % 700;
        let mut left = clocks;
        while left > 0 {
            let event = single.clocks_to_event();
            let before = single;
            for step in 1..=event.min(left) {
                single.clock();
                if step < event {
                    assert_eq!(single.flags, before.flags);
                    assert_eq!(single.cb1(), before.cb1());
                    assert_eq!(single.pins(PORT_B), before.pins(PORT_B));
                }
            }
            left -= event.min(left);
        }
        fast.run(clocks);
        assert_eq!(single, fast);
    }
}
