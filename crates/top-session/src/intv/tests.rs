// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::intv::{Contacts, LEFT, Model, RIGHT, VideoStandard};
use top_host_api::{
    ControlError, DeviceInput, DevicePath, IntegrityClaim, entry_list, keys::KeySet,
};

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// The handler sets border colour 5. The main program counts at `$0202` and
/// copies the controller ports to `$0200` (left) and `$0201`.
fn session() -> IntvSession {
    let handler: &[u16] = &[
        0x02b8, 0x0005, // $1004: MVII #5, R0
        0x0240, 0x002c, // MVO R0, $002C: border colour
        0x02b7, // PULR R7
    ];
    let main: &[u16] = &[
        0x02be, 0x0300, // $1020: MVII #$0300, R6
        0x0002, // EIS
        0x0281, 0x01ff, // loop: MVI $01FF, R1
        0x0241, 0x0200, // MVO R1, $0200
        0x0281, 0x01fe, // MVI $01FE, R1
        0x0241, 0x0201, // MVO R1, $0201
        0x000a, // INCR R2
        0x0242, 0x0202, // MVO R2, $0202
        0x0220, 0x000c, // B loop
    ];
    let mut executive = vec![0; 4096];
    // $1000: B $1020.
    for (at, code) in [(0, [0x0200, 0x001e].as_slice()), (4, handler), (0x20, main)] {
        executive[at..at + code.len()].copy_from_slice(code);
    }
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::MasterComponent,
                video: VideoStandard::Ntsc,
                voice: false,
                ecs: false,
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: Units::default(),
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
fn run(session: &mut IntvSession) -> ([u32; 2], Vec<u32>, Frames) {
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
    ([frame.width, frame.height], pixels, frames)
}

fn event(session: &mut IntvSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

/// The ports as the program saw them, closed lines set.
fn seen(session: &IntvSession) -> [u16; 2] {
    let ram = session.system().machine().board().ram();
    [0, 1].map(|at| ram.read_system(at) ^ 0xff)
}

fn count(session: &IntvSession) -> u16 {
    session.system().machine().board().ram().read_system(2)
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    let mut session = session();
    let (.., short) = run(&mut session);
    assert!(session.digests().is_none());
    assert!((73..=74).contains(&short.1), "{}", short.1);
    let (size, pixels, sound) = run(&mut session);
    let info = session.av_info();
    assert_eq!(size, [189, 240]);
    assert_eq!([info.width, info.height], size);
    assert_eq!(pixels.len(), 189 * 240);
    // Colour 5 of the table.
    assert!(pixels.iter().all(|pixel| *pixel == 0x0000_a756));
    assert!((801..=802).contains(&sound.1), "{}", sound.1);
    assert_eq!(sound.0, short.1 as u64);
    assert_eq!(
        sound.0 + sound.1 as u64,
        session.system().intv_audio_position()
    );
    assert!(session.digests().is_some());
}

/// Command 0 runs the FIFO, command 1 runs the same phrase in the resident
/// ROM. SP0256 op 7 repeats 15 times, A = $39 << 2, pitch = 4, then RTS.
/// The CP1610 packs those 30 bits in three decles, the ROM in bytes.
pub(super) fn speech_session(voice: bool, command: u16) -> IntvSession {
    let program = [
        0x02b8, 0x017f, 0x0240, 0x0081, // MVII #$17F, R0 / MVO R0, $81
        0x02b8, 0x004e, 0x0240, 0x0081, // MVII #$04E, R0 / MVO R0, $81
        0x02b8, 0x0000, 0x0240, 0x0081, // MVII #0, R0 / MVO R0, $81
        0x02b8, command, 0x0240, 0x0080, // load the phrase address
        0x0281, 0x0080, // MVI $80, R1 just before the first sample
        0x0282, 0x0080, // MVI $80, R2 after the sample
        0x0283, 0x0081, // MVI $81, R3
        0x02b8, 0x003f, 0x0240, 0x01f8, // hold the AY gates open
        0x02b8, 0x000f, 0x0240, 0x01fb, // channel A at full level
        0x0220, 0x0001, // B to itself
    ];
    let mut executive = vec![0; 4096];
    executive[..program.len()].copy_from_slice(&program);
    let mut speech = vec![0; 2048];
    speech[..6].copy_from_slice(&[0xe1, 0, 0x7f, 0x39, 1, 0]);
    // Command 3 calls $100A for one silence period, then returns at $1008.
    speech[6..12].copy_from_slice(&[0xd0, 0x50, 0, 0, 0xf1, 0]);
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::Sears,
                voice,
                ..BoardProfile::default()
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: Units {
                speech_rom: voice.then(|| speech.into_boxed_slice()),
                cartridge: None,
            },
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn speech_probe_tracks_the_live_return_address_and_restores_it() {
    let mut session = speech_session(true, 3);
    run(&mut session);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let call = session.intv_ext().unwrap().intv_speech().unwrap();
    assert_eq!((call.address, call.rom_bit), (0x100b, Some(0)));
    assert_eq!(call.return_address, Some(0x1008));
    assert!(!call.standby);

    run(&mut session);
    let done = session.intv_ext().unwrap().intv_speech().unwrap();
    assert_eq!(done.address, 0x1009);
    assert_eq!(done.return_address, None);
    assert!(done.standby);

    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(session.intv_ext().unwrap().intv_speech().unwrap(), call);
}

#[test]
fn cp1610_fifo_and_resident_phrases_mix_at_the_speech_crystal_edge() {
    let mut fifo = speech_session(true, 0);
    let mut resident = speech_session(true, 1);
    let mut bare = speech_session(false, 0);
    for session in [&mut fifo, &mut resident, &mut bare] {
        run(session);
    }
    let ports = |session: &IntvSession| {
        let r = session.system().machine().cpu().registers().r;
        [r[1], r[2], r[3]]
    };
    assert_eq!(ports(&fifo), [0x8000, 0, 0]);
    assert_eq!(ports(&bare), [0xffff; 3]);
    assert_eq!(fifo.value(INTV_MODEL_KEY), Some("sears"));
    assert_eq!(fifo.value(INTV_VOICE_KEY), Some("on"));
    assert_eq!(bare.value(INTV_VOICE_KEY), Some("off"));
    let pcm = &fifo.capture.pcm.frames;
    assert_eq!(pcm, &resident.capture.pcm.frames);
    // The first impulse drives (512 >> 4) * 64 from tick 16,108.
    // PCM interval 5 covers [13,423, 16,779), so only 671 ticks contribute.
    let sample =
        |area: i64, ticks: i64| [i16::try_from(area * 32_767 / (ticks * 48_000)).unwrap(); 2];
    assert_eq!(pcm[5], sample(2048 * 671, 3356));
    assert_eq!(pcm[6], sample(2048, 1));
    assert_eq!(bare.capture.pcm.frames[6], [0; 2]);
    // The next impulse coincides with the steady output of channel A.
    assert_eq!(bare.capture.pcm.frames[26], sample(32_767 / 3, 1));
    assert_eq!(pcm[26], sample(32_767 / 3 + 2048, 1));
}

#[test]
fn intellivoice_restores_a_sounding_phrase_and_survives_power_cycle() {
    let mut fitted = speech_session(true, 0);
    run(&mut fitted);
    let first = fitted.capture.pcm.frames.clone();
    let saved = fitted.save_bytes(StateContext::File).unwrap();
    run(&mut fitted);
    let rest = fitted.capture.pcm.frames.clone();
    let end = fitted.state_hash().unwrap();
    fitted.load_bytes(StateContext::File, &saved).unwrap();
    run(&mut fitted);
    assert_eq!(fitted.capture.pcm.frames, rest);
    assert_eq!(fitted.state_hash().unwrap(), end);
    fitted.reset(ResetKind::PowerOn).unwrap();
    run(&mut fitted);
    assert_eq!(fitted.capture.pcm.frames, first);

    let mut bare = speech_session(false, 0);
    let before = bare.state_hash().unwrap();
    assert!(bare.load_bytes(StateContext::File, &saved).is_err());
    assert_eq!(bare.state_hash().unwrap(), before);
}

#[test]
fn every_key_of_both_controllers_has_an_event() {
    let mut session = session();
    for port in 0..2 {
        for (key, expected) in [
            0x81, 0x41, 0x21, 0x82, 0x42, 0x22, 0x84, 0x44, 0x24, 0x88, 0x48, 0x28,
        ]
        .into_iter()
        .enumerate()
        {
            let mut rows = [0; 4];
            rows[key / 3] = 1 << (key % 3);
            event(&mut session, HostEventKind::AtariKeypad { port, rows }).unwrap();
            run(&mut session);
            assert_eq!(seen(&session)[port as usize], expected, "key {key}");
        }
        let rows = [0; 4];
        event(&mut session, HostEventKind::AtariKeypad { port, rows }).unwrap();
    }
    let rows = [0; 4];
    let missing = HostEventKind::AtariKeypad { port: 2, rows };
    assert_eq!(event(&mut session, missing), Err(EventError::Unsupported));
}

#[test]
fn the_buttons_and_the_keypad_share_one_unit() {
    let mut session = session();
    let rows = [0, 0b010, 0, 0];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    event(&mut session, hand(0, [0, 0], 1)).unwrap();
    run(&mut session);
    let held = session.system().machine().board().controllers;
    assert_eq!((held[LEFT].keys, held[LEFT].actions), (1 << 4, 1 << 1));
    assert_eq!(held[RIGHT], Contacts::RELEASED);
    assert_eq!(seen(&session), [0x42 | 0x60, 0]);
}

fn hand(port: u32, [x, y]: [i32; 2], actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(port),
        input: DeviceInput {
            actions,
            axes: [x, y, 0, 0, 0, 0, 0, 0],
        },
    }
}

#[test]
fn the_declared_device_reaches_all_sixteen_directions() {
    let mut session = session();
    // From north, clockwise.
    let lines = [
        0x04, 0x14, 0x16, 0x06, 0x02, 0x12, 0x13, 0x03, 0x01, 0x11, 0x19, 0x09, 0x08, 0x18, 0x1c,
        0x0c,
    ];
    let edge = [
        [0, -127],
        [49, -117],
        [90, -90],
        [117, -49],
        [127, 0],
        [117, 49],
        [90, 90],
        [49, 117],
        [0, 127],
        [-49, 117],
        [-90, 90],
        [-117, 49],
        [-127, 0],
        [-117, -49],
        [-90, -90],
        [-49, -117],
    ];
    for port in 0..2 {
        for (at, expected) in edge.into_iter().zip(lines) {
            event(&mut session, hand(port, at, 0)).unwrap();
            run(&mut session);
            assert_eq!(seen(&session)[port as usize], expected, "{port}, {at:?}");
        }
        for (actions, expected) in [(1 << 1, 0xa0), (1, 0x60), (1 << 8, 0xc0), (0, 0)] {
            event(&mut session, hand(port, [0, 0], actions)).unwrap();
            run(&mut session);
            assert_eq!(seen(&session)[port as usize], expected, "{actions:#x}");
        }
    }
}

#[test]
fn a_device_sample_is_checked_and_leaves_the_keys() {
    let mut session = session();
    run(&mut session);
    let rows = [0, 0b010, 0, 0];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    event(&mut session, hand(0, [127, 0], 1)).unwrap();
    let held = Contacts {
        keys: 1 << 4,
        actions: 1 << 1,
        disc: 5,
    };
    let state = |session: &IntvSession| session.device_state(DevicePath::port(0)).unwrap();
    let input = state(&session);
    assert_eq!((input.actions, input.axes[0], input.axes[1]), (1, 127, 0));

    let pad = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    assert_eq!(event(&mut session, pad), Err(EventError::Unsupported));
    let cut = session.cut();
    for (kind, at, error) in [
        (hand(2, [0, 0], 0), cut, EventError::Unsupported),
        (hand(0, [128, 0], 0), cut, EventError::Refused),
        (hand(0, [0, 0], 1 << 9), cut, EventError::Refused),
        (
            hand(0, [0, 0], 0),
            Time {
                edge: cut.edge + 1,
                ..cut
            },
            EventError::Refused,
        ),
        (
            hand(0, [0, 0], 0),
            Time {
                edge: cut.edge - 1,
                ..cut
            },
            EventError::Past,
        ),
    ] {
        let at = Some(at);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.system().machine().board().controllers[LEFT], held);

    // What the machine held comes back with a state, and the next event of one
    // kind does not bring back what the other kind held after the save.
    let bytes = session.save_bytes(StateContext::File).unwrap();
    let rows = [0; 4];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert_eq!(state(&session), input);
    event(&mut session, hand(0, [127, 0], 1)).unwrap();
    assert_eq!(session.system().machine().board().controllers[LEFT], held);
}

#[test]
fn both_key_events_hold_the_same_keys() {
    let mut session = session();
    run(&mut session);
    for port in 0..2 {
        let path = DevicePath::port(port);
        // Every key, and every pair of keys.
        for (first, second) in (0..12_u8).flat_map(|first| (first..12).map(move |key| (first, key)))
        {
            // The disc and a button stay as they are.
            event(&mut session, hand(port, [90, 90], 1)).unwrap();
            let held = session.device_state(path);
            let down = KeySet::EMPTY.with(first).with(second);
            event(&mut session, HostEventKind::Keys { path, down }).unwrap();
            assert_eq!(session.key_state(path), Some(down));
            let declared = session.state_hash().unwrap();
            let none = KeySet::EMPTY;
            event(&mut session, HostEventKind::Keys { path, down: none }).unwrap();
            assert_ne!(session.state_hash().unwrap(), declared);

            let mut rows = [0; 4];
            for key in [first, second] {
                rows[usize::from(key / 3)] |= 1 << (key % 3);
            }
            event(&mut session, HostEventKind::AtariKeypad { port, rows }).unwrap();
            assert_eq!(session.state_hash().unwrap(), declared, "{first}, {second}");
            assert_eq!(session.device_state(path), held);

            // The declared event replaces what the older one held.
            let rows = [7; 4];
            event(&mut session, HostEventKind::AtariKeypad { port, rows }).unwrap();
            assert_ne!(session.state_hash().unwrap(), declared);
            event(&mut session, HostEventKind::Keys { path, down }).unwrap();
            assert_eq!(session.state_hash().unwrap(), declared, "{first}, {second}");
        }
    }
}

#[test]
fn a_set_of_keys_is_checked_and_comes_back_with_a_state() {
    let mut session = session();
    run(&mut session);
    let path = DevicePath::port(1);
    let keys = |path, down| HostEventKind::Keys { path, down };
    let down = KeySet::EMPTY.with(9).with(11);
    event(&mut session, keys(path, down)).unwrap();
    run(&mut session);
    // Clear and Enter, ORed by the machine.
    assert_eq!(seen(&session), [0, 0x88 | 0x28]);

    let cut = session.cut();
    let later = Time {
        edge: cut.edge + 1,
        ..cut
    };
    for (kind, at, error) in [
        (keys(path, down.with(12)), cut, EventError::Refused),
        (keys(path, down), later, EventError::Refused),
        (
            keys(DevicePath::port(2), down),
            cut,
            EventError::Unsupported,
        ),
        (
            keys(DevicePath::CONSOLE, down),
            cut,
            EventError::Unsupported,
        ),
    ] {
        let at = Some(at);
        assert_eq!(session.push_event(HostEvent { at, kind }), Err(error));
    }
    assert_eq!(session.key_state(path), Some(down));

    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, keys(path, KeySet::EMPTY)).unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert_eq!(session.key_state(path), Some(down));
    assert_eq!(session.key_state(DevicePath::port(0)), Some(KeySet::EMPTY));
}

#[test]
fn an_event_acts_at_the_cut_only() {
    let mut session = session();
    run(&mut session);
    let cut = session.cut();
    let at = |edge| HostEvent {
        at: Some(Time { edge, ..cut }),
        kind: hand(0, [0, 0], 1),
    };
    assert_eq!(session.push_event(at(cut.edge - 1)), Err(EventError::Past));
    let later = session.push_event(at(cut.edge + 1));
    assert_eq!(later, Err(EventError::Refused));
    let foreign = HostEvent {
        at: Some(Time::odyssey2(cut.edge)),
        kind: hand(0, [0, 0], 1),
    };
    assert_eq!(session.push_event(foreign), Err(EventError::Refused));
    // Nothing refused was kept.
    assert_eq!(
        event(&mut session, hand(2, [0, 0], 1)),
        Err(EventError::Unsupported)
    );
    run(&mut session);
    assert_eq!(seen(&session), [0, 0]);
    let now = HostEvent {
        at: Some(session.cut()),
        kind: hand(0, [0, 0], 1),
    };
    assert_eq!(session.push_event(now), Ok(()));
    run(&mut session);
    assert_eq!(seen(&session), [0x60, 0]);
    assert_eq!(session.set_device(0, INTV_HAND), Ok(()));
    assert_eq!(session.set_device(0, 0), Err(ControlError::Invalid));
    assert_eq!(session.set_device(2, INTV_HAND), Err(ControlError::Invalid));
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session();
    for _ in 0..3 {
        run(&mut session);
    }
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(&mut session, hand(1, [0, 0], 1)).unwrap();
    let (_, picture, sound) = run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    // The contacts are the saved ones until the host sends an event.
    run(&mut session);
    assert_eq!(seen(&session), [0, 0]);
    session.load_bytes(StateContext::File, &bytes).unwrap();
    event(&mut session, hand(1, [0, 0], 1)).unwrap();
    let again = run(&mut session);
    assert_eq!(session.state_hash().unwrap(), changed);
    assert!(again.1 == picture && (again.2.0, again.2.1) == (sound.0, sound.1));

    // A damaged file leaves the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn the_button_resets_the_processor_and_the_switch_everything() {
    let mut session = session();
    for _ in 0..3 {
        run(&mut session);
    }
    event(&mut session, hand(0, [0, 0], 1)).unwrap();
    let (cut, counted) = (session.cut(), count(&session));
    assert!(counted > 0);
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!((session.cut(), count(&session)), (cut, counted));
    run(&mut session);
    assert_eq!(seen(&session), [0x60, 0]);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!((session.cut().edge, count(&session)), (0, 0));
    assert!(session.retained_picture().is_none() && session.digests().is_none());
    run(&mut session);
    assert_eq!(seen(&session), [0, 0]);
}

#[test]
fn open_firmware_is_disclosed_and_refused_under_every_claim() {
    let claims = [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ];
    let admitted = |session: &mut IntvSession| {
        claims.map(|claim| crate::execution::check_session(session, claim).is_ok())
    };
    let mut other = session();
    assert_eq!(other.value(INTV_FIRMWARE_KEY), Some("auto"));
    assert_eq!(other.integrity(), IntegrityReport::default());
    assert_eq!(admitted(&mut other), [true; 3]);

    let grom = vec![0x5a; 2048].into_boxed_slice();
    for grom in [None, Some(grom)] {
        let boot = IntvBoot {
            profile: BoardProfile::default(),
            firmware: Firmware::open(Model::MasterComponent, grom),
            units: Units::default(),
        };
        let mut open = IntvSession::boot(boot, NonZeroU64::MIN).unwrap();
        // The switch of the console does not clear it.
        for _ in 0..2 {
            assert_eq!(open.value(INTV_FIRMWARE_KEY), Some(INTV_FIRMWARE_OPEN));
            let report = open.integrity();
            let options: Vec<_> = report
                .options
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            assert_eq!(options, [(INTV_FIRMWARE_KEY, INTV_FIRMWARE_OPEN)]);
            assert_eq!(report.enhancements, [EnhancementClass::MachineAltering]);
            let entries = entry_list(open.schema(), &report);
            let altering: Vec<_> = entries
                .iter()
                .filter(|entry| entry.class == EnhancementClass::MachineAltering)
                .map(|entry| entry.id.as_str())
                .collect();
            assert_eq!(altering, [INTV_FIRMWARE_KEY]);
            assert_eq!(admitted(&mut open), [false; 3]);
            open.reset(ResetKind::PowerOn).unwrap();
        }
        // The two do not share states.
        let saved = open.save_bytes(StateContext::File).unwrap();
        assert!(other.load_bytes(StateContext::File, &saved).is_err());
    }
}

#[test]
fn jlp_flash_session_confirms_writes_survives_power_cycle_and_detaches_on_foreign_load() {
    use top_core::intv::{Cartridge, JlpConfig, JlpMode, MapDescription, jlp};

    // Program writes 0xCAFE to JLP RAM $8040 and commits row 0 to flash, then halts.
    let program = [
        0x0001, 0x02b9, 0x40, 0x80, // SDBD; MVII #$8040, R1
        0x0001, 0x02b8, 0xfe, 0xca,   // SDBD; MVII #$CAFE, R0
        0x0248, // MVO@ R0, R1
        0x0001, 0x02b9, 0x25, 0x80, // SDBD; MVII #$8025, R1
        0x0001, 0x02b8, 0x40, 0x80,   // SDBD; MVII #$8040, R0
        0x0248, // MVO@ R0, R1
        0x0001, 0x02b9, 0x26, 0x80, // SDBD; MVII #$8026, R1
        0x02b8, 0x0000, // MVII #0, R0
        0x0248, // MVO@ R0, R1
        0x0001, 0x02b9, 0x2d, 0x80, // SDBD; MVII #$802D, R1
        0x0001, 0x02b8, 0xde, 0xc0,   // SDBD; MVII #$C0DE, R0
        0x0248, // MVO@ R0, R1
        0x0000, // HLT
    ];
    let mut executive = vec![0; 4096];
    executive[..program.len()].copy_from_slice(&program);
    let mut map = MapDescription::standard(1);
    map.features.jlp = JlpConfig {
        mode: JlpMode::Enabled,
        flash_sectors: 1,
    };
    let cart = Cartridge::new(map, vec![0].into_boxed_slice()).unwrap();
    let mut session = IntvSession::boot(
        IntvBoot {
            profile: BoardProfile::default(),
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: Units {
                cartridge: Some(cart),
                speech_rom: None,
            },
        },
        NonZeroU64::MIN,
    )
    .unwrap();

    let saved_cold = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(session.jlp_flash().unwrap().len(), jlp::FLASH_SECTOR_BYTES);
    assert!(session.jlp_flash().unwrap().iter().all(|&b| b == 0xff));

    // One field runs the program and confirms the flash write to SaveSet.
    run(&mut session);
    assert_eq!(&session.jlp_flash().unwrap()[0..2], &[0xca, 0xfe]);
    assert!(session.saves().waiting().next().is_some());

    // Power-cycling preserves non-volatile JLP flash.
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(&session.jlp_flash().unwrap()[0..2], &[0xca, 0xfe]);

    // Loading a foreign state with different flash contents detaches persistence.
    session.load_bytes(StateContext::File, &saved_cold).unwrap();
    assert_eq!(&session.jlp_flash().unwrap()[0..2], &[0xff, 0xff]);
    assert_eq!(
        session.saves().detached(JLP_FLASH_SAVE),
        Some(crate::save_set::DetachReason::Loaded)
    );
}

fn ecs_session(program: &[u16]) -> IntvSession {
    let mut executive = vec![0; 4096];
    executive[..program.len()].copy_from_slice(program);
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                ecs: true,
                ..BoardProfile::default()
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: Some(vec![0; top_core::intv::ECS_ROM_WORDS].into()),
            },
            units: Units::default(),
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn ecs_players_reach_the_second_psg_and_restore_with_its_audio() {
    let mut fitted = ecs_session(&[
        0x02b8, 0x003f, 0x0240, 0x00f8, // constant levels, both ports input
        0x02b8, 0x000f, 0x0240, 0x00fb, // ECS channel A only
        0x0281, 0x00ff, // MVI $00FF, R1
        0x0282, 0x00fe, // MVI $00FE, R2
        0x0220, 1, // B to itself
    ]);
    let bare = session();
    assert!(bare.intv_ext().unwrap().intv_sound().unwrap().ecs.is_none());
    let left = DevicePath::port(2);
    let right = DevicePath::port(3);
    for path in [left, right] {
        assert!(bare.devices(path.port).is_empty());
        assert_eq!(bare.device(path.port), None);
        assert!(bare.controls(path).is_none());
        assert!(bare.keys(path).is_none());
        assert!(bare.device_state(path).is_none());
        assert!(bare.key_state(path).is_none());
        assert_eq!(fitted.set_device(path.port, INTV_HAND), Ok(()));
        assert_eq!(fitted.controls(path).unwrap().key, HAND.key);
        assert_eq!(fitted.keys(path).unwrap().key, KEYS.key);
    }
    assert_eq!(
        event(&mut fitted, hand(4, [0, 0], 0)),
        Err(EventError::Unsupported)
    );
    let down = KeySet::EMPTY.with(0);
    event(&mut fitted, HostEventKind::Keys { path: left, down }).unwrap();
    event(&mut fitted, hand(3, [0, -127], 1)).unwrap();
    run(&mut fitted);
    let r = fitted.system().machine().cpu().registers().r;
    assert_eq!([r[1], r[2]], [0x7e, 0x9b]);
    let before = fitted.state_hash().unwrap();
    let view = fitted.intv_ext().unwrap().intv_sound().unwrap();
    let second = view.ecs.unwrap();
    assert_eq!(fitted.state_hash().unwrap(), before);
    assert_eq!(second.base_address, 0x00f0);
    assert_eq!([second.port_a, second.port_b], [0x9b, 0x7e]);
    assert_eq!([view.main.port_a, view.main.port_b], [0xff; 2]);
    assert_eq!([view.main.mix, second.mix], [0, 32_767]);
    let level = i16::try_from(32_767 / 6 * 32_767 / 48_000).unwrap();
    assert_eq!(fitted.capture.pcm.frames[26], [level; 2]);

    let saved = fitted.save_bytes(StateContext::File).unwrap();
    let disc = fitted.device_state(right);
    fitted.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(fitted.key_state(left), Some(KeySet::EMPTY));
    assert_ne!(fitted.device_state(right), disc);
    fitted.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(fitted.key_state(left), Some(down));
    assert_eq!(fitted.device_state(right), disc);
    assert_eq!(fitted.state_hash().unwrap(), before);
}

#[test]
fn ecs_keyboard_selection_owns_both_sockets_and_only_when_fitted() {
    let mut bare = session();
    let path = DevicePath::port(2);
    let other = DevicePath::port(3);
    let down = KeySet::EMPTY.with(0);
    for device in [INTV_COMPUTER, INTV_MUSIC] {
        assert_eq!(bare.set_device(2, device), Err(ControlError::Invalid));
    }
    assert_eq!(
        event(&mut bare, HostEventKind::Keys { path, down }),
        Err(EventError::Unsupported)
    );
    for address in [0x00f8, 0x00fe, 0x00ff] {
        assert_eq!(bare.system().machine().board().peek(address), 0xffff);
    }
    let mut fitted = ecs_session(&[]);
    for port in [0, 1, 3, 4] {
        assert_eq!(
            fitted.set_device(port, INTV_COMPUTER),
            Err(ControlError::Invalid)
        );
    }
    event(&mut fitted, hand(3, [0, -127], 1)).unwrap();
    event(&mut fitted, HostEventKind::Keys { path, down }).unwrap();
    fitted.set_device(2, INTV_COMPUTER).unwrap();
    assert_eq!(fitted.key_state(path), Some(KeySet::EMPTY));
    assert_eq!(fitted.device(3), None);
    assert_eq!(fitted.keys(other), None);
    assert_eq!(fitted.device_state(path), None);
    assert_eq!(fitted.device_state(other), None);
    assert_eq!(
        event(&mut fitted, hand(3, [0, 127], 0)),
        Err(EventError::Unsupported)
    );
    let keypad = HostEventKind::AtariKeypad {
        port: 2,
        rows: [1; 4],
    };
    assert_eq!(event(&mut fitted, keypad), Err(EventError::Unsupported));
    event(&mut fitted, HostEventKind::Keys { path, down }).unwrap();
    fitted.set_device(2, INTV_COMPUTER).unwrap();
    for code in [7, 48, 64] {
        let invalid = HostEventKind::Keys {
            path,
            down: down.with(code),
        };
        assert_eq!(event(&mut fitted, invalid), Err(EventError::Refused));
        assert_eq!(fitted.key_state(path), Some(down));
    }
    fitted.set_device(2, INTV_MUSIC).unwrap();
    assert_eq!(fitted.key_state(path), Some(KeySet::EMPTY));
    fitted.set_device(2, INTV_HAND).unwrap();
    assert_eq!(fitted.key_state(path), Some(KeySet::EMPTY));
    assert_eq!(fitted.device_state(other), Some(DeviceInput::default()));
}

#[test]
fn ecs_computer_scans_in_both_directions_with_latch_readback() {
    let mut fitted = ecs_session(&[
        0x02b8, 0x00df, 0x0240, 0x00fe, // preload A5 low, both inputs
        0x02b8, 0x00bf, 0x0240, 0x00ff, // preload B6 low
        0x0281, 0x00fe, 0x0282, 0x00ff, // idle pins
        0x02b8, 0x007f, 0x0240, 0x00f8, // A drives
        0x0283, 0x00ff, // space and control
        0x02b8, 0x00bf, 0x0240, 0x00f8, // B drives
        0x0284, 0x00fe, // B6 selected, B0 high masks A5
        0x02b8, 0x003e, 0x0240, 0x00ff, // drive B0, B6 and B7 low
        0x0285, 0x00fe, // A5 and A6
        0x02b8, 0x00ff, 0x0240, 0x00f8, // both outputs
        0x0220, 1,
    ]);
    let path = DevicePath::port(2);
    fitted.set_device(2, INTV_COMPUTER).unwrap();
    let down = KeySet::EMPTY.with(40).with(46).with(55);
    event(&mut fitted, HostEventKind::Keys { path, down }).unwrap();
    run(&mut fitted);
    let r = fitted.system().machine().cpu().registers().r;
    assert_eq!(&r[1..=5], &[0xff, 0xff, 0xbe, 0xff, 0x9f]);
    let view = fitted.intv_ext().unwrap().intv_sound().unwrap();
    let ecs = view.ecs.unwrap();
    assert_eq!([ecs.port_a, ecs.port_b], [0xdf, 0x3e]);
    assert_eq!([view.main.port_a, view.main.port_b], [0xff; 2]);
}

#[test]
fn ecs_music_chord_and_scan_latch_survive_a_file_round_trip() {
    let mut fitted = ecs_session(&[
        0x02b8, 0x0040, 0x0240, 0x00f8, // A drives
        0x02b8, 0x00fe, 0x0240, 0x00fe, // row 0 only
        0x0281, 0x00ff, // E2 and G2
        0x02b8, 0x00be, 0x0240, 0x00fe, // rows 0 and 6
        0x0282, 0x00ff, // E2, G2 and C6
        0x0220, 1,
    ]);
    let path = DevicePath::port(2);
    fitted.set_device(2, INTV_MUSIC).unwrap();
    let down = KeySet::EMPTY.with(4).with(7).with(48);
    event(&mut fitted, HostEventKind::Keys { path, down }).unwrap();
    run(&mut fitted);
    let r = fitted.system().machine().cpu().registers().r;
    assert_eq!([r[1], r[2]], [0x6f, 0x6e]);
    let saved = fitted.save_bytes(StateContext::File).unwrap();
    let before = fitted.state_hash().unwrap();
    fitted.reset(ResetKind::Soft).unwrap();
    assert_eq!(fitted.key_state(path), Some(down));
    fitted.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(fitted.device(2), Some(INTV_MUSIC));
    assert_eq!(fitted.key_state(path), Some(KeySet::EMPTY));
    fitted.set_device(2, INTV_HAND).unwrap();
    fitted.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(fitted.device(2), Some(INTV_MUSIC));
    assert_eq!(fitted.key_state(path), Some(down));
    let view = fitted.intv_ext().unwrap().intv_sound().unwrap();
    let ecs = view.ecs.unwrap();
    assert_eq!([ecs.port_a, ecs.port_b], [0xbe, 0x6e]);
    assert_eq!(fitted.state_hash().unwrap(), before);
    let release = HostEventKind::Keys {
        path,
        down: KeySet::EMPTY,
    };
    event(&mut fitted, release).unwrap();
    assert_eq!(fitted.system().machine().board().peek(0x00ff), 0xff);
}

fn tone_session(video: VideoStandard) -> IntvSession {
    let handler: &[u16] = &[
        0x02b8, 0x0005, // $1004: MVII #5, R0
        0x0240, 0x002c, // MVO R0, $002C: border colour
        0x02b7, // PULR R7
    ];
    let main: &[u16] = &[
        0x02be, 0x0300, // $1020: MVII #$0300, R6
        0x02b8, 0x00fa, // MVII #250, R0
        0x0240, 0x01f0, // MVO R0, $01F0: tone A period = 250 (500.000 Hz on PAL)
        0x02b8, 0x003e, // MVII #$3E, R0
        0x0240, 0x01f8, // MVO R0, $01F8: tone A enabled, ports input
        0x02b8, 0x000f, // MVII #15, R0
        0x0240, 0x01fb, // MVO R0, $01FB: level 15
        0x0002, // EIS
        0x0220, 0x0001, // B: branch to itself
    ];
    let mut executive = vec![0; 4096];
    for (at, code) in [(0, [0x0200, 0x001e].as_slice()), (4, handler), (0x20, main)] {
        executive[at..at + code.len()].copy_from_slice(code);
    }
    IntvSession::boot(
        IntvBoot {
            profile: BoardProfile {
                model: Model::MasterComponent,
                video,
                voice: false,
                ecs: false,
            },
            firmware: Firmware {
                executive: executive.into(),
                grom: vec![0; 2048].into(),
                extension: None,
                ecs_rom: None,
            },
            units: Units::default(),
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[test]
fn pal_session_renders_50hz_field_and_tracks_sound() {
    use top_host_api::{DomainId, IntvSticWindow, StepUnit};

    let mut pal = tone_session(VideoStandard::Pal);
    let mut ntsc = tone_session(VideoStandard::Ntsc);
    assert_eq!(pal.ticks_per_second().get(), 16_000_000);
    assert_eq!(ntsc.ticks_per_second().get(), 161_079_525);
    assert_eq!(pal.cut(), Time::lynx(0));
    let info = pal.av_info();
    assert_eq!((info.width, info.height), (189, 240));
    assert_eq!(
        (info.fps.numerator, info.fps.denominator.get()),
        (16_000_000, 319_488)
    );

    // Power-on beam is 24 lines before the end of the 312-line field (line 288).
    let start_beam = pal.beam().unwrap();
    assert_eq!(
        (start_beam.frame, start_beam.line, start_beam.clock),
        (0, 288, 0)
    );
    pal.step(StepUnit::Line).unwrap();
    let mut frames = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut frames,
        effects: &mut NoEffects,
    };
    assert!(matches!(
        pal.run_frame(RETAIN, &mut out),
        RunOutcome::Stopped(_)
    ));
    assert_eq!(pal.cut(), Time::lynx(1_024));
    let next_beam = pal.beam().unwrap();
    assert_eq!(
        (next_beam.frame, next_beam.line, next_beam.clock),
        (0, 289, 0)
    );

    // Finish short field 0, then run complete 50 Hz PAL field 1.
    run(&mut pal);
    assert!(pal.digests().is_none());
    let (size, pixels, sound) = run(&mut pal);
    assert_eq!(size, [189, 240]);
    assert_eq!(pixels.len(), 189 * 240);
    assert!(pixels.iter().all(|pixel| *pixel == 0x0000_a756));
    // 319,488 / 16,000,000 * 48,000 = 958.464 PCM frames per PAL field.
    assert!((958..=959).contains(&sound.1), "{}", sound.1);
    assert!(pal.digests().is_some());
    let field = Probe::field(&pal).unwrap();
    assert_eq!(field.info.start.domain, DomainId::Lynx);
    assert_eq!(field.info.standard, av::VideoStandard::Pal);

    // Debugger STIC and PSG views reflect PAL 4 MHz / 312-line parameters.
    let stic = pal.intv_ext().unwrap().intv_stic().unwrap().frame;
    assert_eq!((stic.cycles_per_frame, stic.cycles_per_line), (19_968, 64));
    assert_eq!(
        (stic.registers_end, stic.graphics_end, stic.row_request),
        (6_393, 7_456, 118)
    );
    assert_eq!(stic.window, IntvSticWindow::Registers);

    let pal_psg = pal.intv_ext().unwrap().intv_sound().unwrap().main;
    assert_eq!(pal_psg.clock_hz, 2_000_000);
    assert_eq!(pal_psg.channels[0].period, 250);
    assert_eq!(pal_psg.channels[0].pitch_millihz, 500_000);

    run(&mut ntsc);
    run(&mut ntsc);
    let ntsc_psg = ntsc.intv_ext().unwrap().intv_sound().unwrap().main;
    assert_eq!(ntsc_psg.clock_hz, 1_789_773);
    assert_eq!(ntsc_psg.channels[0].period, 250);
    assert_eq!(ntsc_psg.channels[0].pitch_millihz, 447_443);
}

#[test]
fn pal_session_roundtrips_and_refuses_ntsc_state() {
    let mut pal = tone_session(VideoStandard::Pal);
    let mut ntsc = tone_session(VideoStandard::Ntsc);
    run(&mut pal);
    run(&mut pal);
    run(&mut ntsc);
    run(&mut ntsc);

    let pal_bytes = pal.save_bytes(StateContext::File).unwrap();
    let pal_hash = pal.state_hash().unwrap();
    let pal_cut = pal.cut();
    let ntsc_bytes = ntsc.save_bytes(StateContext::File).unwrap();
    let ntsc_hash = ntsc.state_hash().unwrap();
    let ntsc_cut = ntsc.cut();

    assert!(ntsc.load_bytes(StateContext::File, &pal_bytes).is_err());
    assert_eq!(
        (ntsc.cut(), ntsc.state_hash().unwrap()),
        (ntsc_cut, ntsc_hash)
    );

    assert!(pal.load_bytes(StateContext::File, &ntsc_bytes).is_err());
    assert_eq!((pal.cut(), pal.state_hash().unwrap()), (pal_cut, pal_hash));

    run(&mut pal);
    assert_ne!(pal.cut(), pal_cut);
    pal.load_bytes(StateContext::File, &pal_bytes).unwrap();
    assert_eq!((pal.cut(), pal.state_hash().unwrap()), (pal_cut, pal_hash));
}
