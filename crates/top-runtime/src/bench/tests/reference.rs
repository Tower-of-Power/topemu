// SPDX-License-Identifier: MPL-2.0
//! Live bench + process integration without a window or external media.

use std::{collections::BTreeMap, path::Path};

use top_gfx::FramePacket;
use top_host_api::{EnhancementClass, IntegrityClaim, refused_class};

use super::*;
use crate::bench::mame::{Binding, Evidence, Fault, FrameTransform, Launch, Speaker};

const CLAIMS: [IntegrityClaim; 3] = [
    IntegrityClaim::Hardcore,
    IntegrityClaim::Ranked,
    IntegrityClaim::Verify,
];

fn config(mode: &str) -> (Launch, Evidence) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../top-mame-seat/tests");
    let mono = Speaker {
        tag: ":mono".into(),
        channel: 0,
    };
    let launch = Launch {
        executable: dir.join("peer.py"),
        rom_path: dir,
        system: mode.into(),
        media_digest: [1; 32],
        options_digest: [2; 32],
        law_digest: [3; 16],
        bindings: vec![
            Binding {
                port: 0,
                button: 2,
                tag: ":SYSTEM".into(),
                mask: 1,
                token: "COIN1".into(),
            },
            Binding {
                port: 1,
                button: 8,
                tag: ":P2".into(),
                mask: 128,
                token: "P2_BUTTON1".into(),
            },
        ],
        speakers: [mono.clone(), mono],
        timeout: Duration::from_secs(3),
        media: BTreeMap::new(),
        slots: BTreeMap::new(),
        transform: FrameTransform::Raw,
    };
    // Two tracked text fixtures stand in for resolved media and firmware.
    let evidence =
        Evidence::measure(&launch, &["peer.py".into()], &["machine.lua".into()]).unwrap();
    (launch, evidence)
}

fn native(options: BenchOptions) -> Rig {
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(clock.clone(), options).unwrap();
    let player = Player::place(&bench, &clock, 60, false, NO_COST, |_| Duration::ZERO).unwrap();
    Rig {
        players: vec![player],
        bench,
    }
}

fn place(bench: &BenchRuntime, mode: &str) -> io::Result<(Runtime, FrameReceiver)> {
    let (launch, profile) = config(mode);
    bench.place_mame(launch, profile, None)
}

fn assert_ineligible(runtime: &Runtime) {
    let inspected = runtime.inspect(|_, facts| facts).unwrap().recv().unwrap();
    assert!(inspected.execution.is_none());
    for claim in CLAIMS {
        assert_eq!(
            refused_class(claim, &inspected.entries),
            Some(EnhancementClass::MachineAltering)
        );
    }
    assert!(runtime.status().digests.is_none());
    assert!(!runtime.status().slot_ready);
}

