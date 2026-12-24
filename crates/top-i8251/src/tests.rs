// SPDX-License-Identifier: MPL-2.0
//! Expected values are taken from the data sheet's formats and rules.

use super::*;

// Mode words, written field by field: stop, parity, length, rate.
const X1: u8 = 0b01;
const X16: u8 = 0b10;
const X64: u8 = 0b11;
const LEN5: u8 = 0b00 << 2;
const LEN7: u8 = 0b10 << 2;
const LEN8: u8 = 0b11 << 2;
const ODD: u8 = 0b01 << 4;
const EVEN: u8 = 0b11 << 4;
const STOP1: u8 = 0b01 << 6;
const STOP15: u8 = 0b10 << 6;
const STOP2: u8 = 0b11 << 6;

/// `TxEN` and `RxE`.
const RUN: u8 = 0x05;

fn chip(mode: u8) -> I8251 {
    let mut chip = I8251::new();
    chip.set_cts(true);
    chip.write_control(mode);
    chip.write_control(RUN);
    chip
}

/// Holds `RxD` for a number of `RxC` periods.
fn hold(chip: &mut I8251, level: bool, clocks: u32) {
    chip.set_rxd(level);
    let mut left = clocks;
    while left != 0 {
        left -= chip.clock_rx(left);
    }
}

/// Sends `cells` bit cells, least significant first, at x16.
fn cells(chip: &mut I8251, value: u16, count: u32) {
    for bit in 0..count {
        hold(chip, (value >> bit) & 1 != 0, 16);
    }
}

/// An 8N1 character at x16 after some idle time.
fn receive(chip: &mut I8251, data: u8) {
    hold(chip, true, 16);
    cells(chip, (u16::from(data) << 1) | 0x200, 10);
}

fn run_tx(chip: &mut I8251, clocks: u32) {
    let mut left = clocks;
    while left != 0 {
        left -= chip.clock_tx(left);
    }
}

/// The `TxD` level during each of the next `clocks` periods.
fn levels<const N: usize>(chip: &mut I8251) -> [bool; N] {
    core::array::from_fn(|_| {
        chip.clock_tx(1);
        chip.txd()
    })
}

#[test]
fn frame_time_follows_divider_length_parity_and_stop() {
    // Stop time in half bits.
    let stops = [(STOP1, 2), (STOP15, 3), (STOP2, 4)];
    for (rate, divider) in [(X1, 1), (X16, 16), (X64, 64)] {
        for length in 0..4_u8 {
            for parity in [0, ODD, EVEN] {
                for (stop, halves) in stops {
                    let mode = rate | (length << 2) | parity | stop;
                    let cells = 1 + 5 + u32::from(length) + u32::from(parity != 0);
                    // At x1 the half bit is dropped (inferred).
                    let expected = cells * divider + halves * divider / 2;
                    let mut chip = chip(mode);
                    chip.write_data(0x55);
                    assert_eq!(chip.clock_tx(1000), 1, "start edge, mode {mode:#04x}");
                    assert!(!chip.txd() && !chip.tx_empty());
                    let mut taken = 0;
                    while !chip.tx_empty() {
                        taken += chip.clock_tx(u32::MAX);
                    }
                    assert_eq!(taken, expected, "mode {mode:#04x}");
                    assert!(chip.txd());
                    assert_eq!(chip.next_event_tx(), None);
                }
            }
        }
    }
}

#[test]
fn frame_bits_are_start_data_parity_stop() {
    // 5 bits, odd parity, x1, two stop bits; the three high bits are dropped.
    let mut odd = chip(X1 | LEN5 | ODD | STOP2);
    odd.write_data(0xe3);
    let wire = levels::<10>(&mut odd);
    let expected = [0, 1, 1, 0, 0, 0, 1, 1, 1, 1].map(|b| b == 1);
    assert_eq!(wire, expected);
    // Even parity of 0x03 is 0.
    let mut even = chip(X1 | LEN7 | EVEN | STOP1);
    even.write_data(0x03);
    let wire = levels::<10>(&mut even);
    assert_eq!(wire, [0, 1, 1, 0, 0, 0, 0, 0, 0, 1].map(|b| b == 1));
}

