// SPDX-License-Identifier: MPL-2.0
//! All positions are boundaries before the row's first input.

use top_workbench::{BenchFile, Fill, PadColumn, RollError};

use super::*;
use crate::movie::{RollCommand, RollEdit, RollPage};

const PAD: PadColumn = PadColumn {
    seat: SEAT,
    port: 0,
};

impl Rig<'_> {
    pub(super) fn roll(&mut self, command: RollCommand) -> Box<RollPage> {
        let reply = self.movie(MovieCommand::Roll(command)).unwrap();
        let Reply::Roll(page) = reply else {
            panic!("no input roll")
        };
        page
    }

    fn edit(&mut self, edit: RollEdit) -> Box<RollPage> {
        self.roll(RollCommand::Edit(edit))
    }

    fn hash(&mut self) -> u64 {
        self.driver.session.state_hash().unwrap()
    }
}

#[test]
fn roll_paint_preserves_other_buttons_and_invalidates_only_later_cuts() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.pad(&[Button::B]);
    game.run(2);
    game.pad(&[]);
    game.run(3);
    let initial = game.hash();
    let page = game.roll(RollCommand::Open);
    assert!(game.driver.status.paused);
    assert_eq!(page.current, Some(5));
    assert_eq!(page.pads[0].column, PAD);
    let page = game.edit(RollEdit::Paint {
        turns: 1..4,
        pad: PAD,
        mask: 8,
        pressed: true,
    });
    let values: Vec<_> = page.rows.iter().map(|row| row.pads[0].buttons).collect();
    assert_eq!(values, [1, 9, 8, 8, 0]);
    assert_eq!(page.rerecords, 1);
    assert_eq!(page.current, None);
    assert_eq!(game.roll(RollCommand::Seek(1)).current, Some(1));
    let page = game.edit(RollEdit::Set {
        turn: 1,
        pad: PAD,
        buttons: 9,
    });
    assert_eq!((page.current, page.rerecords), (Some(1), 1));
    let page = game.edit(RollEdit::Set {
        turn: 1,
        pad: PAD,
        buttons: 0,
    });
    assert_eq!((page.current, page.rerecords), (Some(1), 2));
    let saved = game.stop();
    assert_eq!(saved.end, 5);
    assert_eq!(game.hash(), initial);
    assert_eq!(game.mode(), None);
    assert_eq!(BenchMovie::decode(&saved.encode().unwrap()).unwrap(), saved);
}

#[test]
fn roll_moves_markers_counts_other_records_and_protects_their_rows() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.run(1);
    let sample = |position| HostEventKind::Paddle {
        port: 0,
        position,
        fire: false,
    };
    game.driver
        .command(Command::Input(HostEvent {
            at: None,
            kind: sample(9),
        }))
        .unwrap();
    game.run(2);
    game.roll(RollCommand::Open);
    let named = game.edit(RollEdit::Marker {
        turn: 1,
        label: Some("Door".into()),
    });
    assert_eq!(named.rerecords, 0);
    assert_eq!(named.rows[1].others, 1);
    let page = game.edit(RollEdit::Insert {
        at: 1,
        count: 2,
        fill: Fill::Hold,
    });
    assert_eq!(page.turns, 0..5);
    assert_eq!(page.markers[0].turn, 3);
    assert_eq!(page.samples[0].turn, 3);
    let delete = |turns| RollEdit::Delete { turns };
    let failed = game.movie(MovieCommand::Roll(RollCommand::Edit(delete(2..4))));
    assert_eq!(
        refusal(failed),
        MovieRefusal::Roll(RollError::OtherRecords { turn: 3 })
    );
    let page = game.edit(RollEdit::Sample {
        turn: 3,
        index: page.samples[0].index,
        kind: sample(18),
    });
    assert_eq!(page.samples[0].kind, sample(18));
    let page = game.edit(delete(1..3));
    assert_eq!(page.markers[0].turn, 1);
    let page = game.edit(RollEdit::Marker {
        turn: 1,
        label: None,
    });
    assert!(page.markers.is_empty());
    assert_eq!(page.rerecords, 3);
    assert_eq!(game.stop().end, 3);
}

#[test]
fn roll_seek_replays_edited_inputs_from_a_nonzero_start_and_restores_the_game() {
    let clock = VirtualClock::default();
    let mut game = rig(&clock, reader(), None);
    game.run(2);
    let start = game.hash();
    game.movie(MovieCommand::RecordFromHere {
        system: "md".into(),
    })
    .unwrap();
    game.pad(&[Button::Left]);
    game.run(3);
    let end = game.hash();
    let page = game.roll(RollCommand::Open);
    assert_eq!(page.turns, 2..5);
    game.roll(RollCommand::Seek(2));
    assert_eq!(game.hash(), start);
    game.roll(RollCommand::Seek(5));
    assert_eq!(game.hash(), end);
    game.edit(RollEdit::Set {
        turn: 4,
        pad: PAD,
        buttons: 0,
    });
    game.roll(RollCommand::Seek(5));
    assert_ne!(game.hash(), end);
    let movie = game.stop();
    assert_eq!(game.hash(), end);
    let mut player = rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(3);
    assert_ne!(player.hash(), end);
}

