// SPDX-License-Identifier: MPL-2.0
//! The input roll over a movie (issue #163).

use super::{file::sample, movie::bound, *};

const P0: PadColumn = PadColumn { seat: A, port: 0 };
const P1: PadColumn = PadColumn { seat: A, port: 1 };

fn pad(turn: u64, column: PadColumn, buttons: u16) -> Record {
    Record::Input {
        turn,
        seat: column.seat,
        event: HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: column.port,
                buttons,
            },
        },
    }
}

fn reset(turn: u64) -> Record {
    Record::Bench {
        turn,
        event: BenchEvent::Reset {
            seat: A,
            kind: ResetKind::Soft,
        },
    }
}

fn movie(manifest: Manifest, end: u64, records: Vec<Record>) -> BenchMovie {
    let start = MovieStart::PowerOn {
        router: InputRouter::default(),
    };
    BenchMovie {
        end,
        log: BenchLog::from_ordered(records),
        ..BenchMovie::new(manifest, start)
    }
}

/// Six turns. One pad has samples in turns 0, 1 and 4, and turn 3 holds a
/// reset.
fn roll() -> InputRoll {
    let records = vec![pad(0, P0, 1), pad(1, P0, 3), reset(3), pad(4, P0, 4)];
    InputRoll::new(movie(Manifest::Unbound, 6, records)).unwrap()
}

/// What one column shows, row by row.
fn shown(roll: &InputRoll, column: PadColumn) -> Vec<u16> {
    let index = roll
        .columns()
        .iter()
        .position(|&other| other == column)
        .unwrap();
    roll.page(0..u64::MAX)
        .iter()
        .map(|row| row.pads[index].buttons)
        .collect()
}

const fn at(turn: u64) -> Position {
    Position {
        turns: turn,
        records: turn,
    }
}

fn hashes(state: u64) -> Vec<Option<Mark>> {
    let mark = Mark {
        edge: state,
        state,
        output: None,
    };
    vec![Some(mark), Some(mark)]
}

fn keyframe_turns(roll: &InputRoll) -> Vec<u64> {
    let keyframes = &roll.movie().keyframes;
    keyframes.iter().map(|keyframe| keyframe.at.turns).collect()
}

#[test]
fn a_row_shows_what_the_pad_holds() {
    let roll = roll();
    assert_eq!(roll.rows(), 0..6);
    assert_eq!(roll.columns(), [P0]);
    assert_eq!(shown(&roll, P0), [1, 3, 3, 3, 4, 4]);

    let page = roll.page(2..4);
    assert_eq!(page.len(), 2);
    assert_eq!((page[0].turn, page[0].others), (2, 0));
    assert!(!page[0].pads[0].explicit);
    assert_eq!((page[1].turn, page[1].others), (3, 1));
    assert!(roll.page(6..9).is_empty());

    let cell = |buttons, explicit| Some(PadCell { buttons, explicit });
    assert_eq!(roll.cell(1, P0), cell(3, true));
    assert_eq!(roll.cell(5, P0), cell(4, false));
    assert_eq!(roll.cell(2, P1), cell(0, false));
    assert_eq!(roll.cell(6, P0), None);
    assert_eq!(
        roll.row_position(4),
        Some(Position {
            turns: 4,
            records: 3
        })
    );
    assert_eq!(
        roll.row_position(6),
        Some(Position {
            turns: 6,
            records: 4
        })
    );
    assert_eq!(roll.row_position(7), None);
}

#[test]
fn an_edit_stays_in_its_row() {
    let mut roll = roll();
    assert_eq!(roll.set_pad(1, P0, 3), Ok(false));
    assert_eq!(roll.take_stale(), None);

    assert_eq!(roll.set_pad(1, P0, 8), Ok(true));
    assert_eq!(shown(&roll, P0), [1, 8, 3, 3, 4, 4]);
    assert_eq!(roll.toggle(5, P0, 4), Ok(true));
    assert_eq!(shown(&roll, P0), [1, 8, 3, 3, 4, 0]);

    // A pad without a sample is released again in the next row.
    assert_eq!(roll.set_pad(2, P1, 0x10), Ok(true));
    assert_eq!(roll.columns(), [P0, P1]);
    assert_eq!(shown(&roll, P1), [0, 0, 0x10, 0, 0, 0]);
    assert_eq!(roll.page(3..4)[0].others, 1);

    assert_eq!(roll.set_pad(6, P0, 1), Err(RollError::Turn));
    assert_eq!(roll.toggle(6, P0, 1), Err(RollError::Turn));
    assert_eq!(roll.take_stale(), Some(1));
    assert_eq!(roll.take_stale(), None);

    let movie = roll.into_movie();
    assert_eq!(movie.check(), Ok(()));
    assert_eq!(movie.counters.unwrap().rerecords, 3);
}

