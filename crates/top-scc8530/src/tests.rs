// SPDX-License-Identifier: MPL-2.0
//! Tests from the manufacturer manual, with own values.

use super::*;

const COMMAND_RESET_EXTERNAL: u8 = 2 << 3;
const COMMAND_ABORT: u8 = 3 << 3;
const COMMAND_NEXT_CHARACTER: u8 = 4 << 3;
const COMMAND_RESET_TRANSMIT: u8 = 5 << 3;
const COMMAND_RESET_ERRORS: u8 = 6 << 3;
const COMMAND_RESET_HIGHEST: u8 = 7 << 3;
const RESET_UNDERRUN: u8 = 3 << 6;

fn write(scc: &mut Scc, channel: usize, register: u8, value: u8) {
    let high = if register > 7 { 1 << 3 } else { 0 };
    scc.write_control(channel, high | (register & 7));
    scc.write_control(channel, value);
}

fn read(scc: &mut Scc, channel: usize, register: u8) -> u8 {
    let high = if register > 7 { 1 << 3 } else { 0 };
    scc.write_control(channel, high | (register & 7));
    scc.read_control(channel)
}

/// Runs `RTxC` of a channel and returns what was sent.
fn run(scc: &mut Scc, channel: usize, clocks: u32) -> Option<Sent> {
    let mut sent = None;
    scc.run(channel, ClockInput::Receive, clocks, &mut |item| {
        assert_eq!(sent.replace(item), None);
    });
    sent
}

/// Eight bits, no parity, one stop bit, clock mode 16, clocks from `RTxC`,
/// everything enabled.
fn asynchronous(scc: &mut Scc, channel: usize) {
    write(scc, channel, 4, 0x44);
    write(scc, channel, 11, 0x00);
    write(scc, channel, 3, 0xC1);
    write(scc, channel, 5, 0x68);
}

#[test]
fn the_register_selection_serves_one_access_of_either_channel() {
    let mut scc = Scc::new();
    scc.write_control(CHANNEL_A, 0x08 | 4);
    scc.write_control(CHANNEL_B, 0x5A);
    assert_eq!(scc.channels[CHANNEL_B].registers[12], 0x5A);
    assert_eq!(scc.pointer, 0);
    assert_eq!(read(&mut scc, CHANNEL_B, 12), 0x5A);
    // Register 14 does not exist for reads and shows register 10.
    write(&mut scc, CHANNEL_A, 13, 0x77);
    assert_eq!(read(&mut scc, CHANNEL_A, 9), 0x77);
    assert_eq!(read(&mut scc, CHANNEL_A, 14), 0);
    // A data access keeps the selection.
    scc.write_control(CHANNEL_A, 0x08 | 5);
    let _ = scc.read_data(CHANNEL_A);
    assert_eq!(scc.read_control(CHANNEL_A), 0x77);
}

#[test]
fn state_after_reset() {
    let mut scc = Scc::new();
    assert_eq!(scc.read_control(CHANNEL_A), RR0_TX_EMPTY | RR0_UNDERRUN);
    assert_eq!(read(&mut scc, CHANNEL_A, 1), 0x06 | RR1_ALL_SENT);
    assert_eq!(read(&mut scc, CHANNEL_A, 15), 0xF8);
    assert!(!scc.interrupt());

    asynchronous(&mut scc, CHANNEL_A);
    asynchronous(&mut scc, CHANNEL_B);
    scc.receive(CHANNEL_A, 1, 0);
    scc.receive(CHANNEL_B, 2, 0);
    write(&mut scc, CHANNEL_A, 9, 0x48);
    assert_eq!(scc.master, 0x08);
    assert_eq!(scc.read_data(CHANNEL_A), 1);
    assert_eq!(scc.read_control(CHANNEL_B) & RR0_RX_AVAILABLE, 0);
    assert_eq!(scc.channels[CHANNEL_B].registers[3], 0xC0);
}

