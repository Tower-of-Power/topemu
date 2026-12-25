// SPDX-License-Identifier: MPL-2.0
//! Seek command and the times of the mechanism.
use super::*;

const MS: u64 = 1000 * US;
/// Last frame of a disc of 74 minutes.
const LAST: u32 = 333_000 + 149;

/// Send a seek and return when its answer came.
fn seek(cd: &mut Drive, command: u8, frame: u32) -> u64 {
    read(cd, command, frame, 0)
}

#[test]
fn a_turn_and_a_seek_grow_with_the_radius() {
    // The turn is 129 ms at 25 mm, and 299 ms at 58 mm.
    assert_eq!(drive::turn(150) / MS, 128);
    assert_eq!(drive::turn(0), drive::turn(150));
    assert_eq!(drive::turn(LAST) / MS, 299);
    // Nine sectors lie on a turn near the centre.
    for (to, millis) in [(150, 25), (160, 25), (180, 50), (4650, 188), (LAST, 1052)] {
        assert_eq!(drive::seek(150, to) / MS, millis, "{to}");
        assert_eq!(drive::seek(150, to), drive::seek(to, 150));
    }
}

#[test]
fn a_frame_passes_once_a_turn() {
    let known = (1000, 1000 * MS);
    let turn = drive::turn(1003);
    let first = 1000 * MS + 3 * CD_SECTOR;
    for (earliest, expected) in [
        (first, first),
        (first + 1, first + turn),
        (first + 5 * turn, first + 5 * turn),
        (first - turn, first - turn),
        (0, first % turn),
    ] {
        assert_eq!(drive::pass(known, 1003, earliest), expected);
    }
    // A frame before the known one, and the end of the clock.
    let earlier = drive::pass((1000, 0), 999, 0);
    assert_eq!(earlier, drive::turn(999) - CD_SECTOR);
    assert_eq!(drive::pass((0, 0), 449_999, u64::MAX), u64::MAX);
    assert!(drive::pass((449_999, 0), 0, 0) < drive::turn(0));
}

#[test]
fn the_first_sector_waits_for_its_frame() {
    // Reads of one frame come whole turns after each other.
    let mut cd = Drive::new(true);
    let mut last = 0;
    for pause in [0, 1, 40, 77, 100, 130] {
        cd.advance(cd.now + pause * MS);
        let start = read(&mut cd, READ_MODE_1 | WITH_ANSWER, 160, 160);
        let time = sector_at(&cd);
        assert!((96 * MS..96 * MS + drive::turn(160)).contains(&(time - start)));
        if last != 0 {
            assert_eq!((time - last) % drive::turn(160), 0);
        }
        last = time;
        settle(&mut cd);
        packets(&mut cd);
    }
}

#[test]
fn a_seek_gives_its_two_packets() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    let start = seek(&mut cd, SEEK | BOTH, 175);
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd), [[0x00, IDLE, 0, 0]]);
    acknowledge(&mut cd);
    finish(&mut cd);
    assert_eq!(cd.now, start + drive::seek(150, 175) - ANSWER_TIME);
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd), [[0x04, HOLDS, 0, 0]]);
    assert_eq!(cd.next_event(), None);
    // The way back starts there.
    let start = seek(&mut cd, SEEK | WITH_ANSWER, 150);
    settle(&mut cd);
    assert_eq!(cd.now, start + drive::seek(175, 150) - ANSWER_TIME);
    // Off the disc or no position: the pickup stays, and the packets come.
    for frame in [0, 149, LEAD_OUT, 5000] {
        acknowledge(&mut cd);
        packets(&mut cd);
        let start = seek(&mut cd, SEEK | WITH_ANSWER, frame);
        settle(&mut cd);
        assert_eq!((cd.now, cd.place), (start + 23 * MS, 150));
        assert_eq!(packets(&mut cd), [[0, HOLDS, 0, 0], [0x04, HOLDS, 0, 0]]);
    }
    // Without the answer bit it moves in silence.
    acknowledge(&mut cd);
    seek(&mut cd, SEEK | WITH_INTERRUPT, 175);
    acknowledge(&mut cd);
    settle(&mut cd);
    assert_eq!((cd.place, cd.read(0x04c0)), (175, READY));
}

