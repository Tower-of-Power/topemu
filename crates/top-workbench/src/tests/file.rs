// SPDX-License-Identifier: MPL-2.0
//! The bench file, the movie, and moving a bench to a saved cut.

use alloc::{collections::BTreeMap, string::String};
use core::fmt::Write;

use super::*;
use crate::wire::xxh64;

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<_> = text.split_whitespace().flat_map(str::chars).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(&pair.iter().collect::<String>(), 16).unwrap())
        .collect()
}

fn print(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in bytes {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

/// Two seats, a cable and one of every route, matching the fixtures that an
/// independent encoder wrote from the grammar in the module headers.
fn sample() -> BenchFile {
    let seat = |system: &str, fill, rate, domain, phase| PlacedSeat {
        seat: SeatIdentity {
            system: system.to_string(),
            media: [fill; 32],
            options: [fill + 1; 32],
            law: [fill + 2; 16],
        },
        rate,
        domain,
        phase,
    };
    let ext = ConnectorName(*b"ext\0\0\0\0\0");
    let mut map = PadMap::IDENTITY;
    map.0[0] = 0x0100;
    BenchFile {
        identity: BenchIdentity {
            law: 1,
            seats: vec![
                seat("one", 0x10, ratio(60, 1), 0, 0),
                seat("zwö", 0x20, ratio(472_500_000, 11), 12, 9),
            ],
            cables: vec![CableIdentity {
                kind: *b"cable-01",
                revision: 3,
                latency: 1,
                ends: vec![
                    CableEnd::Seat {
                        seat: A,
                        connector: ext,
                    },
                    CableEnd::Seat {
                        seat: B,
                        connector: ext,
                    },
                    CableEnd::Outside {
                        name: ConnectorName(*b"line\0\0\0\0"),
                        recorded: true,
                    },
                ],
            }],
        },
        turns: 0x0102_0304_0506_0708,
        router: InputRouter::new(vec![
            Route::Seat { seat: A, port: 1 },
            mirror(),
            Route::Mapped {
                seat: B,
                port: 0,
                map,
            },
        ]),
        seats: vec![
            Some(SeatState {
                edge: 1010,
                ticks: 17,
                held: Some(0x0102_0304_0506_0707),
                image: SeatImage(vec![0xaa, 0xbb, 0xcc]),
            }),
            None,
        ],
        cables: vec![CableState {
            run: 7,
            outside: vec![(2, 0x44)],
            arrivals: vec![Arrival {
                at: 8,
                end: 1,
                value: 0x7f,
            }],
            state: vec![0x55],
        }],
    }
}

fn mirror() -> Route {
    Route::Mirror {
        seats: vec![(A, 0), (B, 2)],
    }
}

fn sample_movie() -> BenchMovie {
    let reset = |seat, kind| Record::Bench {
        turn: 3,
        event: BenchEvent::Reset { seat, kind },
    };
    BenchMovie {
        start: MovieStart::PowerOn {
            identity: sample().identity,
            router: InputRouter::new(vec![Route::Seat { seat: A, port: 1 }]),
        },
        end: 6,
        log: BenchLog::from_ordered(vec![
            Record::Input {
                turn: 0,
                seat: A,
                event: HostEvent {
                    at: None,
                    kind: HostEventKind::Pad {
                        port: 0,
                        buttons: 0x0a5a,
                    },
                },
            },
            Record::Input {
                turn: 2,
                seat: B,
                event: HostEvent {
                    at: Some(Time::md(1005)),
                    kind: HostEventKind::DiscEjected(true),
                },
            },
            Record::Bench {
                turn: 2,
                event: BenchEvent::Route {
                    player: 3,
                    route: mirror(),
                },
            },
            reset(A, ResetKind::Soft),
            reset(B, ResetKind::PowerOn),
            Record::Bench {
                turn: 5,
                event: BenchEvent::Remove { seat: B },
            },
            Record::Bench {
                turn: 5,
                event: BenchEvent::Hold { seats: vec![A, B] },
            },
            Record::Bench {
                turn: 5,
                event: BenchEvent::Release { seats: vec![A] },
            },
            Record::Bench {
                turn: 6,
                event: BenchEvent::Import {
                    seat: B,
                    image: SeatImage(vec![0x66, 0x77]),
                },
            },
            Record::Bench {
                turn: 6,
                event: BenchEvent::Outside {
                    cable: 0,
                    end: 2,
                    value: 0x0123_4567_89ab_cdef,
                },
            },
        ]),
    }
}

#[test]
fn version_one_of_both_containers_is_frozen() {
    let file = hex(include_str!("../../tests/fixtures/bench-v1.hex"));
    let encoded = sample().encode();
    assert!(encoded == file, "bench file is {}", print(&encoded));
    assert_eq!(BenchFile::decode(&file), Ok(sample()));

    let movie = hex(include_str!("../../tests/fixtures/movie-v1.hex"));
    let encoded = sample_movie().encode();
    assert!(encoded == movie, "movie is {}", print(&encoded));
    assert_eq!(BenchMovie::decode(&movie), Ok(sample_movie()));

    // The other start of a movie is the state of the file.
    let mut cut = sample_movie();
    let mut start = sample();
    start.turns = 0;
    cut.start = MovieStart::Cut(start);
    assert_eq!(BenchMovie::decode(&cut.encode()), Ok(cut));
}

#[test]
fn the_layouts_are_the_registered_ones() {
    let mut rows = BTreeMap::new();
    for line in include_str!("../../../../schemas/bench.lock").lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut words = line.split(' ');
        let mut word = || words.next().unwrap();
        let (magic, version) = (word().to_string(), word().parse::<u16>().unwrap());
        rows.insert((magic, version), word().to_string());
    }
    for (magic, version, layout) in [
        (BENCH_FILE_MAGIC, BENCH_FILE_VERSION, BENCH_FILE_LAYOUT),
        (BENCH_MOVIE_MAGIC, BENCH_MOVIE_VERSION, BENCH_MOVIE_LAYOUT),
    ] {
        let magic = print(&magic);
        let digest = format!("{:016x}", xxh64(layout.as_bytes()));
        assert_eq!(rows.get(&(magic.clone(), version)), Some(&digest));
        assert!(!rows.contains_key(&(magic, version + 1)));
    }
}

#[test]
fn xxh64_gives_the_reference_answers() {
    // Those of `crates/top-state/src/xxh64.rs`, for (i * 7 + 3) mod 256.
    for (len, answer) in [
        (4, 0x9bb6_4b7d_66ee_9fda),
        (14, 0xc7f1_d4d0_acfa_5a14),
        (32, 0x23c3_c17e_f790_fd97),
        (33, 0x50a7_cfc7_ba58_8784),
        (222, 0x8488_aa61_fc67_f7eb),
    ] {
        let bytes: Vec<_> = (0..len)
            .map(|index: u32| (index * 7 + 3).to_le_bytes()[0])
            .collect();
        assert_eq!(xxh64(&bytes), answer, "{len} bytes");
    }
    assert_eq!(xxh64(b""), 0xef46_db37_51d8_e999);
}

/// Frame a changed body again, so that only the change is wrong.
fn reseal(bytes: &mut Vec<u8>) {
    bytes.truncate(bytes.len() - 8);
    let sum = xxh64(bytes);
    bytes.extend(sum.to_be_bytes());
}

#[test]
fn damaged_and_foreign_containers_are_refused() {
    let file = sample().encode();
    let movie = sample_movie().encode();
    assert_eq!(BenchFile::decode(&movie), Err(FileError::WrongKind));
    assert_eq!(BenchMovie::decode(&file), Err(FileError::WrongKind));
    assert_eq!(BenchFile::decode(b"TOP"), Err(FileError::WrongKind));
    for bytes in [&file, &movie] {
        for index in 6..bytes.len() {
            let mut bad = bytes.clone();
            bad[index] ^= 0x10;
            assert!(matches!(
                (BenchFile::decode(&bad), BenchMovie::decode(&bad)),
                (Err(FileError::Checksum), Err(FileError::WrongKind))
                    | (Err(FileError::WrongKind), Err(FileError::Checksum))
            ));
        }
        for end in 6..bytes.len() {
            let mut short = bytes[..end].to_vec();
            assert!(BenchFile::decode(&short).is_err() && BenchMovie::decode(&short).is_err());
            // A valid frame around a body that ends early.
            if end >= 14 {
                reseal(&mut short);
                assert!(BenchFile::decode(&short).is_err() && BenchMovie::decode(&short).is_err());
            }
        }
    }
    let mut newer = file.clone();
    newer[5] = 2;
    assert_eq!(BenchFile::decode(&newer), Err(FileError::Version(2)));

    let mut longer = file;
    longer.push(0);
    longer.extend([0; 7]);
    reseal(&mut longer);
    assert!(BenchFile::decode(&longer).is_err());

    let mut lopsided = sample();
    lopsided.seats.pop();
    assert_eq!(
        BenchFile::decode(&lopsided.encode()),
        Err(FileError::Malformed)
    );
    let mut backwards = sample_movie();
    backwards.end = 4;
    assert_eq!(
        BenchMovie::decode(&backwards.encode()),
        Err(FileError::Malformed)
    );

    // The tag of the first record's event is 0001. A later build may use
    // 0x4001.
    let mut later = movie;
    let pad = [0, 0, 1, 0, 0, 0, 0, 0x0a, 0x5a];
    let at = later.windows(9).position(|bytes| bytes == pad).unwrap();
    later[at + 1] = 0x40;
    reseal(&mut later);
    assert_eq!(
        BenchMovie::decode(&later),
        Err(FileError::UnknownEvent(0x4001))
    );
}

#[test]
fn an_identity_names_its_first_difference() {
    let file = sample();
    let differs = |change: fn(&mut BenchIdentity)| {
        let mut other = file.identity.clone();
        change(&mut other);
        assert_ne!(other.digest(), file.identity.digest());
        file.identity.check(&other).unwrap_err()
    };
    assert_eq!(file.identity.check(&sample().identity), Ok(()));
    assert_eq!(file.identity.digest(), sample().identity.digest());
    assert_eq!(differs(|id| id.law = 2), IdentityMismatch::LawRevision);
    assert_eq!(
        differs(|id| drop(id.seats.pop())),
        IdentityMismatch::SeatCount
    );
    assert_eq!(
        differs(|id| id.seats[1].seat.system.push('x')),
        IdentityMismatch::System(B)
    );
    assert_eq!(
        differs(|id| id.seats[0].seat.media[31] = 0),
        IdentityMismatch::Media(A)
    );
    assert_eq!(
        differs(|id| id.seats[0].seat.options[0] = 0),
        IdentityMismatch::Options(A)
    );
    assert_eq!(
        differs(|id| id.seats[1].seat.law[0] = 0),
        IdentityMismatch::SeatLaw(B)
    );
    for change in [
        (|id| id.seats[1].rate = ratio(60, 1)) as fn(&mut BenchIdentity),
        |id| id.seats[1].domain = 0,
        |id| id.seats[1].phase = 0,
    ] {
        assert_eq!(differs(change), IdentityMismatch::Clock(B));
    }
    assert_eq!(
        differs(|id| id.cables[0].latency = 2),
        IdentityMismatch::Cables
    );
}

fn pair() -> Bench<Pulse> {
    bench(
        vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)],
        straight(),
    )
}