#[test]
fn a_character_takes_its_bits_times_the_clock_mode() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_B);
    write(&mut scc, CHANNEL_B, 1, 0x02);
    assert_eq!(scc.pending(), 0);
    scc.write_data(CHANNEL_B, 0x41);
    scc.write_data(CHANNEL_B, 0x42);
    assert_eq!(scc.read_control(CHANNEL_B) & RR0_TX_EMPTY, 0);
    assert_eq!(scc.pending(), 0);
    assert_eq!(
        scc.clocks_to_event(CHANNEL_B, ClockInput::Receive),
        Some(160)
    );
    assert_eq!(scc.clocks_to_event(CHANNEL_B, ClockInput::System), None);
    assert_eq!(run(&mut scc, CHANNEL_B, 159), None);
    assert_eq!(run(&mut scc, CHANNEL_B, 1), Some(Sent::Data(0x41)));
    assert_eq!(scc.pending(), IP_TRANSMIT);
    assert_eq!(read(&mut scc, CHANNEL_B, 1) & RR1_ALL_SENT, 0);
    scc.write_control(CHANNEL_B, COMMAND_RESET_TRANSMIT);
    assert_eq!(scc.pending(), 0);
    assert_eq!(run(&mut scc, CHANNEL_B, 160), Some(Sent::Data(0x42)));
    assert_eq!(read(&mut scc, CHANNEL_B, 1) & RR1_ALL_SENT, RR1_ALL_SENT);
    assert_eq!(run(&mut scc, CHANNEL_B, 1000), None);
}

#[test]
fn the_state_does_not_depend_on_the_parts_of_the_time() {
    let mut whole = Scc::new();
    asynchronous(&mut whole, CHANNEL_A);
    whole.write_data(CHANNEL_A, 0x41);
    let mut parts = whole;
    let mut again = whole;
    assert!(whole.is_valid());
    assert_eq!(run(&mut whole, CHANNEL_A, 200), Some(Sent::Data(0x41)));
    for _ in 0..200 {
        let _ = run(&mut parts, CHANNEL_A, 1);
        assert!(parts.is_valid());
    }
    assert_eq!(parts, whole);
    // A character with no clock left, and clocks without a character.
    again.channels[CHANNEL_A].transmitter.left = 0;
    whole.channels[CHANNEL_A].transmitter.left = 1;
    assert!(!again.is_valid() && !whole.is_valid());
}

#[test]
fn character_formats() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    // Seven bits, parity, two stop bits, clock mode 1.
    write(&mut scc, CHANNEL_A, 4, 0x0D);
    write(&mut scc, CHANNEL_A, 5, 0x28);
    scc.write_data(CHANNEL_A, 0xFF);
    assert_eq!(run(&mut scc, CHANNEL_A, 10), None);
    assert_eq!(run(&mut scc, CHANNEL_A, 1), Some(Sent::Data(0x7F)));
    // Three bits by the pattern of the five-bit mode.
    write(&mut scc, CHANNEL_A, 5, 0x08);
    scc.write_data(CHANNEL_A, 0b1100_0101);
    assert_eq!(run(&mut scc, CHANNEL_A, 7), Some(Sent::Data(0b101)));

    // Six received bits with odd parity in bit 6.
    write(&mut scc, CHANNEL_A, 4, 0x45);
    write(&mut scc, CHANNEL_A, 3, 0x81);
    scc.receive(CHANNEL_A, 0x03, 0);
    scc.receive(CHANNEL_A, 0x03, RR1_PARITY);
    assert_eq!(scc.read_data(CHANNEL_A), 0xC3);
    assert_eq!(read(&mut scc, CHANNEL_A, 1) & RR1_PARITY, RR1_PARITY);
    assert_eq!(scc.read_data(CHANNEL_A), 0x83);
    // The parity error stays until the command.
    assert_eq!(read(&mut scc, CHANNEL_A, 1) & RR1_PARITY, RR1_PARITY);
    scc.write_control(CHANNEL_A, COMMAND_RESET_ERRORS);
    assert_eq!(read(&mut scc, CHANNEL_A, 1) & RR1_PARITY, 0);
}

