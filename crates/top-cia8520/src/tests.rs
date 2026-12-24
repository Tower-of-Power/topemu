// SPDX-License-Identifier: MPL-2.0
//! Values are from \[1] appendix F unless a test says otherwise.

use super::access::{Access, E_PERIOD, access};
use super::*;

#[test]
fn register_select_follows_the_chip_register_map() {
    let expected = [
        Register::Pra,
        Register::Prb,
        Register::Ddra,
        Register::Ddrb,
        Register::Talo,
        Register::Tahi,
        Register::Tblo,
        Register::Tbhi,
        Register::TodLow,
        Register::TodMid,
        Register::TodHigh,
        Register::Unused,
        Register::Sdr,
        Register::Icr,
        Register::Cra,
        Register::Crb,
    ];
    for (select, register) in (0_u8..).zip(expected) {
        assert_eq!(Register::from_select(select), register);
        assert_eq!(Register::from_select(select | 0xF0), register);
    }
}

#[test]
fn timer_b_input_uses_control_b_bits_six_and_five() {
    assert_eq!(TimerBInput::from_control(0x9F), TimerBInput::Clock);
    assert_eq!(TimerBInput::from_control(0x20), TimerBInput::Count);
    assert_eq!(TimerBInput::from_control(0x40), TimerBInput::TimerA);
    assert_eq!(TimerBInput::from_control(0x60), TimerBInput::TimerAGated);
}

#[test]
fn port_read_returns_pin_levels() {
    let mut cia = CiaState::reset();
    assert_eq!(cia.pins(0, 0xA5), 0xA5);
    cia.port[0] = 0xF0;
    cia.direction[0] = 0xCC;
    // Outputs (1100 1100) show the latch, inputs the board level.
    assert_eq!(cia.pins(0, 0x33), 0xF3);
}

#[test]
fn interrupt_control_sets_clears_and_reads_once() {
    let mut cia = CiaState::reset();
    cia.write_mask(ICR_IR | 0x7F);
    assert_eq!(cia.mask, ICR_SOURCES);
    cia.write_mask(ICR_TA | ICR_FLAG);
    assert_eq!(cia.mask, ICR_TB | ICR_ALARM | ICR_SP);

    // A masked source is visible but does not assert the output.
    cia.pending = ICR_TA;
    assert!(!cia.interrupt());
    assert_eq!(cia.read_pending(), ICR_TA);

    cia.pending = ICR_TA | ICR_SP;
    assert!(cia.interrupt());
    assert_eq!(cia.read_pending(), ICR_IR | ICR_TA | ICR_SP);
    assert!(!cia.interrupt());
    assert_eq!(cia.read_pending(), 0);
}

const FLOAT: [u8; 2] = [0xFF; 2];

/// Clocks until `source` is requested, up to `limit`.
fn clocks_until(cia: &mut CiaState, source: u8, limit: u32) -> Option<u32> {
    (1..=limit).find(|_| {
        cia.clock();
        cia.read(Register::Icr, FLOAT) & source != 0
    })
}

#[test]
fn continuous_timer_repeats_every_latch_plus_one_clocks() {
    let mut cia = CiaState::reset();
    cia.write(Register::Talo, 4);
    assert_eq!(cia.counter[0], 0xFFFF, "the low byte loads nothing");
    cia.write(Register::Tahi, 0);
    assert_eq!(cia.counter[0], 4, "a stopped timer loads on the high byte");
    cia.write(Register::Cra, CR_START);
    for _ in 0..3 {
        assert_eq!(clocks_until(&mut cia, ICR_TA, 10), Some(5));
    }
    // A running timer takes the new latch only at the next underflow.
    cia.write(Register::Talo, 1);
    cia.write(Register::Tahi, 0);
    assert_eq!(clocks_until(&mut cia, ICR_TA, 10), Some(5));
    assert_eq!(clocks_until(&mut cia, ICR_TA, 10), Some(2));
    // The strobe loads at once and reads back as zero.
    cia.write(Register::Talo, 9);
    cia.write(Register::Cra, CR_START | CR_LOAD);
    assert_eq!(cia.read(Register::Talo, FLOAT), 9);
    assert_eq!(cia.read(Register::Cra, FLOAT), CR_START);
}