#[test]
fn the_question_for_the_state_waits_for_a_seek() {
    let mut cd = Drive::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    let start = seek(&mut cd, SEEK | BOTH, 175);
    let arrival = start + drive::seek(150, 175) - ANSWER_TIME;
    acknowledge(&mut cd);
    packets(&mut cd);
    send(&mut cd, DRIVE_STATE | BOTH);
    assert_eq!(cd.next_event(), Some(arrival));
    assert!(cd.validate(cd.now).is_ok());
    // Another disc does not change the wait.
    let mut other = Drive {
        cd: cd.cd,
        disc: cd.disc.clone(),
    };
    other.set_disc(true);
    assert!(other.validate(other.now).is_ok());
    assert_eq!(other.next_event(), Some(arrival));
    cd.advance(arrival - 1);
    assert!(!cd.interrupt() && packets(&mut cd).is_empty());
    cd.advance(arrival);
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd), [[0x04, HOLDS, 0, 0], [0x00, HOLDS, 0, 0]]);
    // Near its end the question takes its own time.
    acknowledge(&mut cd);
    let start = seek(&mut cd, SEEK | WITH_ANSWER, 150);
    cd.advance(start + drive::seek(175, 150) - ANSWER_TIME - US);
    acknowledge(&mut cd);
    let asked = cd.now;
    send(&mut cd, DRIVE_STATE | WITH_ANSWER);
    settle(&mut cd);
    assert_eq!(cd.now, asked + SHORT_ANSWER_TIME);
}

#[test]
fn a_seek_with_a_missing_or_changed_disc() {
    for (inserted, packet) in [(false, [0x00, 0x09, 0, 0]), (true, [0x21, 0x08, 0, 0])] {
        let mut cd = Drive::new(true);
        cd.write(0x04c0, REQUEST_ENABLE);
        cd.set_disc(inserted);
        seek(&mut cd, SEEK | BOTH, 175);
        assert!(!cd.interrupt());
        assert_eq!(packets(&mut cd), [packet]);
        settle(&mut cd);
        assert!(cd.interrupt());
        assert_eq!(packets(&mut cd), [[0x04, HOLDS, 0, 0]]);
    }
    // A change on the way does not stop the seek.
    let mut cd = Drive::new(true);
    seek(&mut cd, SEEK | WITH_ANSWER, 175);
    cd.set_disc(true);
    settle(&mut cd);
    assert_eq!(cd.place, 150);
    assert_eq!(packets(&mut cd).last(), Some(&[0x04, HOLDS, 0, 0]));
}

#[test]
fn a_seek_replaces_a_read_and_a_stop() {
    let mut cd = Drive::new(true);
    read(&mut cd, READ_MODE_1 | WITH_ANSWER, 150, 160);
    finish(&mut cd);
    seek(&mut cd, SEEK | WITH_ANSWER, 175);
    settle(&mut cd);
    assert_eq!(packets(&mut cd), [[0, READS, 0, 0], [0x04, HOLDS, 0, 0]]);
    // One that waits for a stop drops its end, and the disc turns first.
    answer(&mut cd, STOP);
    let start = seek(&mut cd, SEEK | WITH_ANSWER, 150);
    assert_eq!(packets(&mut cd), [[0, STANDS, 0, 0]]);
    settle(&mut cd);
    assert_eq!(cd.now, start + 1898 * MS);
    assert_eq!(packets(&mut cd), [[0x04, HOLDS, 0, 0]]);
    // A reset keeps the place of the pickup, and drops the packet.
    seek(&mut cd, SEEK | WITH_ANSWER, 175);
    cd.write(0x04c0, RESET);
    assert_eq!((cd.place, cd.next_event()), (175, None));
    assert!(cd.validate(cd.now).is_ok());
}

#[test]
fn a_read_far_away_takes_longer() {
    let sectors: Vec<_> = (0..6000)
        .map(|_| CdSector {
            raw: raw(150),
            subcode: [0; 96],
        })
        .collect();
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let disc =
        CdMedia::new(vec![track].into(), 6000).and_then(|disc| disc.with_sectors(sectors.into()));
    let time = |near: bool| {
        let mut cd = Drive {
            cd: Cd::new(),
            disc: disc.clone(),
        };
        if near {
            seek(&mut cd, SEEK, 5899);
            settle(&mut cd);
        }
        let start = read(&mut cd, READ_MODE_1 | WITH_ANSWER, 5900, 5900);
        (sector_at(&cd) - start, cd.cd)
    };
    let (near, _) = time(true);
    let (far, state) = time(false);
    let least = drive::seek(150, 5900) + 53 * MS;
    assert!((least..least + drive::turn(5900)).contains(&far));
    assert!((96 * MS..96 * MS + drive::turn(5900)).contains(&near));
    // The same on every run.
    assert_eq!(time(false), (far, state));
}
