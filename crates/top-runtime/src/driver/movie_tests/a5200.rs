// SPDX-License-Identifier: MPL-2.0
//! Movies of the Atari 5200: power-on recording and replay, mutants, timed
//! Trak-Ball reports at a turn boundary (ADR-0042 L3), and manifest refusals.
use top_core::{
    a5200::{Config, Device, FirmwareRole, Model, OPEN_BIOS},
    cartridge::a5200::resolve,
};
use top_host_api::{
    DeviceInput, DevicePath, KeySet, TrackballInput,
    a5200::{ControllerInput, Key, digital_axis},
};
use top_session::{A5200Seed, A5200Session};

use super::*;
use crate::launch::a5200::{A5200Media, FIRMWARE_ROLE, JACKS, MODEL, from_movie};

const PROGRAM: &[u8] = &[
    0x78, 0xa9, 0x28, 0x8d, 0x1a, 0xc0, 0xe6, 0x80, 0x4c, 0x06, 0xb0,
];

pub(super) fn cartridge() -> [u8; 4096] {
    let mut image = [0; 4096];
    image[..PROGRAM.len()].copy_from_slice(PROGRAM);
    image
}

fn test_bios() -> [u8; 2048] {
    let mut bios = [0; 2048];
    bios[0x7fa..].copy_from_slice(&[0, 0xb0, 0, 0xb0, 0, 0xb0]);
    bios
}

pub(super) fn console(
    image: &[u8],
    config: Config,
    role: FirmwareRole,
    firmware: Option<&[u8]>,
    seed: A5200Seed,
) -> A5200Session {
    let resolved = resolve(image, None).unwrap();
    A5200Session::boot(&resolved, config, role, firmware, seed, NonZeroU64::MIN).unwrap()
}

fn send(rig: &mut Rig<'_>, event: HostEvent) {
    rig.driver.command(Command::Input(event)).unwrap();
}

fn pad_event(at: Option<Time>, port: u8, keys: u16, lower_fire: bool) -> HostEvent {
    HostEvent {
        at,
        kind: HostEventKind::Atari5200(ControllerInput {
            port,
            axes: [128; 2],
            keys,
            lower_fire,
            upper_fire: false,
        }),
    }
}

fn session_point(rig: &mut Rig<'_>) -> (Time, u64) {
    let session = &mut rig.driver.session;
    (session.cut(), session.state_hash().unwrap())
}

fn replay(movie: &BenchMovie, media: A5200Media<'_>) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie, media).unwrap(), None);
    player.play(&movie).unwrap();
    (player.paused_by(), session_point(&mut player))
}

#[test]
fn a_recording_from_power_on_replays_and_rejects_mutants() {
    let image = cartridge();
    let media = A5200Media {
        cartridge: &image,
        firmware: None,
    };
    let clock = VirtualClock::default();
    let mut rig = rig(
        &clock,
        console(
            &image,
            Config::default(),
            FirmwareRole::Open,
            None,
            A5200Seed::Default,
        ),
        None,
    );
    rig.record();
    rig.run(2);
    send(
        &mut rig,
        HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        },
    );
    rig.run(2);
    send(&mut rig, pad_event(None, 0, 1, false));
    send(&mut rig, pad_event(None, 0, 2, true));
    rig.run(2);
    let end = session_point(&mut rig);
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (6, 3));
    assert_eq!(replay(&movie, media), (REPRODUCED, end));

    let with = |order: &[usize]| {
        let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
        let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
        for turn in 0..movie.end {
            for &index in order {
                let record = &movie.log.records()[index];
                if let Record::Input { seat, event, .. } = record
                    && record.turn() == turn
                {
                    recorder.input(*seat, Time::md(0), event.clone());
                }
            }
            recorder.end_turn();
        }
        let last = movie.anchors.last().unwrap().seats.clone();
        recorder.finish(Some(last)).unwrap()
    };
    assert_eq!(replay(&with(&[0, 1, 2]), media), (REPRODUCED, end));
    for order in [&[0, 1][..], &[0, 2, 1][..]] {
        assert!(matches!(
            replay(&with(order), media).0,
            MovieEvent::Diverged(_)
        ));
    }
}

