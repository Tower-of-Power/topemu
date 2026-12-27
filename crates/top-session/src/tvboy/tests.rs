// SPDX-License-Identifier: MPL-2.0
//! All programs, contact sequences and glyphs are synthetic.

use top_core::tvboy::{
    Button, CharacterRows, DOT_TICKS, LINE_TICKS, MASK_LEN, SAMPLE_TICKS,
    Variant::{Hd6801V0P, Mc6801U4},
};
use top_host_api::{DeviceInput, DevicePath, Effect};

use super::*;

mod debug;

const PARTS: [Variant; 2] = [Mc6801U4, Hd6801V0P];
const PAD: DevicePath = DevicePath::port(0);
const PANEL_PATH: DevicePath = DevicePath::CONSOLE;
const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

// Drive the address bus, set CG2, paint opposite corners red and blue,
// hold both sound pins high and poll the two contact rows into common RAM.
const PROGRAM: &[u8] = &[
    0x86, 0xff, 0x97, 5, // Enable P4.
    0x86, 0x11, 0xb7, 0x20, 0, // CG2.
    0x86, 0xc0, 0xb7, 0x10, 0, // Top left.
    0x86, 2, 0xb7, 0x17, 0xff, // Bottom right.
    0x86, 0x63, 0x97, 0, // Drive gate, wave and both selects.
    0x86, 0x61, 0x97, 2, 0x96, 3, 0x97, 0x80, // Stick.
    0x86, 0x62, 0x97, 2, 0x96, 3, 0x97, 0x81, // Buttons.
    0x20, 0xee, // Repeat both reads.
];

fn boot(part: Variant, code: &[u8], mask: u8, rows: &CharacterRows) -> TvBoySession {
    let mut image = vec![0; 4096];
    image[..code.len()].copy_from_slice(code);
    image[4094] = 0xf0;
    TvBoySession::boot(
        Cartridge::new(image.into(), part).unwrap(),
        &Firmware::new(&[mask; MASK_LEN], *rows),
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn session(part: Variant) -> TvBoySession {
    boot(part, PROGRAM, 0, &CharacterRows::blank())
}

#[derive(Default)]
struct Sound {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct Effects;

impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

fn run(machine: &mut TvBoySession, control: RunControl) -> Sound {
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        audio: &mut sound,
        effects: &mut Effects,
        video: VideoOut::None,
    };
    assert!(matches!(
        machine.run_frame(control, &mut out),
        RunOutcome::FrameDone
    ));
    let publish = control.phase != ExecutionPhase::Speculative;
    assert_eq!(
        matches!(out.video, VideoOut::Software(_)),
        publish && control.video
    );
    assert_eq!(!sound.frames.is_empty(), publish && control.audio);
    sound
}

fn pixel(session: &TvBoySession, x: usize, y: usize) -> u32 {
    let frame = session.retained_picture().unwrap();
    let offset = y * frame.pitch as usize + 4 * x;
    u32::from_ne_bytes(frame.pixels[offset..offset + 4].try_into().unwrap())
}

fn event(path: DevicePath, actions: u32) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path,
            input: DeviceInput {
                actions,
                ..DeviceInput::default()
            },
        },
    }
}

#[test]
fn tvboy_both_processors_deliver_cropped_corners_and_contiguous_dual_mono() {
    for part in PARTS {
        let mut live = session(part);
        assert_eq!(live.system().machine().board().mcu().variant(), part);
        let av = live.av_info();
        assert_eq!((av.width, av.height), (372, 243));
        assert_eq!(av.fps.numerator, TICKS_PER_SECOND);
        assert_eq!(av.fps.denominator.get(), FIELD_TICKS);
        assert_eq!(av.sample_rate.numerator, 48_000);
        let mut next = 0;
        for index in 0..3 {
            let sound = run(&mut live, RETAIN);
            assert_eq!(sound.first, next);
            next += sound.frames.len() as u64;
            assert_eq!(next, ((index + 1) * FIELD_TICKS - 1) / SAMPLE_TICKS);
            assert!(sound.frames.iter().all(|[l, r]| l == r && *l >= 0));
            assert_eq!(sound.frames.last(), Some(&[i16::MAX; 2]));
            let frame = live.retained_picture().unwrap();
            let info = frame.field.unwrap();
            assert!(info.aligned && info.complete);
            assert_eq!(info.index, index);
            assert_eq!(info.start, Time::pcfx(index * FIELD_TICKS));
            assert_eq!(info.end, live.cut());
            assert_eq!(frame.pitch, 372 * 4);
            assert_eq!(frame.pixels.len(), 372 * 243 * 4);
            assert_eq!(live.capture.codes.len(), 456 * 262);
            assert!(live.digests().is_some());
            assert_eq!(pixel(&live, 57, 25), 0x20_ed46);
            assert_eq!(pixel(&live, 58, 25), 0xee_3632);
            assert_eq!(pixel(&live, 59, 25), 0xee_3632);
            assert_eq!(pixel(&live, 60, 25), 0x20_ed46);
            assert_eq!(pixel(&live, 313, 216), 0x35_58f4);
            assert_eq!(pixel(&live, 314, 216), 0x20_ed46);
            assert_eq!(pixel(&live, 371, 242), 0x20_ed46);
        }
    }
}

