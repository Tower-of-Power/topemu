// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::coleco::{BoardProfile, Model};
use top_host_api::{ControlError, DeviceInput, DevicePath, controls::DeviceControls, keys::KeySet};

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// Sets backdrop colour 4, then copies the controller ports to RAM for ever:
/// `$7000` and `$7001` the joystick halves, `$7002` the first keypad half.
fn firmware() -> Firmware {
    let code = [
        0xf3, // $00: DI
        0x3e, 0x04, 0xd3, 0xbf, 0x3e, 0x87, 0xd3, 0xbf, // $01: register 7 = 4
        0xd3, 0xc0, // $09: OUT ($C0),A
        0xdb, 0xfc, 0x32, 0x00, 0x70, // $0B: connector one
        0xdb, 0xff, 0x32, 0x01, 0x70, // $10: connector two
        0xd3, 0x80, // $15: OUT ($80),A
        0xdb, 0xfc, 0x32, 0x02, 0x70, // $17: keypad half
        0x18, 0xeb, // $1C: JR $09
    ];
    let mut rom = vec![0; 0x2000];
    rom[..code.len()].copy_from_slice(&code);
    rom.into()
}

fn session(video: VideoStandard) -> ColecoSession {
    ColecoSession::boot(
        ColecoBoot {
            config: Config {
                profile: BoardProfile::new(Model::ColecoVision, video),
                ..Config::default()
            },
            firmware: Some(firmware()),
            cartridge: Cartridge::Empty,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Frames(u64, usize);

impl top_host_api::AudioSink for Frames {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one field and return its picture size, its pixels and its sound.
fn run(session: &mut ColecoSession) -> ([u32; 2], Vec<u32>, Frames) {
    let mut frames = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut frames,
        effects: &mut NoEffects,
    };
    assert!(matches!(
        session.run_frame(RETAIN, &mut out),
        RunOutcome::FrameDone
    ));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    let pixels = frame
        .pixels
        .chunks(frame.pitch as usize)
        .take(frame.height as usize)
        .flat_map(|row| row.chunks_exact(4).take(frame.width as usize))
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()) & 0x00ff_ffff)
        .collect();
    let size = [frame.width, frame.height];
    (size, pixels, frames)
}

fn event(session: &mut ColecoSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

/// Sample a port's unit with these actions held and these encoder steps.
fn sample(actions: u32, steps: [i32; 2]) -> DeviceInput {
    let mut input = DeviceInput {
        actions,
        ..DeviceInput::default()
    };
    input.axes[..2].copy_from_slice(&steps);
    input
}

fn device(port: u32, input: DeviceInput) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(port),
        input,
    }
}

fn ports(session: &ColecoSession) -> [u8; 3] {
    [0, 1, 2].map(|at| session.system().machine().board().memory().read_ram(at))
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    for (video, frames) in [(VideoStandard::Ntsc, 801), (VideoStandard::Pal, 956)] {
        let mut session = session(video);
        run(&mut session);
        let (size, pixels, sound) = run(&mut session);
        let info = session.av_info();
        assert_eq!(size, [284, 192]);
        assert_eq!([info.width, info.height], size);
        assert_eq!(pixels.len(), 284 * 192);
        assert!(pixels.iter().all(|&pixel| pixel == 0x0054_55ed));
        assert!((frames..=frames + 1).contains(&sound.1), "{}", sound.1);
        assert_eq!(
            sound.0 + sound.1 as u64,
            session.system().coleco_audio_position()
        );
        assert!(session.digests().is_some());
        assert_eq!(session.cut().edge, 2 * video.field_ticks());
    }
}

#[test]
fn every_declaration_is_sound() {
    for unit in [&HAND, &SUPER_ACTION, &DRIVING, &ROLLER] {
        assert_eq!(unit.validate(), Ok(()), "{}", unit.key);
    }
}