#[test]
fn next_event_tx_names_each_line_change() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    assert_eq!(chip.next_event_tx(), None);
    chip.write_data(0x02);
    assert_eq!(chip.next_event_tx(), Some(1));
    chip.clock_tx(1);
    // Start and data bit 0 are both low.
    assert_eq!(chip.next_event_tx(), Some(32));
    assert_eq!(chip.clock_tx(10), 10);
    assert_eq!(chip.next_event_tx(), Some(22));
    assert_eq!(chip.clock_tx(100), 22);
    assert!(chip.txd());
    assert_eq!(chip.clock_tx(100), 16);
    assert!(!chip.txd());
    assert_eq!(chip.clock_tx(0), 0);
}

#[test]
fn transmitter_is_double_buffered() {
    let mut chip = chip(X1 | LEN8 | STOP1);
    assert!(chip.tx_ready() && chip.tx_empty());
    chip.write_data(0xff);
    assert!(!chip.tx_ready() && !chip.tx_empty());
    chip.clock_tx(1);
    assert!(chip.tx_ready() && !chip.tx_empty());
    chip.write_data(0x00);
    assert_eq!(chip.read_status() & STATUS_TX_READY, 0);
    // The second start bit follows the first stop bit without a gap.
    run_tx(&mut chip, 9);
    assert!(chip.txd() && !chip.tx_ready());
    chip.clock_tx(1);
    assert!(!chip.txd() && chip.tx_ready());
}

#[test]
fn closing_the_gate_finishes_what_was_written() {
    for by_cts in [true, false] {
        let close = |chip: &mut I8251| {
            if by_cts {
                chip.set_cts(false);
            } else {
                chip.write_control(0x04);
            }
        };
        let mut chip = chip(X1 | LEN8 | STOP1);
        chip.write_data(0x00);
        chip.clock_tx(1);
        chip.write_data(0x00);
        run_tx(&mut chip, 4);
        close(&mut chip);
        assert!(!chip.tx_ready() && !chip.tx_empty());
        // The character in the shifter and the buffered one both go out.
        run_tx(&mut chip, 6);
        assert!(!chip.txd(), "second start bit");
        assert!(!chip.tx_empty());
        // A later write waits for the gate.
        chip.write_data(0x00);
        run_tx(&mut chip, 10);
        assert!(chip.txd() && chip.tx_empty() && !chip.tx_ready());
        assert_eq!(chip.read_status() & STATUS_TX_READY, 0);
        assert_eq!(chip.next_event_tx(), None);
        chip.set_cts(true);
        chip.write_control(RUN);
        assert!(!chip.tx_empty());
        chip.clock_tx(1);
        assert!(!chip.txd());
    }
}

#[test]
fn a_character_written_before_the_first_clock_is_still_sent() {
    let mut chip = chip(X1 | LEN8 | STOP1);
    chip.write_data(0x00);
    chip.set_cts(false);
    chip.clock_tx(1);
    assert!(!chip.txd());
}

#[test]
fn overwriting_a_held_character_makes_it_wait() {
    let mut chip = chip(X1 | LEN8 | STOP1);
    chip.write_data(0x11);
    chip.set_cts(false);
    chip.write_data(0x22);
    assert!(chip.tx_empty());
    assert_eq!(chip.next_event_tx(), None);
}

#[test]
fn tx_ready_pin_differs_from_status_bit() {
    let mut chip = I8251::new();
    chip.write_control(X16 | LEN8 | STOP1);
    assert_eq!(chip.read_status() & STATUS_TX_READY, STATUS_TX_READY);
    assert!(!chip.tx_ready());
    chip.write_control(RUN);
    assert!(!chip.tx_ready());
    chip.set_cts(true);
    assert!(chip.tx_ready());
    chip.write_control(0x04);
    assert!(!chip.tx_ready());
}

#[test]
fn break_holds_the_output_low() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    chip.write_control(RUN | COMMAND_BREAK);
    assert!(!chip.txd());
    chip.write_data(0xff);
    chip.clock_tx(1);
    assert_eq!(chip.next_event_tx(), Some(160));
    run_tx(&mut chip, 160);
    assert!(!chip.txd() && chip.tx_empty());
    chip.write_control(RUN);
    assert!(chip.txd());
}