#[test]
fn admission_precedes_spawn_and_checks_every_constituent() {
    let empty = BenchRuntime::start(VirtualClock::default(), BenchOptions::default()).unwrap();
    assert!(place(&empty, "slow").is_err());
    for options in [
        BenchOptions {
            early_starts: true,
            ..BenchOptions::default()
        },
        BenchOptions {
            record: true,
            ..BenchOptions::default()
        },
    ] {
        let rig = native(options);
        assert!(place(&rig.bench, "slow").is_err());
        assert!(rig.bench.state().mame.is_none());
    }
    let rig = native(BenchOptions::default());
    let (launch, profile) = config("slow");
    let mut bad_root = launch.clone();
    bad_root.rom_path.clone_from(&launch.executable);
    let error = Evidence::measure(&bad_root, &["".into()], &[]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    for claim in CLAIMS {
        let mut bad = launch.clone();
        bad.executable.clear();
        let Err(err) = rig.bench.place_mame(bad, profile.clone(), Some(claim)) else {
            panic!("reference admitted with {claim:?}");
        };
        assert!(err.to_string().contains("ClaimRefused"));
    }
    let mut changed = launch.clone();
    changed.bindings[0].button = 4;
    assert!(
        rig.bench
            .place_mame(changed, profile.clone(), None)
            .is_err()
    );
    let mut changed = launch.clone();
    changed.slots.insert("joy1".into(), "joy".into());
    assert!(
        rig.bench
            .place_mame(changed, profile.clone(), None)
            .is_err()
    );
    for i in 0..7 {
        let mut bad = profile.clone();
        match i {
            0 => bad.identity.options[0] ^= 1,
            1 => bad.media.values_mut().next().unwrap()[0] ^= 1,
            2 => bad.firmware.values_mut().next().unwrap()[0] ^= 1,
            3 => bad.executable[0] ^= 1,
            4 => bad.plugin[0] ^= 1,
            5 => bad.storage[0] ^= 1,
            _ => bad.identity.law[0] ^= 1,
        }
        assert!(rig.bench.place_mame(launch.clone(), bad, None).is_err());
    }
    assert!(place(&rig.bench, "old").is_err());
    assert_eq!(rig.bench.state().seats.len(), 1);
    assert!(rig.bench.state().mame.is_none());
    rig.bench
        .power_on(vec![], InputRouter::new(vec![]))
        .unwrap();
    assert!(rig.bench.state().identity.is_some());
    assert!(place(&rig.bench, "slow").is_err());
}

#[test]
fn observation_only_survives_detach_and_never_appears_in_a_native_log() {
    let rig = native(BenchOptions::default());
    let (reference, _frames) = place(&rig.bench, "slow").unwrap();
    assert!(place(&rig.bench, "slow").is_err());
    let rejoin = Rejoin {
        seats: vec![LEFT],
        resume: false,
    };
    assert!(
        rig.bench
            .power_on_rejoining(vec![], both(), rejoin)
            .is_err()
    );
    rig.bench.power_on(vec![], both()).unwrap();
    let state = rig.bench.state();
    let facts = state.mame.unwrap();
    assert_eq!(facts.seat, RIGHT);
    assert_eq!(facts.native[0].cut, Time::md(0));
    assert_eq!(facts.native[0].identity.system, "pattern-60");
    assert_eq!(facts.evidence.identity.law, [3; 16]);
    assert_eq!(facts.preroll.frame, 42);
    assert_eq!(facts.build, "synthetic");
    assert_eq!(facts.rate.numerator, 50);
    assert_eq!(reference.status().cut.edge, 0);
    assert!(state.identity.is_none() && state.rewind.is_none());
    for claim in CLAIMS {
        assert_eq!(facts.claim(claim), Err(Fault::ClaimRefused));
    }
    assert_ineligible(&reference);
    assert_ineligible(&rig.players[0].runtime);
    for command in [
        BenchCommand::Save,
        BenchCommand::Load(vec![]),
        BenchCommand::TakeLog,
        BenchCommand::SetEarlyStarts(true),
        BenchCommand::RewindHold(true),
        BenchCommand::StepBack,
        BenchCommand::SetRewind {
            seconds: 1,
            bytes: 10_000,
        },
    ] {
        assert!(matches!(
            rig.command(command),
            Err(BenchCommandError::ObservationOnly)
        ));
    }
    assert!(
        rig.players[0]
            .command(Command::SetIntegrityMode(true))
            .is_err()
    );
    assert!(
        rig.players[0]
            .command(Command::Save {
                label: String::new()
            })
            .is_err()
    );
    assert!(
        rig.command(BenchCommand::Reset {
            seat: RIGHT,
            kind: ResetKind::PowerOn
        })
        .is_err()
    );
    reference.shutdown().unwrap();
    rig.run(BenchCommand::Step);
    assert!(!rig.bench.state().seats[1].present);
    assert_eq!(rig.bench.state().mame.as_ref(), Some(&facts));
    assert_ineligible(&rig.players[0].runtime);
    assert!(matches!(
        rig.command(BenchCommand::TakeLog),
        Err(BenchCommandError::ObservationOnly)
    ));
}

fn pixels(frames: &mut FrameReceiver) -> Vec<u8> {
    let Some(FramePacket::Software(frame)) = frames.take() else {
        panic!("no completed reference picture")
    };
    frame.as_frame().pixels.to_vec()
}

fn assert_input_refused(reference: &Runtime, command: Command) {
    reference.send(5, command).unwrap();
    loop {
        if let Event::Command { tag: 5, result } = reference.events().recv().unwrap() {
            assert!(matches!(result, Err(CommandError::Input(_))));
            break;
        }
    }
}

#[test]
fn direct_events_must_be_untimed_and_mapped() {
    let rig = native(BenchOptions::default());
    let (reference, _frames) = place(&rig.bench, "slow").unwrap();
    rig.bench.power_on(vec![], both()).unwrap();
    assert_input_refused(
        &reference,
        Command::SetSeatBindings {
            seats: 2,
            bindings: Vec::new(),
        },
    );
    let now = Some(reference.status().cut);
    for (at, kind) in [
        (
            now,
            HostEventKind::Pad {
                port: 0,
                buttons: 4,
            },
        ),
        (now, HostEventKind::Reset(ResetKind::Soft)),
        (
            None,
            HostEventKind::Pad {
                port: 0,
                buttons: 5,
            },
        ),
        (
            None,
            HostEventKind::Pad {
                port: 2,
                buttons: 0,
            },
        ),
    ] {
        assert_input_refused(&reference, Command::Input(HostEvent { at, kind }));
    }
    assert_eq!(rig.bench.state().turns, 0);
    rig.run(BenchCommand::Reset {
        seat: RIGHT,
        kind: ResetKind::Soft,
    });
    rig.run(BenchCommand::Advance(RIGHT));
    assert_eq!(reference.status().cut.edge, 1);
}

#[test]
fn mirrored_pad_release_and_soft_reset_on_the_real_grid() {
    let mut input = ScriptedInput::default();
    input.push(
        1,
        ControlChange {
            control: Control::Gamepad(0, Button::Select),
            pressed: true,
        },
    );
    let rig = native(BenchOptions {
        input: Some(Box::new(input)),
        ..BenchOptions::default()
    });
    let (reference, mut frames) = place(&rig.bench, "fast").unwrap();
    rig.bench.power_on(vec![], both()).unwrap();
    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.players[0].port_one(), [(0, 4)]);
    assert_eq!(pixels(&mut frames)[0], 4);
    rig.run(BenchCommand::Hold(RIGHT));
    rig.run(BenchCommand::Route {
        player: 0,
        route: Route::Seat {
            seat: LEFT,
            port: 0,
        },
    });
    rig.run(BenchCommand::Release(RIGHT));
    rig.run(BenchCommand::Reset {
        seat: RIGHT,
        kind: ResetKind::Soft,
    });
    rig.run(BenchCommand::Advance(RIGHT));
    assert_eq!(&pixels(&mut frames)[..4], &[0, 0, 1, 0]);
    assert_eq!(reference.status().cut.edge, 2);
    assert_eq!(rig.players[0].fields(), 1);
    assert_eq!(rig.bench.state().turns, 3);
    for _ in 0..8 {
        rig.run(BenchCommand::Step);
    }
    assert!(reference.status().cut.edge > rig.players[0].fields());
    assert!(
        reference
            .events()
            .try_iter()
            .all(|e| !matches!(e, Event::InputFailed(_)))
    );
}

