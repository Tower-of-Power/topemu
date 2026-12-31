// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use super::{
    CRYSTAL_HZ, Civil, CivilTime, ClockAct, MiscScalars, Rtc4513, RtcBattery, RtcBootPolicy,
    RtcChipKind, RtcPersistRecord, SharpRtc, clock_ratio,
};
use crate::{Board, cart::Mapper};

fn sharp_write(rtc: &mut SharpRtc, nibbles: [u8; 12]) {
    rtc.write(14);
    rtc.write(0);
    for nibble in nibbles {
        rtc.write(nibble);
    }
}

fn sharp_read(rtc: &mut SharpRtc) -> [u8; 13] {
    assert_eq!(rtc.read(), 15);
    let time = core::array::from_fn(|_| rtc.read());
    assert_eq!(rtc.read(), 15);
    time
}

#[test]
fn srtc_protocol_and_calendar() {
    let mut rtc = SharpRtc::default();
    assert_eq!(sharp_read(&mut rtc), [0; 13]);
    rtc.write(14);
    assert_eq!(rtc.read(), 0);
    rtc.write(15);
    assert_eq!(rtc.read(), 0);
    rtc.write(13);
    assert_eq!(sharp_read(&mut rtc), [0; 13]);
    sharp_write(&mut rtc, [0, 0, 0, 0, 0, 0, 1, 0, 1, 6, 9, 9]);
    rtc.write(13);
    assert_eq!(sharp_read(&mut rtc)[12], 1); // 1996-01-01
    sharp_write(&mut rtc, [9, 5, 9, 5, 3, 2, 8, 2, 2, 0, 0, 10]);
    rtc.write(13);
    assert_eq!(sharp_read(&mut rtc)[12], 1); // 2000-02-28
    rtc.advance(1);
    assert_eq!(
        sharp_read(&mut rtc),
        [0, 0, 0, 0, 0, 0, 9, 2, 2, 0, 0, 10, 2]
    );
    rtc.advance(86_400);
    assert_eq!(
        sharp_read(&mut rtc),
        [0, 0, 0, 0, 0, 0, 1, 0, 3, 0, 0, 10, 3]
    );
    for (lo, hi, century, weekday) in [(9, 9, 9, 1), (0, 0, 11, 1)] {
        sharp_write(&mut rtc, [9, 5, 9, 5, 3, 2, 8, 2, 2, lo, hi, century]);
        rtc.advance(1);
        rtc.write(13);
        assert_eq!(
            sharp_read(&mut rtc),
            [0, 0, 0, 0, 0, 0, 1, 0, 3, lo, hi, century, weekday]
        );
    }
    rtc.write(14);
    rtc.write(4);
    assert_eq!(rtc.read(), 0);
    rtc.write(13);
    assert_eq!(sharp_read(&mut rtc), [0; 13]);
}

fn epson_serial(rtc: &mut Rtc4513, data: u8) {
    let board = Board::Pal3Chip213;
    rtc.write(board, 0x4841, data);
    assert_eq!(rtc.peek(0x4842), 0);
    // 8 cycles of 2.097152 MHz take just over 81 PAL master ticks.
    for _ in 0..81 {
        rtc.tick(board);
    }
    assert_eq!(rtc.peek(0x4842), 0);
    rtc.tick(board);
    assert_eq!(rtc.peek(0x4842), 0x80);
}