#[test]
fn receives_a_character_at_the_stop_sample() {
    let mut chip = chip(X16 | LEN8 | STOP2);
    hold(&mut chip, true, 4);
    assert_eq!(chip.next_event_rx(), None);
    cells(&mut chip, 0xa5 << 1, 9);
    chip.set_rxd(true);
    assert_eq!(chip.next_event_rx(), Some(9));
    assert_eq!(chip.clock_rx(8), 8);
    assert!(!chip.rx_ready());
    assert_eq!(chip.clock_rx(100), 1);
    assert!(chip.rx_ready());
    assert_eq!(chip.peek_status() & 0x3a, STATUS_RX_READY);
    assert_eq!(chip.peek_data(), 0xa5);
    assert!(chip.rx_ready(), "a peek changes nothing");
    assert_eq!(chip.read_data(), 0xa5);
    assert!(!chip.rx_ready());
    assert_eq!(chip.next_event_rx(), None);
}

#[test]
fn short_characters_read_with_zero_high_bits() {
    for length in 0..4_u8 {
        let bits = 5 + u32::from(length);
        let mut chip = chip(X16 | (length << 2) | STOP1);
        hold(&mut chip, true, 16);
        let ones = (1_u16 << bits) - 1;
        cells(&mut chip, (ones << 1) | (1 << (bits + 1)), bits + 2);
        assert_eq!(u16::from(chip.read_data()), ones);
    }
}

#[test]
fn false_start_is_ignored() {
    for (rate, divider) in [(X16, 16), (X64, 64)] {
        let mut chip = chip(rate | LEN8 | STOP1);
        hold(&mut chip, true, 4);
        // High again before the middle of the start bit.
        hold(&mut chip, false, divider / 2);
        hold(&mut chip, true, divider * 20);
        assert!(!chip.rx_ready());
        assert_eq!(chip.next_event_rx(), None);
    }
}

#[test]
fn line_must_be_high_after_reset() {
    let mut chip = I8251::new();
    chip.set_rxd(false);
    chip.write_control(X16 | LEN8 | STOP1);
    chip.write_control(RUN);
    hold(&mut chip, false, 1000);
    assert!(!chip.rx_ready() && !chip.break_detected());
    assert_eq!(chip.next_event_rx(), None);
    receive(&mut chip, 0x42);
    assert_eq!(chip.read_data(), 0x42);
}

#[test]
fn parity_error_and_recovery() {
    // 0x01 has one bit set: even parity 1, odd parity 0.
    for (parity, right) in [(EVEN, 1_u16), (ODD, 0)] {
        let wrong = right ^ 1;
        let mut chip = chip(X16 | LEN8 | parity | STOP1);
        hold(&mut chip, true, 16);
        cells(&mut chip, (0x01 << 1) | (wrong << 9) | (1 << 10), 11);
        assert_eq!(chip.read_status() & 0x38, STATUS_PARITY);
        assert_eq!(chip.read_data(), 0x01);
        hold(&mut chip, true, 16);
        cells(&mut chip, (0x01 << 1) | (right << 9) | (1 << 10), 11);
        assert_eq!(chip.read_data(), 0x01);
        assert_eq!(chip.read_status() & 0x38, STATUS_PARITY, "sticky");
        chip.write_control(RUN | COMMAND_ERROR_RESET);
        assert_eq!(chip.read_status() & 0x38, 0);
    }
}

#[test]
fn overrun_keeps_the_new_character_and_recovers() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    receive(&mut chip, 0x11);
    receive(&mut chip, 0x22);
    assert_eq!(chip.read_status() & 0x38, STATUS_OVERRUN);
    assert_eq!(chip.read_data(), 0x22);
    chip.write_control(RUN | COMMAND_ERROR_RESET);
    receive(&mut chip, 0x33);
    assert_eq!(chip.read_status() & 0x38, 0);
    assert_eq!(chip.read_data(), 0x33);
}

#[test]
fn framing_error_and_recovery() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    hold(&mut chip, true, 16);
    cells(&mut chip, 0x5a << 1, 10);
    assert_eq!(chip.read_status() & 0x38, STATUS_FRAMING);
    assert_eq!(chip.read_data(), 0x5a);
    receive(&mut chip, 0x3c);
    assert_eq!(chip.read_data(), 0x3c);
    chip.write_control(RUN | COMMAND_ERROR_RESET);
    assert_eq!(chip.read_status() & 0x38, 0);
}

#[test]
fn receive_enable_gates_delivery() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    chip.write_control(0x01);
    receive(&mut chip, 0x11);
    assert!(!chip.rx_ready());
    chip.write_control(RUN);
    assert!(!chip.rx_ready());
    receive(&mut chip, 0x22);
    assert!(chip.rx_ready());
    chip.write_control(0x01);
    assert!(!chip.rx_ready(), "held clear while disabled");
    // Enabled only after the start bit: not delivered.
    hold(&mut chip, true, 16);
    hold(&mut chip, false, 16);
    chip.write_control(RUN);
    hold(&mut chip, true, 160);
    assert!(!chip.rx_ready());
}