#[test]
fn the_baud_rate_generator_divides() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    write(&mut scc, CHANNEL_A, 11, 0x10);
    write(&mut scc, CHANNEL_A, 12, 3);
    // Source PCLK.
    write(&mut scc, CHANNEL_A, 14, 0x03);
    let send = |scc: &mut Scc| {
        scc.write_data(CHANNEL_A, 0x55);
        let clocks = scc
            .clocks_to_event(CHANNEL_A, ClockInput::System)
            .expect("the transmitter runs");
        let mut sent = 0;
        let mut sink = |_| sent += 1;
        scc.run(CHANNEL_A, ClockInput::Receive, 10_000, &mut sink);
        scc.run(CHANNEL_A, ClockInput::System, clocks - 1, &mut sink);
        assert_eq!(sent, 0);
        scc.run(CHANNEL_A, ClockInput::System, 1, &mut |_| sent += 1);
        assert_eq!(sent, 1);
        clocks
    };
    send(&mut scc);
    // From one end to the next: ten bits of 2 * 16 * (3 + 2) clocks.
    assert_eq!(send(&mut scc), 10 * 2 * 16 * 5);
}

#[test]
fn the_generator_gives_the_same_in_any_steps() {
    let mut whole = Scc::new();
    asynchronous(&mut whole, CHANNEL_A);
    write(&mut whole, CHANNEL_A, 4, 0x04);
    write(&mut whole, CHANNEL_A, 11, 0x10);
    write(&mut whole, CHANNEL_A, 12, 1);
    write(&mut whole, CHANNEL_A, 14, 0x01);
    whole.write_data(CHANNEL_A, 1);
    whole.write_data(CHANNEL_A, 2);
    let mut steps = whole;
    let mut single = whole;
    for size in 1..14 {
        run(&mut whole, CHANNEL_A, size);
        for _ in 0..size {
            run(&mut single, CHANNEL_A, 1);
        }
        assert_eq!(whole, single);
    }
    run(&mut steps, CHANNEL_A, 40);
    run(&mut steps, CHANNEL_A, 51);
    assert_eq!(whole, steps);
}

#[test]
fn the_zero_count_interrupts_only_when_enabled() {
    let mut scc = Scc::new();
    write(&mut scc, CHANNEL_A, 12, 8);
    write(&mut scc, CHANNEL_A, 14, 0x01);
    write(&mut scc, CHANNEL_A, 1, 0x01);
    run(&mut scc, CHANNEL_A, 101);
    assert_eq!(scc.pending(), 0);
    write(&mut scc, CHANNEL_A, 15, RR0_ZERO_COUNT);
    assert_eq!(
        scc.clocks_to_event(CHANNEL_A, ClockInput::Receive),
        Some(10)
    );
    run(&mut scc, CHANNEL_A, 9);
    assert_eq!(scc.pending(), 0);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_ZERO_COUNT, RR0_ZERO_COUNT);
    run(&mut scc, CHANNEL_A, 1);
    assert_eq!(scc.pending(), IP_EXTERNAL << IP_CHANNEL_A);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_ZERO_COUNT, 0);
}