#[test]
fn the_roller_controller_has_the_hand_controllers_controls_and_two_axes() {
    use top_host_api::controls::ControlKind;
    let slots = |unit: &DeviceControls| -> Vec<u8> {
        unit.controls
            .iter()
            .filter_map(|control| match control.kind {
                ControlKind::Relative { slot, .. } | ControlKind::Absolute { slot, .. } => {
                    Some(slot)
                }
                _ => None,
            })
            .collect()
    };
    let (hand, ball) = ROLLER.controls.split_at(HAND.controls.len());
    assert_eq!(hand, HAND.controls);
    assert_eq!(ball.len(), 2);
    assert!(slots(&HAND).is_empty());
    assert_eq!(slots(&ROLLER), [0, 1]);
}

#[test]
fn the_stick_and_the_keypad_share_one_unit() {
    let mut session = session(VideoStandard::Ntsc);
    run(&mut session);
    assert_eq!(ports(&session), [0x7f; 3]);
    // Up and the left button, then the right one, with key 5 held throughout.
    event(&mut session, device(0, sample((1 << 4) | 1, [0; 2]))).unwrap();
    let rows = [0, 0b010, 0, 0];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    run(&mut session);
    assert_eq!(ports(&session), [0x3e, 0x7f, 0x73]);
    event(&mut session, device(0, sample(1 << 8, [0; 2]))).unwrap();
    run(&mut session);
    assert_eq!(ports(&session), [0x7f, 0x7f, 0x33]);
}

#[test]
fn a_sample_the_unit_cannot_have_changes_nothing() {
    let mut session = session(VideoStandard::Ntsc);
    run(&mut session);
    let before = session.state_hash().unwrap();
    let nested = HostEventKind::Device {
        path: DevicePath {
            port: 0,
            sockets: [1, 0, 0],
        },
        input: DeviceInput::default(),
    };
    for (kind, error) in [
        // The Hand Controller has no purple button and no encoder.
        (device(0, sample(1 << 1, [0; 2])), EventError::Refused),
        (device(0, sample(0, [1, 0])), EventError::Refused),
        (device(2, DeviceInput::default()), EventError::Unsupported),
        (nested, EventError::Unsupported),
        // A declared unit has one door for each control.
        (
            HostEventKind::Pad {
                port: 0,
                buttons: 1,
            },
            EventError::Unsupported,
        ),
    ] {
        assert_eq!(event(&mut session, kind), Err(error));
    }
    session.set_device(1, COLECO_NONE).unwrap();
    assert_eq!(
        event(&mut session, device(1, DeviceInput::default())),
        Err(EventError::Unsupported)
    );
    session.set_device(1, COLECO_HAND).unwrap();
    session.set_device(1, COLECO_DRIVING).unwrap();
    let rows = [1, 0, 0, 0];
    assert_eq!(
        event(&mut session, HostEventKind::AtariKeypad { port: 1, rows }),
        Err(EventError::Unsupported)
    );
    session.set_device(1, COLECO_HAND).unwrap();
    // The refused events queued nothing: only the port changes remain.
    let mut other = self::session(VideoStandard::Ntsc);
    run(&mut other);
    assert_eq!(other.state_hash().unwrap(), before);
    for id in [COLECO_NONE, COLECO_HAND, COLECO_DRIVING, COLECO_HAND] {
        other.set_device(1, id).unwrap();
    }
    assert_eq!(session.state_hash().unwrap(), other.state_hash().unwrap());
}