#[test]
fn rows_are_copied_filled_and_pasted_as_one_edit() {
    let mut roll = roll();
    let clip = roll.copy(0..2);
    assert_eq!(
        (clip.len(), clip.is_empty(), clip.columns()),
        (2, false, &[P0][..])
    );
    assert!(roll.copy(6..9).is_empty());

    assert_eq!(roll.paste(3, &clip), Ok(2));
    assert_eq!(shown(&roll, P0), [1, 3, 3, 1, 3, 4]);
    // Only the first row of the clip has a place.
    assert_eq!(roll.paste(5, &clip), Ok(1));
    assert_eq!(shown(&roll, P0), [1, 3, 3, 1, 3, 1]);
    assert_eq!(roll.paste(6, &clip), Ok(0));
    assert_eq!(roll.paste(7, &clip), Err(RollError::Turn));

    // Rows 1 and 2 show the value already, with and without a sample.
    assert_eq!(roll.fill(1..4, P0, 3), Ok(true));
    assert_eq!(shown(&roll, P0), [1, 3, 3, 3, 3, 1]);
    assert_eq!(roll.fill(1..4, P0, 3), Ok(false));
    assert_eq!(roll.set_pad(2, P0, 3), Ok(false));
    assert_eq!(roll.fill(4..7, P0, 0), Err(RollError::Turn));

    assert_eq!(roll.take_stale(), Some(3));
    assert_eq!(roll.page(3..4)[0].others, 1);
    let movie = roll.into_movie();
    assert_eq!(movie.check(), Ok(()));
    assert_eq!(movie.counters.unwrap().rerecords, 3);
}

#[test]
fn an_edit_replaces_the_samples_inside_a_field() {
    let inside = Record::Input {
        turn: 1,
        seat: A,
        event: HostEvent {
            at: Some(Time::default()),
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 2,
            },
        },
    };
    let records = vec![pad(0, P0, 1), inside.clone()];
    let mut roll = InputRoll::new(movie(Manifest::Unbound, 3, records)).unwrap();
    assert_eq!(shown(&roll, P0), [1, 2, 2]);

    // The next row begins with what the pad held, then its own sample.
    assert_eq!(roll.set_pad(0, P0, 5), Ok(true));
    assert_eq!(shown(&roll, P0), [5, 2, 2]);
    assert_eq!(
        roll.movie().log.records(),
        [pad(0, P0, 5), pad(1, P0, 1), inside]
    );

    assert_eq!(roll.set_pad(1, P0, 2), Ok(true));
    assert_eq!(
        roll.movie().log.records(),
        [pad(0, P0, 5), pad(1, P0, 2), pad(2, P0, 2)]
    );
}

#[test]
fn rows_are_inserted_and_deleted_with_their_markers() {
    let mut roll = roll();
    roll.set_marker(4, "jump").unwrap();
    roll.set_marker(1, "first").unwrap();
    roll.set_marker(1, "run up").unwrap();

    roll.insert_fields(2, 2, Fill::Blank).unwrap();
    assert_eq!(roll.rows(), 0..8);
    assert_eq!(shown(&roll, P0), [1, 3, 0, 0, 3, 3, 4, 4]);
    assert_eq!(roll.page(5..6)[0].others, 1);
    roll.insert_fields(8, 1, Fill::Hold).unwrap();
    assert_eq!(shown(&roll, P0), [1, 3, 0, 0, 3, 3, 4, 4, 4]);
    roll.insert_fields(3, 0, Fill::Blank).unwrap();
    assert_eq!(roll.rows(), 0..9);

    assert_eq!(
        roll.delete_fields(4..6, false),
        Err(RollError::OtherRecords { turn: 5 })
    );
    roll.delete_fields(2..4, false).unwrap();
    assert_eq!(shown(&roll, P0), [1, 3, 3, 3, 4, 4, 4]);
    let marker = |turn, label: &str| Marker {
        turn,
        label: label.to_string(),
    };
    assert_eq!(roll.markers(), [marker(1, "run up"), marker(4, "jump")]);

    // The reset goes with its row, and so does the marker.
    roll.delete_fields(3..5, true).unwrap();
    assert_eq!(shown(&roll, P0), [1, 3, 3, 4, 4]);
    assert_eq!(
        roll.page(0..5).iter().map(|row| row.others).sum::<usize>(),
        0
    );
    assert_eq!(roll.markers(), [marker(1, "run up")]);
    assert!(roll.remove_marker(1));
    assert!(!roll.remove_marker(1));

    assert_eq!(roll.set_marker(6, "past"), Err(RollError::Turn));
    assert_eq!(roll.insert_fields(6, 1, Fill::Hold), Err(RollError::Turn));
    assert_eq!(roll.delete_fields(4..6, true), Err(RollError::Turn));
    assert_eq!(
        roll.insert_fields(0, u64::MAX, Fill::Hold),
        Err(RollError::TooLong)
    );
    assert_eq!(roll.into_movie().check(), Ok(()));
}