#[test]
fn the_external_conditions_share_a_latch() {
    let mut scc = Scc::new();
    write(&mut scc, CHANNEL_B, 15, RR0_CTS | RR0_DCD);
    write(&mut scc, CHANNEL_B, 1, 0x01);
    write(&mut scc, CHANNEL_B, 9, 0x08);
    // Not enabled: visible at once, no interrupt.
    write(&mut scc, CHANNEL_B, 4, 0x44);
    scc.set_sync(CHANNEL_B, true);
    assert_eq!(scc.read_control(CHANNEL_B) & RR0_SYNC_HUNT, RR0_SYNC_HUNT);
    assert!(!scc.interrupt());

    scc.set_cts(CHANNEL_B, true);
    assert!(scc.interrupt());
    scc.set_dcd(CHANNEL_B, true);
    let status = scc.read_control(CHANNEL_B);
    assert_eq!(status & (RR0_CTS | RR0_DCD), RR0_CTS);
    // DCD still differs, so the latch closes again.
    scc.write_control(CHANNEL_B, COMMAND_RESET_EXTERNAL);
    assert!(scc.interrupt());
    let status = scc.read_control(CHANNEL_B);
    assert_eq!(status & (RR0_CTS | RR0_DCD), RR0_CTS | RR0_DCD);
    // Two changes during the service go unseen.
    scc.set_cts(CHANNEL_B, false);
    scc.set_cts(CHANNEL_B, true);
    scc.write_control(CHANNEL_B, COMMAND_RESET_EXTERNAL);
    assert!(!scc.interrupt());
}

#[test]
fn a_short_break_is_not_lost() {
    let mut scc = Scc::new();
    write(&mut scc, CHANNEL_A, 1, 0x01);
    write(&mut scc, CHANNEL_A, 15, RR0_CTS | RR0_BREAK);
    scc.set_cts(CHANNEL_A, true);
    scc.set_break(CHANNEL_A, true);
    scc.set_break(CHANNEL_A, false);
    scc.write_control(CHANNEL_A, COMMAND_RESET_EXTERNAL);
    assert_eq!(scc.pending(), IP_EXTERNAL << IP_CHANNEL_A);
    scc.write_control(CHANNEL_A, COMMAND_RESET_EXTERNAL);
    assert_eq!(scc.pending(), 0);
}

#[test]
fn the_fourth_character_overruns() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    for data in 1..=4 {
        scc.receive(CHANNEL_A, data, 0);
    }
    assert_eq!(read(&mut scc, CHANNEL_A, 1) & RR1_OVERRUN, 0);
    assert_eq!(scc.read_data(CHANNEL_A), 1);
    assert_eq!(read(&mut scc, CHANNEL_A, 8), 2);
    assert_eq!(read(&mut scc, CHANNEL_A, 1) & RR1_OVERRUN, RR1_OVERRUN);
    assert_eq!(scc.read_data(CHANNEL_A), 4);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_RX_AVAILABLE, 0);
}

#[test]
fn receive_interrupt_on_the_first_character() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_B);
    write(&mut scc, CHANNEL_B, 1, 0x08);
    scc.receive(CHANNEL_B, 1, 0);
    scc.receive(CHANNEL_B, 2, RR1_FRAMING);
    scc.receive(CHANNEL_B, 3, 0);
    assert_eq!(scc.pending(), IP_RECEIVE);
    assert_eq!(scc.read_data(CHANNEL_B), 1);
    assert_eq!(scc.pending(), 0);
    // The special condition comes with the read and locks the buffer.
    assert_eq!(scc.read_data(CHANNEL_B), 2);
    assert_eq!(scc.pending(), IP_RECEIVE);
    assert_eq!(scc.read_data(CHANNEL_B), 2);
    assert_eq!(read(&mut scc, CHANNEL_B, 1) & RR1_FRAMING, RR1_FRAMING);
    scc.write_control(CHANNEL_B, COMMAND_RESET_ERRORS);
    assert_eq!(scc.pending(), 0);
    scc.write_control(CHANNEL_B, COMMAND_NEXT_CHARACTER);
    assert_eq!(scc.pending(), IP_RECEIVE);
    assert_eq!(scc.read_data(CHANNEL_B), 3);
}

