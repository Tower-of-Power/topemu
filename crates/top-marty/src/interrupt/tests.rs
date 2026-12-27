// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::clock::{MICROSECOND, TIMER};
use crate::timers::{ChannelTimers, IntervalTimer};

impl Interrupts {
    /// Both acknowledge cycles with nothing between them.
    pub(crate) fn acknowledge(&mut self) -> u8 {
        self.first_acknowledge();
        self.second_acknowledge()
    }
}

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
fn marty_dbg5_both_pic_acknowledgements_survive_inspection() {
    let mut lines = started();
    lines.set_line(Line::Cd, true);
    lines.first_acknowledge();
    lines.set_line(Line::Floppy, true);
    let before = lines;
    let [master, slave] = lines.controllers();
    assert_eq!(master.acknowledge, Some(7));
    assert_eq!(slave.acknowledge, Some(1));
    assert!(!master.spurious && !slave.spurious);
    assert_eq!((master.isr, slave.isr), (0x80, 2));
    assert_eq!((master.request, slave.request), (Some(6), None));
    assert_eq!((slave.levels, slave.irr), (2, 0));
    assert_eq!(lines, before);
    assert_eq!(lines.second_acknowledge(), 0x49);
    assert!(lines.controllers().iter().all(|p| p.acknowledge.is_none()));

    let mut empty = started();
    empty.first_acknowledge();
    let [master, slave] = empty.controllers();
    assert!(master.spurious && slave.spurious);
    assert_eq!((master.isr, slave.isr), (0, 0));
    assert_eq!(empty.second_acknowledge(), 0x4f);
}

