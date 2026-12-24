// SPDX-License-Identifier: MPL-2.0
// Expected values are `single-source (FMT)`, which checks them on the console.
// `single-source (Geartowns)`: status `40h` after one end and `60h` from the
// second, the length of period zero, the second enable, the power-on values.
use super::*;

const US: u64 = MICROSECOND;

fn started(period: u16, now: u64) -> IntervalTimer {
    let mut timer = IntervalTimer::POWER_ON;
    set_period(&mut timer, period, now);
    timer.write(0x0068, 0, now);
    timer
}

fn set_period(timer: &mut IntervalTimer, period: u16, now: u64) {
    let [low, high] = period.to_le_bytes();
    timer.write(0x006a, low, now);
    timer.write(0x006b, high, now);
}

#[test]
fn free_run_counts_microseconds_and_wraps() {
    let word = |time| u16::from_le_bytes([free_run(0x26, time), free_run(0x27, time)]);
    assert_eq!((word(0), word(US - 1), word(US)), (0, 0, 1));
    assert_eq!(word(0x1234 * US), 0x1234);
    assert_eq!((word(0xffff * US), word(0x1_0000 * US)), (0xffff, 0));
}

#[test]
fn first_interval_starts_at_the_enable() {
    let mut timer = IntervalTimer::POWER_ON;
    set_period(&mut timer, 1000, 0);
    timer.advance(5000 * US);
    // Nothing counts while disabled.
    assert_eq!((timer.peek(0x0068), timer.next_event()), (0x80, None));
    timer.write(0x0068, 0, 5000 * US);
    assert_eq!(timer.next_event(), Some(6000 * US));
    timer.advance(6000 * US - 1);
    assert!(!timer.request());
    timer.advance(6000 * US);
    assert!(timer.request());
    assert_eq!(timer.next_event(), None);
}

#[test]
fn request_is_held_until_the_status_is_read() {
    let mut timer = started(2000, 0);
    timer.advance(2000 * US);
    assert_eq!(timer.peek(0x0068), 0x40);
    timer.advance(7000 * US);
    assert!(timer.request());
    assert_eq!(timer.read(0x0068), 0x60);
    assert!(!timer.request());
    assert_eq!(timer.read(0x0068), 0x00);
    // The intervals keep their phase.
    assert_eq!(timer.next_event(), Some(8000 * US));
}

#[test]
fn ten_periods_do_not_drift() {
    let mut timer = started(1000, 7);
    for n in 1..=10 {
        assert_eq!(timer.next_event(), Some(7 + n * 1000 * US));
        // The owner arrives late, the next interval does not.
        timer.advance(7 + n * 1000 * US + 300);
        assert_eq!(timer.read(0x0068), 0x40);
    }
}

#[test]
fn new_period_waits_for_the_next_interval() {
    let mut timer = started(2000, 0);
    timer.advance(500 * US);
    set_period(&mut timer, 4000, 500 * US);
    assert_eq!(timer.next_event(), Some(2000 * US));
    timer.advance(2000 * US);
    assert_eq!(timer.read(0x0068), 0x40);
    assert_eq!(timer.next_event(), Some(6000 * US));
}

#[test]
fn new_period_applies_inside_one_long_advance() {
    let mut timer = started(2, 0);
    set_period(&mut timer, 4, US);
    // Ends at 2, 6 and 10 µs.
    timer.advance(10 * US);
    assert_eq!(timer.read(0x0068), 0x60);
    assert_eq!(timer.next_event(), Some(14 * US));
}

#[test]
fn second_end_sets_the_overrun_bit() {
    let mut timer = started(5, 0);
    timer.advance(5 * US);
    assert_eq!(timer.peek(0x0068), 0x40);
    timer.advance(10 * US);
    assert_eq!(timer.peek(0x0068), 0x60);
}

#[test]
fn disabling_drops_a_pending_request() {
    let mut timer = started(1000, 0);
    timer.advance(1000 * US);
    assert!(timer.request());
    timer.write(0x0068, 0x80, 1000 * US);
    assert!(!timer.request());
    timer.advance(9000 * US);
    assert_eq!(timer.read(0x0068), 0x80);
    // Enabling again starts a full interval with the old period.
    timer.write(0x0068, 0, 9300 * US);
    assert_eq!(timer.next_event(), Some(10_300 * US));
}