#[test]
fn receive_interrupt_on_all_characters_never_locks() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_B);
    write(&mut scc, CHANNEL_B, 1, 0x10);
    write(&mut scc, CHANNEL_B, 2, 0x00);
    scc.receive(CHANNEL_B, 1, RR1_FRAMING);
    scc.receive(CHANNEL_B, 2, 0);
    assert_eq!(read(&mut scc, CHANNEL_B, 2), 3 << 1);
    assert_eq!(scc.read_data(CHANNEL_B), 1);
    assert_eq!(read(&mut scc, CHANNEL_B, 2), 2 << 1);
    assert_eq!(scc.read_data(CHANNEL_B), 2);
    assert_eq!(scc.pending(), 0);
}

#[test]
fn vector_and_priority() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    asynchronous(&mut scc, CHANNEL_B);
    write(&mut scc, CHANNEL_A, 2, 0xF1);
    assert_eq!(read(&mut scc, CHANNEL_A, 2), 0xF1);
    assert_eq!(read(&mut scc, CHANNEL_B, 2), 0xF7);
    write(&mut scc, CHANNEL_A, 1, 0x10);
    write(&mut scc, CHANNEL_B, 1, 0x02);
    scc.write_data(CHANNEL_B, 0);
    // No request without the master enable.
    assert_eq!(read(&mut scc, CHANNEL_A, 3), IP_TRANSMIT);
    assert_eq!(read(&mut scc, CHANNEL_B, 3), 0);
    assert!(!scc.interrupt());
    // Master enable, vector includes status.
    write(&mut scc, CHANNEL_A, 9, 0x09);
    assert!(scc.interrupt());
    assert_eq!(scc.acknowledge(), Some(0xF1));
    assert!(!scc.interrupt());
    // A higher source interrupts the service of a lower one.
    scc.receive(CHANNEL_A, 7, 0);
    assert!(scc.interrupt());
    assert_eq!(scc.acknowledge(), Some(0xFD));
    let _ = scc.read_data(CHANNEL_A);
    assert_eq!(scc.acknowledge(), None);
    scc.write_control(CHANNEL_A, COMMAND_RESET_HIGHEST);
    assert!(!scc.interrupt());
    scc.write_control(CHANNEL_A, COMMAND_RESET_HIGHEST);
    assert!(scc.interrupt());
    // Status in the high bits, reversed: receiver of A is 6, so 011.
    scc.receive(CHANNEL_A, 7, 0);
    write(&mut scc, CHANNEL_A, 9, 0x19);
    assert_eq!(read(&mut scc, CHANNEL_B, 2), 0xB1);
}

#[test]
fn a_read_of_the_vector_can_acknowledge() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    write(&mut scc, CHANNEL_A, 1, 0x10);
    write(&mut scc, CHANNEL_A, 9, 0x28);
    scc.receive(CHANNEL_A, 7, 0);
    assert!(scc.interrupt());
    let _ = read(&mut scc, CHANNEL_B, 2);
    assert!(!scc.interrupt());
    assert_eq!(scc.in_service, IP_RECEIVE << IP_CHANNEL_A);
}

#[test]
fn a_frame_ends_with_its_check_sum() {
    let mut scc = Scc::new();
    // SDLC, eight bits, clocks from RTxC.
    write(&mut scc, CHANNEL_A, 4, 0x20);
    write(&mut scc, CHANNEL_A, 11, 0x00);
    write(&mut scc, CHANNEL_A, 5, 0x68);
    write(&mut scc, CHANNEL_A, 15, RR0_UNDERRUN);
    write(&mut scc, CHANNEL_A, 1, 0x03);
    scc.write_data(CHANNEL_A, 0xAA);
    scc.write_control(CHANNEL_A, RESET_UNDERRUN);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_UNDERRUN, 0);
    scc.write_control(CHANNEL_A, COMMAND_RESET_TRANSMIT);
    assert_eq!(scc.pending(), 0);
    assert_eq!(run(&mut scc, CHANNEL_A, 8), Some(Sent::Data(0xAA)));
    assert_eq!(scc.pending(), IP_EXTERNAL << IP_CHANNEL_A);
    let status = scc.read_control(CHANNEL_A);
    assert_eq!(status & (RR0_UNDERRUN | RR0_TX_EMPTY), RR0_UNDERRUN);
    assert_eq!(run(&mut scc, CHANNEL_A, 16), Some(Sent::EndOfFrame));
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_TX_EMPTY, RR0_TX_EMPTY);
    assert_eq!(scc.pending(), (IP_EXTERNAL | IP_TRANSMIT) << IP_CHANNEL_A);

    scc.write_data(CHANNEL_A, 0xBB);
    scc.write_control(CHANNEL_A, COMMAND_ABORT);
    assert_eq!(run(&mut scc, CHANNEL_A, 8), Some(Sent::Abort));
}