#[test]
fn break_is_detected_after_two_characters() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    hold(&mut chip, true, 16);
    // Two 10-bit characters up to the middle of the second stop bit.
    let second_stop = 1 + 8 + 19 * 16;
    hold(&mut chip, false, second_stop - 1);
    assert!(!chip.break_detected());
    assert_eq!(chip.read_status() & 0x38, STATUS_FRAMING);
    assert_eq!(chip.next_event_rx(), Some(1));
    hold(&mut chip, false, 1);
    assert!(chip.break_detected());
    assert_eq!(chip.read_status() & STATUS_BREAK, STATUS_BREAK);
    assert_eq!(chip.read_data(), 0);
    hold(&mut chip, false, 1000);
    assert!(!chip.rx_ready(), "one character per break");
    assert_eq!(chip.next_event_rx(), None);
    chip.set_rxd(true);
    assert_eq!(chip.next_event_rx(), Some(1));
    hold(&mut chip, true, 1);
    assert!(!chip.break_detected());
}

#[test]
fn one_low_character_is_no_break() {
    let mut chip = chip(X16 | LEN8 | STOP1);
    hold(&mut chip, true, 16);
    hold(&mut chip, false, 160);
    hold(&mut chip, true, 1);
    hold(&mut chip, false, 160);
    assert!(!chip.break_detected());
}

#[test]
fn register_sequence_and_resets() {
    let mut chip = I8251::new();
    assert_eq!(chip.phase(), Phase::Mode);
    chip.write_control(X16);
    assert_eq!(chip.phase(), Phase::Command);
    chip.write_control(0x22);
    assert!(chip.dtr() && chip.rts());
    chip.write_control(COMMAND_RESET | 0x22);
    assert_eq!(chip.phase(), Phase::Mode);
    assert!(!chip.dtr() && !chip.rts());
    // Two sync characters, then one; a value with bit 6 is just a character.
    for (mode, syncs) in [(0x00, 2), (MODE_SINGLE_SYNC, 1)] {
        chip.reset();
        chip.write_control(mode);
        for _ in 0..syncs {
            assert_ne!(chip.phase(), Phase::Command);
            chip.write_control(COMMAND_RESET);
        }
        assert_eq!(chip.phase(), Phase::Command);
    }
    // The documented worst-case recovery: three zeros, then reset.
    chip.reset();
    for value in [0, 0, 0, COMMAND_RESET] {
        chip.write_control(value);
    }
    assert_eq!(chip.phase(), Phase::Mode);
}

#[test]
fn synchronous_mode_transfers_nothing() {
    let mut chip = I8251::new();
    chip.set_cts(true);
    for value in [MODE_SINGLE_SYNC | LEN8, 0x16, RUN | COMMAND_HUNT] {
        chip.write_control(value);
    }
    chip.write_data(0);
    assert_eq!(chip.next_event_tx(), None);
    assert_eq!(chip.clock_tx(100), 100);
    assert!(chip.txd());
    hold(&mut chip, true, 4);
    hold(&mut chip, false, 1000);
    assert_eq!(chip.next_event_rx(), None);
    assert!(!chip.rx_ready() && !chip.break_detected());
}

#[test]
fn dsr_is_status_bit_seven_and_survives_reset() {
    let mut chip = I8251::new();
    chip.set_dsr(true);
    chip.reset();
    assert_eq!(chip.read_status(), 0x85);
    chip.set_dsr(false);
    assert_eq!(chip.read_status(), 0x05);
}

/// Moves every byte from one chip to another, a clock at a time, or by jumps.
fn loop_back(mode: u8, jump: bool) {
    let mut sender = chip(mode);
    let mut receiver = chip(mode);
    hold(&mut receiver, true, 1);
    let mut next = 0_u16;
    let mut got = 0_u16;
    while got < 256 {
        if next < 256 && sender.tx_ready() {
            sender.write_data(next.to_le_bytes()[0]);
            next += 1;
        }
        let step = if jump {
            let events = [sender.next_event_tx(), receiver.next_event_rx()];
            events.into_iter().flatten().min().expect("stalled")
        } else {
            1
        };
        // The line changes at the last period of the step.
        receiver.set_rxd(sender.txd());
        hold(&mut receiver, sender.txd(), step - 1);
        assert_eq!(sender.clock_tx(step), step);
        hold(&mut receiver, sender.txd(), 1);
        if receiver.rx_ready() {
            assert_eq!(u16::from(receiver.read_data()), got);
            got += 1;
        }
        assert_eq!(receiver.read_status() & 0x78, 0);
    }
}