#[test]
fn the_controls_follow_the_unit_and_the_machine_answers_its_levels() {
    let mut session = session(VideoStandard::Ntsc);
    let key = |session: &ColecoSession, port| {
        session
            .controls(DevicePath::port(port))
            .map(|unit: &DeviceControls| unit.key)
    };
    for (id, one, two) in [
        (COLECO_NONE, None, Some("coleco-hand")),
        (COLECO_HAND, Some("coleco-hand"), Some("coleco-hand")),
        (
            COLECO_SUPER_ACTION,
            Some("coleco-super-action"),
            Some("coleco-hand"),
        ),
        (COLECO_DRIVING, Some("coleco-driving"), Some("coleco-hand")),
        // The second hand controller sits in the Roller Controller.
        (COLECO_ROLLER, Some("coleco-roller"), Some("coleco-hand")),
    ] {
        session.set_device(0, id).unwrap();
        assert_eq!([key(&session, 0), key(&session, 1)], [one, two]);
        for port in [0, 1] {
            let path = DevicePath::port(port);
            let Some(unit) = session.controls(path) else {
                assert_eq!(session.device_state(path), None);
                continue;
            };
            // Every contact at once, then none.
            let all = unit.controls.iter().fold(0, |bits, control| {
                use top_host_api::controls::ControlKind;
                match control.kind {
                    ControlKind::Action { bit, .. } => bits | 1 << bit,
                    _ => bits,
                }
            });
            for actions in [all, 0] {
                event(&mut session, device(port, sample(actions, [0; 2]))).unwrap();
                // Before the field and after it.
                assert_eq!(session.device_state(path), Some(sample(actions, [0; 2])));
                run(&mut session);
                assert_eq!(session.device_state(path), Some(sample(actions, [0; 2])));
            }
        }
    }
    assert_eq!(key(&session, 2), None);
    assert_eq!(session.controls(DevicePath::CONSOLE), None);
}

#[test]
fn every_unit_can_be_chosen_while_the_console_runs() {
    let mut session = session(VideoStandard::Ntsc);
    let ids: Vec<u32> = session.devices(0).iter().map(|device| device.id).collect();
    assert_eq!(
        ids,
        [
            COLECO_NONE,
            COLECO_HAND,
            COLECO_SUPER_ACTION,
            COLECO_DRIVING,
            COLECO_ROLLER
        ]
    );
    for id in ids {
        session.set_device(1, id).unwrap();
        assert_eq!(session.device(1), Some(id));
        run(&mut session);
        assert_eq!(session.device(1), Some(id));
        let both = id == COLECO_ROLLER;
        assert_eq!(session.device(0), Some(if both { id } else { COLECO_HAND }));
    }
    assert_eq!(session.set_device(0, 9), Err(ControlError::Invalid));
    assert_eq!(
        session.set_device(2, COLECO_HAND),
        Err(ControlError::Invalid)
    );
}

#[test]
fn a_wheel_turns_by_the_steps_of_the_event() {
    let mut session = session(VideoStandard::Ntsc);
    session.set_device(0, COLECO_DRIVING).unwrap();
    // Encoder pins of one turn, and the pedal on the fire line.
    for (steps, fire, expected) in [
        (0, true, 0x3f),
        (1, false, 0x5f),
        (3, false, 0x7f),
        (-1, false, 0x6f),
        (-3, false, 0x7f),
        (i32::MAX, false, 0x7f),
        (i32::MIN, false, 0x7f),
    ] {
        let kind = device(0, sample(u32::from(fire), [steps, 0]));
        event(&mut session, kind).unwrap();
        run(&mut session);
        // One more field in case the last step fell after the last read.
        run(&mut session);
        // D7 is the one-shot, which can still run after a falling edge.
        assert_eq!(ports(&session)[0] & 0x7f, expected, "{steps} steps");
    }
}