#[test]
fn a_quiet_line_in_a_synchronous_mode_keeps_hunting() {
    let mut scc = Scc::new();
    write(&mut scc, CHANNEL_A, 4, 0x20);
    write(&mut scc, CHANNEL_A, 3, 0xC1);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_SYNC_HUNT, RR0_SYNC_HUNT);
    run(&mut scc, CHANNEL_A, 100_000);
    assert_eq!(
        scc.read_control(CHANNEL_A) & (RR0_SYNC_HUNT | RR0_RX_AVAILABLE),
        RR0_SYNC_HUNT
    );
    scc.receive(CHANNEL_A, 1, RR1_END_OF_FRAME);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_SYNC_HUNT, 0x10);
    scc.write_control(CHANNEL_A, COMMAND_RESET_EXTERNAL);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_SYNC_HUNT, 0);
}

#[test]
fn loopback_ignores_the_line() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    write(&mut scc, CHANNEL_A, 14, 0x10);
    scc.receive(CHANNEL_A, 0x11, 0);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_RX_AVAILABLE, 0);
    scc.write_data(CHANNEL_A, 0x22);
    run(&mut scc, CHANNEL_A, 160);
    assert_eq!(scc.read_data(CHANNEL_A), 0x22);
}

#[test]
fn auto_enables_gate_both_directions() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_A);
    write(&mut scc, CHANNEL_A, 3, 0xE1);
    scc.receive(CHANNEL_A, 1, 0);
    assert_eq!(scc.read_control(CHANNEL_A) & RR0_RX_AVAILABLE, 0);
    scc.write_data(CHANNEL_A, 2);
    assert_eq!(run(&mut scc, CHANNEL_A, 1000), None);
    scc.set_cts(CHANNEL_A, true);
    scc.set_dcd(CHANNEL_A, true);
    scc.receive(CHANNEL_A, 1, 0);
    assert_eq!(scc.read_data(CHANNEL_A), 1);
    assert_eq!(run(&mut scc, CHANNEL_A, 160), Some(Sent::Data(2)));
}

#[test]
fn outputs_and_requests() {
    let mut scc = Scc::new();
    asynchronous(&mut scc, CHANNEL_B);
    write(&mut scc, CHANNEL_B, 5, 0xFA);
    assert!(scc.rts(CHANNEL_B) && scc.dtr(CHANNEL_B) && scc.sends_break(CHANNEL_B));
    write(&mut scc, CHANNEL_B, 5, 0x68);
    assert!(!scc.rts(CHANNEL_B) && !scc.dtr(CHANNEL_B) && !scc.sends_break(CHANNEL_B));
    assert!(!scc.request(CHANNEL_B));
    write(&mut scc, CHANNEL_B, 1, 0xE0);
    assert!(!scc.request(CHANNEL_B));
    scc.receive(CHANNEL_B, 9, 0);
    assert!(scc.request(CHANNEL_B));
    write(&mut scc, CHANNEL_B, 1, 0xC0);
    write(&mut scc, CHANNEL_B, 14, 0x04);
    assert!(scc.request(CHANNEL_B) && scc.dtr(CHANNEL_B));
    scc.write_data(CHANNEL_B, 1);
    scc.write_data(CHANNEL_B, 2);
    assert!(!scc.request(CHANNEL_B) && !scc.dtr(CHANNEL_B));
}
