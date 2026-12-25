// SPDX-License-Identifier: MPL-2.0
//! Movies of the Atari 7800 on the common container (ADR-0042 §2.13, step 12),
//! ported from the removed `A7800Movie` tests.
use top_core::{a7800::Config, cartridge::a7800::Controller};
use top_host_api::{GunInput, TrackballInput};
use top_session::{A7800Session, a7800::A7800_PORT_KEYS};

use super::*;

fn dma(change: impl FnOnce(&mut Config)) -> A7800Session {
    let mut config = Config::default();
    change(&mut config);
    A7800Session::dma_fixture(config, NonZeroU64::MIN).unwrap()
}

fn compat() -> A7800Session {
    A7800Session::compatibility_fixture(NonZeroU64::MIN).unwrap()
}

fn send(rig: &mut Rig<'_>, at: Option<Time>, kind: HostEventKind) {
    rig.driver
        .command(Command::Input(HostEvent { at, kind }))
        .unwrap();
}

fn replay(session: A7800Session, movie: &BenchMovie) -> (MovieEvent, u64) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, session, None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let hash = player.driver.session.state_hash().unwrap();
    (event, hash)
}

fn mutate(movie: &BenchMovie, order: &[usize]) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    let first = movie.anchors[0].seats.clone();
    recorder.anchor(first, None).unwrap();
    for turn in 0..movie.end {
        for &index in order {
            let record = &movie.log.records()[index];
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
            {
                recorder.input(*seat, Time::a7800(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

#[test]
fn a_recording_from_power_on_replays_and_detects_mutants() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, dma(|_| {}), None);
    rig.record();
    send(&mut rig, None, HostEventKind::AtariPause { pressed: true });
    send(&mut rig, None, HostEventKind::AtariPause { pressed: false });
    rig.run(4);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (4, 2));
    assert_eq!(movie.anchors.len(), 2);
    assert_eq!(replay(dma(|_| {}), &movie), (REPRODUCED, end));
    assert_eq!(replay(dma(|_| {}), &mutate(&movie, &[0, 1])).0, REPRODUCED);

    // Dropping one record or reversing two same-turn records must diverge.
    for order in [&[0][..], &[1, 0][..]] {
        assert!(matches!(
            replay(dma(|_| {}), &mutate(&movie, order)).0,
            MovieEvent::Diverged(divergence) if divergence.at.turns == 4
        ));
    }
}

#[test]
fn compatibility_movie_replays_through_handoff_and_detected_tia_fields() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, compat(), None);
    rig.record();
    rig.run(1);
    let core = rig.driver.session.core();
    assert_eq!(core.av_info().width, 160);
    assert!(rig.driver.session.frame_digests().is_none());
    let cut = rig.driver.session.cut();
    send(
        &mut rig,
        Some(cut),
        HostEventKind::AtariPause { pressed: true },
    );
    rig.run(2);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    assert_eq!(movie.end, 3);

    // A compatibility movie does not play on a DMA fixture console.
    let mut wrong = self::rig(&clock, dma(|_| {}), None);
    assert!(matches!(
        refusal(wrong.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Medium(_))
    ));

    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut player = self::rig(&clock, compat(), None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), end);
}

#[test]
fn movie_keeps_future_inputs_and_same_edge_order() {
    let config = |config: &mut Config| config.cartridge.controllers[0] = Controller::LightGun;
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, dma(config), None);
    let at = Time::a7800(44);
    send(
        &mut rig,
        Some(at),
        HostEventKind::AtariPause { pressed: true },
    );
    let system = "a7800".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    assert!(
        rig.driver
            .command(Command::Input(HostEvent {
                at: Some(at),
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1,
                },
            }))
            .is_err()
    );
    send(
        &mut rig,
        Some(at),
        HostEventKind::AtariPause { pressed: false },
    );
    send(
        &mut rig,
        Some(at),
        HostEventKind::Gun {
            port: 0,
            secondary: false,
            input: GunInput::default(),
        },
    );
    rig.run(2);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 2);
    assert!(
        movie.log.records().iter().all(|record| {
            matches!(record, Record::Input { event, .. } if event.at == Some(at))
        })
    );
    assert_eq!(replay(dma(config), &movie), (REPRODUCED, end));
}

#[test]
fn a_controller_swap_applies_live_and_replays() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, dma(|_| {}), None);
    rig.run(1);
    let system = "a7800".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    send(
        &mut rig,
        None,
        HostEventKind::Option {
            key: A7800_PORT_KEYS[0].into(),
            value: "driving".into(),
        },
    );
    assert_eq!(rig.driver.session.port_one_device(), Some(769));
    let cut = rig.driver.session.cut();
    send(
        &mut rig,
        Some(Time {
            edge: cut.edge + 2,
            ..cut
        }),
        HostEventKind::AtariDriving {
            port: 0,
            steps: 1,
            fire: true,
        },
    );
    rig.run(2);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 2);

    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut player = self::rig(&clock, dma(|_| {}), None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), end);
    assert_eq!(player.driver.session.port_one_device(), Some(769));
}

#[test]
fn tier_b_movies_replay_the_same_queued_input_edges() {
    let cases = [
        (
            [Controller::Snes2Atari, Controller::Trackball],
            [
                HostEventKind::Pad {
                    port: 0,
                    buttons: 0x0a53,
                },
                HostEventKind::Trackball {
                    port: 1,
                    input: TrackballInput {
                        delta: [1, -2],
                        buttons: 1,
                    },
                },
            ],
        ),
        (
            [Controller::Driving, Controller::Keypad],
            [
                HostEventKind::AtariDriving {
                    port: 0,
                    steps: -3,
                    fire: true,
                },
                HostEventKind::AtariKeypad {
                    port: 1,
                    rows: [1, 2, 4, 7],
                },
            ],
        ),
        (
            [Controller::StMouse, Controller::AmigaMouse],
            [
                HostEventKind::Mouse {
                    port: 0,
                    dx: 38_001,
                    dy: i32::MIN,
                    buttons: 1,
                },
                HostEventKind::Mouse {
                    port: 1,
                    dx: -1,
                    dy: 1,
                    buttons: 0,
                },
            ],
        ),
    ];
    for (controllers, events) in cases {
        let config = |config: &mut Config| config.cartridge.controllers = controllers;
        let clock = VirtualClock::default();
        let mut rig = rig(&clock, dma(config), None);
        rig.record();
        for event in &events {
            send(&mut rig, Some(Time::a7800(100)), event.clone());
        }
        rig.run(2);
        let end = rig.driver.session.state_hash().unwrap();
        let movie = rig.stop();
        let recorded: Vec<_> = movie
            .log
            .records()
            .iter()
            .filter_map(|record| match record {
                Record::Input { event, .. } => Some(&event.kind),
                _ => None,
            })
            .collect();
        assert_eq!(recorded, events.iter().collect::<Vec<_>>());
        assert_eq!(replay(dma(config), &movie), (REPRODUCED, end));
    }
}

#[test]
fn a_changed_cheat_set_is_recorded_and_replays() {
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
        address: 0x27ff,
        value: 7,
    }]);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, dma(|_| {}), None);
    rig.record();
    rig.run(1);
    rig.driver
        .command(Command::SetCheats(patches.clone()))
        .unwrap();
    rig.run(2);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    assert!(movie.log.records().iter().any(|record| {
        matches!(
            record,
            Record::Input {
                turn: 1,
                event: HostEvent {
                    kind: HostEventKind::Cheats { .. },
                    ..
                },
                ..
            }
        )
    }));
    assert_eq!(replay(dma(|_| {}), &movie), (REPRODUCED, end));
}