#[test]
fn fault_pauses_the_bench_even_if_no_one_reads_the_reference_mailbox() {
    for mode in ["crash", "drift", "hang"] {
        let rig = native(BenchOptions::default());
        let (reference, mut frames) = place(&rig.bench, mode).unwrap();
        rig.bench.power_on(vec![], both()).unwrap();
        rig.run(BenchCommand::Step);
        rig.bench.send(9, BenchCommand::Step).unwrap();
        let notice = rig
            .bench
            .notices()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert!(matches!(
            notice,
            BenchNotice::Fault {
                seat: RIGHT,
                fault: SeatFault::Reported(_)
            }
        ));
        assert!(matches!(
            rig.bench.notices().recv().unwrap(),
            BenchNotice::Command {
                tag: 9,
                result: Err(BenchCommandError::Faulted(RIGHT))
            }
        ));
        let state = rig.bench.state();
        assert!(state.paused);
        assert_eq!(state.status, BenchStatus::Faulted(RIGHT));
        assert_eq!(reference.status().cut.edge, 0);
        assert!(frames.take().is_none());
        assert!(matches!(
            rig.command(BenchCommand::Resume),
            Err(BenchCommandError::Faulted(RIGHT))
        ));
        assert!(
            rig.command(BenchCommand::Reset {
                seat: RIGHT,
                kind: ResetKind::Soft
            })
            .is_err()
        );
        reference.shutdown().unwrap();
        rig.run(BenchCommand::Step);
        assert_eq!(rig.players[0].fields(), 2);
        assert_ineligible(&rig.players[0].runtime);
    }
}