#[test]
fn every_source_raises_its_line() {
    for (line, vector) in [
        (Line::Keyboard, 0x41),
        (Line::Floppy, 0x46),
        (Line::Cd, 0x49),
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
    lines.raise_vertical();
    assert!(lines.request());
    lines.write(0x0010, 0x0a);
    assert_eq!(lines.read(0x0010), 0x08);
    // Neither a read of the port nor the next sync changes it.
    assert_eq!(lines.read(0x05ca), 0xff);
    lines.raise_vertical();
    assert_eq!(lines.read(0x0010), 0x08);
    // The value does not count.
    lines.write(0x05ca, 0xff);
    assert_eq!(lines.read(0x0010), 0x00);
    assert!(!lines.request());
    lines.raise_vertical();
    assert_eq!(lines.acknowledge(), 0x4b);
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
    lines.set_line(Line::Keyboard, true);
    assert!(!lines.request());
    assert_eq!(lines.acknowledge(), 0xff);
}

#[test]
fn a_poll_of_the_slave_leaves_the_other_request_visible() {
    let mut lines = started();
    lines.set_line(Line::Sound, true);
    lines.write(0x0000, 0x0c);
    assert_eq!(lines.read(0x0000), 0xbf);
    lines.write(0x0010, 0x0c);
    // The poll already chose the sound line.
    lines.set_line(Line::Cd, true);
    assert_eq!(lines.read(0x0010), 0xbd);
    lines.write(0x0000, 0x20);
    assert!(lines.request());
    assert_eq!(lines.acknowledge(), 0x49);
}

#[test]
fn a_status_read_of_the_slave_is_no_new_request() {
    let mut lines = started();
    lines.set_line(Line::Cd, true);
    lines.write(0x0000, 0x0c);
    lines.read(0x0000);
    lines.write(0x0000, 0x20);
    assert!(!lines.request());
    lines.read(0x0010);
    lines.read(0x0012);
    assert!(!lines.request());
}

#[test]
fn a_wrong_cascade_setup_leaves_the_floppy_line_alone() {
    let mut lines = Interrupts::new();
    // The program names input 6, the board wires input 7.
    for (port, vector, wiring) in [(0x0000, 0x40, 0x40), (0x0010, 0x48, 0x06)] {
        lines.write(port, 0x11);
        for value in [vector, wiring, 0x01, 0x00] {
            lines.write(port | 2, value);
        }
    }
    lines.set_line(Line::Floppy, true);
    lines.set_line(Line::Cd, true);
    assert_eq!(lines.acknowledge(), 0x49);
    lines.write(0x0000, 0x20);
    lines.write(0x0010, 0x20);
    // Level mode shows the inputs themselves.
    lines.write(0x0000, 0x19);
    lines.write(0x0002, 0x40);
    lines.write(0x0002, 0x40);
    lines.write(0x0002, 0x01);
    assert_eq!(lines.read(0x0000), 0x40);
}

#[test]
fn a_line_masked_before_the_acknowledge_still_gets_the_slaves_vector() {
    let mut lines = started();
    lines.set_line(Line::Cd, true);
    assert!(lines.request());
    lines.write(0x0002, 0x80);
    assert!(!lines.request());
    assert_eq!(lines.acknowledge(), 0x49);
    // The master took nothing into service.
    lines.write(0x0000, 0x0b);
    assert_eq!(lines.read(0x0000), 0x00);
}

#[test]
fn line_0_stays_high_until_every_timer_is_clear() {
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut lines = started();
        let mut channels = ChannelTimers::new();
        let mut interval = IntervalTimer::POWER_ON;
        // Channels 0 and 1, mode 3, 100 pulses; the second timer, 300 µs.
        for (control, port) in [(0x36, 0x0040), (0x76, 0x0042)] {
            channels.write(0x0046, control);
            channels.write(port, 100);
            channels.write(port, 0);
        }
        channels.write(0x0060, 0x83);
        interval.write(0x006a, 44, 0);
        interval.write(0x006b, 1, 0);
        interval.write(0x0068, 0, 0);
        lines.set_timers(&channels, &interval);
        assert!(!lines.request());
        let now = (101 * TIMER).max(300 * MICROSECOND);
        channels.advance(now);
        interval.advance(now);
        lines.set_timers(&channels, &interval);
        assert_eq!(lines.acknowledge(), 0x40);
        lines.write(0x0000, 0x0a);
        for (step, source) in order.into_iter().enumerate() {
            match source {
                0 => channels.write(0x0060, 0x83),
                1 => channels.write(0x0042, 100),
                _ => drop(interval.read(0x0068)),
            }
            lines.set_timers(&channels, &interval);
            let high = lines.master.peek(false);
            assert_eq!(high, 0, "edge mode consumed the request");
            // A line that dropped would now rise again.
            let mut again = lines;
            let mut other = interval;
            other.write(0x0068, 0x80, now);
            other.write(0x006a, 1, now);
            other.write(0x006b, 0, now);
            other.write(0x0068, 0, now);
            other.advance(now + MICROSECOND);
            again.set_timers(&channels, &other);
            assert_eq!(again.read(0x0000) == 1, step == 2, "{order:?}");
        }
    }
}

#[test]
fn a_request_between_the_acknowledge_cycles_waits() {
    let mut lines = started();
    lines.set_line(Line::Sound, true);
    lines.first_acknowledge();
    assert!(!lines.request());
    let mut saved = lines;
    for lines in [&mut lines, &mut saved] {
        assert!(lines.valid());
        // One line of each controller, both better than the frozen one.
        lines.set_line(Line::Cd, true);
        lines.set_line(Line::Keyboard, true);
        assert_eq!(lines.second_acknowledge(), 0x4d);
        assert_eq!(lines.acknowledge(), 0x41);
        lines.write(0x0000, 0x20);
        lines.write(0x0000, 0x20);
        assert_eq!(lines.acknowledge(), 0x49);
    }
}

#[test]
fn a_waiting_slave_line_returns_at_the_automatic_end() {
    let mut lines = Interrupts::new();
    for (port, vector, wiring) in [(0x0000, 0x40, 0x80), (0x0010, 0x48, 0x07)] {
        lines.write(port, 0x11);
        for value in [vector, wiring, 0x03, 0x00] {
            lines.write(port | 2, value);
        }
    }
    lines.set_line(Line::Cd, true);
    lines.set_line(Line::Sound, true);
    lines.first_acknowledge();
    assert!(!lines.request());
    assert_eq!(lines.second_acknowledge(), 0x49);
    assert!(lines.request());
    assert_eq!(lines.acknowledge(), 0x4d);
    assert!(!lines.request());
}