#[test]
fn enabling_twice_does_not_restart() {
    let mut timer = started(1000, 0);
    timer.write(0x0068, 0, 400 * US);
    assert_eq!(timer.next_event(), Some(1000 * US));
    timer.advance(1000 * US);
    timer.write(0x0068, 0, 1000 * US);
    assert!(timer.request());
}

#[test]
fn period_ports_read_the_period() {
    let mut timer = started(0x1234, 0);
    timer.advance(600 * US);
    assert_eq!((timer.read(0x006a), timer.read(0x006b)), (0x34, 0x12));
}

#[test]
fn period_zero_is_the_longest() {
    let timer = started(0, 0);
    assert_eq!(timer.next_event(), Some(0x1_0000 * US));
}

#[test]
fn advance_may_be_split_anywhere() {
    let mut whole = started(3, 0);
    let mut pieces = whole;
    whole.advance(20 * US + 5);
    for step in 0..=20 {
        pieces.advance(step * US + 5);
    }
    assert_eq!(whole, pieces);
}

#[test]
fn state_validation() {
    let ok = |timer: IntervalTimer, now| timer.validate(now).is_ok();
    let mut timer = started(1000, 0);
    assert!(ok(IntervalTimer::POWER_ON, 0) && ok(timer, 0));
    // The interval ended before the time of the machine.
    assert!(!ok(timer, 1000 * US));
    timer.advance(5000 * US);
    assert!(ok(timer, 5000 * US));
    assert!(!ok(
        IntervalTimer {
            request: false,
            ..timer
        },
        5000 * US
    ));
    assert!(!ok(
        IntervalTimer {
            enabled: false,
            ..timer
        },
        5000 * US
    ));
    // Longer ago than the interval in progress lasts.
    assert!(!ok(timer, 6000 * US));
    // Started after the time of the machine.
    assert!(!ok(timer, 5000 * US - 1));
    // No interval can have ended at power-on.
    assert!(!ok(
        IntervalTimer {
            started: 0,
            ..timer
        },
        0
    ));
}

#[test]
fn an_overdue_timer_is_advanced_before_it_is_saved() {
    let mut timer = started(2, 0);
    timer.advance(2 * US);
    // The request waits, so no event is due, but intervals go on ending.
    assert_eq!(timer.next_event(), None);
    assert!(timer.validate(7 * US).is_err());
    timer.advance(7 * US);
    assert!(timer.validate(7 * US).is_ok());
    assert_eq!(timer.peek(0x0068), 0x60);
}

/// Program a channel with both bytes of a count.
fn program(timers: &mut ChannelTimers, channel: u8, mode: u8, count: u16) {
    let [low, high] = count.to_le_bytes();
    let port = 0x0040 + u16::from(channel) * 2;
    timers.write(0x0046, channel << 6 | 0x30 | mode << 1);
    timers.write(port, low);
    timers.write(port, high);
}

#[test]
fn channel_0_requests_once_per_period() {
    let mut timers = ChannelTimers::new();
    program(&mut timers, 0, 3, 3072);
    timers.write(0x0060, 0x81);
    let mut last = None;
    for _ in 0..5 {
        let event = timers.next_event().unwrap();
        timers.advance(event - 1);
        assert!(!timers.request());
        timers.advance(event);
        assert!(timers.request());
        assert_eq!(timers.next_event(), None);
        assert_eq!(timers.read(0x0060), 0x07);
        if let Some(last) = last {
            // 3072 pulses of 307.2 kHz.
            assert_eq!(event - last, 10_000 * US);
        }
        last = Some(event);
        timers.write(0x0060, 0x81);
        assert!(!timers.request());
    }
}

#[test]
fn channel_1_times_out_once_and_its_counter_clears_it() {
    let mut timers = ChannelTimers::new();
    // Set at power-on, and the enable alone makes it a request.
    assert_eq!(timers.read(0x0060), 0x02);
    timers.write(0x0060, 0x02);
    assert!(timers.request());
    program(&mut timers, 1, 0, 100);
    assert_eq!(timers.read(0x0060), 0x08);
    timers.advance(101 * TIMER);
    assert!(timers.request());
    // Bit 7 is for channel 0.
    timers.write(0x0060, 0x82);
    assert!(timers.request());
    timers.advance(300_000 * TIMER);
    timers.write(0x0042, 100);
    assert!(!timers.request());
    // Half a count does not run.
    assert_eq!(timers.next_event(), None);
}

