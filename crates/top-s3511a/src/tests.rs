// SPDX-License-Identifier: MPL-2.0
extern crate std;

use super::{BitOrder, NonZeroU32, Options, Pod, S3511a, Seed};
use std::vec::Vec;
use top_state::Put;

#[derive(Default)]
struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

const SECOND: u64 = 65_536;
const RATE: NonZeroU32 = match NonZeroU32::new(65_536) {
    Some(rate) => rate,
    None => unreachable!(),
};
const MSB: BitOrder = BitOrder::MostSignificantFirst;
const LSB: BitOrder = BitOrder::LeastSignificantFirst;

fn chip() -> S3511a {
    S3511a::new(NonZeroU32::new(65_536).unwrap())
}

fn start(rtc: &mut S3511a, command: u8) {
    rtc.set_pins(true, true, true);
    assert_eq!(rtc.transfer_byte(command, MSB), 0xff);
}

fn end(rtc: &mut S3511a) {
    rtc.set_pins(false, true, true);
    assert!(!rtc.sio_low());
}

fn write(rtc: &mut S3511a, command: u8, data: &[u8]) {
    start(rtc, command);
    for &byte in data {
        assert_eq!(rtc.transfer_byte(byte, LSB), 0xff);
    }
    end(rtc);
}

fn read<const N: usize>(rtc: &mut S3511a, command: u8) -> [u8; N] {
    start(rtc, command);
    let data = core::array::from_fn(|_| rtc.transfer_byte(0xff, LSB));
    end(rtc);
    data
}

fn status(rtc: &mut S3511a, data: u8) {
    write(rtc, 0x62, &[data]);
}

fn time(rtc: &mut S3511a, hour: u8, minute: u8, second: u8) {
    write(rtc, 0x66, &[hour, minute, second]);
}

#[test]
fn pin_edges_follow_the_datasheet_status_frame() {
    let mut rtc = chip();
    rtc.set_pins(false, true, true);
    rtc.set_pins(true, true, true);
    // 0110 (prefix), 001 (status), 1 (read).
    for bit in [false, true, true, false, false, false, true, true] {
        rtc.set_pins(true, false, bit);
        rtc.set_pins(true, true, !bit);
        assert!(!rtc.sio_low());
    }
    // POWER and INTFE are high, low bit on the wire first.
    for bit in [false, true, false, false, false, false, false, true] {
        rtc.set_pins(true, false, true);
        assert_eq!(!rtc.sio_low(), bit);
        rtc.set_pins(true, true, true);
        assert_eq!(!rtc.sio_low(), bit);
    }
    assert_eq!(rtc.transfer_byte(0, LSB), 0xff);
    end(&mut rtc);
}

#[test]
fn either_byte_packing_sends_the_same_wire_bits() {
    let mut rtc = chip();
    // Putting 0110 001 0 into bit 0 first packs it as 0x46.
    rtc.set_pins(true, true, true);
    rtc.transfer_byte(0x46, LSB);
    rtc.transfer_byte(0x02, MSB); // 0100 0000 when interpreted LSB first.
    end(&mut rtc);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0xc0]);
    rtc.set_pins(true, true, true);
    rtc.transfer_byte(0xc6, LSB); // 0110 001 1.
    assert_eq!(rtc.transfer_byte(0xff, MSB), 0x03);
    end(&mut rtc);
}

#[test]
fn cold_start_and_both_reset_directions() {
    let mut rtc = chip();
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x82]);
    assert!(rtc.int_low());
    rtc.advance(SECOND / 2);
    assert!(!rtc.int_low());
    for command in [0x60, 0x61] {
        status(&mut rtc, 0x62);
        write(&mut rtc, 0x68, &[0xff, 0xff]);
        write(&mut rtc, 0x64, &[0x24, 2, 0x29, 4, 0x93, 5, 9]);
        write(&mut rtc, 0x6c, &[]);
        write(&mut rtc, command, &[]);
        assert_eq!(read::<1>(&mut rtc, 0x63), [0]);
        assert_eq!(read::<7>(&mut rtc, 0x65), [0, 1, 1, 0, 0, 0, 0]);
        assert!(!rtc.int_low());
        status(&mut rtc, 2);
        assert!(!rtc.int_low()); // The reset also erased the frequency mask.
    }
}