#[test]
fn tvboy_all_seven_contacts_reach_the_guest_on_their_own_row() {
    for part in PARTS {
        let mut live = session(part);
        for (path, bit, contact, row, mask) in [
            (PAD, 4, Button::Up, 0x80, 2),
            (PAD, 5, Button::Down, 0x80, 4),
            (PAD, 6, Button::Left, 0x80, 8),
            (PAD, 7, Button::Right, 0x80, 16),
            (PAD, 8, Button::A, 0x81, 2),
            (PAD, 3, Button::StartB, 0x81, 4),
            (PANEL_PATH, 2, Button::Pause, 0x81, 8),
        ] {
            let mut sample = event(path, 1 << bit);
            sample.at = Some(live.cut());
            live.push_event(sample.clone()).unwrap();
            live.push_event(sample).unwrap();
            assert_eq!(live.device_state(path).unwrap().actions, 1 << bit);
            run(&mut live, RETAIN);
            let board = live.system().machine().board();
            assert!(board.inputs.pressed(contact));
            assert_eq!(board.peek(row), 0xde ^ mask);
            assert_eq!(board.peek(row ^ 1), 0xde);
            live.push_event(event(path, 0)).unwrap();
            assert!(!live.system().machine().board().inputs.pressed(contact));
        }
    }
}

#[test]
fn tvboy_invalid_samples_are_atomic_and_reset_obeys_the_cut() {
    let mut live = session(Mc6801U4);
    live.push_event(event(PAD, 0xf0 | 8)).unwrap();
    live.push_event(event(PANEL_PATH, 4)).unwrap();
    run(&mut live, RETAIN);
    let cut = live.cut();
    let hash = live.state_hash().unwrap();
    for (at, error) in [
        (Time::md(cut.edge), EventError::Refused),
        (Time::pcfx(cut.edge - 1), EventError::Past),
        (Time::pcfx(cut.edge + 1), EventError::Refused),
    ] {
        for kind in [event(PAD, 0).kind, HostEventKind::Reset(ResetKind::Soft)] {
            assert_eq!(
                live.push_event(HostEvent { at: Some(at), kind }),
                Err(error)
            );
        }
    }
    assert_eq!(live.push_event(event(PAD, 0x101)), Err(EventError::Refused));
    assert_eq!(
        live.push_event(event(DevicePath::port(1), 0)),
        Err(EventError::Unsupported)
    );
    assert_eq!(live.state_hash().unwrap(), hash);
    let before = live.system().machine().board().clone();
    live.push_event(HostEvent {
        at: Some(cut),
        kind: HostEventKind::Reset(ResetKind::Soft),
    })
    .unwrap();
    let after = live.system().machine().board();
    assert_eq!(after.mcu().signals().address, 0xfffe);
    assert_eq!(after.vdg(), before.vdg());
    assert_eq!(after.inputs, before.inputs);
    assert_eq!(after.vram(), before.vram());
    assert_eq!(live.cut(), cut);
    assert_eq!(live.device_state(PAD).unwrap().actions, 0xf8);
    assert_eq!(live.device_state(PANEL_PATH).unwrap().actions, 4);
    live.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(live.cut(), Time::pcfx(0));
    assert_eq!(live.device_state(PAD), Some(DeviceInput::default()));
    assert_eq!(live.device_state(PANEL_PATH), Some(DeviceInput::default()));
    assert!(live.retained_picture().is_none());
    assert_eq!(live.state_hash(), session(Mc6801U4).state_hash());
}

#[test]
fn tvboy_suppressed_output_does_not_change_native_digests_or_execution() {
    let mut reference = session(Hd6801V0P);
    let mut hidden = session(Hd6801V0P);
    for control in [
        RunControl {
            video: false,
            audio: false,
            ..RETAIN
        },
        RunControl {
            phase: ExecutionPhase::Speculative,
            ..RETAIN
        },
    ] {
        run(&mut reference, RETAIN);
        run(&mut hidden, control);
        assert!(hidden.retained_picture().is_none());
        assert_eq!(hidden.digests(), reference.digests());
        assert_eq!(hidden.state_hash(), reference.state_hash());
    }
}