#[test]
fn one_shot_timer_starts_on_the_high_byte_and_stops() {
    let mut cia = CiaState::reset();
    cia.write(Register::Crb, CR_RUNMODE);
    cia.write(Register::Tblo, 2);
    cia.write(Register::Tbhi, 0);
    assert_eq!(cia.read(Register::Crb, FLOAT), CR_RUNMODE | CR_START);
    assert_eq!(clocks_until(&mut cia, ICR_TB, 10), Some(3));
    assert_eq!(cia.read(Register::Crb, FLOAT), CR_RUNMODE);
    assert_eq!(cia.counter[1], 2, "reloaded");
    assert_eq!(clocks_until(&mut cia, ICR_TB, 10), None);
}

#[test]
fn timer_b_counts_timer_a_underflows_while_count_is_high() {
    let mut cia = CiaState::reset();
    cia.latch = [1, 2];
    cia.counter = [1, 2];
    cia.write(Register::Crb, CR_START | 0x60);
    cia.write(Register::Cra, CR_START);
    assert_eq!(clocks_until(&mut cia, ICR_TB, 20), Some(6));
    cia.set_count_input(false);
    assert_eq!(clocks_until(&mut cia, ICR_TB, 20), None);
    cia.write(Register::Crb, CR_START | 0x40);
    assert_eq!(clocks_until(&mut cia, ICR_TB, 20), Some(6));
}

#[test]
fn timers_count_rising_count_edges() {
    let mut cia = CiaState::reset();
    cia.latch = [0, 1];
    cia.counter = [0, 1];
    cia.write(Register::Cra, CR_START | CRA_INMODE);
    cia.write(Register::Crb, CR_START | 0x20);
    cia.clock();
    cia.set_count_input(false);
    assert_eq!(cia.read(Register::Icr, FLOAT), 0);
    cia.set_count_input(true);
    assert_eq!(cia.read(Register::Icr, FLOAT), ICR_TA);
    cia.set_count_input(false);
    cia.set_count_input(true);
    assert_eq!(cia.read(Register::Icr, FLOAT), ICR_TA | ICR_TB);
}

#[test]
fn timer_outputs_replace_port_b_pins() {
    let mut cia = CiaState::reset();
    cia.latch = [1, 0];
    cia.counter = [1, 0];
    // Timer A pulses on pin 6; the direction register says input.
    cia.write(Register::Cra, CR_START | CR_PBON);
    let level = |cia: &mut CiaState| cia.read(Register::Prb, [0, 0]);
    let pulses = [0, 0x40, 0, 0x40].map(|expected| {
        cia.clock();
        level(&mut cia) == expected
    });
    assert_eq!(pulses, [true; 4]);
    // Timer B toggles pin 7, high from the start.
    cia.write(Register::Cra, 0);
    cia.write(Register::Crb, CR_START | CR_PBON | CR_OUTMODE);
    assert_eq!(level(&mut cia), 0x80);
    cia.clock();
    assert_eq!(level(&mut cia), 0);
    cia.clock();
    assert_eq!(level(&mut cia), 0x80);
}

#[test]
fn event_counter_latches_stops_and_raises_the_alarm() {
    let mut cia = CiaState::reset();
    cia.write(Register::Crb, CRB_ALARM);
    cia.write(Register::TodHigh, 0x01);
    cia.write(Register::TodMid, 0x00);
    cia.write(Register::TodLow, 0x01);
    cia.write(Register::Crb, 0);
    assert_eq!((cia.tod, cia.alarm), (0, 0x01_0001));

    cia.write(Register::TodHigh, 0x00);
    cia.write(Register::TodMid, 0xFF);
    cia.tod_edge();
    assert_eq!(cia.tod, 0x00_FF00, "stopped until the low byte is written");
    cia.write(Register::TodLow, 0xFF);
    assert_eq!(cia.read(Register::TodHigh, FLOAT), 0x00);
    cia.tod_edge();
    assert_eq!(cia.tod, 0x01_0000, "counts while the outputs are latched");
    assert_eq!(cia.read(Register::TodMid, FLOAT), 0xFF);
    assert_eq!(cia.read(Register::TodLow, FLOAT), 0xFF);
    assert_eq!(cia.read(Register::TodLow, FLOAT), 0x00);

    assert_eq!(cia.pending, 0);
    cia.tod_edge();
    assert_eq!(cia.pending, ICR_ALARM);
    cia.tod = 0x00FF_FFFF;
    cia.tod_edge();
    assert_eq!(cia.tod, 0);
}