#[test]
fn roll_opens_a_loaded_power_on_movie_and_seeks_to_the_original_boot_cut() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.run(5);
    let movie = BenchMovie::decode(&game.stop().encode().unwrap()).unwrap();
    assert!(matches!(movie.start, MovieStart::PowerOn { .. }));
    let mut player = pattern(&clock);
    let boot = player.hash();
    player.play(&movie).unwrap();
    player.run(3);
    let entry = player.hash();
    assert_ne!(boot, entry);
    assert_eq!(player.roll(RollCommand::Open).current, Some(3));
    assert_eq!(player.roll(RollCommand::Seek(0)).current, Some(0));
    assert_eq!(player.hash(), boot);
    assert_eq!(player.stop(), movie);
    assert_eq!(player.hash(), entry);
}

#[test]
fn greenzone_failed_seek_discards_preview_keyframes_and_anchors() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.run(603);
    let mut movie = game.stop();
    movie.keyframes.clear();
    movie.anchors.retain(|anchor| anchor.at.turns != 600);
    let end = movie.anchors.last_mut().unwrap();
    assert_eq!(end.at.turns, 603);
    end.seats[0].as_mut().unwrap().state ^= 1;

    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    player.roll(RollCommand::Open);
    let before = player.hash();
    let result = player.movie(MovieCommand::Roll(RollCommand::Seek(603)));
    assert_eq!(refusal(result), MovieRefusal::OffTimeline);
    assert_eq!(player.hash(), before);
    let page = player.roll(RollCommand::Page(600));
    assert_eq!(page.current, Some(0));
    assert!(page.keyframes.is_empty());
    assert_eq!(player.stop(), movie);
}

#[test]
fn greenzone_captures_during_record_and_play_and_skips_a_broken_prefix() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.run(603);
    let expected = game.hash();
    let mut movie = game.stop();
    assert_eq!(movie.keyframes.len(), 1);
    assert_eq!(movie.keyframes[0].at.turns, 600);
    let mut replay = pattern(&clock);
    let mut bare = movie.clone();
    bare.keyframes.clear();
    replay.play(&bare).unwrap();
    replay.run(601);
    let page = replay.roll(RollCommand::Open);
    assert_eq!(page.keyframes, [600]);
    assert_eq!(page.rows.len(), 64);
    replay.edit(RollEdit::Insert {
        at: 599,
        count: 1,
        fill: Fill::Blank,
    });
    let page = replay.roll(RollCommand::Page(600));
    assert!(page.keyframes.is_empty());
    assert_eq!(page.current, None);

    // Replaying the prefix would hit this bad anchor. A seek from the
    // validated keyframe checks its own cut and runs just the final fields.
    movie.anchors[0].seats[0].as_mut().unwrap().state ^= 1;
    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    player.roll(RollCommand::Open);
    let page = player.roll(RollCommand::Seek(603));
    assert_eq!(page.current, Some(603));
    assert_eq!(player.hash(), expected);
}

#[test]
fn greenzone_rejects_a_loadable_wrong_hash_and_rebuilds_from_the_previous_keyframe() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    game.record();
    game.run(1203);
    let expected = game.hash();
    let mut movie = game.stop();
    let valid = movie.keyframes[1].file.clone();
    let mut file = BenchFile::decode(&valid).unwrap();
    file.seats[0].as_mut().unwrap().image.0 = 7_u64.to_be_bytes().to_vec();
    movie.keyframes[1].file = file.encode();
    movie.anchors[0].seats[0].as_mut().unwrap().state ^= 1;
    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    player.roll(RollCommand::Open);
    player.roll(RollCommand::Seek(1203));
    assert_eq!(player.hash(), expected);
    let saved = player.stop();
    assert_eq!(saved.keyframes.len(), 2);
    assert_eq!(saved.keyframes[1].file, valid);
}

#[test]
fn roll_refusals_do_not_lose_the_cursor_or_the_movie() {
    let clock = VirtualClock::default();
    let mut game = pattern(&clock);
    let open = || MovieCommand::Roll(RollCommand::Open);
    assert_eq!(refusal(game.movie(open())), MovieRefusal::Idle);
    game.record();
    game.run(4);
    let mut movie = game.stop();
    movie.anchors.last_mut().unwrap().seats[0]
        .as_mut()
        .unwrap()
        .state ^= 1;
    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    player.roll(RollCommand::Open);
    player.roll(RollCommand::Seek(2));
    let before = player.hash();
    let seek = |turn| MovieCommand::Roll(RollCommand::Seek(turn));
    assert_eq!(
        refusal(player.movie(seek(5))),
        MovieRefusal::Roll(RollError::Turn)
    );
    assert_eq!(refusal(player.movie(seek(4))), MovieRefusal::OffTimeline);
    assert_eq!(player.hash(), before);
    assert_eq!(player.roll(RollCommand::Page(0)).current, Some(2));
    for command in [Command::Resume, Command::RunField, Command::Input(pad(&[]))] {
        assert_eq!(
            refusal(player.driver.command(command)),
            MovieRefusal::Active
        );
    }
    assert_eq!(player.stop(), movie);
}