fn run(bench: &mut Bench<Pulse>, host: &mut Host, turns: usize) {
    for _ in 0..turns {
        assert_eq!(bench.step(host).unwrap().end, TurnEnd::Complete);
    }
}

#[test]
fn a_loaded_file_continues_the_saved_timeline() {
    let mut live = pair();
    let mut host = Host::default();
    run(&mut live, &mut host, 31);
    let moved = BenchEvent::Route {
        player: 1,
        route: Route::Seat { seat: B, port: 1 },
    };
    live.apply(moved).unwrap();
    let saved = live.save().unwrap();
    let bytes = saved.encode();
    let before = live.take_log();
    run(&mut live, &mut host, 40);

    // A bench elsewhere on its own timeline, with other routes.
    let mut other = pair();
    let mut elsewhere = Host::default();
    run(&mut other, &mut elsewhere, 12);
    let left = other.load(&BenchFile::decode(&bytes).unwrap()).unwrap();
    assert!(!left.records().is_empty());
    assert!(other.log().records().is_empty());
    assert_eq!(other.turns(), 31);
    assert_eq!(other.save().unwrap(), saved);

    // The recorded continuation gives the same states there.
    let mut replay = Replay::new(live.log());
    for _ in 0..40 {
        replay.step(&mut other, &mut elsewhere).unwrap();
    }
    replay.finish(&mut other).unwrap();
    assert_eq!(states(&other), states(&live));
    assert_eq!(other.save(), live.save());
    assert!(before.records().last().unwrap().turn() <= 31);
}