#[test]
fn power_detection_latches_until_a_status_read_and_healthy_sample() {
    let mut rtc = chip();
    status(&mut rtc, 0x7f);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0xea]); // Reserved bits read zero.
    assert_eq!(read::<1>(&mut rtc, 0x63), [0xea]); // Reading does not clear it immediately.
    rtc.advance(SECOND);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x6a]);
    rtc.set_voltage_low(true);
    rtc.advance(SECOND);
    rtc.set_voltage_low(false);
    rtc.advance(SECOND * 2);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0xea]);
    rtc.advance(SECOND);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x6a]);
}

#[test]
fn power_detector_samples_at_the_end_of_the_midsecond_pulse() {
    let mut rtc = chip();
    write(&mut rtc, 0x60, &[]);
    rtc.set_voltage_low(true);
    // Exactly 0.515625 s on this tick grid.
    let latch = SECOND / 2 + SECOND / 64;
    rtc.advance(latch - 1);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0]);
    rtc.advance(1);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x80]);
    rtc.set_voltage_low(false);
    rtc.advance(SECOND - 1);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x80]);
    rtc.advance(1);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0]);
}

#[test]
fn dates_roll_through_months_leap_days_and_years() {
    let mut rtc = chip();
    status(&mut rtc, 0x40);
    for (before, after) in [
        ([0x23, 1, 0x31], [0x23, 2, 1]),
        ([0x23, 2, 0x28], [0x23, 3, 1]),
        ([0x24, 2, 0x28], [0x24, 2, 0x29]),
        ([0x24, 2, 0x29], [0x24, 3, 1]),
        ([0x24, 4, 0x30], [0x24, 5, 1]),
        ([0x99, 0x12, 0x31], [0, 1, 1]),
        ([0, 2, 0x28], [0, 2, 0x29]),
    ] {
        let [year, month, day] = before;
        write(&mut rtc, 0x64, &[year, month, day, 6, 0x23, 0x59, 0x59]);
        assert_eq!(read::<3>(&mut rtc, 0x67), [0xa3, 0x59, 0x59]);
        rtc.advance(SECOND);
        let [year, month, day] = after;
        assert_eq!(read::<7>(&mut rtc, 0x65), [year, month, day, 0, 0, 0, 0]);
    }
}

#[test]
fn twelve_hour_noon_and_midnight_set_and_clear_pm() {
    let mut rtc = chip();
    write(&mut rtc, 0x60, &[]);
    time(&mut rtc, 0x11, 0x59, 0x59);
    rtc.advance(SECOND);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0x80, 0, 0]);
    time(&mut rtc, 0x91, 0x59, 0x59);
    rtc.advance(SECOND);
    assert_eq!(read::<7>(&mut rtc, 0x65), [0, 1, 2, 1, 0, 0, 0]);
    time(&mut rtc, 0x81, 5, 9);
    status(&mut rtc, 0x40);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0x93, 5, 9]);
}

#[test]
fn invalid_calendar_fields_follow_the_nonexistent_data_table() {
    let mut rtc = chip();
    status(&mut rtc, 0x40);
    write(&mut rtc, 0x64, &[0xfa, 0x1a, 0x32, 7, 0x24, 0x60, 0x71]);
    assert_eq!(read::<7>(&mut rtc, 0x65), [0, 1, 1, 0, 0, 0, 0x71]);
    rtc.advance(SECOND);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0, 1, 0]);
    write(&mut rtc, 0x64, &[0x23, 2, 0x29, 6, 0, 0, 0]);
    assert_eq!(read::<7>(&mut rtc, 0x65), [0x23, 3, 1, 6, 0, 0, 0]);
}

#[test]
fn factory_flag_and_unassigned_commands_have_no_irq_strobe() {
    let mut rtc = chip();
    write(&mut rtc, 0x60, &[]);
    write(&mut rtc, 0x6c, &[]);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0, 0, 0x80]);
    assert!(!rtc.int_low());
    write(&mut rtc, 0x6e, &[]);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0, 0, 0]);
    write(&mut rtc, 0x6a, &[0xff, 0xff]);
    status(&mut rtc, 2);
    assert!(!rtc.int_low());
    assert_eq!(read::<2>(&mut rtc, 0x69), [0xff; 2]); // Write-only INT register.
    assert_eq!(read::<2>(&mut rtc, 0x6b), [0xff; 2]);
}

