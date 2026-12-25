// SPDX-License-Identifier: MPL-2.0
//! Movie version 2, the recorder and the player (ADR-0042).

use alloc::{boxed::Box, string::String};

use top_host_api::{
    EnhancementClass,
    wire::{Entry, EntryKind, encode_entries},
};

use super::{
    file::{hex, pair, print, reseal, run, sample, sample_movie},
    *,
};

const fn position(turns: u64, records: u64) -> Position {
    Position { turns, records }
}

fn entry(id: &str, kind: EntryKind, class: EnhancementClass, value: &str) -> Entry {
    Entry {
        id: id.to_string(),
        kind,
        class,
        value: value.to_string(),
        default: false,
        digests: Vec::new(),
    }
}

fn row(system: &str) -> SeatManifest {
    SeatManifest {
        system: system.to_string(),
        law: ReplayLaw {
            core: "core".to_string(),
            profile: "exact".to_string(),
            epoch: 1,
            schema: 2,
            field_cut: 0,
        },
        entries: Vec::new(),
        consoles: vec![Console::default()],
    }
}

/// A manifest with one plain row per seat.
pub(super) fn bound(identity: &BenchIdentity) -> Manifest {
    Manifest::Bound {
        identity: identity.clone(),
        seats: identity
            .seats
            .iter()
            .map(|place| row(&place.seat.system))
            .collect(),
    }
}

fn sample_rows() -> Vec<SeatManifest> {
    let medium = |role: &str, scheme, fill, size| Medium {
        role: role.to_string(),
        scheme,
        digest: [fill; 32],
        size,
    };
    vec![
        SeatManifest {
            system: "one".to_string(),
            law: ReplayLaw {
                core: "core-1".to_string(),
                profile: "exact".to_string(),
                epoch: 7,
                schema: 0x1112_1314_1516_1718,
                field_cut: 1,
            },
            entries: vec![
                Entry {
                    digests: vec![[0x31; 32], [0x32; 32]],
                    ..entry(
                        "patch:0",
                        EntryKind::ContentPatch,
                        EnhancementClass::Content,
                        "",
                    )
                },
                Entry {
                    default: true,
                    ..entry(
                        "region",
                        EntryKind::Option,
                        EnhancementClass::Configuration,
                        "pal",
                    )
                },
                entry(
                    "cheat:0",
                    EntryKind::Cheat,
                    EnhancementClass::MachineAltering,
                    "AB-CD",
                ),
            ],
            consoles: vec![Console {
                name: "main".to_string(),
                media: vec![
                    medium("cart", DigestScheme::Sha256, 0x41, 0x0020_0000),
                    medium("disc", DigestScheme::Fingerprint, 0x42, 0x1_2345_6789),
                ],
                firmware: vec![medium("bios", DigestScheme::Sha256, 0x43, 0x800)],
                durable: vec![DurableImage {
                    role: "sram".to_string(),
                    sha256: [0x44; 32],
                    bytes: vec![1, 2, 3],
                }],
                boot: vec![("seed".to_string(), vec![0xfe, 0xdc])],
                ports: vec![0, 2],
            }],
        },
        SeatManifest {
            system: "zwö".to_string(),
            law: ReplayLaw {
                core: "core-2".to_string(),
                profile: "zwei-play".to_string(),
                epoch: 9,
                schema: 0x2122_2324_2526_2728,
                field_cut: 0,
            },
            entries: Vec::new(),
            consoles: Vec::new(),
        },
    ]
}

/// The movie of the version 2 fixture, which an independent encoder wrote
/// from the grammar in the module headers. Its log is that of version 1 with a
/// taint at the end.
pub(super) fn sample_v2() -> BenchMovie {
    let old = sample_movie();
    let mut records = old.log.records().to_vec();
    records.push(Record::Taint {
        turn: 6,
        seat: A,
        reason: TaintReason::TOOL,
    });
    BenchMovie {
        manifest: Manifest::Bound {
            identity: sample().identity,
            seats: sample_rows(),
        },
        start: old.start,
        end: 6,
        log: BenchLog::from_ordered(records),
        anchors: vec![
            Anchor {
                at: position(0, 0),
                saved: None,
                seats: vec![
                    Some(mark(1000, 0xa1)),
                    Some(Mark {
                        output: Some(OutputDigests {
                            video: 0xb1,
                            audio: 0xb2,
                        }),
                        ..mark(9, 0xa2)
                    }),
                ],
            },
            Anchor {
                at: position(5, 6),
                saved: Some(0xfeed_face_cafe_beef),
                seats: vec![Some(mark(1005, 0xa3)), None],
            },
        ],
        keyframes: vec![Keyframe {
            at: position(5, 5),
            file: vec![0x99, 0x98],
        }],
        counters: Some(Counters {
            rerecords: 3,
            lag: vec![Some(4), None],
        }),
        metadata: vec![
            ("author".to_string(), "Zoë".to_string()),
            ("origin".to_string(), "recorded".to_string()),
        ],
        others: vec![(*b"zzzz", vec![0x5a, 0xa5])],
    }
}