#[test]
fn rtc4513_protocol_controls_and_bcd() {
    let mut rtc = Rtc4513::default();
    let board = Board::Pal3Chip213;
    assert_eq!(rtc.battery.nibbles[1], 8);
    rtc.write(board, 0x4840, 1);
    assert_eq!(rtc.peek(0x4840), 1);
    epson_serial(&mut rtc, 3);
    epson_serial(&mut rtc, 15);
    epson_serial(&mut rtc, 4);
    epson_serial(&mut rtc, 9);
    epson_serial(&mut rtc, 5);
    assert_eq!(&rtc.battery.nibbles[..2], &[9, 5]);
    rtc.write(board, 0x4840, 0);
    rtc.write(board, 0x4840, 1);
    epson_serial(&mut rtc, 12);
    epson_serial(&mut rtc, 15);
    assert_eq!(rtc.read(board, 0x4841), 4);
    assert_eq!(rtc.read(board, 0x4841), 0); // Busy transfer is ignored.
    for _ in 0..82 {
        rtc.tick(board);
    }
    assert_eq!(rtc.read(board, 0x4841), 9);
    rtc.second();
    assert_eq!(rtc.battery.nibbles[0], 0);
    rtc.index = 3;
    assert_eq!(rtc.register() & 8, 8);
    rtc.select(0);
    assert_eq!(rtc.register() & 8, 0);

    rtc.index = 13;
    rtc.write_register(board, 1);
    rtc.battery.phase = 0x7fff;
    rtc.battery.fraction = clock_ratio(board).0 - CRYSTAL_HZ;
    rtc.tick(board);
    assert!(rtc.pending_tick);
    assert_eq!(rtc.battery.nibbles[0], 0);
    rtc.write_register(board, 0);
    assert_eq!(rtc.battery.nibbles[0], 1);

    for (seconds, expected_minutes) in [([9, 2], 0), ([0, 3], 1)] {
        rtc.battery.nibbles[..4].copy_from_slice(&[seconds[0], seconds[1], 0, 0]);
        rtc.write_register(board, 8);
        assert_ne!(rtc.adjust, 0);
        for _ in 0..2600 {
            rtc.tick(board);
        }
        assert_eq!(rtc.battery.nibbles[13] & 8, 0);
        assert_eq!(&rtc.battery.nibbles[..3], &[0, 0, expected_minutes]);
    }

    rtc.index = 15;
    for control in [5, 6] {
        rtc.write_register(board, control);
        let old_phase = rtc.battery.phase;
        for _ in 0..1000 {
            rtc.tick(board);
        }
        assert_eq!(rtc.battery.phase, old_phase);
    }
    rtc.write_register(board, 0);
    let cal = [3, 9, 11, 12, 9, 3, 6];
    rtc.battery.nibbles[6..13].copy_from_slice(&cal);
    for (time, hours) in [
        ([9, 5, 9, 5, 1, 5], [2, 1]), // 11:59:59 PM -> 12 AM
        ([9, 5, 9, 5, 2, 1], [1, 0]), // 12:59:59 AM -> 1 AM
    ] {
        rtc.battery.nibbles[..6].copy_from_slice(&time);
        rtc.second();
        assert_eq!(&rtc.battery.nibbles[..6], &[0, 0, 0, 0, hours[0], hours[1]]);
        assert_eq!(rtc.battery.nibbles[6..13], cal);
    }
    rtc.battery.nibbles[..4].copy_from_slice(&[12, 0, 0, 0]);
    rtc.second();
    assert_eq!(rtc.battery.nibbles[0], 13);
    rtc.second();
    assert_eq!(&rtc.battery.nibbles[..2], &[0, 1]);

    for year in [[0, 0], [6, 9], [9, 9]] {
        rtc.battery.nibbles = [9, 5, 9, 5, 3, 2, 8, 2, 2, 0, year[0], year[1], 1, 2, 0, 4];
        rtc.second();
        assert_eq!(
            &rtc.battery.nibbles[6..9],
            if year == [9, 9] {
                &[1, 0, 3]
            } else {
                &[9, 2, 2]
            }
        );
    }
}

#[test]
fn rtc4513_periodic_irq_rates() {
    let mut rtc = Rtc4513::default();
    let board = Board::default();
    for (rate, seconds, phase) in [(0, 0, 512), (1, 0, 0), (2, 59, 0), (3, 3599, 0)] {
        rtc.battery.nibbles[14] = (rate << 2) | 2;
        rtc.timer_seconds = seconds;
        rtc.battery.phase = phase;
        rtc.timer_tick();
        assert!(rtc.irq);
        rtc.index = 13;
        assert_eq!(rtc.register() & 4, 4);
        rtc.battery.nibbles[14] |= 1;
        assert_eq!(rtc.register() & 4, 0);
        rtc.select = 1;
        rtc.mode = 3;
        assert_eq!(rtc.read(board, 0x4841) & 4, 0);
        assert!(!rtc.irq);
        rtc.busy = 0;
        rtc.timer_seconds = seconds;
        rtc.timer_tick();
        assert!(rtc.irq);
        rtc.battery.phase += 256;
        rtc.timer_tick();
        assert!(!rtc.irq);
    }
    rtc.battery.nibbles[14] = 3 << 2;
    rtc.timer_seconds = 1439;
    rtc.battery.phase = 0;
    rtc.timer_tick();
    assert!(!rtc.irq);
}

fn seed_policy(chip: RtcChipKind, nibbles: [u8; 16], phase: u16, elapsed: u64) -> RtcBootPolicy {
    RtcBootPolicy::ExplicitSeed {
        record: RtcPersistRecord {
            version: 1,
            chip,
            nibbles,
            subsecond_ticks: phase,
        },
        offline_elapsed_secs: elapsed,
    }
}