#[test]
fn tvboy_portable_state_and_rewind_replay_both_parts_with_their_contacts() {
    for part in PARTS {
        let mut live = session(part);
        assert!(!live.configure_rewind(1, 3));
        assert!(live.configure_rewind(8 << 20, 3));
        live.push_event(event(PANEL_PATH, 4)).unwrap();
        run(&mut live, RETAIN);
        let file = live.save_bytes(StateContext::File).unwrap();
        let hash = live.state_hash().unwrap();
        let picture = live.retained_picture().unwrap().pixels.to_vec();
        let job = live.capture_rewind().unwrap().unwrap();
        if let Some(result) = job.compress() {
            assert!(live.accept_rewind(result));
        }
        assert!(live.capture_rewind().unwrap().is_none());
        live.push_event(event(PANEL_PATH, 0)).unwrap();
        live.push_event(event(PAD, 8)).unwrap();
        let audio = run(&mut live, RETAIN);
        let digests = live.digests();
        let final_hash = live.state_hash().unwrap();
        live.capture_rewind().unwrap();
        assert_eq!(live.rewind_available(), 1);
        assert!(live.rewind(2).is_err());
        assert_eq!(live.state_hash().unwrap(), final_hash);
        live.rewind(1).unwrap();
        assert_eq!(live.retained_picture().unwrap().pixels, picture);
        assert_eq!(live.state_hash().unwrap(), hash);
        assert_eq!(live.device_state(PANEL_PATH).unwrap().actions, 4);
        for restore in [false, true] {
            if restore {
                live.load_bytes(StateContext::File, &file).unwrap();
                assert_eq!(live.rewind_available(), 0);
                assert!(live.retained_picture().is_none());
                assert!(live.digests().is_none());
            }
            live.push_event(event(PANEL_PATH, 0)).unwrap();
            live.push_event(event(PAD, 8)).unwrap();
            let replay = run(&mut live, RETAIN);
            assert_eq!(replay.first, audio.first);
            assert_eq!(replay.frames, audio.frames);
            assert_eq!(live.digests(), digests);
            assert_eq!(live.state_hash().unwrap(), final_hash);
        }
        live.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(live.rewind_available(), 0);
    }
}

#[test]
fn tvboy_wrong_part_program_mask_or_decoding_keeps_the_live_timeline() {
    let mut glyphs = CharacterRows::blank();
    glyphs.set_glyph(3, [0x1f; 7]);
    let mut live = session(Mc6801U4);
    live.configure_rewind(8 << 20, 3);
    live.capture_rewind().unwrap();
    run(&mut live, RETAIN);
    let hash = live.state_hash().unwrap();
    for other in [
        session(Hd6801V0P),
        boot(Mc6801U4, &[0x20, 0xfe], 0, &CharacterRows::blank()),
        boot(Mc6801U4, PROGRAM, 1, &CharacterRows::blank()),
        boot(Mc6801U4, PROGRAM, 0, &glyphs),
    ] {
        let foreign = other.save_bytes(StateContext::File).unwrap();
        assert_eq!(
            live.load_bytes(StateContext::File, &foreign),
            Err(StateError::Incompatible)
        );
        assert!(live.load_bytes(StateContext::File, &foreign[..24]).is_err());
        assert_eq!(live.state_hash().unwrap(), hash);
        assert_eq!(live.rewind_available(), 1);
        assert!(live.retained_picture().is_some());
    }
}

#[test]
fn tvboy_midline_file_keeps_dot_origin_and_does_not_digest_a_partial_frame() {
    let mut live = session(Mc6801U4);
    run(&mut live, RETAIN);
    let cut = Time::pcfx(FIELD_TICKS + 25 * LINE_TICKS + 94 * DOT_TICKS + 1);
    assert_eq!(
        live.system.run_until(&mut Play, cut, &mut live.recovery),
        top_core::RunOutcome::Reached(cut)
    );
    let file = live.save_bytes(StateContext::File).unwrap();
    let mut restored = session(Mc6801U4);
    restored.load_bytes(StateContext::File, &file).unwrap();
    let sound = run(&mut restored, RETAIN);
    assert_eq!(sound.first, (cut.edge - 1) / SAMPLE_TICKS);
    assert_eq!(pixel(&restored, 58, 25), 0);
    assert_eq!(pixel(&restored, 59, 25), 0xee_3632);
    assert!(!restored.retained_picture().unwrap().field.unwrap().complete);
    assert!(restored.digests().is_none());
    run(&mut live, RETAIN);
    assert_eq!(restored.state_hash(), live.state_hash());
    run(&mut restored, RETAIN);
    assert!(restored.digests().is_some());
}