const fn mark(edge: u64, state: u64) -> Mark {
    Mark {
        edge,
        state,
        output: None,
    }
}

/// The movie without its informative sections.
fn stripped(movie: &BenchMovie) -> BenchMovie {
    BenchMovie {
        end: movie.end,
        log: movie.log.clone(),
        ..BenchMovie::new(movie.manifest.clone(), movie.start.clone())
    }
}

/// `body` in the frame of version 2.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut bytes = b"TOPM\0\x02".to_vec();
    bytes.extend(body);
    bytes.extend([0; 8]);
    reseal(&mut bytes);
    bytes
}

fn section(tag: [u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_vec();
    bytes.extend((body.len() as u64).to_be_bytes());
    bytes.extend(body);
    bytes
}

#[test]
fn version_two_is_frozen() {
    let movie = hex(include_str!("../../tests/fixtures/movie-v2.hex"));
    let encoded = sample_v2().encode().unwrap();
    assert!(encoded == movie, "movie is {}", print(&encoded));
    assert_eq!(BenchMovie::decode(&movie), Ok(sample_v2()));
    assert_eq!(BenchMovie::binding_range(&movie), Ok(0..1181));
}

#[test]
fn every_start_and_an_unbound_manifest_survive_the_file() {
    let mut at_file = sample_v2();
    let mut start = sample();
    start.turns = 0;
    at_file.start = MovieStart::Cut(start);
    let mut elsewhere = sample_v2();
    elsewhere.start = MovieStart::Reference {
        sha256: [7; 32],
        turns: 0,
    };
    let unbound = BenchMovie {
        end: 6,
        log: sample_v2().log,
        ..BenchMovie::new(Manifest::Unbound, sample_v2().start)
    };
    for movie in [&at_file, &elsewhere, &unbound] {
        let decoded = BenchMovie::decode(&movie.encode().unwrap());
        assert_eq!(decoded.as_ref(), Ok(movie));
    }
    assert_eq!(Player::new(unbound).err(), Some(MovieDefect::Unbound));
}

#[test]
fn informative_sections_come_and_go_without_touching_the_binding_bytes() {
    let full = sample_v2();
    let bare = stripped(&full);
    let bare_bytes = bare.encode().unwrap();
    let range = BenchMovie::binding_range(&bare_bytes).unwrap();
    // Without informative sections only the checksum follows.
    assert_eq!(range, 0..bare_bytes.len() - 8);
    let binding = &bare_bytes[range.clone()];

    let mut changed = vec![full.clone()];
    let mut only = |change: fn(&mut BenchMovie, BenchMovie)| {
        let mut movie = bare.clone();
        change(&mut movie, full.clone());
        changed.push(movie);
    };
    only(|movie, full| movie.anchors = full.anchors);
    only(|movie, full| movie.keyframes = full.keyframes);
    only(|movie, full| movie.counters = full.counters);
    only(|movie, full| movie.metadata = full.metadata);
    only(|movie, full| movie.others = full.others);
    for movie in changed {
        let bytes = movie.encode().unwrap();
        assert_ne!(bytes, bare_bytes);
        assert_eq!(BenchMovie::binding_range(&bytes), Ok(range.clone()));
        assert_eq!(&bytes[range.clone()], binding);
        assert_eq!(BenchMovie::decode(&bytes), Ok(movie));
    }

    // Anything binding does change them.
    let mut longer = bare;
    longer.end += 1;
    let bytes = longer.encode().unwrap();
    assert_ne!(&bytes[BenchMovie::binding_range(&bytes).unwrap()], binding);
}

#[test]
fn sections_run_exactly_to_the_checksum() {
    let bytes = sample_v2().encode().unwrap();
    let mut ends = Vec::new();
    let mut at = 6;
    while at < bytes.len() - 8 {
        let len = u64::from_be_bytes(bytes[at + 4..at + 12].try_into().unwrap());
        at += 12 + usize::try_from(len).unwrap();
        ends.push(at);
    }
    assert_eq!((ends.len(), at), (8, bytes.len() - 8));
    // Cut anywhere else, the last section is a partial one or a binding
    // section is missing.
    for end in 6..=at {
        let short = framed(&bytes[6..end]);
        let whole = ends[2..].contains(&end);
        assert_eq!(BenchMovie::decode(&short).is_ok(), whole, "at {end}");
        assert_eq!(
            BenchMovie::binding_range(&short).is_ok(),
            end >= ends[2],
            "at {end}"
        );
    }
    let mut trailing = bytes[6..at].to_vec();
    trailing.extend(b"meta");
    assert_eq!(
        BenchMovie::decode(&framed(&trailing)),
        Err(FileError::Truncated)
    );
    // Too short for a checksum.
    assert_eq!(
        BenchMovie::decode(b"TOPM\0\x02\0\0\0"),
        Err(FileError::Truncated)
    );
}

#[test]
fn a_reader_keeps_what_informs_and_refuses_what_binds() {
    let bare = stripped(&sample_v2()).encode().unwrap();
    let body = &bare[6..bare.len() - 8];
    let with = |tail: &[Vec<u8>]| {
        let mut bytes = body.to_vec();
        bytes.extend(tail.iter().flatten());
        BenchMovie::decode(&framed(&bytes))
    };
    let kept = with(&[section(*b"newB", &[1]), section(*b"newA", &[])]).unwrap();
    assert_eq!(kept.others, [(*b"newB", vec![1]), (*b"newA", vec![])]);

    let refused = |tail: &[Vec<u8>]| with(tail).unwrap_err();
    assert_eq!(
        refused(&[section(*b"NEWB", &[1])]),
        FileError::UnknownSection(*b"NEWB")
    );
    for tail in [
        // Twice, a second binding one, no kind, and a wrong body.
        vec![section(*b"newB", &[1]), section(*b"newB", &[1])],
        vec![section(*b"meta", &[0; 8]), section(*b"meta", &[0; 8])],
        vec![section(*b"ILOG", &[0; 16])],
        vec![section(*b"1abc", &[])],
        vec![section(*b"meta", &[0; 9])],
    ] {
        assert_eq!(refused(&tail), FileError::Malformed);
    }

    // The binding sections stand in their order.
    let manifest =
        12 + usize::try_from(u64::from_be_bytes(body[4..12].try_into().unwrap())).unwrap();
    let mut turned = body[manifest..].to_vec();
    turned.extend(&body[..manifest]);
    let turned = framed(&turned);
    assert_eq!(BenchMovie::decode(&turned), Err(FileError::Malformed));
    assert_eq!(
        BenchMovie::binding_range(&turned),
        Err(FileError::Malformed)
    );
}

#[test]
fn entries_have_one_order_and_no_unknown_kind() {
    let movie = sample_v2();
    let bytes = movie.encode().unwrap();
    let mut shuffled = movie.clone();
    let Manifest::Bound { seats, .. } = &mut shuffled.manifest else {
        panic!("the sample is bound");
    };
    seats[0].entries.reverse();
    assert_eq!(shuffled.encode().unwrap(), bytes);

    // `region`, then its kind and class.
    let at = bytes.windows(6).position(|text| text == b"region").unwrap() + 6;
    let changed = |offset: usize, value| {
        let mut bad = bytes.clone();
        bad[at + offset] = value;
        reseal(&mut bad);
        BenchMovie::decode(&bad)
    };
    assert_eq!(changed(0, 9), Err(FileError::UnknownEntry(9)));
    assert_eq!(changed(1, 9), Err(FileError::UnknownEntry(9)));
    // A known class that puts the row behind the next one.
    assert_eq!(changed(1, 5), Err(FileError::Malformed));
}

#[test]
fn a_movie_whose_parts_do_not_fit_is_not_written() {
    let defect = |change: fn(&mut BenchMovie)| {
        let mut movie = sample_v2();
        change(&mut movie);
        movie.encode().unwrap_err()
    };
    assert_eq!(
        defect(|movie| movie.manifest = Manifest::Unknown(sample().identity)),
        MovieDefect::NoManifest
    );
    assert_eq!(
        defect(|movie| movie.manifest = Manifest::Unbound),
        MovieDefect::Unbound
    );
    let rows = |movie: &mut BenchMovie, count| {
        if let Manifest::Bound { seats, .. } = &mut movie.manifest {
            seats.truncate(count);
        }
    };
    for count in 0..2 {
        let mut movie = sample_v2();
        rows(&mut movie, count);
        assert_eq!(movie.encode(), Err(MovieDefect::SeatRows));
    }
    assert_eq!(
        defect(|movie| {
            let mut file = sample();
            file.turns = 0;
            file.identity.law = 2;
            movie.start = MovieStart::Cut(file);
        }),
        MovieDefect::Start
    );
    assert_eq!(defect(|movie| movie.end = 5), MovieDefect::Records);
    assert_eq!(
        defect(|movie| {
            movie.start = MovieStart::Reference {
                sha256: [0; 32],
                turns: 1,
            };
        }),
        MovieDefect::Records
    );
    for change in [
        // No such record, before a record of its past, after one of its
        // future, beyond the end, and backwards.
        (|movie| movie.anchors[1].at = position(6, 12)) as fn(&mut BenchMovie),
        |movie| movie.anchors[1].at = position(5, 4),
        |movie| movie.anchors[1].at = position(5, 9),
        |movie| movie.keyframes[0].at = position(7, 11),
        |movie| movie.anchors.reverse(),
    ] {
        assert_eq!(defect(change), MovieDefect::Position);
    }
    assert_eq!(
        defect(|movie| movie.anchors[0].seats.truncate(1)),
        MovieDefect::PerSeat
    );
    assert_eq!(
        defect(|movie| movie.counters = Some(Counters::default())),
        MovieDefect::PerSeat
    );
    for tag in [*b"Zzzz", *b"meta", *b"1zzz"] {
        let mut movie = sample_v2();
        movie.others[0].0 = tag;
        assert_eq!(movie.encode(), Err(MovieDefect::Section(tag)));
    }
}

#[test]
fn the_seat_digests_hash_the_bytes_of_the_manifest() {
    let movie = sample_v2();
    let bytes = movie.encode().unwrap();
    let Manifest::Bound { seats, .. } = movie.manifest else {
        panic!("the sample is bound");
    };
    let holds = |part: &[u8]| bytes.windows(part.len()).any(|bytes| bytes == part);
    let seat = &seats[0];
    assert!(holds(&seat.law_bytes()));

    // Two lists of media as they stand, then a role and a digest without the
    // image.
    let media = seat.media_bytes();
    let durable = 8 + 4 + 32;
    assert!(holds(&media[..media.len() - durable]));
    assert!(holds(&media[media.len() - durable..]));

    // The region and the cheat, then the boot record and the ports.
    let options = seat.options_bytes();
    let boot = 8 + 8 + 4 + 8 + 2 + 8 + 2 * 4;
    let mut binding = Vec::new();
    encode_entries(&seat.entries[1..], &mut binding);
    assert_eq!(options[..options.len() - boot], binding);
    assert!(holds(&options[options.len() - boot..]));
    // Neither the patch of a medium nor presentation binds.
    let mut other = seat.clone();
    let patch = other.entries.remove(0);
    assert_eq!(patch.kind, EntryKind::ContentPatch);
    for class in [
        EnhancementClass::FinalPresentation,
        EnhancementClass::InformedPresentation,
    ] {
        other
            .entries
            .push(entry("pack", EntryKind::Pack, class, "x"));
    }
    // Nor does the start of a clock, which the movie still names.
    for id in ["gba.rtc", "neogeo_rtc"] {
        let class = EnhancementClass::Configuration;
        other
            .entries
            .push(entry(id, EntryKind::Option, class, "fixed"));
    }
    let start = [1, 0, 0, 0, 0, 0, 0, 0, 9].to_vec();
    other.consoles[0]
        .boot
        .insert(0, ("clock.start".into(), start));
    let away = ("clock.away.cartridge".into(), [0; 8].to_vec());
    other.consoles[0].boot.push(away);
    assert_eq!(other.options_bytes(), options);
    other.entries.remove(0);
    assert_ne!(other.options_bytes(), options);
}

/// A made-up state hash of every seat of the bench.
fn marks(bench: &Bench<Pulse>) -> Vec<Option<Mark>> {
    [A, B]
        .iter()
        .map(|&seat| {
            let seat = bench.seat(seat)?;
            let pads = u64::from(seat.pads[0]) << 16 | u64::from(seat.pads[1]);
            Some(mark(seat.cut.edge, mix(seat.state ^ pads)))
        })
        .collect()
}

fn every(turns: u64) -> NonZeroU64 {
    NonZeroU64::new(turns).unwrap()
}

/// Run a bench and report to the recorder what it accepted.
fn record(bench: &mut Bench<Pulse>, host: &mut Host, recorder: &mut Recorder, turns: usize) {
    for _ in 0..turns {
        if recorder.anchor_due() {
            recorder.anchor(marks(bench), None).unwrap();
        }
        run(bench, host, 1);
        report(bench, recorder);
        recorder.end_turn();
    }
}

/// The records of a bench that no one took yet.
fn report(bench: &mut Bench<Pulse>, recorder: &mut Recorder) {
    for record in bench.take_log().records() {
        match record {
            Record::Input { seat, event, .. } => {
                recorder.input(*seat, Time::md(0), event.clone());
            }
            Record::Bench { event, .. } => recorder.bench(event.clone()),
            Record::Taint { .. } => panic!("a bench logs no taint"),
        }
    }
}

/// A movie of 25 turns with an anchor every 10, and a reset after the last.
fn recorded() -> BenchMovie {
    let mut live = pair();
    let mut host = Host::default();
    let start = MovieStart::PowerOn {
        router: live.router().clone(),
    };
    let mut recorder = Recorder::new(bound(live.identity()), start, every(10)).unwrap();
    record(&mut live, &mut host, &mut recorder, 25);
    live.apply(BenchEvent::Reset {
        seat: A,
        kind: ResetKind::Soft,
    })
    .unwrap();
    report(&mut live, &mut recorder);
    let movie = recorder.finish(Some(marks(&live))).unwrap();
    assert_eq!(movie.check(), Ok(()));
    BenchMovie::decode(&movie.encode().unwrap()).unwrap()
}

/// Carry the cues out on single seats, without the bench's replay.
struct Stage {
    bench: Bench<Pulse>,
    host: Host,
}

impl Stage {
    fn new() -> Self {
        Self {
            bench: pair(),
            host: Host::default(),
        }
    }

    /// Up to `turns` turns, the end or a difference.
    fn play(&mut self, player: &mut Player, turns: u64) -> Result<(), Box<Divergence>> {
        loop {
            let at = player.position();
            match player.next_cue() {
                Cue::Check => player.check(&marks(&self.bench))?,
                Cue::Feed(Record::Input { seat, event, .. }) => {
                    self.bench.admit(*seat, event.clone()).unwrap().unwrap();
                }
                Cue::Feed(Record::Bench { event, .. }) => {
                    self.bench.apply(event.clone()).unwrap();
                }
                Cue::Feed(Record::Taint { .. }) => {}
                Cue::Turn => {
                    self.bench.take_turn(&mut self.host).unwrap();
                    if at.turns + 1 == turns {
                        return Ok(());
                    }
                }
                Cue::End => return Ok(()),
            }
        }
    }
}

#[test]
fn a_recording_reproduces_itself() {
    let movie = recorded();
    let at: Vec<_> = movie.anchors.iter().map(|anchor| anchor.at).collect();
    assert_eq!(
        at.iter().map(|at| at.turns).collect::<Vec<_>>(),
        [0, 10, 20, 25]
    );
    assert_eq!(at[3], movie.end_position());
    // The periodic ones stand before the records of their turn.
    let next = movie.log.records()[usize::try_from(at[1].records).unwrap()].turn();
    assert_eq!(next, 10);
    assert_eq!(
        movie.counters,
        Some(Counters {
            rerecords: 0,
            lag: vec![None; 2]
        })
    );

    let mut player = Player::new(movie.clone()).unwrap();
    assert_eq!(player.outcome(), None);
    assert_eq!(Stage::new().play(&mut player, u64::MAX), Ok(()));
    assert_eq!(player.position(), movie.end_position());
    assert_eq!(player.outcome(), Some(Outcome::Reproduced));

    // The bench's own replay takes the same movie.
    let mut bench = pair();
    let mut host = Host::default();
    let mut replay = movie.play(&mut bench).unwrap();
    while bench.turns() < movie.end {
        replay.step(&mut bench, &mut host).unwrap();
    }
    replay.finish(&mut bench).unwrap();
    assert_eq!(marks(&bench), movie.anchors[3].seats);
    assert_eq!(movie.play(&mut bench).err(), Some(PlayError::NotAtPowerOn));
}

#[test]
fn a_lost_or_a_moved_record_is_found_at_the_next_anchor() {
    let movie = recorded();
    let mut broken = Vec::new();
    for change in [
        (|records| drop(records.remove(10))) as fn(&mut Vec<Record>),
        |records| {
            // Two inputs of one port trade places.
            let other = (11..records.len()).find(|&index| same_port(&records[10], &records[index]));
            let other = other.unwrap();
            let (first, second) = (event_of(&records[10]), event_of(&records[other]));
            assert_ne!(first, second);
            set_event(&mut records[10], second);
            set_event(&mut records[other], first);
        },
    ] {
        let mut records = movie.log.records().to_vec();
        assert_eq!(records[10].turn(), 10);
        change(&mut records);
        let mut other = stripped(&movie);
        other.log = BenchLog::from_ordered(records);
        // The anchors of the good run at the same turns.
        for anchor in &movie.anchors {
            let records = other.log.records();
            let count = if anchor.at.turns == movie.end {
                records.len()
            } else {
                records.partition_point(|record| record.turn() < anchor.at.turns)
            };
            other.anchors.push(Anchor {
                at: position(anchor.at.turns, count as u64),
                ..anchor.clone()
            });
        }
        broken.push(other);
    }
    for movie in broken {
        let mut player = Player::new(movie).unwrap();
        let mut stage = Stage::new();
        let report = stage.play(&mut player, u64::MAX).unwrap_err();
        assert!(report.at.turns > 0 && report.expected != report.actual);
        assert!(report.last_match.unwrap() < report.at);
        assert_eq!(player.position(), report.at);
        let diverged = Some(Outcome::Diverged {
            turn: report.at.turns,
        });
        assert_eq!(player.outcome(), diverged);
        // It goes on only without comparing, and the report stands.
        assert_eq!(stage.play(&mut player, u64::MAX), Ok(()));
        assert_eq!(player.outcome(), diverged);
    }
}

fn event_of(record: &Record) -> HostEvent {
    match record {
        Record::Input { event, .. } => event.clone(),
        _ => panic!("an input"),
    }
}

fn set_event(record: &mut Record, new: HostEvent) {
    if let Record::Input { event, .. } = record {
        *event = new;
    }
}

fn same_port(a: &Record, b: &Record) -> bool {
    let place = |record: &Record| match record {
        Record::Input { seat, .. } => Some(*seat),
        _ => None,
    };
    place(a) == place(b) && event_of(a) != event_of(b)
}

#[test]
fn a_movie_plays_from_power_on_from_a_cut_and_from_a_file_elsewhere() {
    let mut live = pair();
    let mut host = Host {
        motion: true,
        ..Host::default()
    };
    let start = MovieStart::PowerOn {
        router: live.router().clone(),
    };
    run(&mut live, &mut host, 25);
    let first = BenchMovie {
        end: live.turns(),
        log: live.take_log(),
        ..BenchMovie::new(bound(live.identity()), start)
    };
    let middle = states(&live);
    let file = live.save().unwrap();
    run(&mut live, &mut host, 25);
    live.apply(BenchEvent::Remove { seat: A }).unwrap();
    let second = BenchMovie {
        end: live.turns(),
        log: live.take_log(),
        ..BenchMovie::new(bound(live.identity()), MovieStart::Cut(file.clone()))
    };
    let third = BenchMovie {
        start: MovieStart::Reference {
            sha256: [1; 32],
            turns: 25,
        },
        ..second.clone()
    };

    let last = states(&live);
    for (movie, expected) in [(first, &middle), (second, &last), (third, &last)] {
        let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
        // The movie brings its routes; this bench starts without any.
        let mut bench = bench(
            vec![Pulse::new(60, 1, 10), Pulse::new(50, 1, 10)],
            InputRouter::default(),
        );
        let mut replay = if matches!(movie.start, MovieStart::Reference { .. }) {
            assert_eq!(
                movie.play(&mut bench).err(),
                Some(PlayError::StartElsewhere)
            );
            let mut wrong = file.clone();
            wrong.turns += 1;
            assert_eq!(
                movie.play_from(&wrong, &mut bench).err(),
                Some(PlayError::Load(LoadError::Inconsistent))
            );
            movie.play_from(&file, &mut bench).unwrap()
        } else {
            movie.play(&mut bench).unwrap()
        };
        while bench.turns() < movie.end {
            replay.step(&mut bench, &mut host).unwrap();
        }
        replay.finish(&mut bench).unwrap();
        assert_eq!(&states(&bench), expected);
        assert_eq!(bench.log(), &movie.log);
        if matches!(movie.start, MovieStart::PowerOn { .. }) {
            assert_eq!(movie.play(&mut bench).err(), Some(PlayError::NotAtPowerOn));
        }
    }
}

#[test]
fn an_event_at_its_own_cut_is_written_without_a_time() {
    let start = MovieStart::PowerOn { router: straight() };
    let mut recorder = Recorder::new(bound(pair().identity()), start, every(1)).unwrap();
    let cut = Time::md(1_000);
    let stamped = |at| HostEvent {
        at: Some(at),
        ..motion(3)
    };
    recorder.input(A, cut, stamped(cut));
    recorder.input(A, cut, stamped(Time::md(1_001)));
    let expected = [motion(3), stamped(Time::md(1_001))];
    for (record, expected) in recorder.movie().log.records().iter().zip(expected) {
        assert_eq!(event_of(record), expected);
    }
    // The turn has records, so its periodic anchor is late now.
    assert!(!recorder.anchor_due());
    recorder.end_turn();
    assert!(recorder.anchor_due());
    recorder.anchor(vec![None, None], None).unwrap();
    assert!(!recorder.anchor_due());
    assert_eq!(recorder.anchor(vec![None], None), Err(MovieDefect::PerSeat));
}

#[test]
fn going_back_drops_the_future_and_counts_once() {
    let mut live = pair();
    let mut host = Host::default();
    let start = MovieStart::PowerOn {
        router: live.router().clone(),
    };
    let mut recorder = Recorder::new(bound(live.identity()), start, every(10)).unwrap();
    record(&mut live, &mut host, &mut recorder, 12);
    let (saved, there) = (live.save().unwrap(), recorder.position());
    recorder.anchor(marks(&live), Some(0x5a5a)).unwrap();
    recorder.keyframe(&saved).unwrap();
    let mut late = saved.clone();
    late.turns += 1;
    assert_eq!(recorder.keyframe(&late), Err(MovieDefect::Position));
    record(&mut live, &mut host, &mut recorder, 10);
    assert_eq!(recorder.movie().anchors.len(), 4);

    let rerecords = |recorder: &Recorder| recorder.movie().counters.clone().unwrap().rerecords;
    // A held rewind: two steps, one rerecord.
    let near = recorder.movie().anchors[3].at;
    recorder.go_back(near).unwrap();
    assert_eq!((recorder.position(), rerecords(&recorder)), (near, 1));
    assert_eq!(recorder.saved(0x5a5b), None);
    assert_eq!(recorder.saved(0x5a5a).unwrap().at, there);
    recorder.go_back(there).unwrap();
    assert_eq!((recorder.position(), rerecords(&recorder)), (there, 1));
    // The anchor and the keyframe of that very position stay.
    assert_eq!(recorder.movie().anchors.len(), 3);
    assert_eq!(recorder.movie().keyframes.len(), 1);
    // Nowhere is not a way back, and here is none either.
    assert_eq!(recorder.go_back(near), Err(MovieDefect::Position));
    recorder.go_back(there).unwrap();

    live.load(&saved).unwrap();
    record(&mut live, &mut host, &mut recorder, 9);
    recorder.go_back(position(0, 0)).unwrap();
    assert_eq!(rerecords(&recorder), 2);
    recorder.go_back(position(0, 0)).unwrap();
    assert_eq!(rerecords(&recorder), 2);
    assert_eq!(recorder.movie().check(), Ok(()));
}

#[test]
fn a_movie_that_was_taken_over_reproduces() {
    let movie = recorded();
    let mut player = Player::new(movie).unwrap();
    let mut stage = Stage::new();
    stage.play(&mut player, 14).unwrap();
    let at = player.position();
    stage.bench.take_log();
    let mut recorder = Recorder::resume(player.into_movie(), at, every(10)).unwrap();
    assert_eq!(recorder.position(), at);
    assert_eq!(recorder.movie().anchors.len(), 2);
    let mut host = Host {
        asked: vec![(Instant::ZERO, Vec::new()); 99],
        ..Host::default()
    };
    record(&mut stage.bench, &mut host, &mut recorder, 20);
    let movie = recorder.finish(Some(marks(&stage.bench))).unwrap();
    assert_eq!(movie.counters.as_ref().unwrap().rerecords, 1);
    assert_eq!(movie.end, 34);

    let mut player = Player::new(movie.clone()).unwrap();
    assert_eq!(Stage::new().play(&mut player, u64::MAX), Ok(()));
    assert_eq!(player.outcome(), Some(Outcome::Reproduced));

    let nowhere = position(movie.end + 1, 0);
    assert_eq!(
        Recorder::resume(movie, nowhere, every(1)).err(),
        Some(MovieDefect::Position)
    );
    // Version 1 needs the manifest of the live seats first.
    let mut old = sample_movie();
    let end = old.end_position();
    let refused = Recorder::resume(old.clone(), end, every(1)).err();
    assert_eq!(refused, Some(MovieDefect::NoManifest));
    old.manifest = bound(&sample().identity);
    assert!(Recorder::resume(old, end, every(1)).is_ok());
}

#[test]
fn a_replay_that_was_not_checked_whole_says_so() {
    let outcome = |mut player: Player| {
        assert_eq!(Stage::new().play(&mut player, u64::MAX), Ok(()));
        player.outcome()
    };
    let unchecked = Some(Outcome::Unchecked);
    let movie = recorded();
    assert_eq!(outcome(Player::new(stripped(&movie)).unwrap()), unchecked);
    let mut open = movie.clone();
    open.anchors.pop();
    assert_eq!(outcome(Player::new(open).unwrap()), unchecked);
    let mut player = Player::new(movie.clone()).unwrap();
    player.stop_comparing();
    assert_eq!(outcome(player), unchecked);

    // A host that ignores a check has not made it.
    let mut player = Player::new(movie.clone()).unwrap();
    while player.next_cue() != Cue::End {}
    assert_eq!(player.outcome(), unchecked);

    // Going back to a capture keeps the whole run whole.
    let mut player = Player::new(movie.clone()).unwrap();
    let mut stage = Stage::new();
    stage.play(&mut player, 7).unwrap();
    let (early, at) = (stage.bench.save().unwrap(), player.position());
    stage.play(&mut player, 23).unwrap();
    stage.bench.load(&early).unwrap();
    player.seek(at).unwrap();
    assert_eq!(player.position(), at);
    stage.play(&mut player, 21).unwrap();
    let (late, ahead) = (stage.bench.save().unwrap(), player.position());
    stage.play(&mut player, u64::MAX).unwrap();
    assert_eq!(player.outcome(), Some(Outcome::Reproduced));

    // Jumping ahead does not, although every anchor on the way matches.
    let mut player = Player::new(movie).unwrap();
    let mut stage = Stage::new();
    stage.play(&mut player, 7).unwrap();
    stage.bench.load(&late).unwrap();
    player.seek(ahead).unwrap();
    stage.play(&mut player, u64::MAX).unwrap();
    assert_eq!(player.outcome(), unchecked);
    // Back behind the jump and through, it is whole.
    stage.bench.load(&early).unwrap();
    player.seek(at).unwrap();
    assert_eq!(player.outcome(), None);
    stage.play(&mut player, u64::MAX).unwrap();
    assert_eq!(player.outcome(), Some(Outcome::Reproduced));
    assert_eq!(player.seek(position(3, 0)), Err(MovieDefect::Position));
}

#[test]
fn a_tainted_seat_is_not_compared_from_there() {
    let mut live = pair();
    let mut host = Host::default();
    let start = MovieStart::PowerOn {
        router: live.router().clone(),
    };
    let mut recorder = Recorder::new(bound(live.identity()), start, every(5)).unwrap();
    record(&mut live, &mut host, &mut recorder, 12);
    recorder.taint(A, TaintReason::DEBUGGER);
    live.seat_mut(A).unwrap().state ^= 1;
    record(&mut live, &mut host, &mut recorder, 12);
    let movie = recorder.finish(Some(marks(&live))).unwrap();
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();

    let mut player = Player::new(movie.clone()).unwrap();
    assert_eq!(Stage::new().play(&mut player, u64::MAX), Ok(()));
    assert_eq!(player.outcome(), Some(Outcome::Unchecked));

    // Seat B is still compared, and so is A before the taint.
    for (anchor, seat) in [(4, B), (1, A)] {
        let mut wrong = movie.clone();
        let place = usize::from(seat.0);
        wrong.anchors[anchor].seats[place].as_mut().unwrap().state ^= 1;
        let mut player = Player::new(wrong).unwrap();
        let report = Stage::new().play(&mut player, u64::MAX).unwrap_err();
        assert_eq!((report.seat, report.at), (seat, movie.anchors[anchor].at));
        assert_eq!(report.last_match, Some(movie.anchors[anchor - 1].at));
    }
}

#[test]
fn output_digests_count_only_when_both_sides_have_them() {
    let digests = |video| OutputDigests { video, audio: 2 };
    let with = |output| Mark {
        output,
        ..mark(1, 1)
    };
    let expected = with(Some(digests(1)));
    assert!(expected.matches(&expected));
    assert!(expected.matches(&with(None)) && with(None).matches(&expected));
    assert!(!expected.matches(&with(Some(digests(9)))));
    assert!(!expected.matches(&mark(1, 2)) && !expected.matches(&mark(2, 1)));
}

#[test]
fn text_that_is_not_utf_8_is_refused() {
    let mut movie = stripped(&sample_v2());
    movie.metadata = vec![(String::from("key"), String::from("abc"))];
    let mut bytes = movie.encode().unwrap();
    let at = bytes.len() - 8 - 1;
    bytes[at] = 0xff;
    reseal(&mut bytes);
    assert_eq!(BenchMovie::decode(&bytes), Err(FileError::Malformed));
}