#[test]
fn rtc_offline_lifecycle() {
    for chip in [RtcChipKind::EpsonRtc4513, RtcChipKind::SharpSrtc] {
        let fixed = if chip == RtcChipKind::EpsonRtc4513 {
            Rtc4513::new(RtcBootPolicy::FixedEpoch).battery.nibbles
        } else {
            SharpRtc::new(RtcBootPolicy::FixedEpoch).battery.nibbles
        };
        assert_eq!(fixed[12], 6);
        for (elapsed, day, month, year) in [
            (0, 1, 1, 0),
            (86_400, 2, 1, 0),
            (366 * 86_400, 1, 1, 1),
            (3653 * 86_400, 1, 1, 10),
        ] {
            let policy = seed_policy(chip, fixed, 211, elapsed);
            let record = if chip == RtcChipKind::EpsonRtc4513 {
                Rtc4513::new(policy).battery.record(chip)
            } else {
                SharpRtc::new(policy).battery.record(chip)
            };
            assert_eq!(record.subsecond_ticks, 211);
            assert_eq!(&record.nibbles[6..9], &[day, 0, month]);
            let (lo, hi) = if chip == RtcChipKind::EpsonRtc4513 {
                (10, 11)
            } else {
                (9, 10)
            };
            assert_eq!(record.nibbles[hi] * 10 + record.nibbles[lo], year);
        }
    }

    let fixed = Rtc4513::new(RtcBootPolicy::FixedEpoch).battery.nibbles;
    for (control_d, control_f, pending, seconds) in
        [(2, 6, false, 0), (3, 4, true, 0), (0, 4, false, 1)]
    {
        let mut nibbles = fixed;
        nibbles[13] = control_d;
        nibbles[15] = control_f;
        let rtc = Rtc4513::new(seed_policy(RtcChipKind::EpsonRtc4513, nibbles, 111, 86_401));
        assert_eq!(rtc.pending_tick, pending);
        assert_eq!(rtc.battery.nibbles[0], seconds);
        assert_eq!(rtc.battery.nibbles[6..13], nibbles[6..13]);
    }
}

#[test]
fn rtc_rational_lifecycle() {
    // Skip only spans where a crystal edge cannot occur. Exercise the same
    // edge transition as the scheduler for every actual crystal tick.
    for board in [Board::default(), Board::Pal3Chip213] {
        let (rate, denominator) = clock_ratio(board);
        let step = denominator * CRYSTAL_HZ;
        let mut epson = Rtc4513::new(RtcBootPolicy::FixedEpoch);
        let mut sharp = SharpRtc::new(RtcBootPolicy::FixedEpoch);
        let expected = 11 * u64::from(rate);
        let mut master = 0;
        for _ in 0..11 * CRYSTAL_HZ {
            let step_to_edge = (rate - sharp.battery.fraction).div_ceil(step);
            let skip = (step_to_edge - 1) * step;
            sharp.battery.fraction += skip;
            epson.battery.fraction += skip;
            sharp.tick(board);
            epson.tick(board);
            master += u64::from(step_to_edge);
        }
        assert_eq!(master, expected.div_ceil(u64::from(denominator)));
        for battery in [sharp.battery, epson.battery] {
            assert_eq!(battery.phase, 0);
            assert_eq!(&battery.nibbles[..2], &[1, 1]);
        }
    }
}

/// Uneven spans must land on the same state as one tick per master edge,
/// through seconds, a held and a stopped clock, a busy port and a 30-second
/// adjustment that ends between two crystal edges.
#[test]
fn rtc_spans_match_single_edges() {
    const SPANS: [u64; 7] = [1, 2, 81, 654, 656, 2_617, 40_001];
    for board in [Board::default(), Board::Pal3Chip213] {
        let sharp_seed = SharpRtc::new(RtcBootPolicy::FixedEpoch).battery.nibbles;
        let seed = seed_policy(RtcChipKind::SharpSrtc, sharp_seed, 0x7ffe, 0);
        let mut sharp = [SharpRtc::new(seed); 2];
        for edges in SPANS {
            sharp[0].advance_edges(board, edges);
            for _ in 0..edges {
                sharp[1].tick(board);
            }
            assert_eq!(sharp[0], sharp[1], "{edges}");
        }

        let mut nibbles = Rtc4513::new(RtcBootPolicy::FixedEpoch).battery.nibbles;
        for (control_d, control_f) in [(2, 4), (3, 4), (2, 6)] {
            nibbles[13] = control_d;
            nibbles[15] = control_f;
            let seed = seed_policy(RtcChipKind::EpsonRtc4513, nibbles, 0x7ffe, 0);
            let mut epson = [Rtc4513::new(seed); 2];
            for rtc in &mut epson {
                rtc.write(board, 0x4840, 1);
                rtc.index = 13;
                rtc.write_register(board, 8 | control_d);
                rtc.write(board, 0x4841, 3);
                assert!(rtc.busy != 0 && rtc.adjust != 0);
            }
            for edges in SPANS {
                epson[0].advance_edges(board, edges);
                for _ in 0..edges {
                    epson[1].tick(board);
                }
                assert_eq!(epson[0], epson[1], "{edges}");
            }
            assert_eq!((epson[0].busy, epson[0].adjust), (0, 0));
        }
    }
}