#[test]
fn alarm_latches_and_matches_the_full_hour_including_pm() {
    let mut rtc = chip();
    time(&mut rtc, 0x81, 0x59, 0x59);
    write(&mut rtc, 0x68, &[2, 0]); // 2 AM.
    status(&mut rtc, 0x20);
    rtc.advance(SECOND);
    assert!(!rtc.int_low());
    time(&mut rtc, 0x81, 0x59, 0x59);
    write(&mut rtc, 0x68, &[0x82, 0]); // 2 PM.
    rtc.advance(SECOND);
    assert!(rtc.int_low());
    rtc.advance(SECOND * 60);
    assert!(rtc.int_low());
    status(&mut rtc, 0);
    assert!(!rtc.int_low());
}

#[test]
fn time_only_write_can_latch_the_midnight_alarm() {
    let mut rtc = chip();
    time(&mut rtc, 8, 0, 0);
    write(&mut rtc, 0x68, &[0, 0]);
    status(&mut rtc, 0x20);
    assert!(!rtc.int_low());
    time(&mut rtc, 9, 0, 0);
    assert!(rtc.int_low());
    assert_eq!(read::<3>(&mut rtc, 0x67), [9, 0, 0]);
}

#[test]
fn each_frequency_bit_selects_its_documented_divider_tap() {
    for bit in 0..16 {
        let mut rtc = chip();
        write(&mut rtc, 0x68, &(1u16 << bit).to_le_bytes());
        status(&mut rtc, 0x22); // INTAE is ignored in frequency mode.
        let half_period = 1 << bit;
        rtc.advance(half_period - 1);
        assert!(rtc.int_low());
        rtc.advance(1);
        assert!(!rtc.int_low());
        rtc.advance(half_period);
        assert!(rtc.int_low());
    }
}

#[test]
fn frequency_output_ands_selected_waveforms() {
    let mut rtc = chip();
    write(&mut rtc, 0x68, &[0x0a, 0]); // 16384 Hz AND 4096 Hz.
    for tick in 0..16 {
        assert_eq!(rtc.int_low(), !matches!(tick, 10 | 11 | 14 | 15));
        rtc.advance(1);
    }
}

#[test]
fn minute_edge_latches_and_retriggers_only_in_the_carry_window() {
    let mut rtc = chip();
    time(&mut rtc, 0, 0, 0x59);
    status(&mut rtc, 8);
    assert!(!rtc.int_low());
    rtc.advance(SECOND);
    assert!(rtc.int_low());
    status(&mut rtc, 0);
    assert!(!rtc.int_low());
    status(&mut rtc, 8);
    assert!(rtc.int_low());
    rtc.advance(SECOND / 100 + 1);
    assert!(rtc.int_low());
    status(&mut rtc, 0);
    status(&mut rtc, 8);
    assert!(!rtc.int_low());
}

#[test]
fn minute_steady_has_half_a_minute_of_low_output() {
    let mut rtc = chip();
    time(&mut rtc, 0, 0, 0x59);
    status(&mut rtc, 0x0a);
    rtc.advance(SECOND - 1);
    assert!(!rtc.int_low());
    rtc.advance(1);
    assert!(rtc.int_low());
    rtc.advance(SECOND * 30 - 1);
    status(&mut rtc, 0);
    assert!(!rtc.int_low());
    status(&mut rtc, 0x0a);
    assert!(rtc.int_low());
    rtc.advance(1);
    assert!(!rtc.int_low());
    rtc.advance(SECOND * 30);
    assert!(rtc.int_low());
}