#[test]
fn a_held_seat_is_saved_held_beside_its_place() {
    let hold = |seats| BenchEvent::Hold { seats };
    let mut live = pair();
    let mut host = Host::default();
    run(&mut live, &mut host, 5);
    live.apply(hold(vec![B])).unwrap();
    run(&mut live, &mut host, 9);
    let saved = live.save().unwrap();
    live.take_log();

    let mut other = pair();
    let mut elsewhere = Host::default();
    // This one holds the other side.
    other.apply(hold(vec![A])).unwrap();
    run(&mut other, &mut elsewhere, 4);
    other
        .load(&BenchFile::decode(&saved.encode()).unwrap())
        .unwrap();
    assert!(other.is_held(B) && !other.is_held(A));
    assert_eq!(other.next_turn(), live.next_turn());

    run(&mut live, &mut host, 3);
    live.apply(BenchEvent::Release { seats: vec![B] }).unwrap();
    run(&mut live, &mut host, 20);
    let mut replay = Replay::new(live.log());
    while other.turns() < live.turns() {
        replay.step(&mut other, &mut elsewhere).unwrap();
    }
    replay.finish(&mut other).unwrap();
    assert_eq!(other.save(), live.save());
}

#[test]
fn a_movie_plays_from_power_on_and_from_a_cut() {
    let mut live = pair();
    let mut host = Host {
        motion: true,
        ..Host::default()
    };
    let start = MovieStart::PowerOn {
        identity: live.identity().clone(),
        router: live.router().clone(),
    };
    run(&mut live, &mut host, 25);
    let first = BenchMovie {
        start,
        end: live.turns(),
        log: live.take_log(),
    };
    let middle = states(&live);
    let start = MovieStart::Cut(live.save().unwrap());
    run(&mut live, &mut host, 25);
    live.apply(BenchEvent::Remove { seat: A }).unwrap();
    let second = BenchMovie {
        start,
        end: live.turns(),
        log: live.take_log(),
    };

    for (movie, expected) in [(first, middle), (second, states(&live))] {
        let movie = BenchMovie::decode(&movie.encode()).unwrap();
        // The movie brings its routes; this bench starts without any.
        let mut bench = bench(
            vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)],
            InputRouter::default(),
        );
        let mut replay = movie.play(&mut bench).unwrap();
        while bench.turns() < movie.end {
            replay.step(&mut bench, &mut host).unwrap();
        }
        replay.finish(&mut bench).unwrap();
        assert_eq!(states(&bench), expected);
        assert_eq!(bench.log(), &movie.log);
        if matches!(movie.start, MovieStart::PowerOn { .. }) {
            assert_eq!(movie.play(&mut bench).err(), Some(PlayError::NotAtPowerOn));
        }
    }
}

