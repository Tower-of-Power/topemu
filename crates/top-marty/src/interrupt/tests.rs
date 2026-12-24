// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::clock::{MICROSECOND, TIMER};
use crate::timers::{ChannelTimers, IntervalTimer};

/// Edge mode, vectors `40h` and `48h`, everything unmasked.
fn started() -> Interrupts {
    let mut lines = Interrupts::new();
    for (port, vector, wiring) in [(0x0000, 0x40, 0x80), (0x0010, 0x48, 0x07)] {
        lines.write(port, 0x11);
        for value in [vector, wiring, 0x01, 0x00] {
            lines.write(port | 2, value);
        }
    }
    lines
}

fn end_of_interrupt(lines: &mut Interrupts, vector: u8) {
    if vector >= 0x48 {
        lines.write(0x0010, 0x20);
    }
    lines.write(0x0000, 0x20);
}

#[test]
fn every_source_raises_its_line() {
    for (line, vector) in [
        (Line::Timers, 0x40),
        (Line::Keyboard, 0x41),
        (Line::Serial, 0x42),
        (Line::Floppy, 0x46),
        (Line::Cd, 0x49),
        (Line::Vertical, 0x4b),
        (Line::Sound, 0x4d),
    ] {
        let mut lines = started();
        assert!(!lines.request());
        lines.set_line(line, true);
        assert!(lines.request(), "{line:?}");
        assert_eq!(lines.acknowledge(), vector);
        assert!(!lines.request());
        end_of_interrupt(&mut lines, vector);
        // Edge mode: the held line is not a new request.
        assert!(!lines.request());
        lines.set_line(line, false);
        lines.set_line(line, true);
        assert!(lines.request());
        assert!(lines.valid());
    }
}

#[test]
fn a_waiting_slave_line_follows_the_one_in_service() {
    let mut lines = started();
    lines.set_line(Line::Cd, true);
    lines.set_line(Line::Sound, true);
    assert_eq!(lines.acknowledge(), 0x49);
    assert!(!lines.request());
    end_of_interrupt(&mut lines, 0x49);
    assert!(lines.request());
    assert_eq!(lines.acknowledge(), 0x4d);
}

#[test]
fn the_vertical_interrupt_holds_until_its_port_is_written() {
    let mut lines = started();
    lines.set_line(Line::Vertical, true);
    lines.write(0x0010, 0x0a);
    assert_eq!(lines.read(0x0010), 0x08);
    // The value does not count.
    lines.write(0x05ca, 0xff);
    assert_eq!(lines.read(0x0010), 0x00);
    assert!(!lines.request());
}

#[test]
fn poll_words_of_the_console() {
    let mut lines = started();
    lines.write(0x0000, 0x0c);
    assert_eq!(lines.read(0x0000), 0x3f);
    lines.set_line(Line::Floppy, true);
    lines.write(0x0000, 0x0c);
    assert_eq!(lines.peek(0x0000), 0xbe);
    assert_eq!(lines.read(0x0000), 0xbe);
    // The poll took the request.
    assert!(!lines.request());
}

#[test]
fn polling_through_the_cascade() {
    let mut lines = started();
    lines.set_line(Line::Cd, true);
    lines.write(0x0000, 0x0c);
    assert_eq!(lines.read(0x0000), 0xbf);
    lines.write(0x0010, 0x0c);
    assert_eq!(lines.read(0x0010), 0xb9);
    lines.write(0x0010, 0x20);
    lines.write(0x0000, 0x20);
    assert!(!lines.request());
}

#[test]
fn a_masked_line_still_shows_as_requested() {
    let mut lines = started();
    lines.write(0x0002, 0x40);
    lines.set_line(Line::Floppy, true);
    assert!(!lines.request());
    lines.write(0x0000, 0x0a);
    assert_eq!(lines.read(0x0000), 0x40);
}

#[test]
fn no_controller_answers_before_the_setup() {
    let mut lines = Interrupts::new();
    lines.set_line(Line::Timers, true);
    assert!(!lines.request());
    assert_eq!(lines.acknowledge(), 0xff);
}

#[test]
fn line_0_stays_high_until_every_timer_is_clear() {
    let mut lines = started();
    let mut channels = ChannelTimers::new();
    let mut interval = IntervalTimer::POWER_ON;
    // Channel 0, mode 3, 100 pulses; the second timer, 300 µs.
    channels.write(0x0046, 0x36);
    channels.write(0x0040, 100);
    channels.write(0x0040, 0);
    channels.write(0x0060, 0x81);
    interval.write(0x006a, 44, 0);
    interval.write(0x006b, 1, 0);
    interval.write(0x0068, 0, 0);
    let now = (101 * TIMER).max(300 * MICROSECOND);
    channels.advance(now);
    interval.advance(now);
    let drive = |lines: &mut Interrupts, channels: &ChannelTimers, interval: &IntervalTimer| {
        lines.set_line(Line::Timers, channels.request() || interval.request());
    };
    let level = |lines: &mut Interrupts| {
        lines.write(0x0000, 0x0a);
        lines.read(0x0000)
    };
    assert!(channels.request() && interval.request());
    drive(&mut lines, &channels, &interval);
    assert_eq!(level(&mut lines), 1);
    channels.write(0x0060, 0x81);
    drive(&mut lines, &channels, &interval);
    assert_eq!(level(&mut lines), 1);
    interval.read(0x0068);
    drive(&mut lines, &channels, &interval);
    assert_eq!(level(&mut lines), 0);
}