#[test]
fn a_mode_with_a_low_output_clears_channel_1() {
    let mut timers = ChannelTimers::new();
    // Latching the count changes nothing.
    timers.write(0x0046, 0x40);
    assert_eq!(timers.peek(0x0060), 0x02);
    timers.write(0x0046, 0x70);
    assert_eq!(timers.peek(0x0060), 0x00);
    // Mode 2 raises the output at once.
    timers.write(0x0046, 0x74);
    assert_eq!(timers.peek(0x0060), 0x02);
}

#[test]
fn a_disabled_timeout_waits() {
    let mut timers = ChannelTimers::new();
    program(&mut timers, 0, 3, 100);
    timers.write(0x0060, 0x80);
    assert_eq!(timers.next_event(), None);
    timers.advance(1000 * TIMER);
    assert!(!timers.request());
    assert_eq!(timers.peek(0x0060) & 1, 1);
    timers.write(0x0060, 0x01);
    assert!(timers.request());
}

#[test]
fn sound_gate_reads_back_in_another_bit() {
    let mut timers = ChannelTimers::new();
    timers.write(0x0060, 0x04);
    assert!(timers.sound_gate());
    assert_eq!(timers.read(0x0060), 0x12);
}

#[test]
fn serial_channel_has_its_own_clock() {
    let mut timers = ChannelTimers::new();
    // Channel 4, mode 3, 8 pulses of 1.2288 MHz: two of the slower clock.
    timers.write(0x0056, 0x76);
    timers.write(0x0052, 8);
    timers.write(0x0052, 0);
    timers.advance(SERIAL_TIMER);
    let mut changes = 0;
    let mut level = timers.output(4);
    for pulse in 2..=33 {
        timers.advance(pulse * SERIAL_TIMER);
        changes += u32::from(timers.output(4) != level);
        level = timers.output(4);
    }
    assert_eq!(changes, 8);
}

#[test]
fn channels_may_be_advanced_in_pieces() {
    let mut whole = ChannelTimers::new();
    program(&mut whole, 0, 3, 7);
    program(&mut whole, 1, 0, 50);
    program(&mut whole, 2, 3, 9);
    let mut pieces = whole;
    let end = 60 * TIMER + 17;
    whole.advance(end);
    let mut now = 0;
    while now < end {
        now = (now + TIMER / 3 + 1).min(end);
        pieces.advance(now);
    }
    assert_eq!(whole, pieces);
    assert!(whole.validate(end).is_ok());
    assert!(whole.validate(end + 1).is_err());
}

#[test]
fn the_first_mode_of_channel_0_is_no_timeout() {
    let mut timers = ChannelTimers::new();
    timers.write(0x0060, 0x01);
    timers.write(0x0046, 0x36);
    assert!(!timers.request());
    // Channel 1 powers on with its timeout.
    assert_eq!(timers.read(0x0060), 0x06);
}

#[test]
fn odd_timer_ports_do_nothing() {
    let mut timers = ChannelTimers::new();
    let before = timers;
    for port in [
        0x0041, 0x0043, 0x0045, 0x0047, 0x0051, 0x0053, 0x0055, 0x0057,
    ] {
        timers.write(port, 0x36);
        assert_eq!((timers.peek(port), timers.read(port)), (0xff, 0xff));
    }
    assert_eq!(timers, before);
}

#[test]
fn an_edge_past_the_end_of_the_clock_is_no_event() {
    let mut timers = ChannelTimers::new();
    timers.write(0x0046, 0x30);
    timers.write(0x0060, 0x01);
    let last = u64::MAX / TIMER;
    timers.advance((last - 5) * TIMER);
    timers.write(0x0040, 4);
    timers.write(0x0040, 0);
    assert_eq!(timers.next_event(), Some(last * TIMER));
    timers.write(0x0040, 5);
    timers.write(0x0040, 0);
    assert_eq!(timers.next_event(), None);
}