#[test]
fn partial_frames_are_discarded_and_reads_hold_a_snapshot() {
    let mut rtc = chip();
    time(&mut rtc, 0, 5, 9);
    rtc.set_pins(true, true, true);
    for bit in [false, true, true, false, false, false, false] {
        rtc.set_pins(true, false, bit);
        rtc.set_pins(true, true, bit);
    }
    end(&mut rtc); // An incomplete reset command must do nothing.
    write(&mut rtc, 0x66, &[0, 0]); // An incomplete time write must do nothing.
    write(&mut rtc, 0x26, &[0, 0, 0]); // Invalid prefix.
    start(&mut rtc, 0x67);
    assert_eq!(rtc.transfer_byte(0xff, LSB), 0);
    rtc.advance(SECOND);
    assert_eq!(rtc.transfer_byte(0xff, LSB), 5);
    assert_eq!(rtc.transfer_byte(0xff, LSB), 9);
    end(&mut rtc);
    assert_eq!(read::<3>(&mut rtc, 0x67), [0, 5, 0x10]);
}

#[test]
fn pod_round_trip_preserves_serial_state_and_subsecond_phase() {
    let mut rtc = chip();
    rtc.advance(SECOND - 1);
    start(&mut rtc, 0x66);
    rtc.transfer_byte(0, LSB);
    rtc.transfer_byte(0, LSB);
    rtc.set_pins(true, false, true); // First bit of seconds.
    for file in [false, true] {
        let mut wire = Wire::default();
        if file {
            rtc.put_file(&mut wire);
        } else {
            rtc.put(&mut wire);
        }
        let mut restored = chip();
        let mut bytes = wire.0.as_slice();
        if file {
            restored.get_file(&mut bytes).unwrap();
        } else {
            restored.get(&mut bytes).unwrap();
        }
        assert!(bytes.is_empty());
        assert_eq!(restored, rtc);
        restored.set_pins(true, true, true);
        for _ in 1..8 {
            restored.set_pins(true, false, false);
            restored.set_pins(true, true, false);
        }
        end(&mut restored);
        assert_eq!(read::<3>(&mut restored, 0x67), [0, 0, 1]);
        restored.advance(1);
        assert_eq!(read::<3>(&mut restored, 0x67), [0, 0, 2]);
    }
}

#[test]
fn set_date_and_date_writes_follow_adr_0069() {
    use top_time::civil::CivilTime;

    let mut rtc = chip();
    assert!(rtc.valid());
    assert_eq!(rtc.date_writes(), 0);
    status(&mut rtc, 0x42);
    write(&mut rtc, 0x68, &[0x34, 0x12]);
    rtc.set_date(CivilTime::new(1_709_211_909).unwrap()); // 2024-02-29 Thu 13:05:09
    assert_eq!(rtc.date_writes(), 0);
    assert_eq!(rtc.status(), 0xc2);
    assert_eq!(rtc.int_register(), 0x1234);
    assert_eq!(
        rtc.calendar_bytes(),
        [0x24, 0x02, 0x29, 0x04, 0x93, 0x05, 0x09]
    );
    // Dates before 2000 clamp to 2000-01-01 00:00:00 (Saturday = 6).
    rtc.set_date(CivilTime::MIN);
    assert_eq!(rtc.calendar_bytes(), [0, 1, 1, 6, 0, 0, 0]);
    assert_eq!(rtc.date_writes(), 0);
    // Guest writes increment the counter; resets and status/INT writes do not.
    write(&mut rtc, 0x64, &[0x24, 2, 0x29, 4, 0x13, 5, 9]);
    assert_eq!(rtc.date_writes(), 1);
    time(&mut rtc, 0x14, 0, 0);
    assert_eq!(rtc.date_writes(), 2);
    write(&mut rtc, 0x60, &[]);
    assert_eq!(rtc.date_writes(), 2);
}