#[test]
fn loop_back_of_all_bytes() {
    for rate in [X1, X16, X64] {
        for jump in [false, true] {
            loop_back(rate | LEN8 | EVEN | STOP1, jump);
        }
    }
    loop_back(X16 | LEN8 | STOP15, false);
}

#[test]
fn parity_error_shows_at_the_parity_sample() {
    let mut chip = chip(X16 | LEN8 | EVEN | STOP1);
    hold(&mut chip, true, 16);
    // Start and 0x01; its even parity bit is 1, so send 0.
    cells(&mut chip, 0x01 << 1, 9);
    chip.set_rxd(false);
    assert_eq!(chip.next_event_rx(), Some(9));
    assert_eq!(chip.clock_rx(8), 8);
    assert_eq!(chip.read_status() & STATUS_PARITY, 0);
    assert_eq!(chip.clock_rx(100), 1);
    assert_eq!(chip.read_status() & 0x3a, STATUS_PARITY);
    chip.write_control(RUN | COMMAND_ERROR_RESET);
    hold(&mut chip, false, 7);
    hold(&mut chip, true, 16);
    assert_eq!(chip.read_status() & 0x3a, STATUS_RX_READY);
}

/// One byte shifting, one waiting, a received one pending with a parity error.
fn busy() -> I8251 {
    let mut chip = chip(X16 | LEN8 | EVEN | STOP1);
    hold(&mut chip, true, 16);
    cells(&mut chip, (0x01 << 1) | (1 << 10), 11);
    chip.write_data(0x00);
    run_tx(&mut chip, 20);
    chip.write_data(0x00);
    assert!(!chip.txd() && chip.rx_ready() && !chip.tx_ready());
    assert_ne!(chip.read_status() & STATUS_PARITY, 0);
    chip
}

#[test]
fn both_resets_drop_everything_in_flight() {
    for pin in [true, false] {
        let mut chip = busy();
        if pin {
            chip.reset();
        } else {
            chip.write_control(COMMAND_RESET);
        }
        assert!(chip.txd() && chip.tx_empty() && !chip.rx_ready());
        assert_eq!(chip.read_status(), STATUS_TX_READY | STATUS_TX_EMPTY);
        assert_eq!(chip.peek_data(), 0);
        // The same format again: nothing of the old frames comes back.
        chip.write_control(X16 | LEN8 | EVEN | STOP1);
        chip.write_control(RUN);
        assert_eq!(chip.next_event_tx(), None);
        for _ in 0..400 {
            chip.clock_tx(1);
            assert!(chip.txd());
        }
        assert!(chip.valid());
    }
}

struct Bytes {
    data: [u8; 256],
    used: usize,
}

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.data[self.used..self.used + bytes.len()].copy_from_slice(bytes);
        self.used += bytes.len();
    }
}

#[test]
fn round_trip_in_the_middle_of_both_characters() {
    use top_state::Pod;
    let mut chip = chip(X16 | LEN8 | ODD | STOP2);
    hold(&mut chip, true, 16);
    cells(&mut chip, 0x5a << 1, 5);
    chip.write_data(0xc3);
    run_tx(&mut chip, 40);
    assert!(chip.tx.active && chip.rx.assembling && chip.valid());
    let mut saved = Bytes {
        data: [0; 256],
        used: 0,
    };
    chip.put(&mut saved);
    let mut loaded = I8251::new();
    let mut source = &saved.data[..saved.used];
    loaded.get(&mut source).expect("loads");
    assert_eq!(loaded, chip);
    assert!(source.is_empty() && loaded.valid());
    for _ in 0..200 {
        assert_eq!(loaded.clock_tx(1), chip.clock_tx(1));
        assert_eq!(loaded.clock_rx(1), chip.clock_rx(1));
        assert_eq!(loaded, chip);
    }
}