#[test]
fn serial_input_takes_eight_rising_edges() {
    let mut cia = CiaState::reset();
    let byte = 0xA7_u8;
    for bit in (0..8).rev() {
        assert_eq!(cia.pending, 0);
        cia.set_count_input(false);
        cia.set_data_input(byte >> bit & 1 != 0);
        cia.set_count_input(true);
    }
    assert_eq!(cia.pending, ICR_SP);
    assert_eq!(cia.read(Register::Sdr, FLOAT), byte);
}

#[test]
fn serial_output_reaches_a_second_unit_without_a_gap() {
    let mut sender = CiaState::reset();
    let mut receiver = CiaState::reset();
    sender.latch[0] = 1;
    sender.counter[0] = 1;
    sender.write(Register::Cra, CR_START | CRA_SPMODE);
    sender.write(Register::Sdr, 0x3C);
    sender.write(Register::Sdr, 0xC5);
    let mut bytes = [0; 2];
    let mut count = 0;
    // Two clocks for each underflow, two underflows for each bit.
    for clock in 1..=64 {
        sender.clock();
        receiver.set_data_input(sender.data_line());
        receiver.set_count_input(sender.count_line());
        if receiver.read(Register::Icr, FLOAT) & ICR_SP != 0 {
            assert_eq!(clock, 32 * (count + 1));
            bytes[count] = receiver.read(Register::Sdr, FLOAT);
            count += 1;
        }
        let sent = sender.read(Register::Icr, FLOAT) & ICR_SP != 0;
        assert_eq!(sent, clock % 32 == 0);
    }
    assert_eq!(bytes, [0x3C, 0xC5]);
    assert!(sender.count_line(), "CNT returns high");
    assert!(sender.data_line(), "SP keeps the last bit");
    assert!(!sender.output.busy);
}

#[test]
fn flag_edge_requests_an_interrupt() {
    let mut cia = CiaState::reset();
    cia.write(Register::Icr, ICR_IR | ICR_FLAG);
    cia.flag_edge();
    assert!(cia.interrupt());
}

/// Arrival phase, register time and release time for every phase at which a
/// 14 MHz processor can arrive.
const ACCESS_TIMES: [(u8, u8, u8); 20] = [
    (0, 40, 64),
    (2, 38, 62),
    (4, 36, 60),
    (6, 34, 58),
    (8, 32, 56),
    (10, 30, 54),
    (12, 28, 52),
    (14, 26, 50),
    (16, 24, 48),
    (18, 62, 86),
    (20, 60, 84),
    (22, 58, 82),
    (24, 56, 80),
    (26, 54, 78),
    (28, 52, 76),
    (30, 50, 74),
    (32, 48, 72),
    (34, 46, 70),
    (36, 44, 68),
    (38, 42, 66),
];

#[test]
fn an_access_waits_for_its_e_clock_phase() {
    for (phase, register, release) in ACCESS_TIMES {
        assert_eq!(access(phase), Access { register, release }, "phase {phase}");
        // Registers are reached at the edge at which the timers count.
        assert_eq!((phase + register) % E_PERIOD, 0);
        assert_eq!(access(phase + E_PERIOD), access(phase));
        // The next access of a processor that does nothing else.
        let next = access(phase + release);
        assert_eq!(next.register + release - register, 2 * E_PERIOD);
    }
}
