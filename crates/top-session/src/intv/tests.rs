// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::intv::{LEFT, Model, RIGHT, VideoStandard};
use top_host_api::ControlError;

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
            },
            cartridge: None,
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

fn pad(port: u32, buttons: u16) -> HostEventKind {
    HostEventKind::Pad { port, buttons }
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

#[test]
fn every_contact_of_both_controllers_has_an_event() {
    let mut session = session();
    for port in 0..2 {
        // Pad bits: up, right, down, left and what lies between; Y, X, B, A.
        for (buttons, expected) in [
            (0x010, 0x04),
            (0x090, 0x16),
            (0x080, 0x02),
            (0x0a0, 0x13),
            (0x020, 0x01),
            (0x060, 0x19),
            (0x040, 0x08),
            (0x050, 0x1c),
            (0x030, 0x00),
            (0x0c0, 0x00),
            (0x002, 0xa0),
            (0x200, 0xa0),
            (0x001, 0x60),
            (0x100, 0xc0),
        ] {
            event(&mut session, pad(port, buttons)).unwrap();
            run(&mut session);
            let mut lines = [0; 2];
            lines[port as usize] = expected;
            assert_eq!(seen(&session), lines, "port {port}, {buttons:#x}");
        }
        event(&mut session, pad(port, 0)).unwrap();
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
    assert_eq!(event(&mut session, pad(2, 0)), Err(EventError::Unsupported));
}

#[test]
fn the_pad_and_the_keypad_share_one_unit() {
    let mut session = session();
    let rows = [0, 0b010, 0, 0];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    event(&mut session, pad(0, 1)).unwrap();
    run(&mut session);
    let held = session.system().machine().board().controllers;
    assert_eq!((held[LEFT].keys, held[LEFT].actions), (1 << 4, 1 << 1));
    assert_eq!(held[RIGHT], Contacts::RELEASED);
    assert_eq!(seen(&session), [0x42 | 0x60, 0]);
}

#[test]
fn an_event_acts_at_the_cut_only() {
    let mut session = session();
    run(&mut session);
    let cut = session.cut();
    let at = |edge| HostEvent {
        at: Some(Time { edge, ..cut }),
        kind: pad(0, 1),
    };
    assert_eq!(session.push_event(at(cut.edge - 1)), Err(EventError::Past));
    assert_eq!(
        session.push_event(at(cut.edge + 1)),
        Err(EventError::Unsupported)
    );
    let foreign = HostEvent {
        at: Some(Time::odyssey2(cut.edge)),
        kind: pad(0, 1),
    };
    assert_eq!(session.push_event(foreign), Err(EventError::Unsupported));
    // Nothing refused was kept.
    assert_eq!(event(&mut session, pad(2, 1)), Err(EventError::Unsupported));
    run(&mut session);
    assert_eq!(seen(&session), [0, 0]);
    let now = HostEvent {
        at: Some(session.cut()),
        kind: pad(0, 1),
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
    event(&mut session, pad(1, 1)).unwrap();
    let (_, picture, sound) = run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    // The contacts are the saved ones until the host sends an event.
    run(&mut session);
    assert_eq!(seen(&session), [0, 0]);
    session.load_bytes(StateContext::File, &bytes).unwrap();
    event(&mut session, pad(1, 1)).unwrap();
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
    event(&mut session, pad(0, 1)).unwrap();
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