#[test]
fn trackball_movie_records_buttons_and_zero_motion_with_equal_tick_order() {
    let image = cartridge();
    let bios = test_bios();
    let mut config = Config::default();
    config.jacks[0] = Device::Trackball;
    let seed = A5200Seed::Host(17);
    let clock = VirtualClock::default();
    let mut rig = rig(
        &clock,
        console(&image, config, FirmwareRole::Testboot, Some(&bios), seed),
        None,
    );
    rig.record();
    // All timed events are admitted at the turn boundary (ADR-0042 L3).
    send(&mut rig, pad_event(Some(Time::md(120)), 0, 1, false));
    send(
        &mut rig,
        HostEvent {
            at: Some(Time::md(120)),
            kind: HostEventKind::Trackball {
                port: 0,
                input: TrackballInput {
                    delta: [18, -9],
                    buttons: 3,
                },
            },
        },
    );
    send(
        &mut rig,
        HostEvent {
            at: Some(Time::md(10_060)),
            kind: HostEventKind::Trackball {
                port: 0,
                input: TrackballInput::default(),
            },
        },
    );
    rig.run(2);
    let end = session_point(&mut rig);
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (2, 3));
    let media = A5200Media {
        cartridge: &image,
        firmware: Some(&bios),
    };
    assert_eq!(replay(&movie, media), (REPRODUCED, end));
}

#[test]
fn jacks_model_and_firmware_mismatch_refuse_replay() {
    let image = cartridge();
    let config = Config {
        jacks: [
            Device::Masterplay,
            Device::Wico,
            Device::Trackball,
            Device::Disconnected,
        ],
        ..Config::default()
    };
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        console(&image, config, FirmwareRole::Open, None, A5200Seed::Default),
        None,
    );
    recorder.record();
    recorder.run(1);
    let movie = recorder.stop();

    let cases = [
        (
            Config::default(),
            FirmwareRole::Open,
            None,
            Mismatch::Boot(JACKS.into()),
        ),
        (
            Config {
                model: Model::UniversalTwoPort,
                ..config
            },
            FirmwareRole::Open,
            None,
            Mismatch::Boot(MODEL.into()),
        ),
        (
            config,
            FirmwareRole::Testboot,
            Some(OPEN_BIOS.as_slice()),
            Mismatch::Boot(FIRMWARE_ROLE.into()),
        ),
    ];
    for (other_config, role, firmware, mismatch) in cases {
        let mut other = rig(
            &clock,
            console(&image, other_config, role, firmware, A5200Seed::Default),
            None,
        );
        let before = session_point(&mut other);
        let result = other.play(&movie);
        assert_eq!(refusal(result), MovieRefusal::Mismatch(mismatch));
        assert_eq!(session_point(&mut other), before);
    }
}

/// What a player does in one field on the first jack.
#[derive(Clone, Copy, Default)]
struct Move {
    /// The place of the stick from its rest, or the motion of the ball.
    axes: [i16; 2],
    lower: bool,
    upper: bool,
    key: Option<Key>,
}

/// The moves, and still fields at the end.
fn moves() -> Vec<Move> {
    let still = Move::default();
    let mut moves = vec![
        Move {
            axes: [40, -9],
            ..still
        },
        Move {
            axes: [40, -9],
            lower: true,
            ..still
        },
        Move {
            axes: [-70, 0],
            lower: true,
            upper: true,
            key: Some(Key::Star),
        },
        Move {
            key: Some(Key::Start),
            ..still
        },
        Move {
            axes: [0, 75],
            upper: true,
            ..still
        },
    ];
    moves.extend([still; 3]);
    moves
}