#[test]
fn advance_seconds_matches_ticking_and_handles_large_jumps() {
    // Compare directly against single-second ticks across month, leap and alarm boundaries.
    let mut fast = chip();
    let mut slow = chip();
    for rtc in [&mut fast, &mut slow] {
        write(rtc, 0x60, &[]);
        status(rtc, 0x60); // 24h + alarm
        write(rtc, 0x64, &[0x24, 2, 0x28, 3, 0x23, 0x59, 0x7b]);
        write(rtc, 0x68, &[0x80, 0x01]); // unreachable in 24h mode
    }
    fast.advance_seconds(3_661);
    for _ in 0..3_661 {
        slow.advance(SECOND);
    }
    assert_eq!(fast, slow);

    // Alarm matches when jumped over in a multi-hour skip.
    let mut alarm_fast = chip();
    let mut alarm_slow = chip();
    for rtc in [&mut alarm_fast, &mut alarm_slow] {
        write(rtc, 0x60, &[]);
        status(rtc, 0x60);
        write(rtc, 0x68, &[0x93, 0x01]); // 13:01
        time(rtc, 0x13, 0x01, 0x00);
    }
    alarm_fast.advance_seconds(1440 * 60);
    assert!(alarm_fast.int_low());
    alarm_slow.advance_seconds(1439 * 60);
    assert!(!alarm_slow.int_low());
    alarm_slow.advance_seconds(60);
    assert!(alarm_slow.int_low());

    // 10-year jump finishes instantaneously and wraps across leap years.
    let mut decade = chip();
    write(&mut decade, 0x60, &[]);
    status(&mut decade, 0x40);
    write(&mut decade, 0x64, &[0x20, 1, 1, 3, 0, 0, 0]);
    let days_2020_to_2030 = 365 * 10 + 3; // 2020, 2024, 2028
    decade.advance_seconds(days_2020_to_2030 * 86_400);
    assert_eq!(decade.calendar_bytes(), [0x30, 1, 1, 2, 0, 0, 0]);
    assert!(decade.valid());

    // Steady minute clears at second 30 after a multi-minute jump.
    let mut steady = chip();
    write(&mut steady, 0x60, &[]);
    status(&mut steady, 0x0a);
    time(&mut steady, 0, 0, 0x59);
    steady.advance_seconds(121);
    assert!(steady.int_low());
    steady.advance_seconds(29);
    assert!(steady.int_low());
    steady.advance_seconds(1);
    assert!(!steady.int_low());

    // Crossing a second boundary by one tick must not prematurely sample POWER.
    let mut edge = chip();
    edge.advance(SECOND - 1);
    assert_eq!(read::<1>(&mut edge, 0x63), [0x82]);
    edge.advance(1);
    assert_eq!(read::<1>(&mut edge, 0x63), [0x82]);
    edge.advance((33 * SECOND).div_ceil(64) - 1);
    assert_eq!(read::<1>(&mut edge, 0x63), [0x82]);
    edge.advance(1);
    assert_eq!(read::<1>(&mut edge, 0x63), [0x02]);
}

#[test]
fn from_seed_starts_running_with_power_clear() {
    let seed = Seed {
        year: 0,
        month: 1,
        day: 1,
        weekday: 6,
        hour: 0,
        minute: 0,
        second: 0,
        status: 0x40,
        phase: 0,
    };
    let mut rtc = S3511a::from_seed(RATE, seed).unwrap();
    assert!(rtc.valid());
    assert_eq!(rtc.seed(), seed);
    assert_eq!(rtc.status(), 0x40);
    assert_eq!(rtc.int_register(), 0);
    assert_eq!(rtc.next_int_edge(), None);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x40]);
    assert_eq!(read::<7>(&mut rtc, 0x65), [0x00, 0x01, 0x01, 0x06, 0, 0, 0]);
    // Reset afterwards still follows the datasheet.
    write(&mut rtc, 0x60, &[]);
    assert_eq!(read::<1>(&mut rtc, 0x63), [0x00]);
    assert_eq!(read::<7>(&mut rtc, 0x65), [0x00, 0x01, 0x01, 0x00, 0, 0, 0]);

    // Invalid calendar, non-writable status bits or out-of-range phase fail.
    assert!(
        S3511a::from_seed(
            RATE,
            Seed {
                status: 0x80,
                ..seed
            }
        )
        .is_none()
    );
    assert!(S3511a::from_seed(RATE, Seed { month: 13, ..seed }).is_none());
    assert!(S3511a::from_seed(RATE, Seed { second: 60, ..seed }).is_none());
    assert!(
        S3511a::from_seed(
            RATE,
            Seed {
                phase: SECOND,
                ..seed
            }
        )
        .is_none()
    );
}