/// Each change must make a valid state invalid.
fn refused(base: I8251, damage: &[fn(&mut I8251)]) {
    assert!(base.valid());
    for (number, change) in damage.iter().enumerate() {
        let mut chip = base;
        change(&mut chip);
        assert!(!chip.valid(), "damage {number}");
        // Refused or not, running it must not overflow or hang.
        for level in [false, true] {
            chip.set_rxd(level);
            let _ = (chip.next_event_tx(), chip.next_event_rx());
            chip.clock_tx(u32::MAX);
            chip.clock_rx(u32::MAX);
            chip.clock_tx(1);
            chip.clock_rx(1);
        }
    }
}

#[test]
fn damaged_states_without_a_format_are_refused() {
    let fresh = I8251::new();
    refused(
        fresh,
        &[
            |c| c.mode = 1,
            |c| c.command = 1,
            |c| c.errors = STATUS_OVERRUN,
            |c| c.tx.committed = true,
            |c| c.tx.active = true,
            |c| c.tx.frame = 2,
            |c| c.tx.position = 1,
            |c| c.rx.was_high = true,
            |c| {
                c.phase = Phase::Sync1;
                c.mode = X16;
            },
            |c| {
                c.phase = Phase::Sync2;
                c.mode = X16;
            },
            |c| {
                c.phase = Phase::Sync2;
                c.mode = MODE_SINGLE_SYNC;
            },
        ],
    );
}

#[test]
fn damaged_states_in_mid_character_are_refused() {
    // 8E1 at x16, in the middle of both characters.
    let mut running = chip(X16 | LEN8 | EVEN | STOP1);
    hold(&mut running, true, 16);
    cells(&mut running, 0x5a << 1, 5);
    running.write_data(0x0f);
    run_tx(&mut running, 20);
    refused(
        running,
        &[
            |c| c.command |= COMMAND_ERROR_RESET,
            |c| c.command |= COMMAND_RESET,
            |c| c.command |= COMMAND_HUNT,
            |c| c.errors = 0x01,
            |c| c.tx.committed = true,
            |c| c.tx.position = 176,
            |c| c.tx.position = u32::MAX,
            |c| c.tx.frame |= 1,
            |c| c.tx.frame ^= 1 << 9,
            |c| c.tx.frame |= 1 << 10,
            |c| c.tx.frame = u16::MAX,
            |c| c.tx.active = false,
            |c| c.rx.index = 11,
            |c| c.rx.index = u8::MAX,
            |c| c.rx.countdown = 0,
            |c| c.rx.countdown = 17,
            |c| c.rx.countdown = u32::MAX,
            |c| c.rx.shift = 1 << 9,
            |c| c.rx.shift = u16::MAX,
            |c| c.rx.low_run = u32::MAX,
            |c| c.rx.broken = true,
            |c| {
                c.rx.was_high = true;
                c.rx.low_run = 1;
            },
            |c| {
                c.rx.index = 0;
                c.rx.shift = 0;
                c.rx.countdown = 9;
            },
            |c| c.rx.assembling = false,
        ],
    );
}

#[test]
fn damaged_idle_states_are_refused() {
    // 5N1 at x1, idle.
    let idle = chip(X1 | LEN5 | STOP1);
    refused(
        idle,
        &[
            |c| c.errors = STATUS_PARITY,
            |c| c.rx.buffer = 0x20,
            |c| c.rx.index = 1,
            |c| c.rx.countdown = 1,
            |c| c.rx.shift = 1,
            |c| c.rx.wanted = true,
            |c| {
                c.rx.assembling = true;
                c.rx.countdown = 1;
            },
            |c| {
                c.rx.ready = true;
                c.command = 0;
            },
            |c| c.phase = Phase::Mode,
        ],
    );
}

#[test]
fn a_long_mixed_run_stays_valid() {
    // A fixed linear congruential sequence: the same run every time.
    let mut seed = 1_u32;
    let mut draw = move |below: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % below
    };
    let mut chip = I8251::new();
    for step in 0..200_000_u32 {
        let value = draw(256).to_le_bytes()[0];
        match draw(16) {
            0 => chip.write_data(value),
            // Resets are rare, so that characters get through.
            1 if draw(20) == 0 => chip.write_control(COMMAND_RESET),
            1 if draw(20) == 0 => chip.reset(),
            1 => chip.write_control(value & !COMMAND_RESET),
            2 => chip.set_cts(draw(4) != 0),
            3 => chip.set_rxd(value & 1 != 0),
            4 => {
                chip.read_data();
            }
            5..=9 => {
                chip.clock_tx(draw(200));
            }
            _ => {
                chip.clock_rx(draw(200));
            }
        }
        assert!(chip.valid(), "step {step}: {chip:?}");
    }
}