#[test]
fn a_file_from_another_bench_changes_nothing() {
    let mut live = pair();
    run(&mut live, &mut Host::default(), 7);
    let good = live.save().unwrap();
    let was = states(&live);

    let mut refuse = |file: &BenchFile, error| {
        assert_eq!(live.load(file), Err(error));
        assert_eq!(states(&live), was);
        assert_eq!((live.turns(), live.status()), (7, BenchStatus::Ready));
        assert!(!live.log().records().is_empty());
    };
    let mut file = good.clone();
    file.identity.seats[1].phase = 1;
    refuse(&file, LoadError::Identity(IdentityMismatch::Clock(B)));
    let mut file = good.clone();
    file.seats[1] = None;
    refuse(&file, LoadError::Presence(B));
    let mut file = good.clone();
    file.router = InputRouter::new(vec![Route::Seat { seat: A, port: 0 }; 2]);
    refuse(&file, LoadError::Inconsistent);
    let mut file = good.clone();
    file.seats[1].as_mut().unwrap().held = Some(file.turns + 1);
    refuse(&file, LoadError::Inconsistent);
    let mut file = good;
    for seat in file.seats.iter_mut().flatten() {
        seat.held = Some(0);
    }
    refuse(&file, LoadError::Inconsistent);
}

#[test]
fn an_unrecorded_end_outside_makes_the_bench_not_replayable() {
    let mut identity = sample().identity;
    assert!(identity.replayable());
    let Some(CableEnd::Outside { recorded, .. }) = identity.cables[0].ends.last_mut() else {
        panic!("the last end is outside");
    };
    *recorded = false;
    assert!(!identity.replayable());
    let event = BenchEvent::Outside {
        cable: 0,
        end: 2,
        value: 1,
    };
    let none = BenchError::NoOutsideEnd { cable: 0, end: 2 };
    assert_eq!(pair().apply(event), Err(none));
}