fn civil(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> CivilTime {
    CivilTime::from_civil(&Civil {
        year,
        month,
        day,
        weekday: 0,
        hour,
        minute,
        second,
    })
    .unwrap()
}

#[test]
fn a_date_goes_into_the_cells_of_each_clock() {
    let (epson, sharp) = (RtcChipKind::EpsonRtc4513, RtcChipKind::SharpSrtc);
    for chip in [epson, sharp] {
        let (fixed, _) = RtcBootPolicy::FixedEpoch.image(chip);
        assert_eq!(
            RtcPersistRecord::set_to(chip, CivilTime::Y2000),
            fixed.record(chip)
        );
    }
    // A Friday.
    let friday = civil(2024, 3, 1, 23, 34, 56);
    let set = RtcPersistRecord::set_to(sharp, friday);
    assert_eq!(
        set.nibbles,
        [6, 5, 4, 3, 3, 2, 1, 0, 3, 4, 2, 10, 5, 0, 0, 0]
    );
    let late = RtcPersistRecord::set_to(sharp, civil(3000, 1, 1, 0, 0, 0));
    assert_eq!(
        late.nibbles,
        [9, 5, 9, 5, 3, 2, 1, 3, 12, 9, 9, 15, 2, 0, 0, 0]
    );
    assert!(late.valid_for(sharp));
    // The chip counts on, and finds the same weekday by itself.
    let policy = seed_policy(sharp, late.nibbles, 0, 0);
    assert_eq!(SharpRtc::new(policy).weekday(), 2);

    let mut kept = RtcPersistRecord::set_to(epson, friday);
    assert_eq!(
        kept.nibbles,
        [6, 5, 4, 3, 3, 2, 1, 0, 3, 0, 4, 2, 5, 2, 0, 4]
    );
    // 12-hour mode, no calendar, an interrupt setting and `LOST` with a phase.
    kept.nibbles[1] |= 8;
    kept.nibbles[6..].copy_from_slice(&[9, 8, 7, 6, 5, 4, 3, 0, 9, 0]);
    kept.subsecond_ticks = 77;
    for (hour, cells) in [(0, [2, 1]), (9, [9, 0]), (12, [2, 5]), (23, [1, 5])] {
        let set = kept.with_date(civil(2024, 3, 1, hour, 34, 56));
        assert_eq!(set.nibbles[4..6], cells, "{hour}");
        assert_eq!(set.nibbles[..4], [6, 5, 4, 3]);
        assert_eq!(set.nibbles[6..], [9, 8, 7, 6, 5, 4, 3, 0, 9, 0]);
        assert_eq!(set.subsecond_ticks, 0);
        assert!(set.valid_for(epson));
    }
}

#[test]
fn the_cells_give_their_date_back() {
    let cells = |record: RtcPersistRecord| record.civil().unwrap();
    for hour in 0..24 {
        let date = civil(2024, 12, 31, hour, 59, 58);
        let sharp = RtcPersistRecord::set_to(RtcChipKind::SharpSrtc, date);
        assert_eq!(cells(sharp), date.civil());
        let two_digits = Civil {
            year: 24,
            ..date.civil()
        };
        let mut epson = RtcPersistRecord::set_to(RtcChipKind::EpsonRtc4513, date);
        assert_eq!(cells(epson), two_digits);
        // 12-hour mode, `LOST` and the other bits that are no digit.
        epson.nibbles[15] = 0;
        epson = epson.with_date(date);
        for (index, bits) in [(1, 8), (3, 8), (5, 8), (7, 12), (9, 14), (12, 8)] {
            epson.nibbles[index] |= bits;
        }
        assert_eq!(cells(epson), two_digits, "{hour}");
        epson.nibbles[13] = 0;
        assert_eq!(epson.civil(), None);
    }
}

#[test]
fn only_date_writes_count_and_only_settings_change_the_settings() {
    let board = Board::default();
    let mut epson = Rtc4513::new(RtcBootPolicy::FixedEpoch);
    let settings = |rtc: &Rtc4513| rtc.battery.record(RtcChipKind::EpsonRtc4513).settings();
    let mut write = |index: u8, data: u8| {
        let before = settings(&epson);
        epson.index = index;
        epson.write_register(board, data);
        (settings(&epson) != before, epson.battery.generation)
    };
    // `HOLD` on and off, the same interrupt setting, then another one.
    assert_eq!(write(13, 3), (false, 0));
    assert_eq!(write(13, 2), (false, 0));
    assert_eq!(write(14, 0), (false, 0));
    assert_eq!(write(14, 4), (true, 0));
    assert_eq!(write(14, 4), (false, 0));
    // The second that it already shows, the weekday, `STOP` and `RESET`.
    assert_eq!(write(0, 0), (false, 1));
    assert_eq!(write(12, 3), (false, 2));
    assert_eq!(write(15, 6), (true, 2));
    assert_eq!(write(15, 7).1, 3);
    // 20 hours do not fit the 12-hour mode.
    assert_eq!(write(5, 2).1, 4);
    assert_eq!(write(15, 0).1, 5);
    assert_eq!(write(15, 4), (true, 5));

    let mut sharp = SharpRtc::new(RtcBootPolicy::FixedEpoch);
    sharp.advance_edges(board, 22_000_000);
    assert_eq!(sharp.battery.nibbles[0], 1);
    assert_eq!(sharp.battery.generation, 0);
    for value in [14, 0, 5, 13] {
        sharp.write(value);
    }
    assert_eq!(sharp.battery.generation, 1);
}

struct Bytes(Vec<u8>);

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Field 4 of the battery told what the host had written to its file. A state
/// from then still loads, and gives the same machine as one without it.
#[test]
fn an_older_state_with_an_unwritten_clock_loads_as_the_same_clock() {
    let mut sharp = SharpRtc::default();
    sharp_write(&mut sharp, [0, 3, 5, 4, 3, 2, 1, 3, 12, 4, 2, 10]);
    let wire = |battery: &RtcBattery| {
        let mut bytes = Bytes(Vec::new());
        top_state::Pod::put(battery, &mut bytes);
        bytes.0
    };
    let new = wire(&sharp.battery);
    let flag = 16 + 2 + 4;
    assert_eq!((new.len(), new[flag]), (flag + 1 + 8, 0));

    let mut old = new.clone();
    old[flag] = 1;
    let mut loaded = SharpRtc::default().battery;
    top_state::Pod::get(&mut loaded, &mut &old[..]).unwrap();
    assert_eq!(loaded, sharp.battery);
    assert_eq!(wire(&loaded), new);
    old[flag] = 2;
    assert!(top_state::Pod::get(&mut loaded, &mut &old[..]).is_err());
}

#[test]
fn the_player_changes_the_clock_of_a_running_machine() {
    let date = CivilTime::new(1_709_251_199).unwrap();
    for mapper in [Mapper::Spc7110 { rtc: true }, Mapper::SharpRtc] {
        let mut misc = MiscScalars::new(mapper, RtcBootPolicy::FixedEpoch).unwrap();
        let (cold, before) = misc.persistence().unwrap();
        assert!(misc.change_clock(ClockAct::Set(date)));
        let (set, counted) = misc.persistence().unwrap();
        assert_eq!(set, cold.with_date(date));
        // The count tells the session that the date was set.
        assert_eq!(counted, before + 1);
        assert!(misc.change_clock(ClockAct::Advance(1)));
        let (next, after) = misc.persistence().unwrap();
        let midnight = CivilTime::new(date.seconds() + 1).unwrap();
        assert_eq!(next, cold.with_date(midnight));
        assert_eq!(after, counted);
        assert!(MiscScalars::valid(Some(&misc), mapper, Board::Ntsc3Chip213));
    }
    let mut bare =
        MiscScalars::new(Mapper::Spc7110 { rtc: false }, RtcBootPolicy::FixedEpoch).unwrap();
    assert!(!bare.change_clock(ClockAct::Advance(1)));

    // A stopped clock stands.
    let mut stopped = Rtc4513::new(RtcBootPolicy::FixedEpoch);
    stopped.battery.nibbles[15] |= 2;
    let before = stopped;
    stopped.away(100);
    assert_eq!(stopped, before);
}