#[test]
fn test_start_raises_force_irq_only_when_option_enabled() {
    let send_command = |rtc: &mut S3511a, command: u8, options: Options| -> u32 {
        rtc.set_pins_with_options(false, true, false, options);
        rtc.set_pins_with_options(true, true, false, options);
        let mut irqs = 0;
        for shift in (0..8).rev() {
            let sio = command >> shift & 1 != 0;
            irqs += u32::from(rtc.set_pins_with_options(true, false, sio, options));
            irqs += u32::from(rtc.set_pins_with_options(true, true, sio, options));
        }
        rtc.set_pins_with_options(false, true, false, options);
        irqs
    };

    let mut default_chip = chip();
    assert_eq!(send_command(&mut default_chip, 0x6c, Options::default()), 0);

    let mut gba_chip = chip();
    let gba = Options {
        force_irq_on_test_start: true,
    };
    assert_eq!(send_command(&mut gba_chip, 0x6c, gba), 1);
    assert_eq!(send_command(&mut gba_chip, 0x6e, gba), 0);
}

#[test]
fn next_int_edge_matches_actual_transitions() {
    // Disabled and zero-mask frequency report no deadline.
    let mut rtc = chip();
    write(&mut rtc, 0x60, &[]);
    assert_eq!(rtc.next_int_edge(), None);
    status(&mut rtc, 0x02);
    assert_eq!(rtc.next_int_edge(), None);

    // 1 Hz frequency transitions at half-second boundaries.
    write(&mut rtc, 0x68, &[0x00, 0x80]);
    assert!(rtc.int_low());
    let to_high = rtc.next_int_edge().unwrap();
    rtc.advance(to_high - 1);
    assert!(rtc.int_low());
    rtc.advance(1);
    assert!(!rtc.int_low());
    let to_low = rtc.next_int_edge().unwrap();
    rtc.advance(to_low - 1);
    assert!(!rtc.int_low());
    rtc.advance(1);
    assert!(rtc.int_low());

    // Combined frequency mask (0x0005) steps through low and high accurately.
    let mut combo = S3511a::new(NonZeroU32::new(65_536).unwrap());
    write(&mut combo, 0x60, &[]);
    status(&mut combo, 0x02);
    write(&mut combo, 0x68, &[0x05, 0x00]);
    for _ in 0..8 {
        let before = combo.int_low();
        let wait = combo.next_int_edge().unwrap();
        assert!(wait >= 1);
        combo.advance(wait - 1);
        assert_eq!(combo.int_low(), before);
        combo.advance(1);
        assert_ne!(combo.int_low(), before);
    }

    // Minute steady: goes low on minute carry, high at second 30.
    let mut steady = chip();
    write(&mut steady, 0x60, &[]);
    status(&mut steady, 0x0a);
    time(&mut steady, 0, 0, 0x58);
    assert!(!steady.int_low());
    let carry = steady.next_int_edge().unwrap();
    assert_eq!(carry, 2 * SECOND);
    steady.advance(carry - 1);
    assert!(!steady.int_low());
    steady.advance(1);
    assert!(steady.int_low());
    let clear = steady.next_int_edge().unwrap();
    assert_eq!(clear, 30 * SECOND);
    steady.advance(clear - 1);
    assert!(steady.int_low());
    steady.advance(1);
    assert!(!steady.int_low());

    // Minute edge: fires once, then schedules nothing while latched.
    let mut edge = chip();
    write(&mut edge, 0x60, &[]);
    status(&mut edge, 0x08);
    time(&mut edge, 0, 0, 0x59);
    let wait = edge.next_int_edge().unwrap();
    assert_eq!(wait, SECOND);
    edge.advance(wait);
    assert!(edge.int_low());
    assert_eq!(edge.next_int_edge(), None);

    // Alarm: unreachable time yields None; reachable time fires on exact tick.
    let mut alarm = chip();
    write(&mut alarm, 0x60, &[]);
    status(&mut alarm, 0x60); // 24h + alarm
    write(&mut alarm, 0x68, &[0x80, 0x01]); // unreachable in 24h
    assert_eq!(alarm.next_int_edge(), None);
    write(&mut alarm, 0x68, &[0x93, 0x02]); // 13:02
    time(&mut alarm, 0x13, 0x01, 0x58);
    let wait = alarm.next_int_edge().unwrap();
    assert_eq!(wait, 2 * SECOND);
    alarm.advance(wait - 1);
    assert!(!alarm.int_low());
    alarm.advance(1);
    assert!(alarm.int_low());
    assert_eq!(alarm.next_int_edge(), None);
}