/// The events from before the declared controls: a report with every level, and
/// the ball beside it.
fn older(unit: Device, at: Move) -> Vec<HostEventKind> {
    let ball = unit == Device::Trackball;
    let [x, y] = at.axes.map(|axis| match unit {
        Device::Masterplay => digital_axis(axis < 0, axis > 0),
        _ => u8::try_from(128 + axis).unwrap(),
    });
    let mut events = vec![HostEventKind::Atari5200(ControllerInput {
        port: 0,
        axes: if ball { [128; 2] } else { [x, y] },
        keys: at.key.map_or(0, Key::mask),
        lower_fire: at.lower,
        upper_fire: at.upper,
    })];
    if ball {
        events.push(HostEventKind::Trackball {
            port: 0,
            input: TrackballInput {
                delta: at.axes,
                buttons: u8::from(at.lower) | u8::from(at.upper) << 1,
            },
        });
    }
    events
}

fn declared(unit: Device, at: Move) -> Vec<HostEventKind> {
    let path = DevicePath::port(0);
    let rest = if unit == Device::Trackball { 0 } else { 128 };
    let mut input = DeviceInput {
        actions: u32::from(at.lower) | u32::from(at.upper) << 8,
        ..DeviceInput::default()
    };
    if unit == Device::Masterplay {
        // Its directions are contacts: up, down, left and right.
        let [x, y] = at.axes;
        for (bit, pushed) in (4..).zip([y < 0, y > 0, x < 0, x > 0]) {
            input.actions |= u32::from(pushed) << bit;
        }
        return events_of(path, input, at.key);
    }
    for (axis, moved) in input.axes.iter_mut().zip(at.axes) {
        *axis = i32::from(moved) + rest;
    }
    events_of(path, input, at.key)
}

fn events_of(path: DevicePath, input: DeviceInput, key: Option<Key>) -> Vec<HostEventKind> {
    let down = key.map_or(KeySet::EMPTY, |key| KeySet::EMPTY.with(key as u8));
    vec![
        HostEventKind::Device { path, input },
        HostEventKind::Keys { path, down },
    ]
}

/// ADR-0065 §13, step 10: a recording of the older events and one of the
/// declared controls, with the same moves, reach the same state.
#[test]
fn older_and_declared_recordings_of_the_same_moves_reach_the_same_state() {
    let image = cartridge();
    let bios = test_bios();
    let media = A5200Media {
        cartridge: &image,
        firmware: Some(&bios),
    };
    for unit in [
        Device::Cx52,
        Device::Wico,
        Device::Masterplay,
        Device::Trackball,
    ] {
        let ends = [older, declared].map(|events| {
            let mut config = Config::default();
            config.jacks[0] = unit;
            let clock = VirtualClock::default();
            let (role, seed) = (FirmwareRole::Testboot, A5200Seed::Host(17));
            let machine = console(&image, config, role, Some(&bios), seed);
            let mut rig = rig(&clock, machine, None);
            rig.record();
            for at in moves() {
                for kind in events(unit, at) {
                    send(&mut rig, HostEvent { at: None, kind });
                }
                rig.run(1);
            }
            let end = session_point(&mut rig);
            let movie = rig.stop();
            assert_eq!(replay(&movie, media), (REPRODUCED, end), "{unit:?}");
            end
        });
        assert_eq!(ends[0], ends[1], "{unit:?}");
    }
}

/// The session keeps no count of what its debugger wrote.
#[test]
fn a_write_of_the_debugger_ends_the_comparison() {
    let image = cartridge();
    let open = || {
        console(
            &image,
            Config::default(),
            FirmwareRole::Open,
            None,
            A5200Seed::Default,
        )
    };
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, open(), None);
    rig.record();
    rig.run(4);
    let movie = rig.stop();

    let mut player = self::rig(&clock, open(), None);
    player.play(&movie).unwrap();
    player.run(2);
    probe(&mut player, |probe| {
        probe.edit_memory(top_host_api::AddressSpace(0), 0x1000, &[0x5a])
    })
    .unwrap()
    .unwrap();
    assert!(player.driver.movie.status().unwrap().unchecked);
    assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
}