#[test]
fn a_hold_saved_before_any_turn_still_changes_nothing() {
    for turns in 0..6 {
        let mut live = pair();
        run(&mut live, &mut Host::default(), turns);
        let (due, _) = live.next_turn().unwrap();
        let next = live.next_turn();
        live.apply(BenchEvent::Hold { seats: vec![due] }).unwrap();
        let saved = BenchFile::decode(&live.save().unwrap().encode()).unwrap();
        let mut other = pair();
        other.load(&saved).unwrap();
        other
            .apply(BenchEvent::Release { seats: vec![due] })
            .unwrap();
        assert_eq!(other.next_turn(), next);
    }
}

#[test]
fn a_failed_load_puts_every_seat_back_or_breaks_the_bench() {
    let mut live = pair();
    let mut host = Host::default();
    run(&mut live, &mut host, 4);
    let file = live.save().unwrap();
    run(&mut live, &mut host, 5);
    let was = states(&live);

    // Seat A takes the file, seat B refuses it once.
    live.seat_mut(B).unwrap().reject = 1;
    let failed = |undone| LoadError::Restore {
        seat: B,
        error: StateError::Invalid,
        undone,
    };
    assert_eq!(live.load(&file), Err(failed(true)));
    assert_eq!(states(&live), was);
    assert_eq!(live.status(), BenchStatus::Ready);

    // An image that lands on another cut than the file says is refused too.
    let mut shifted = file.clone();
    shifted.seats[1].as_mut().unwrap().edge += 1;
    assert_eq!(
        live.load(&shifted),
        Err(LoadError::Restore {
            seat: B,
            error: StateError::Incompatible,
            undone: true
        })
    );
    assert_eq!(states(&live), was);
    run(&mut live, &mut host, 1);

    // It also refuses the way back.
    live.seat_mut(B).unwrap().reject = 2;
    assert_eq!(live.load(&file), Err(failed(false)));
    assert_eq!(live.status(), BenchStatus::Broken);
    assert_eq!(live.step(&mut host), Err(StepError::Broken));
    assert_eq!(live.admit(A, motion(1)), Err(BenchError::Broken));
    assert_eq!(live.save(), Err(SaveError::Broken));
    assert_eq!(live.load(&file), Err(LoadError::Broken));
}

#[test]
fn a_bench_saves_only_at_a_cut_and_loads_out_of_a_fault() {
    let mut live = pair();
    let mut host = Host::default();
    let start = live.save().unwrap();
    live.seat_mut(A).unwrap().pause = Some(3);
    live.step(&mut host).unwrap();
    assert_eq!(live.save(), Err(SaveError::MidTurn));
    assert_eq!(live.load(&start), Err(LoadError::MidTurn));
    run(&mut live, &mut host, 1);

    live.seat_mut(B).unwrap().fail_at = Some(0);
    live.step(&mut host).unwrap();
    assert_eq!(live.save(), Err(SaveError::Faulted(B)));
    live.seat_mut(B).unwrap().fail_at = None;
    // A failed machine may not encode. Loading is still a way out.
    live.seat_mut(B).unwrap().mute = true;
    live.load(&start).unwrap();
    assert_eq!((live.turns(), live.status()), (0, BenchStatus::Ready));
    assert_eq!(states(&live), states(&pair()));
    // Without a fault it is an error, and nothing was tried.
    live.step(&mut host).unwrap();
    let was = states(&live);
    assert_eq!(
        live.load(&start),
        Err(LoadError::Checkpoint(B, StateError::Unsupported))
    );
    assert_eq!(states(&live), was);
    assert_eq!(
        live.save(),
        Err(SaveError::Seat(B, StateError::Unsupported))
    );
}
