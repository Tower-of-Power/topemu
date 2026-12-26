// SPDX-License-Identifier: MPL-2.0
//! Channel F recordings at power-on and at a saved cut.

use top_core::channelf::{CartridgeBoard, Firmware, Image, Model};
use top_host_api::{DeviceInput, DevicePath};
use top_session::channelf::{ChannelFBoot, ChannelFSession};

use super::*;

fn console(model: Model, board: Option<CartridgeBoard>) -> ChannelFSession {
    // Loop over the panel and both hand controllers, copying each to scratch.
    let firmware = Firmware::authored(&[0xa0, 0x50, 0xa1, 0x51, 0xa4, 0x52, 0x90, 0xf9]);
    let cartridge = board.map(|board| Image {
        board,
        rom: vec![0x2b; 1024],
    });
    ChannelFSession::boot(
        ChannelFBoot {
            model,
            firmware,
            cartridge,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn point(rig: &mut Rig<'_>) -> (Time, u64) {
    let session = &mut rig.driver.session;
    (session.cut(), session.state_hash().unwrap())
}

#[test]
fn channel_f_roll_seeks_and_replays_an_edited_hand_from_a_saved_pal_cut() {
    use crate::movie::{RollCommand, RollEdit};

    let clock = VirtualClock::default();
    let start = || rig(&clock, console(Model::FirstPal, None), None);
    let mut game = start();
    game.run(2);
    let saved = point(&mut game);
    game.movie(MovieCommand::RecordFromHere {
        system: "channelf".into(),
    })
    .unwrap();
    let hand = |actions| HostEventKind::Device {
        path: DevicePath::port(1),
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    };
    let event = HostEvent {
        at: None,
        kind: hand(1 << 18),
    };
    game.driver.command(Command::Input(event)).unwrap();
    game.run(3);
    let original = point(&mut game);

    let page = game.roll(RollCommand::Open);
    assert_eq!(page.samples.len(), 1);
    assert_eq!(page.samples[0].kind, hand(1 << 18));
    game.roll(RollCommand::Seek(2));
    assert_eq!(point(&mut game), saved);
    game.roll(RollCommand::Edit(RollEdit::Sample {
        turn: 2,
        index: page.samples[0].index,
        kind: hand(1 << 19),
    }));
    game.roll(RollCommand::Seek(5));
    let edited = point(&mut game);
    assert_eq!(edited.0, original.0);
    assert_ne!(edited.1, original.1);
    let movie = game.stop();
    assert_eq!(point(&mut game), original);

    let mut player = start();
    player.play(&movie).unwrap();
    player.run(3);
    assert_eq!(point(&mut player), edited);
}

#[test]
fn channel_f_movies_replay_panel_and_both_hands_from_power_and_saved_cuts() {
    for (model, board) in [
        (Model::SecondNtsc, None),
        (Model::SecondPal, Some(CartridgeBoard::RamAt20)),
    ] {
        let clock = VirtualClock::default();
        for here in [false, true] {
            let mut recorder = rig(&clock, console(model, board), None);
            if here {
                recorder.run(3);
                let system = "channelf".into();
                recorder
                    .movie(MovieCommand::RecordFromHere { system })
                    .unwrap();
            } else {
                recorder.record();
            }
            for (path, actions) in [
                (DevicePath::port(0), 1 << 17),
                (DevicePath::port(1), 1 << 18),
                (DevicePath::CONSOLE, 1 << 3),
            ] {
                let input = DeviceInput {
                    actions,
                    ..DeviceInput::default()
                };
                let kind = HostEventKind::Device { path, input };
                let event = HostEvent { at: None, kind };
                recorder.driver.command(Command::Input(event)).unwrap();
                recorder.run(4);
            }
            let expected = point(&mut recorder);
            let movie = recorder.stop();
            assert_eq!(movie.log.records().len(), 3);
            let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
            let mut player = rig(&clock, console(model, board), None);
            player.play(&movie).unwrap();
            assert_eq!(player.paused_by(), REPRODUCED);
            assert_eq!(point(&mut player), expected);

            let other = if model == Model::SecondPal {
                Model::FirstPal
            } else {
                Model::FirstNtsc
            };
            let mut wrong = rig(&clock, console(other, board), None);
            assert_eq!(
                refusal(wrong.play(&movie)),
                MovieRefusal::Mismatch(Mismatch::Boot("geometry".into()))
            );
            if board.is_some() {
                let mut wrong = rig(&clock, console(model, Some(CartridgeBoard::RamAt24)), None);
                assert!(wrong.play(&movie).is_err());
            }
        }
    }
}