#[test]
fn a_seek_replays_from_the_nearest_keyframe() {
    let mut file = sample();
    let records = (0..100).map(|turn| pad(turn, P0, 1)).collect();
    let mut roll = InputRoll::new(movie(bound(&file.identity), 100, records)).unwrap();
    assert_eq!(roll.row_position(40), Some(at(40)));

    for turn in [20, 60, 40] {
        file.turns = turn;
        roll.capture(at(turn), &file, hashes(turn)).unwrap();
    }
    assert_eq!(keyframe_turns(&roll), [20, 40, 60]);
    assert_eq!(roll.movie().anchors.len(), 3);
    assert_eq!(roll.movie().check(), Ok(()));

    let refused = |defect| Err(RollError::Movie(defect));
    assert_eq!(
        roll.capture(at(41), &file, hashes(1)),
        refused(MovieDefect::Position)
    );
    assert_eq!(
        roll.capture(at(40), &file, vec![None]),
        refused(MovieDefect::PerSeat)
    );
    assert_eq!(
        self::roll().capture(at(0), &file, hashes(1)),
        refused(MovieDefect::Unbound)
    );

    let load = |roll: &InputRoll, live| roll.seek_plan(55, live).unwrap().load;
    let plan = roll.seek_plan(55, None).unwrap();
    assert_eq!(plan.load, SeekFrom::Keyframe(1));
    assert_eq!((plan.from, plan.to, plan.turns()), (at(40), at(55), 15));
    assert_eq!(roll.seek_plan(10, None).unwrap().load, SeekFrom::Start);
    assert_eq!(load(&roll, Some(at(50))), SeekFrom::Here);
    assert_eq!(load(&roll, Some(at(30))), SeekFrom::Keyframe(1));
    assert_eq!(load(&roll, Some(at(56))), SeekFrom::Keyframe(1));
    assert_eq!(roll.seek_plan(101, None), None);

    // An edit drops what stands behind its row and keeps the boundary in
    // front of it.
    assert_eq!(roll.set_pad(40, P0, 2), Ok(true));
    assert_eq!(keyframe_turns(&roll), [20, 40]);
    assert_eq!(roll.movie().anchors.len(), 2);
    assert_eq!(
        roll.seek_plan(90, None).unwrap().load,
        SeekFrom::Keyframe(1)
    );
    assert_eq!(roll.movie().check(), Ok(()));

    // Between the start and turn 40, the keyframe of turn 20 is missed least.
    let size = roll.movie().keyframes[0].file.len();
    roll.thin(size);
    assert_eq!(keyframe_turns(&roll), [40]);
    roll.discard_keyframe(0);
    roll.discard_keyframe(0);
    assert_eq!(roll.seek_plan(90, None).unwrap().load, SeekFrom::Start);
}

#[test]
fn roll_paint_is_one_edit_and_preserves_every_other_bit() {
    let mut roll = roll();
    roll.paint(0..5, P0, 8, true).unwrap();
    assert_eq!(shown(&roll, P0), [9, 11, 11, 11, 12, 4]);
    assert_eq!(roll.movie().counters.as_ref().unwrap().rerecords, 1);
    assert_eq!(roll.take_stale(), Some(0));
    roll.paint(0..5, P0, 8, true).unwrap();
    assert_eq!(roll.take_stale(), None);
    assert_eq!(roll.paint(2..2, P0, 8, false), Err(RollError::Turn));
    assert_eq!(roll.paint(4..7, P0, 8, false), Err(RollError::Turn));
    assert_eq!(roll.take_stale(), None);
    assert_eq!(roll.movie().counters.as_ref().unwrap().rerecords, 1);
    assert_eq!(roll.page(3..4)[0].others, 1);
}

#[test]
fn roll_peripheral_edits_preserve_the_device_and_neighbouring_events() {
    let mouse = |port, dx| HostEventKind::Mouse {
        port,
        dx,
        dy: 3,
        buttons: 1,
    };
    let event = HostEvent {
        at: None,
        kind: mouse(0, 2),
    };
    let records = vec![
        reset(1),
        Record::Input {
            turn: 1,
            seat: A,
            event,
        },
        reset(1),
    ];
    let mut roll = InputRoll::new(movie(Manifest::Unbound, 3, records)).unwrap();
    assert_eq!(
        roll.replace_sample(1, 0, mouse(0, 7)),
        Err(RollError::OtherRecords { turn: 1 })
    );
    assert_eq!(
        roll.replace_sample(1, 1, mouse(1, 7)),
        Err(RollError::OtherRecords { turn: 1 })
    );
    assert_eq!(roll.take_stale(), None);
    roll.replace_sample(1, 1, mouse(0, 7)).unwrap();
    assert_eq!(roll.take_stale(), Some(1));
    let event = HostEvent {
        at: None,
        kind: mouse(0, 7),
    };
    assert_eq!(
        roll.movie().log.records(),
        [
            reset(1),
            Record::Input {
                turn: 1,
                seat: A,
                event
            },
            reset(1)
        ]
    );
}