#[test]
fn coleco_only_files_can_migrate_from_before_the_psg_gain_change() {
    use top_state::{Scratch, Stateful, Synced};

    let mut session = session(VideoStandard::Ntsc);
    let boot = session.boot.clone();
    let machine = Machine::new(boot.config, boot.firmware, boot.cartridge).unwrap();
    let mut identity = machine.identity();
    identity.behaviour_epoch = 2;
    identity.fingerprint = machine.prior_file_fingerprint(2).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::new(2).unwrap(), &identity).unwrap();
    old.set_cut(top_time::Time::md(0));
    let mut scratch = Scratch::new(old.sys.scalars());
    let bytes = old.sys.config().with_file_identity(|id| {
        let prior = file::Identity { release: 2, ..*id };
        let (bound, _) = file::buffer_requirements(&old, &prior, &mut scratch).unwrap();
        let mut bytes = MAGIC.to_vec();
        bytes.resize(MAGIC.len() + bound, 0);
        let len = file::encode(&old, &prior, &mut bytes[MAGIC.len()..], &mut scratch).unwrap();
        bytes.truncate(MAGIC.len() + len);
        bytes
    });

    let initial = session.state_hash().unwrap();
    run(&mut session);
    let advanced = session.state_hash().unwrap();
    assert_ne!(advanced, initial);
    for context in [StateContext::SameBinary, StateContext::SameInstance] {
        assert_eq!(
            session.load_state(context, StateSource::Bytes(&bytes)),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.state_hash().unwrap(), advanced);
    }
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(session.state_hash().unwrap(), initial);
    let current = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(file::image_epoch(&current[MAGIC.len()..]).unwrap(), 3);
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session(VideoStandard::Ntsc);
    for _ in 0..3 {
        run(&mut session);
    }
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, device(1, sample(1, [0; 2]))).unwrap();
    run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    event(&mut session, device(1, sample(1, [0; 2]))).unwrap();
    run(&mut session);
    assert_eq!(session.state_hash().unwrap(), changed);

    // A damaged file and one of another console leave the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    let mut other = self::session(VideoStandard::Pal);
    assert!(other.load_bytes(StateContext::File, &bytes).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn a_rewind_over_several_fields_repeats_the_direct_run() {
    // A stick that moves every field, beside a wheel that turns both ways.
    let step = |session: &mut ColecoSession, field: u32| {
        let steps = if field.is_multiple_of(3) { -40 } else { 25 };
        event(session, device(0, sample(1 << (4 + field % 4), [0; 2]))).unwrap();
        event(session, device(1, sample(field % 2, [steps, 0]))).unwrap();
        run(session);
        session.state_hash().unwrap()
    };
    let boot = || {
        let mut session = session(VideoStandard::Ntsc);
        session.set_device(1, COLECO_DRIVING).unwrap();
        session
    };
    let mut direct = boot();
    let expected: Vec<_> = (0..8).map(|field| step(&mut direct, field)).collect();

    let mut session = boot();
    let mut saved = Vec::new();
    for field in 0..8 {
        saved.push(session.save_bytes(StateContext::SameInstance).unwrap());
        assert_eq!(step(&mut session, field), expected[field as usize]);
    }
    // Back one field at a time, playing on to the end from each.
    for (from, state) in (0..8).zip(&saved).rev() {
        session
            .load_bytes(StateContext::SameInstance, state)
            .unwrap();
        for field in from..8 {
            assert_eq!(
                step(&mut session, field),
                expected[field as usize],
                "field {field} after a rewind to {from}"
            );
        }
    }
}

#[test]
fn a_loaded_state_brings_its_held_contacts() {
    let mut session = session(VideoStandard::Ntsc);
    let held = sample((1 << 4) | 1, [0; 2]);
    // Both keypads, of two kinds of unit, beside the held stick.
    session.set_device(0, COLECO_SUPER_ACTION).unwrap();
    event(&mut session, keys(0, KeySet::EMPTY.with(5))).unwrap();
    event(&mut session, keys(1, KeySet::EMPTY.with(11))).unwrap();
    event(&mut session, device(0, held)).unwrap();
    run(&mut session);
    // Queued on the other connector and not yet made.
    let queued = sample(1 << 8, [0; 2]);
    event(&mut session, device(1, queued)).unwrap();
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let mut other = self::session(VideoStandard::Ntsc);
    run(&mut other);
    other.load_bytes(StateContext::File, &bytes).unwrap();
    let path = DevicePath::port(0);
    assert_eq!(other.device_state(path), Some(held));
    assert_eq!(other.device_state(DevicePath::port(1)), Some(queued));
    assert_eq!(other.key_state(path), Some(KeySet::EMPTY.with(5)));
    assert_eq!(
        other.key_state(DevicePath::port(1)),
        Some(KeySet::EMPTY.with(11))
    );
    // A new sample keeps the key that the state holds.
    event(&mut other, device(0, DeviceInput::default())).unwrap();
    run(&mut other);
    assert_eq!(ports(&other), [0x7f, 0x7f, 0x73]);
}

fn keys(port: u32, down: KeySet) -> HostEventKind {
    HostEventKind::Keys {
        path: DevicePath::port(port),
        down,
    }
}

#[test]
fn both_keypad_events_reach_the_same_state_for_every_key_and_pair() {
    // By code: the row and column of the older event.
    let place = |code: u8| match code {
        0 => (3, 1),
        10 => (3, 0),
        11 => (3, 2),
        digit => (usize::from(digit - 1) / 3, (digit - 1) % 3),
    };
    let mut new = session(VideoStandard::Ntsc);
    let mut old = session(VideoStandard::Ntsc);
    let mut codes = Vec::new();
    for (first, second) in (0..12).flat_map(|a| (a..12).map(move |b| (a, b))) {
        let down = KeySet::EMPTY.with(first).with(second);
        let mut rows = [0; 4];
        for code in [first, second] {
            let (row, column) = place(code);
            rows[row] |= 1 << column;
        }
        event(&mut new, keys(0, down)).unwrap();
        event(&mut old, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
        assert_eq!(new.key_state(DevicePath::port(0)), Some(down));
        run(&mut new);
        run(&mut old);
        assert_eq!(new.state_hash().unwrap(), old.state_hash().unwrap());
        if first == second {
            codes.push(ports(&new)[2] & 0x0f);
        } else if (first, second) == (1, 2) {
            // The machine's answer to two keys: 1 and 2 read as 7.
            assert_eq!(ports(&new)[2], 0x75);
        }
    }
    // The code table of top-coleco, by key.
    assert_eq!(codes, [10, 13, 7, 12, 2, 3, 14, 5, 1, 11, 9, 6]);

    // The last event wins, whichever it is.
    let rows = [1, 0, 0, 0];
    event(&mut new, keys(0, KeySet::EMPTY.with(9))).unwrap();
    event(&mut new, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    assert_eq!(
        new.key_state(DevicePath::port(0)),
        Some(KeySet::EMPTY.with(1))
    );
    event(&mut new, keys(0, KeySet::EMPTY)).unwrap();
    assert_eq!(new.key_state(DevicePath::port(0)), Some(KeySet::EMPTY));
}

#[test]
fn the_keys_follow_the_unit_and_a_bad_set_changes_nothing() {
    for pad in [&HAND_KEYS, &SUPER_ACTION_KEYS, &ROLLER_KEYS] {
        assert_eq!(pad.validate(), Ok(()), "{}", pad.key);
    }
    let mut session = session(VideoStandard::Ntsc);
    let name = |session: &ColecoSession, port| {
        let path = DevicePath::port(port);
        session.keys(path).map(|pad| pad.key)
    };
    for (id, one) in [
        (COLECO_NONE, None),
        (COLECO_DRIVING, None),
        (COLECO_HAND, Some("coleco-hand")),
        (COLECO_SUPER_ACTION, Some("coleco-super-action")),
        (COLECO_ROLLER, Some("coleco-roller")),
    ] {
        session.set_device(0, id).unwrap();
        assert_eq!(name(&session, 0), one);
        assert_eq!(name(&session, 1), Some("coleco-hand"));
        let path = DevicePath::port(0);
        assert_eq!(session.key_state(path), one.map(|_| KeySet::EMPTY));
        let press = keys(0, KeySet::EMPTY.with(5));
        if one.is_some() {
            event(&mut session, press).unwrap();
            event(&mut session, keys(0, KeySet::EMPTY)).unwrap();
        } else {
            assert_eq!(event(&mut session, press), Err(EventError::Unsupported));
        }
        run(&mut session);
    }
    let before = session.state_hash().unwrap();
    let unknown = keys(0, KeySet::EMPTY.with(1).with(12));
    assert_eq!(event(&mut session, unknown), Err(EventError::Refused));
    assert_eq!(
        event(&mut session, keys(2, KeySet::EMPTY)),
        Err(EventError::Unsupported)
    );
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn the_ball_puts_one_axis_on_each_connector() {
    let mut session = session(VideoStandard::Ntsc);
    session.set_device(0, COLECO_ROLLER).unwrap();
    event(&mut session, device(0, sample(0, [1, 0]))).unwrap();
    run(&mut session);
    run(&mut session);
    let [one, two, _] = ports(&session);
    assert_eq!([one & 0x7f, two & 0x7f], [0x5f, 0x7f]);
    event(&mut session, device(0, sample(0, [0, 1]))).unwrap();
    run(&mut session);
    run(&mut session);
    let [one, two, _] = ports(&session);
    assert_eq!([one & 0x7f, two & 0x7f], [0x5f, 0x5f]);
    // The hand controller on connector 2 has no ball.
    assert_eq!(
        event(&mut session, device(1, sample(0, [1, 0]))),
        Err(EventError::Refused)
    );
}

#[test]
fn the_power_switch_keeps_the_units_plugged_in() {
    let mut session = session(VideoStandard::Ntsc);
    session.set_device(1, COLECO_SUPER_ACTION).unwrap();
    event(&mut session, device(1, sample(1, [0; 2]))).unwrap();
    run(&mut session);
    assert_eq!(ports(&session)[1], 0x3f);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut().edge, 0);
    assert_eq!(session.device(1), Some(COLECO_SUPER_ACTION));
    run(&mut session);
    assert_eq!(ports(&session)[1], 0x7f);
}

#[test]
fn the_reset_button_restarts_the_program_and_keeps_the_time() {
    let mut session = session(VideoStandard::Ntsc);
    for _ in 0..3 {
        run(&mut session);
    }
    let cut = session.cut();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.cut(), cut);
    let pc = |session: &ColecoSession| session.system.machine().cpu_registers().pc;
    run(&mut session);
    // Held for the whole field.
    assert_eq!(pc(&session), 0);
    run(&mut session);
    assert_ne!(pc(&session), 0);
    let late = HostEvent {
        at: Some(cut),
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    assert_eq!(session.push_event(late), Err(EventError::Past));
}

#[test]
fn a_console_without_firmware_is_refused() {
    let boot = ColecoBoot {
        config: Config::default(),
        firmware: None,
        cartridge: Cartridge::Empty,
    };
    assert!(ColecoSession::boot(boot, NonZeroU64::MIN).is_err());
}

#[test]
fn both_profiles_report_their_exact_field_rates_and_profile() {
    const fn gcd(mut a: u64, mut b: u64) -> u64 {
        while b != 0 {
            let rem = a % b;
            a = b;
            b = rem;
        }
        a
    }

    for (video, field_ticks, reduced_num, reduced_den) in [
        (
            VideoStandard::Ntsc,
            2_688_120_u64,
            3_579_545_u64,
            59_736_u64,
        ),
        (VideoStandard::Pal, 3_211_380_u64, 3_579_545_u64, 71_364_u64),
    ] {
        let mut session = session(video);
        assert_eq!(
            session.profile(),
            BoardProfile::new(Model::ColecoVision, video)
        );
        let info = session.av_info();
        assert_eq!((info.width, info.height), (284, 192));
        assert_eq!(info.fps.numerator, 161_079_525);
        assert_eq!(info.fps.denominator.get(), field_ticks);
        let divisor = gcd(info.fps.numerator, info.fps.denominator.get());
        assert_eq!(
            (
                info.fps.numerator / divisor,
                info.fps.denominator.get() / divisor
            ),
            (reduced_num, reduced_den)
        );
        run(&mut session);
        assert_eq!(session.cut().edge, field_ticks);
    }
}
