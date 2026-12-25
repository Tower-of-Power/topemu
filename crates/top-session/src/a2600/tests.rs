// SPDX-License-Identifier: MPL-2.0
//! Session tests on synthetic, hand-assembled programs. They exercise the
//! detected-field delivery, state, rewind, run-ahead, movies, persistence and
//! presentation without any retail image.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::a2600::{BootBanks, Config, Controller, LINE_TICKS, MAX_FIELD_TICKS, Revision};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AudioSink, BeamTarget, CoreSession, DebugError,
    EffectSink, EventError, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, PcmBatch,
    PortSet, Probe, ResetKind, Rule, RuleAction, RuleOptions, RuleSelector, RuleTrigger,
    RunControl, RunOutcome, StateContext, StateError, StateSink, StateSource, StepUnit, StopDetail,
    StopReason, Time, VideoOut,
};

use super::*;
use crate::{IntegrityClaim, WriteAck};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const VSYNC: u8 = 0x00;
const VBLANK: u8 = 0x01;
const WSYNC: u8 = 0x02;
const RSYNC: u8 = 0x03;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const PF1: u8 = 0x0e;

/// A tiny 6502 emitter. Branch targets are absolute offsets in the image.
pub(super) struct Asm(pub(super) Vec<u8>);

impl Asm {
    pub(super) fn at(&self) -> usize {
        self.0.len()
    }
    pub(super) fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }
    fn branch(&mut self, op: u8, target: usize) -> &mut Self {
        let offset = i8::try_from(target.cast_signed() - (self.at().cast_signed() + 2)).unwrap();
        self.raw(&[op, offset.to_le_bytes()[0]])
    }
    pub(super) fn image(self) -> Box<[u8]> {
        let mut image = vec![0xea; 4096];
        image[..self.0.len()].copy_from_slice(&self.0);
        image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        image.into()
    }
}

/// A 262-line frame: three VSYNC lines, 37 lines of blank, 192 lines that
/// show SWCHA in the playfield colour, and an overscan of 30 lines. With
/// `alternate` set, every other frame adds 100 more overscan lines.
fn kernel(alternate: bool) -> Box<[u8]> {
    kernel_with(alternate, 30)
}

/// The same frame with `overscan` lines after the picture, so a steady field
/// is `232 + overscan` lines long.
fn kernel_with(alternate: bool, overscan: u8) -> Box<[u8]> {
    let mut a = Asm(Vec::new());
    a.raw(&[0x78, 0xd8, 0xa2, 0xff, 0x9a]); // SEI CLD LDX #$FF TXS
    a.raw(&[0xa9, 0x00, 0x85, 0x80]); // frame counter
    let frame = a.at();
    a.raw(&[0xa9, 0x02, 0x85, VSYNC]);
    a.raw(&[0x85, WSYNC, 0x85, WSYNC, 0x85, WSYNC]);
    a.raw(&[0xa9, 0x00, 0x85, VSYNC]);
    a.raw(&[0xa2, 37]);
    let blank = a.at();
    a.raw(&[0x85, WSYNC, 0xca]).branch(0xd0, blank);
    a.raw(&[0x85, VBLANK]);
    a.raw(&[0xac, 0x80, 0x02]); // LDY SWCHA
    a.raw(&[0xa9, 0xff, 0x85, PF1, 0x84, COLUPF]);
    a.raw(&[0xa2, 192]);
    let rows = a.at();
    a.raw(&[0x86, COLUBK, 0x85, WSYNC, 0xca]).branch(0xd0, rows);
    a.raw(&[0xa9, 0x02, 0x85, VBLANK]);
    if alternate {
        a.raw(&[0xe6, 0x80, 0xa5, 0x80, 0x29, 0x01]);
        a.raw(&[0xf0, 0x04, 0xa9, 100, 0xd0, 0x02, 0xa9, 0x00]);
        a.raw(&[0x18, 0x69, 30, 0xaa]);
    } else {
        a.raw(&[0xa2, overscan]);
    }
    let overscan_loop = a.at();
    a.raw(&[0x85, WSYNC, 0xca]).branch(0xd0, overscan_loop);
    let [low, high] = (0xf000 + u16::try_from(frame).unwrap()).to_le_bytes();
    a.raw(&[0x4c, low, high]);
    a.image()
}

/// Lines that each strobe RSYNC four cycles after the WSYNC release. The strobe
/// resets the colour clock counter in the middle of the line, so every step over
/// it is computed while the strobe is pending. There is no VSYNC: the fields end
/// at the 675-wrap ceiling.
fn rsync_lines() -> Box<[u8]> {
    let mut a = Asm(Vec::new());
    a.raw(&[0x78, 0xd8, 0xa2, 0xff, 0x9a]); // SEI CLD LDX #$FF TXS
    let line = a.at();
    a.raw(&[0x85, WSYNC, 0xea, 0xea, 0x85, RSYNC]); // STA WSYNC, NOP, NOP, STA RSYNC
    let [low, high] = (0xf000 + u16::try_from(line).unwrap()).to_le_bytes();
    a.raw(&[0x4c, low, high]);
    a.image()
}

/// Halts the CPU: the picture never receives a sync pulse, so every field
/// ends at the 675-wrap ceiling.
fn jam() -> Box<[u8]> {
    let mut a = Asm(Vec::new());
    a.raw(&[0x02]);
    a.image()
}

/// Writes 0x35 to the `SaveKey` at address 0x0022, then jams.
fn eeprom_writer() -> Box<[u8]> {
    let mut code = Vec::new();
    let mut store = |value, register| code.extend_from_slice(&[0xa9, value, 0x8d, register, 2]);
    store(12, 0x80);
    store(12, 0x81);
    store(8, 0x80);
    store(0, 0x80);
    for byte in [0xa0, 0, 0x22, 0x35] {
        for bit in (0..8).rev() {
            let sda = u8::from(byte & (1 << bit) != 0) << 2;
            for pins in [sda, sda | 8, sda] {
                store(pins, 0x80);
            }
        }
        for pins in [4, 12, 4] {
            store(pins, 0x80);
        }
    }
    for pins in [0, 8, 12] {
        store(pins, 0x80);
    }
    code.push(0x02);
    Asm(code).image()
}

fn settings() -> A2600Settings {
    A2600Settings {
        crop: Crop::Layout(Layout::Hz60),
        ..A2600Settings::new(Config::default())
    }
}

pub(super) fn boot(rom: Box<[u8]>) -> A2600Session {
    A2600Session::new(settings(), rom, None, INSTANCE).unwrap()
}

#[derive(Default)]
struct Sink {
    pcm: Vec<(u64, [i16; 2])>,
    effects: usize,
}

impl AudioSink for Sink {
    fn push(&mut self, batch: PcmBatch<'_>) {
        for (i, frame) in batch.frames.iter().enumerate() {
            self.pcm.push((batch.first + i as u64, *frame));
        }
    }
}

impl EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {
        self.effects += 1;
    }
}

struct Field {
    digests: Option<FrameDigests>,
    picture: Option<Vec<u8>>,
    size: Option<(u32, u32)>,
    info: Option<top_host_api::FieldInfo>,
    hash: top_state::StateHash,
    cut: Time,
}

fn control(phase: ExecutionPhase) -> RunControl {
    RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    }
}

fn run_with(session: &mut A2600Session, phase: ExecutionPhase, sink: &mut Sink) -> Field {
    let mut effects = Sink::default();
    let (outcome, picture, size, info) = {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: sink,
            effects: &mut effects,
        };
        let outcome = session.run_frame(control(phase), &mut out);
        let (picture, size, info) = match &out.video {
            VideoOut::Software(frame) => (
                Some(frame.pixels.to_vec()),
                Some((frame.width, frame.height)),
                frame.field.copied(),
            ),
            _ => (None, None, None),
        };
        (outcome, picture, size, info)
    };
    assert_eq!(outcome, RunOutcome::FrameDone);
    sink.effects += effects.effects;
    Field {
        digests: session.digests(),
        picture,
        size,
        info,
        hash: session.state_hash().unwrap(),
        cut: session.cut(),
    }
}

fn run(session: &mut A2600Session) -> Field {
    run_with(session, ExecutionPhase::Retained, &mut Sink::default())
}

fn lines(field: &Field) -> u64 {
    let info = field.info.unwrap();
    (info.end.edge - info.start.edge) / LINE_TICKS
}

fn bytes(session: &mut A2600Session, ctx: StateContext) -> Vec<u8> {
    struct Out(Vec<u8>);
    impl StateSink for Out {
        fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }
    let mut out = Out(Vec::new());
    session.save_state(ctx, &mut out).unwrap();
    out.0
}

fn pad(session: &mut A2600Session, at: u64, buttons: u16) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: Some(Time::md(at)),
        kind: HostEventKind::Pad { port: 0, buttons },
    })
}

#[test]
fn a_field_ends_at_the_detected_cut_and_reports_av() {
    let mut session = boot(kernel(false));
    let mut sink = Sink::default();
    let first = run_with(&mut session, ExecutionPhase::Retained, &mut sink);
    let second = run_with(&mut session, ExecutionPhase::Retained, &mut sink);
    // The first field starts at power-on, partway into the frame structure.
    assert!(first.digests.is_some());
    assert_eq!(lines(&second), 262);
    let info = second.info.unwrap();
    assert!(info.complete && info.aligned);
    assert_eq!(info.start, first.cut);
    assert_eq!(info.end, second.cut);
    assert_eq!(second.size, Some((160, 228)));
    // 48 kHz frames arrive contiguously from the power-on grid.
    assert!(sink.pcm.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1));
    let av = session.av_info();
    assert_eq!((av.width, av.height, av.max_width), (160, 228, 160));
    let rate = 161_079_525_u64;
    let per_field = 10_260 * 262;
    let g = gcd(rate, per_field);
    assert_eq!(
        (av.fps.numerator, av.fps.denominator.get()),
        (rate / g, per_field / g)
    );
    assert_eq!((av.sample_rate.numerator, av.aspect.numerator), (48_000, 4));
}

#[test]
fn each_completed_field_reports_its_length_once_for_the_runtime_cadence_window() {
    for (standard, overscan, lines) in [
        (top_core::a2600::VideoStandard::Ntsc, 30, 262),
        (top_core::a2600::VideoStandard::Pal, 80, 312),
    ] {
        let config = Config {
            standard,
            ..Config::default()
        };
        let mut session = A2600Session::new(
            A2600Settings::new(config),
            kernel_with(false, overscan),
            None,
            INSTANCE,
        )
        .unwrap();
        assert_eq!(
            session.fixed_vsync_field(),
            (lines * LINE_TICKS, LINE_TICKS / 2 - 1)
        );
        assert!(session.take_last_field().is_none());
        run(&mut session);
        let _ = session.take_last_field();
        for _ in 0..4 {
            let field = run(&mut session);
            let info = session.take_last_field().unwrap();
            assert_eq!(Some(info), field.info);
            assert!(info.aligned);
            assert_eq!(info.end.edge - info.start.edge, lines * LINE_TICKS);
            assert!(session.take_last_field().is_none(), "reported twice");
        }
    }
}

#[test]
fn variable_fields_leave_the_declared_length_in_the_cadence_report() {
    let mut session = boot(kernel(true));
    run(&mut session);
    let (nominal, tolerance) = session.fixed_vsync_field();
    let misses = (0..6)
        .filter(|_| {
            run(&mut session);
            let info = session.take_last_field().unwrap();
            let ticks = info.end.edge - info.start.edge;
            !info.aligned || ticks.abs_diff(nominal) > tolerance
        })
        .count();
    assert_eq!(misses, 3, "alternate fields are 100 lines longer");
}

#[test]
fn a_program_without_sync_is_cut_at_the_ceiling() {
    let mut session = boot(jam());
    let field = run(&mut session);
    assert!(field.digests.is_some());
    let wraps = lines(&field);
    assert!((674..=676).contains(&wraps), "{wraps} lines");
    assert!(field.cut.edge <= MAX_FIELD_TICKS + 2 * LINE_TICKS);
    // The forced cut preserved the real beam: the next field is also a
    // ceiling field, not a restart.
    let next = run(&mut session);
    assert!((674..=676).contains(&lines(&next)));
}

#[test]
fn variable_length_fields_follow_the_program() {
    let mut session = boot(kernel(true));
    run(&mut session);
    let lengths: Vec<_> = (0..6).map(|_| lines(&run(&mut session))).collect();
    assert!(
        lengths.windows(2).all(|pair| pair[0] != pair[1]),
        "{lengths:?}"
    );
    assert!(
        lengths.iter().all(|n| *n == 262 || *n == 362),
        "{lengths:?}"
    );
}

#[test]
fn split_runs_equal_a_single_pass_state() {
    // The same inputs through two sessions give the same states and digests.
    let drive = |session: &mut A2600Session| {
        let mut out = Vec::new();
        for field in 0..6 {
            if field == 2 {
                let at = session.cut().edge + 40_000;
                pad(session, at, 1 << 4).unwrap();
            }
            let f = run(session);
            out.push((f.hash, f.digests, f.cut));
        }
        out
    };
    let a = drive(&mut boot(kernel(true)));
    let b = drive(&mut boot(kernel(true)));
    assert_eq!(a, b);
    // The joystick changed the picture.
    assert_ne!(a[1].1, a[3].1);
}

#[test]
fn file_and_positional_states_round_trip_at_a_field_cut() {
    let mut original = boot(kernel(true));
    for _ in 0..3 {
        run(&mut original);
    }
    let file = bytes(&mut original, StateContext::File);
    let positional = bytes(&mut original, StateContext::SameInstance);
    let expected = original.state_hash().unwrap();
    for (ctx, image) in [
        (StateContext::File, &file),
        (StateContext::SameInstance, &positional),
        (StateContext::Netplay, &positional),
    ] {
        let mut copy = A2600Session::new(settings(), kernel(true), None, INSTANCE).unwrap();
        copy.load_state(ctx, StateSource::Bytes(image)).unwrap();
        assert_eq!(copy.state_hash().unwrap(), expected);
        assert!(
            copy.retained_picture().is_none(),
            "no picture before a field"
        );
    }
    let mut copy = boot(kernel(true));
    copy.load_state(StateContext::File, StateSource::Bytes(&file))
        .unwrap();
    for _ in 0..4 {
        let a = run(&mut original);
        let b = run(&mut copy);
        assert_eq!((a.hash, a.digests, a.cut), (b.hash, b.digests, b.cut));
    }
}

#[test]
fn a_foreign_or_malformed_state_changes_nothing() {
    let mut other = boot(kernel(false));
    run(&mut other);
    let foreign = bytes(&mut other, StateContext::File);
    let mut session = boot(kernel(true));
    run(&mut session);
    let before = session.state_hash().unwrap();
    assert!(
        session
            .load_state(StateContext::File, StateSource::Bytes(&foreign))
            .is_err()
    );
    assert!(
        session
            .load_state(
                StateContext::File,
                StateSource::Bytes(&foreign[..foreign.len() / 2])
            )
            .is_err()
    );
    assert!(
        session
            .load_state(StateContext::SameInstance, StateSource::Bytes(&[0; 9]))
            .is_err()
    );
    assert_eq!(session.state_hash().unwrap(), before);
    assert_eq!(
        session.load_state(StateContext::SameInstanceManaged, StateSource::Bytes(&[])),
        Err(StateError::Unsupported)
    );
}

#[test]
fn rewind_replays_the_same_fields_across_a_long_frame_and_a_vsync_cut() {
    let mut session = boot(kernel(true));
    assert!(session.enable_rewind(64 << 20));
    let mut history = Vec::new();
    let mut offered = 0;
    for field in 0..9 {
        if field == 4 {
            let at = session.cut().edge + 20_000;
            pad(&mut session, at, 1 << 5).unwrap();
        }
        let f = run(&mut session);
        history.push((f.hash, f.digests, f.cut, f.picture, f.size, f.info));
        // The field has captured itself; the worker gets those bytes.
        if let Ok(Some(capture)) = session.capture_rewind() {
            offered += 1;
            if let Some(result) = capture.compress() {
                assert!(session.accept_rewind(result));
            }
        }
    }
    assert!(offered >= 4);
    assert!(session.rewind_available() >= 4);
    // Back four fields: the machine is the one that ended field index 4.
    session.rewind(4).unwrap();
    assert_eq!(session.cut(), history[4].2);
    assert_eq!(session.state_hash().unwrap(), history[4].0);
    let back = session.retained_picture().expect("picture after rewind");
    let expected = history[4].3.as_deref().expect("field 4 picture");
    assert!(expected.iter().any(|&b| b != 0));
    assert_eq!(back.pixels, expected);
    assert_eq!(Some((back.width, back.height)), history[4].4);
    assert_eq!(back.field.copied(), history[4].5);
    // Changing a live option while paused must not repaint from the stale grid.
    option(&mut session, A2600_PALETTE_KEY, "pal").unwrap();
    assert_eq!(
        session.retained_picture().expect("still shown").pixels,
        expected
    );
    option(&mut session, A2600_PALETTE_KEY, "auto").unwrap();
    for (field, want) in history.iter().enumerate().skip(5) {
        let f = run(&mut session);
        assert_eq!(
            (f.hash, f.digests, f.cut),
            (want.0, want.1, want.2),
            "field {field}"
        );
    }
    // A rewind reaches a cut the ring no longer holds: refused, unchanged.
    let hash = session.state_hash().unwrap();
    assert_eq!(session.rewind(0), Err(StateError::Invalid));
    assert_eq!(session.rewind(1000), Err(StateError::Invalid));
    assert_eq!(session.state_hash().unwrap(), hash);
}

#[test]
fn rewind_keeps_the_packed_picture_and_has_none_at_power_on() {
    let mut session = boot(kernel(true));
    assert!(session.enable_rewind(64 << 20));
    run(&mut session);
    let shown = run(&mut session);
    let before_pixels = shown.picture.expect("field 1 picture");
    assert!(before_pixels.iter().any(|&b| b != 0));
    let before_slot =
        crate::wrap_slot(0, [0; 32], "before", session.retained_picture(), &[]).unwrap();
    let capture = session.capture_rewind().unwrap().unwrap();
    let raw = session.rewind_storage().1;
    assert!(session.accept_rewind(capture.compress().unwrap()));
    let packed = session.rewind_storage().1;
    assert!(packed < raw, "{packed} of {raw}");

    run(&mut session);
    session.rewind(1).unwrap();
    assert_eq!(session.cut(), shown.cut);
    let back = session.retained_picture().expect("picture after rewind");
    assert_eq!(back.pixels, before_pixels.as_slice());
    assert_eq!(Some((back.width, back.height)), shown.size);
    assert_eq!(back.field.copied(), shown.info);
    let saved_slot = crate::wrap_slot(0, [0; 32], "rewound", Some(back), &[]).unwrap();
    let mut dir_a = top_state::file::Directory::new(128);
    let mut dir_b = top_state::file::Directory::new(128);
    assert_eq!(
        crate::inspect_slot(&saved_slot, &mut dir_a)
            .unwrap()
            .thumbnail_rgb,
        crate::inspect_slot(&before_slot, &mut dir_b)
            .unwrap()
            .thumbnail_rgb
    );

    // Power-on cut had no picture yet.
    session.rewind(session.rewind_available()).unwrap();
    assert_eq!(session.cut(), Time::md(0));
    assert!(session.retained_picture().is_none());
}

#[test]
fn run_ahead_predicts_without_changing_the_timeline() {
    let drive = |depth: Option<NonZeroU8>| {
        let mut session = boot(kernel(true));
        session.set_run_ahead(depth);
        let mut out = Vec::new();
        for field in 0..8 {
            if field == 3 {
                let at = session.cut().edge + 15_000;
                pad(&mut session, at, 1 << 6).unwrap();
            }
            out.push(run(&mut session));
        }
        out
    };
    let plain = drive(None);
    for depth in [1_u8, 2] {
        let ahead = drive(NonZeroU8::new(depth));
        for (index, (a, b)) in plain.iter().zip(&ahead).enumerate() {
            assert_eq!(
                (a.hash, a.digests, a.cut),
                (b.hash, b.digests, b.cut),
                "depth {depth} field {index}"
            );
        }
        // The shown picture is the one `depth` fields later, unless the
        // joystick moves in between: a prediction cannot know future input.
        for index in 0..(8 - usize::from(depth)) {
            if index < 3 && index + usize::from(depth) >= 3 {
                assert_ne!(
                    ahead[index].picture,
                    plain[index + usize::from(depth)].picture
                );
                continue;
            }
            assert_eq!(
                ahead[index].picture,
                plain[index + usize::from(depth)].picture,
                "depth {depth} field {index}"
            );
        }
    }
}

#[test]
fn a_movie_replays_deterministically() {
    let mut recorder = boot(kernel(true));
    run(&mut recorder);
    recorder.begin_movie().unwrap();
    let mut expected = Vec::new();
    for field in 0..7 {
        let base = recorder.cut().edge;
        match field {
            1 => pad(&mut recorder, base + 30_000, 1 << 4).unwrap(),
            3 => {
                // An event without a tick is stamped at the cut.
                recorder
                    .push_event(HostEvent {
                        at: None,
                        kind: HostEventKind::Pad {
                            port: 0,
                            buttons: 1 << 7,
                        },
                    })
                    .unwrap();
            }
            4 => recorder
                .set_device(0, u32::from(Controller::Paddles.code()))
                .unwrap(),
            _ => {}
        }
        let f = run(&mut recorder);
        expected.push((f.hash, f.digests, f.cut));
    }
    let movie = recorder.finish_movie().unwrap();
    assert_eq!(movie.frame_cut, A2600_FRAME_CUT);
    assert_eq!(movie.events.len(), 3);
    for lead in [None, NonZeroU8::new(2)] {
        let mut player = boot(kernel(true));
        player.set_run_ahead(lead);
        movie.restore_start(&mut player).unwrap();
        let mut cursor = 0;
        for (field, want) in expected.iter().enumerate() {
            movie.replay_due(&mut player, &mut cursor).unwrap();
            let f = run(&mut player);
            assert_eq!((f.hash, f.digests, f.cut), *want, "field {field}");
        }
        assert_eq!(cursor, 3);
    }
    // A different seed or cut convention is not this recording.
    let other = A2600Session::new(
        A2600Settings::new(Config {
            seed: 1,
            ..Config::default()
        }),
        kernel(true),
        None,
        INSTANCE,
    );
    let mut other = other.unwrap();
    assert_eq!(
        movie.restore_start(&mut other),
        Err(StateError::Incompatible)
    );
}

#[test]
fn controllers_swap_live_and_record_in_the_port_movie() {
    let mut session = boot(kernel(false));
    run(&mut session);
    session.begin_port_movie().unwrap();
    let before = session.state_hash().unwrap();
    let cut = session.cut();
    assert_eq!(
        session.device(0),
        Some(u32::from(Controller::Joystick.code()))
    );
    session
        .set_device(0, u32::from(Controller::Paddles.code()))
        .unwrap();
    // The machine was not rebuilt: the cut did not move.
    assert_eq!(session.cut(), cut);
    run(&mut session);
    assert_eq!(
        session.device(0),
        Some(u32::from(Controller::Paddles.code()))
    );
    assert_ne!(session.state_hash().unwrap(), before);
    // Same device again, an unknown port and an unhosted device are no-ops or refusals.
    session
        .set_device(0, u32::from(Controller::Paddles.code()))
        .unwrap();
    assert_eq!(
        session.set_device(2, 1),
        Err(top_host_api::ControlError::Unsupported)
    );
    assert_eq!(
        session.set_device(0, u32::from(Controller::SaveKey.code())),
        Err(top_host_api::ControlError::Unsupported)
    );
    assert_eq!(
        session.set_device(1, u32::from(Controller::SaveKey.code())),
        Err(top_host_api::ControlError::Unsupported),
        "no EEPROM slot configured"
    );
    let movie = session.finish_port_movie().unwrap();
    assert_eq!(movie.events.len(), 1);
    let mut replay = boot(kernel(false));
    movie.restore_start(&mut replay).unwrap();
    assert_eq!(
        replay.replay_port_change(movie.events[0]),
        Ok(()),
        "the recorded cut is the restored cut"
    );
    run(&mut replay);
    assert_eq!(
        replay.device(0),
        Some(u32::from(Controller::Paddles.code()))
    );
}

#[test]
fn the_right_jack_lists_an_eeprom_only_when_the_slot_exists() {
    let plain = boot(kernel(false));
    assert!(plain.devices(1).iter().all(|d| d.id != 8 && d.id != 9));
    let slotted = A2600Session::new(
        A2600Settings::new(Config {
            eeprom_slot: true,
            ..Config::default()
        }),
        kernel(false),
        None,
        INSTANCE,
    )
    .unwrap();
    assert!(slotted.devices(1).iter().any(|d| d.id == 8));
    assert!(slotted.devices(1).iter().any(|d| d.id == 9));
    assert!(slotted.devices(0).iter().all(|d| d.id != 8 && d.id != 9));
    assert_eq!(slotted.memory().descriptors().len(), 1);
    assert!(plain.memory().descriptors().is_empty());
}

fn saveable() -> A2600Session {
    A2600Session::new(
        A2600Settings::new(Config {
            controllers: [Controller::Joystick, Controller::SaveKey],
            ..Config::default()
        }),
        eeprom_writer(),
        None,
        INSTANCE,
    )
    .unwrap()
}

#[test]
fn eeprom_reaches_storage_only_from_a_confirmed_retained_field() {
    // A speculative field never confirms.
    let mut speculative = saveable();
    let mut sink = Sink::default();
    run_with(&mut speculative, ExecutionPhase::Speculative, &mut sink);
    assert!(speculative.save_write().is_none());

    let mut session = saveable();
    assert_eq!(session.persisted_eeprom().unwrap()[0x22], 0xff);
    assert!(session.save_write().is_none(), "a clean image has no write");
    run(&mut session);
    assert_eq!(session.confirmed_eeprom().unwrap()[0x22], 0x35);
    assert_eq!(session.persisted_eeprom().unwrap()[0x22], 0xff);
    let write = session
        .save_write()
        .expect("a dirty image is offered")
        .clone();
    assert!(write.pages().iter().any(|page| page.bytes.contains(&0x35)));
    // Until the store acknowledges, the same write stays outstanding.
    assert_eq!(session.save_write().unwrap().id(), write.id());
    assert!(session.acknowledge_save(write.id(), WriteAck::Complete));
    assert_eq!(session.persisted_eeprom().unwrap()[0x22], 0x35);
    assert!(session.save_write().is_none());
    assert_eq!(session.memory().view(0).unwrap()[0x22], 0x35);
}

#[test]
fn a_rewound_eeprom_branch_stops_writing_the_shared_store() {
    let mut session = saveable();
    assert!(session.enable_rewind(64 << 20));
    run(&mut session);
    let write = session.save_write().unwrap().clone();
    assert!(session.acknowledge_save(write.id(), WriteAck::Complete));
    assert!(!session.eeprom_detached());
    // Back to the blank key: the guest no longer holds what the store does.
    session.rewind(1).unwrap();
    assert!(session.eeprom_detached());
    let mut effects = Sink::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink::default(),
        effects: &mut effects,
    };
    assert_eq!(
        session.run_frame(control(ExecutionPhase::Retained), &mut out),
        RunOutcome::FrameDone
    );
    assert_eq!(effects.effects, 1, "one notice");
    assert!(session.save_write().is_none());
    assert_eq!(session.persisted_eeprom().unwrap()[0x22], 0x35);
}

#[test]
fn a_matching_load_keeps_the_shared_store() {
    let mut session = saveable();
    let image = bytes(&mut session, StateContext::File);
    run(&mut session);
    let write = session.save_write().unwrap().clone();
    session.acknowledge_save(write.id(), WriteAck::Complete);
    // Loading a state that agrees with the confirmed image keeps ownership;
    // one that differs detaches.
    let mut other = saveable();
    run(&mut other);
    let later = bytes(&mut other, StateContext::File);
    session
        .load_state(StateContext::File, StateSource::Bytes(&later))
        .unwrap();
    assert!(!session.eeprom_detached());
    session
        .load_state(StateContext::File, StateSource::Bytes(&image))
        .unwrap();
    assert!(session.eeprom_detached());
}

#[test]
fn display_options_apply_live_and_never_touch_the_machine() {
    let mut session = boot(kernel(false));
    run(&mut session);
    let before = session.state_hash().unwrap();
    for (key, value) in [
        (A2600_PALETTE_KEY, "pal"),
        (A2600_WINDOW_KEY, "layout-50"),
        (A2600_PHOSPHOR_KEY, "high"),
        (A2600_ASPECT_KEY, "square"),
    ] {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            })
            .unwrap();
        assert_eq!(session.options().value(key), Some(value));
    }
    assert_eq!(session.state_hash().unwrap(), before);
    let av = session.av_info();
    assert_eq!(av.height, 274);
    assert_eq!(
        (av.aspect.numerator, av.aspect.denominator.get()),
        (160, 274)
    );
    for (key, value) in [(A2600_PALETTE_KEY, "teal"), ("a2600_nothing", "x")] {
        assert_eq!(
            session.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            }),
            Err(EventError::Unsupported)
        );
    }
    assert!(
        session
            .options()
            .schema()
            .iter()
            .all(|d| { d.enhancement == Some(top_host_api::EnhancementClass::FinalPresentation) })
    );
    session
        .set_user_crop(Some(Window {
            first: 30,
            height: 100,
        }))
        .unwrap();
    assert_eq!(session.options().value(A2600_WINDOW_KEY), Some("custom"));
    assert_eq!(session.av_info().height, 100);
    assert!(
        session
            .set_user_crop(Some(Window {
                first: 0,
                height: 0
            }))
            .is_err()
    );
    let field = run(&mut session);
    assert_eq!(field.size, Some((160, 100)));
}

#[test]
fn palette_choice_changes_pixels_only() {
    let shot = |palette: &str| {
        let mut session = boot(kernel(false));
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: A2600_PALETTE_KEY.into(),
                    value: palette.into(),
                },
            })
            .unwrap();
        run(&mut session);
        run(&mut session)
    };
    let ntsc = shot("ntsc");
    let pal = shot("pal");
    assert_eq!(ntsc.digests, pal.digests);
    assert_eq!(ntsc.hash, pal.hash);
    assert_ne!(ntsc.picture, pal.picture);
}

#[test]
fn history_and_votes_restart_on_every_discontinuity() {
    let mut session = boot(kernel(false));
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A2600_PHOSPHOR_KEY.into(),
                value: "medium".into(),
            },
        })
        .unwrap();
    assert!(session.enable_rewind(64 << 20));
    run(&mut session);
    run(&mut session);
    assert!(session.phosphor.valid());
    let state = bytes(&mut session, StateContext::SameInstance);
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&state))
        .unwrap();
    assert!(!session.phosphor.valid(), "load");
    run(&mut session);
    assert!(session.phosphor.valid());
    session.rewind(1).unwrap();
    assert!(!session.phosphor.valid(), "rewind");
    run(&mut session);
    assert!(session.phosphor.valid());
    session.set_run_ahead(NonZeroU8::new(1));
    run(&mut session);
    assert!(!session.phosphor.valid(), "run-ahead");
}

#[test]
fn auto_crop_locks_onto_the_picture() {
    let mut session = A2600Session::new(
        A2600Settings::new(Config::default()),
        kernel(false),
        None,
        INSTANCE,
    )
    .unwrap();
    let start = session.window();
    assert_eq!(start, Layout::Hz60.window());
    for _ in 0..6 {
        run(&mut session);
    }
    let locked = session.window();
    // The kernel shows 192 lines with VBLANK on elsewhere.
    assert_eq!(locked.height, 192);
    // A catalogue window wins over detection, a user window over both.
    let mut calibrated = A2600Session::new(
        A2600Settings {
            catalogue_window: Window::from_catalogue("40+180"),
            ..A2600Settings::new(Config::default())
        },
        kernel(false),
        None,
        INSTANCE,
    )
    .unwrap();
    for _ in 0..6 {
        run(&mut calibrated);
    }
    assert_eq!(
        calibrated.window(),
        Window {
            first: 40,
            height: 180
        }
    );
}

#[test]
fn claims_need_a_stock_cold_boot() {
    let mut session = boot(kernel(false));
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        session.load_state(StateContext::SameInstance, StateSource::Bytes(&[])),
        Err(StateError::Refused)
    );
    assert_eq!(session.rewind(1), Err(StateError::Refused));
    // Presentation stays open, run-ahead does not.
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A2600_PHOSPHOR_KEY.into(),
                value: "low".into(),
            },
        })
        .unwrap();
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A2600_RUN_AHEAD_KEY.into(),
                value: "1".into(),
            },
        }),
        Err(EventError::Refused)
    );
    session.leave_integrity_claim();
    run(&mut session);
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Ranked),
        Err(DebugError::IntegrityRequiresColdBoot)
    );

    let refuse = |settings: A2600Settings| {
        A2600Session::new(settings, kernel(false), None, INSTANCE)
            .unwrap()
            .enter_integrity_claim(IntegrityClaim::Verify)
    };
    let forced = A2600Settings {
        forced_standard: true,
        ..A2600Settings::new(Config::default())
    };
    assert!(matches!(
        refuse(forced),
        Err(DebugError::IntegrityOption(_))
    ));
    let revision = A2600Settings::new(Config {
        revision: Revision {
            slow_pf: true,
            ..Revision::default()
        },
        ..Config::default()
    });
    assert!(matches!(
        refuse(revision),
        Err(DebugError::IntegrityOption(_))
    ));
    let seeded = A2600Settings::new(Config {
        boot_banks: BootBanks::Seeded,
        ..Config::default()
    });
    assert!(matches!(
        refuse(seeded),
        Err(DebugError::IntegrityOption(_))
    ));
    let forced_report = A2600Session::new(forced, kernel(false), None, INSTANCE)
        .unwrap()
        .integrity();
    assert!(
        forced_report
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(boot(kernel(false)).integrity().enhancements.is_empty());
}

#[test]
fn the_elf_fast_arm_is_refused_under_a_claim() {
    let elf_fast = A2600Settings::new(Config {
        elf_fast: true,
        ..Config::default()
    });
    assert!(matches!(
        A2600Session::new(elf_fast, kernel(false), None, INSTANCE)
            .unwrap()
            .enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(_))
    ));
    let report = A2600Session::new(elf_fast, kernel(false), None, INSTANCE)
        .unwrap()
        .integrity();
    assert!(
        report
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(
        report
            .options
            .iter()
            .any(|(key, value)| key == A2600_ELF_FAST_KEY && value == "on")
    );
    let mut held = boot(kernel(false));
    held.enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        held.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A2600_ELF_FAST_KEY.into(),
                value: "on".into(),
            },
        }),
        Err(EventError::Refused)
    );
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(
            A2600Session::new(elf_fast, kernel(false), None, INSTANCE)
                .unwrap()
                .enter_integrity_claim(claim)
                .is_err(),
            "{claim:?}"
        );
    }
}

#[test]
fn power_on_reset_is_a_recorded_input_and_soft_reset_is_unsupported() {
    let mut session = boot(kernel(false));
    run(&mut session);
    assert_eq!(session.reset(ResetKind::Soft), Err(EventError::Unsupported));
    session.reset(ResetKind::PowerOn).unwrap();
    // The beam restarts, so the field it ends is not a complete one.
    assert!(run(&mut session).digests.is_none());
    let field = run(&mut session);
    assert!(field.digests.is_some());
}

#[test]
fn a_speculative_field_keeps_the_eeprom_unconfirmed_for_the_session() {
    let mut session = saveable();
    let mut sink = Sink::default();
    run_with(&mut session, ExecutionPhase::Speculative, &mut sink);
    run_with(&mut session, ExecutionPhase::Retained, &mut sink);
    assert!(session.save_write().is_none());
    assert_eq!(session.confirmed_eeprom().unwrap()[0x22], 0xff);
}

#[test]
fn a_load_ends_a_recording() {
    let mut session = boot(kernel(false));
    run(&mut session);
    session.begin_movie().unwrap();
    session.begin_port_movie().unwrap();
    let state = bytes(&mut session, StateContext::SameInstance);
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&state))
        .unwrap();
    assert!(session.finish_movie().is_none());
    assert!(session.finish_port_movie().is_none());
}

fn option(session: &mut A2600Session, key: &str, value: &str) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    })
}

#[test]
fn jack_options_swap_the_controller_live_and_read_back() {
    let mut session = boot(kernel(false));
    run(&mut session);
    assert_eq!(
        session.options().value(A2600_PORT_KEYS[0]),
        Some("joystick")
    );
    option(&mut session, A2600_PORT_KEYS[0], "paddles").unwrap();
    run(&mut session);
    assert_eq!(session.options().value(A2600_PORT_KEYS[0]), Some("paddles"));
    assert_eq!(
        session.device(0),
        Some(u32::from(Controller::Paddles.code()))
    );
    // A name that is not a device, and a device the jack cannot host.
    assert_eq!(
        option(&mut session, A2600_PORT_KEYS[0], "plasma-ball"),
        Err(EventError::Unsupported)
    );
    assert_eq!(
        option(&mut session, A2600_PORT_KEYS[0], "savekey"),
        Err(EventError::Unsupported)
    );
}

#[test]
fn the_tier_b_devices_plug_in_live_and_the_keyboard_takes_both_jacks() {
    let mut session = boot(kernel(false));
    run(&mut session);
    for (value, code) in [
        ("trackball", 10),
        ("atari-mouse", 11),
        ("amiga-mouse", 12),
        ("mindlink", 14),
    ] {
        option(&mut session, A2600_PORT_KEYS[0], value).unwrap();
        run(&mut session);
        assert_eq!(session.device(0), Some(code), "{value}");
        assert_eq!(session.options().value(A2600_PORT_KEYS[0]), Some(value));
    }
    option(&mut session, A2600_PORT_KEYS[1], "compumate").unwrap();
    run(&mut session);
    assert_eq!(session.device(0), Some(13));
    assert_eq!(session.device(1), Some(13));
    assert_eq!(
        session.options().value(A2600_PORT_KEYS[0]),
        Some("compumate")
    );
    // Plugging anything else in frees the other jack as well.
    option(&mut session, A2600_PORT_KEYS[0], "joystick").unwrap();
    run(&mut session);
    assert_eq!(session.device(0), Some(1));
    assert_eq!(session.device(1), Some(0));
}

#[test]
fn the_desktop_schema_names_every_jack_and_the_power_on_rows() {
    let (categories, rows) = a2600_option_schema(true);
    for key in A2600_PORT_KEYS {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        assert!(!row.takes_effect_on_load, "{key} applies at once");
        assert!(
            row.values
                .iter()
                .all(|value| a2600_controller_choice(&value.key).is_some())
        );
    }
    for key in [
        A2600_STANDARD_KEY,
        A2600_POWER_ON_KEY,
        A2600_FAST_LOAD_KEY,
        A2600_ELF_FAST_KEY,
        "a2600_tv_type",
    ] {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        assert!(row.takes_effect_on_load, "{key} is read at power-on");
    }
    // Every row belongs to a category the schema declares.
    for row in &rows {
        assert!(
            categories
                .iter()
                .any(|category| Some(&category.key) == row.category.as_ref()),
            "{}",
            row.key
        );
    }
    // The session itself offers only the display rows.
    let mut session = boot(kernel(false));
    assert!(
        session
            .options()
            .schema()
            .iter()
            .all(|row| row.category.as_deref() == Some("video"))
    );
}

#[test]
fn console_switches_read_back_what_the_host_set() {
    let mut session = boot(kernel(false));
    run(&mut session);
    let at_rest = session.console_switches();
    assert_eq!(
        at_rest,
        ConsoleSwitches {
            reset: false,
            select: false,
            colour: true,
            difficulty_a: [true, true],
            colour_wired: true,
        }
    );
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::AtariSwitches {
                reset: true,
                select: false,
                color: false,
                difficulty_a: [true, false],
            },
        })
        .unwrap();
    run(&mut session);
    let set = session.console_switches();
    assert!(set.reset && !set.select && !set.colour);
    assert_eq!(set.difficulty_a, [true, false]);
}

#[test]
fn a_secam_console_reports_the_tv_type_switch_as_unwired() {
    let config = Config {
        standard: top_core::a2600::VideoStandard::Secam,
        ..Config::default()
    };
    let session =
        A2600Session::new(A2600Settings::new(config), kernel(false), None, INSTANCE).unwrap();
    assert!(!session.console_switches().colour_wired);
}

#[test]
fn a_sample_for_the_new_device_is_accepted_before_the_attach_has_run() {
    let mut session = boot(kernel(false));
    run(&mut session);
    let paddles = u32::from(Controller::Paddles.code());
    session.set_device(0, paddles).unwrap();
    // The attach is queued at this cut and has not run yet, but the jack
    // already reads as the new device, so the host samples that device.
    assert_eq!(session.device(0), Some(paddles));
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::AtariPaddles {
                port: 0,
                resistance: [100, 200],
                fire: [false, true],
            },
        })
        .unwrap();
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::AtariJoypadExtra {
                port: 0,
                directions: 0,
                fire: false,
                extra: [false; 2],
            },
        }),
        Err(EventError::Unsupported),
        "a joystick sample is for the device that was unplugged"
    );
    run(&mut session);
    assert_eq!(session.device(0), Some(paddles));
}

fn ram_cheat(address: u32, value: u8) -> top_cheats::Patches {
    top_cheats::Patches::from_patches([top_cheats::Patch::RamByte { address, value }])
}

#[test]
fn ram_cheats_write_riot_ram_at_every_field_start() {
    let mut session = boot(kernel(true));
    let support = session.set_cheats(ram_cheat(0x80, 0x40));
    assert!(support.ram && !support.rom);
    // The first field ends before the program's first increment.
    run(&mut session);
    for _ in 0..3 {
        run(&mut session);
        // The program increments the counter once per field.
        assert_eq!(session.system.a2600_peek(0x80), 0x41);
    }
    // ROM patches cannot be installed live and are dropped.
    let rom = top_cheats::Patches::from_patches([top_cheats::Patch::RomByte {
        address: 1,
        value: 0,
        compare: None,
    }]);
    session.set_cheats(rom);
    assert!(session.cheats().is_empty());
    assert!(session.integrity().enhancements.is_empty());
}

#[test]
fn a_changed_cheat_set_ends_the_recordings() {
    let mut session = boot(kernel(false));
    session.begin_movie().unwrap();
    session.begin_port_movie().unwrap();
    session.set_cheats(top_cheats::Patches::new());
    assert!(session.movie.is_some() && session.port_movie.is_some());
    session.set_cheats(ram_cheat(0x80, 1));
    assert!(session.finish_movie().is_none());
    assert!(session.finish_port_movie().is_none());
}

#[test]
fn run_ahead_with_cheats_leaves_the_timeline_alone() {
    let drive = |depth: Option<NonZeroU8>| {
        let mut session = boot(kernel(true));
        session.set_cheats(ram_cheat(0x80, 0x10));
        session.set_run_ahead(depth);
        (0..6)
            .map(|_| {
                let f = run(&mut session);
                (f.hash, f.digests, f.cut)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(drive(None), drive(NonZeroU8::new(2)));
}

#[test]
fn cheats_are_machine_altering_and_refused_by_claims() {
    let mut session = boot(kernel(false));
    session.set_cheats(ram_cheat(0x90, 1));
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
    session.set_cheats(top_cheats::Patches::new());
    assert!(session.integrity().enhancements.is_empty());
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert!(!session.set_cheats(ram_cheat(0x90, 1)).ram);
    assert!(session.cheats().is_empty());
}

#[test]
fn rom_patches_change_the_image_and_the_identity() {
    let plain = kernel(false);
    // The blank-lines count: `LDX #37`.
    let at = plain.windows(2).position(|w| w == [0xa2, 37]).unwrap();
    let patches = top_cheats::Patches::from_patches([
        top_cheats::Patch::RomByte {
            address: u32::try_from(at + 1).unwrap(),
            value: 38,
            compare: None,
        },
        top_cheats::Patch::RomByte {
            address: 0x10_0000,
            value: 0,
            compare: None,
        },
    ]);
    let mut image = plain.clone();
    let mut rom_settings = A2600Settings {
        crop: Crop::Layout(Layout::Hz60),
        ..A2600Settings::new(Config::default())
    };
    assert!(!rom_settings.patched_rom);
    assert_eq!(rom_settings.patch_rom(&mut image, &patches), 1);
    assert!(rom_settings.patched_rom);
    assert_eq!(image[at + 1], 38);
    // A second pass changes nothing and leaves the flag as it was.
    assert_eq!(rom_settings.patch_rom(&mut image, &patches), 0);
    assert!(rom_settings.patched_rom);
    assert_eq!(apply_a2600_rom_patches(&mut image, &patches), 0);
    let mut session = A2600Session::new(rom_settings, image, None, INSTANCE).unwrap();
    let mut stock = boot(plain);
    run(&mut session);
    run(&mut stock);
    assert_eq!(lines(&run(&mut session)), 263);
    assert_eq!(lines(&run(&mut stock)), 262);
    assert_ne!(session.state_hash().unwrap(), stock.state_hash().unwrap());
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
}

#[test]
fn a_patched_launch_reports_altered_integrity_and_a_patch_that_changes_nothing_does_not() {
    let plain = kernel(false);
    // The blank-lines count: `LDX #37`.
    let at = u32::try_from(plain.windows(2).position(|w| w == [0xa2, 37]).unwrap() + 1).unwrap();
    let patch = |address, value| {
        top_cheats::Patches::from_patches([top_cheats::Patch::RomByte {
            address,
            value,
            compare: None,
        }])
    };
    let altered = |settings: A2600Settings, image: Box<[u8]>| {
        A2600Session::new(settings, image, None, INSTANCE)
            .unwrap()
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    };
    for (address, value, changed) in [
        // A byte that changes, a byte that already holds the value, and a
        // patch past the end of the image.
        (at, 38, 1),
        (at, 37, 0),
        (0x10_0000, 0, 0),
    ] {
        let mut image = plain.clone();
        let mut settings = A2600Settings::new(Config::default());
        assert_eq!(
            settings.patch_rom(&mut image, &patch(address, value)),
            changed
        );
        assert_eq!(settings.patched_rom, changed != 0);
        assert_eq!(
            altered(settings, image),
            changed != 0,
            "patch at {address:#x}"
        );
    }
}

#[test]
fn the_report_lists_what_the_claims_refuse_as_machine_altering() {
    let report = |config: Config| {
        A2600Session::new(A2600Settings::new(config), kernel(false), None, INSTANCE)
            .unwrap()
            .integrity()
    };
    let altering = |report: &top_host_api::IntegrityReport| {
        report
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    };
    // Randomised power-on banks are machine-altering, as their schema row says.
    let seeded = report(Config {
        boot_banks: BootBanks::Seeded,
        ..Config::default()
    });
    assert!(altering(&seeded));
    assert!(
        seeded
            .options
            .contains(&("a2600_boot_banks".into(), "Seeded".into()))
    );
    // A non-stock TIA revision is a Configuration (ADR-0020, "Options and
    // claims"): the report records it, and only the claim gate refuses it.
    let revision = Revision {
        slow_pf: true,
        ..Revision::default()
    };
    let non_stock = report(Config {
        revision,
        ..Config::default()
    });
    assert!(!altering(&non_stock));
    assert!(
        non_stock
            .options
            .contains(&("a2600_revision".into(), format!("{revision:?}")))
    );
    assert!(report(Config::default()).enhancements.is_empty());
}

#[test]
fn the_run_ahead_setter_and_the_live_option_agree_under_a_claim() {
    let mut session = boot(kernel(false));
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    session.set_run_ahead(NonZeroU8::new(1));
    assert_eq!(session.run_ahead(), None, "a claim admits no prediction");
    assert_eq!(
        option(&mut session, A2600_RUN_AHEAD_KEY, "1"),
        Err(EventError::Refused)
    );
    assert_eq!(session.run_ahead(), None);
    session.leave_integrity_claim();
    assert_eq!(session.active_integrity_claim(), None);
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
    session.set_run_ahead(NonZeroU8::new(2));
    assert_eq!(session.run_ahead(), NonZeroU8::new(2));
    // Turning prediction off stays allowed while a claim is held.
    let mut fresh = boot(kernel(false));
    fresh
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    fresh.set_run_ahead(None);
    assert_eq!(fresh.run_ahead(), None);
    assert_eq!(
        fresh.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
}

#[test]
fn gate_p_conformance_a2600() {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = boot(kernel(false));
        assert!(s.configure_rewind(1 << 20, 8));
        s.set_run_ahead(NonZeroU8::new(1));
        s.enter_integrity_claim(claim).unwrap();
        assert_eq!(s.active_integrity_claim(), Some(claim));
        assert_eq!(s.run_ahead(), None);
        assert_eq!(s.rewind_storage(), (0, 0, false));
        let mut saved = crate::state::Buffer(Vec::new());
        assert_eq!(
            s.save_state(StateContext::SameBinary, &mut saved),
            Ok(top_host_api::StateToken::Unmanaged)
        );
        assert_eq!(
            s.load_state(StateContext::SameBinary, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert!(!s.configure_rewind(1 << 20, 8));
        assert_eq!(
            option(&mut s, A2600_RUN_AHEAD_KEY, "1"),
            Err(EventError::Refused)
        );
        assert!(!s.set_cheats(ram_cheat(0x80, 1)).ram);
        assert_eq!(s.active_integrity_claim(), Some(claim));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        s.load_state(StateContext::SameBinary, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }

    let mut mode = boot(kernel(false));
    mode.set_integrity_mode(true).unwrap();
    assert_eq!(
        mode.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    mode.set_integrity_mode(false).unwrap();
    assert_eq!(mode.active_integrity_claim(), None);
    assert_eq!(
        mode.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}

#[test]
fn run_ahead_predicts_with_the_cheats_on() {
    // `kernel(true)` alternates 262 and 362 lines by the parity of `$80`,
    // which it increments once a field. The cheat pins `$80` to an even
    // value at the start of every field, so each field the program runs is
    // the odd, long one. A prediction that skipped the cheat would show the
    // other parity after a retained field.
    let shown = |cheat: bool, depth: u8| {
        let mut session = boot(kernel(true));
        if cheat {
            session.set_cheats(ram_cheat(0x80, 0x40));
        }
        session.set_run_ahead(NonZeroU8::new(depth));
        // The first fields start from power-on and are not complete.
        (0..10)
            .map(|_| lines(&run(&mut session)))
            .skip(2)
            .collect::<Vec<_>>()
    };
    for depth in [1, 2] {
        let cheated = shown(true, depth);
        assert!(
            cheated.iter().all(|&n| n == 362),
            "depth {depth}: {cheated:?}"
        );
    }
    // Without the cheat the same program alternates, so the check can fail.
    let free = shown(false, 1);
    assert!(free.contains(&262) && free.contains(&362), "{free:?}");
}

#[test]
fn rewind_replays_the_same_fields_with_the_cheats_on() {
    let mut session = boot(kernel(true));
    session.set_cheats(ram_cheat(0x80, 0x40));
    assert!(session.enable_rewind(64 << 20));
    let history: Vec<_> = (0..9)
        .map(|_| {
            let f = run(&mut session);
            (f.hash, f.digests, f.cut)
        })
        .collect();
    assert!(session.rewind_available() >= 4);
    session.rewind(4).unwrap();
    assert_eq!(session.cut(), history[4].2);
    assert_eq!(session.state_hash().unwrap(), history[4].0);
    // The cheats belong to the session, not to the rewound state.
    assert!(!session.cheats().is_empty());
    for (field, want) in history.iter().enumerate().skip(5) {
        let f = run(&mut session);
        assert_eq!((f.hash, f.digests, f.cut), *want, "field {field}");
    }
}

#[test]
fn a_loaded_state_continues_under_the_session_cheats() {
    let mut original = boot(kernel(true));
    original.set_cheats(ram_cheat(0x80, 0x40));
    for _ in 0..3 {
        run(&mut original);
    }
    let file = bytes(&mut original, StateContext::File);
    let mut copy = boot(kernel(true));
    copy.set_cheats(ram_cheat(0x80, 0x40));
    copy.load_state(StateContext::File, StateSource::Bytes(&file))
        .unwrap();
    assert!(!copy.cheats().is_empty());
    // The same state loaded into a session without the cheat leaves the
    // cheats off: the program then runs the other parity.
    let mut bare = boot(kernel(true));
    bare.load_state(StateContext::File, StateSource::Bytes(&file))
        .unwrap();
    assert!(bare.cheats().is_empty());
    let (a, b, c) = (run(&mut original), run(&mut copy), run(&mut bare));
    assert_eq!((a.hash, a.digests, a.cut), (b.hash, b.digests, b.cut));
    assert_ne!(a.hash, c.hash);
    for _ in 0..3 {
        let (a, b) = (run(&mut original), run(&mut copy));
        assert_eq!((a.hash, a.digests, a.cut), (b.hash, b.digests, b.cut));
    }
}

// The debugger, on a call and a field kernel.

const CPU: top_host_api::SourceId = crate::debug::a2600::M6507;

/// `SEI CLD LDX #$FF TXS`, `JSR $F020`, then a jump to itself. The subroutine
/// at `$F020` loads 5, stores it at `$80`, reads it back and returns.
fn caller() -> Box<[u8]> {
    let mut a = Asm(Vec::new());
    a.raw(&[0x78, 0xd8, 0xa2, 0xff, 0x9a]);
    a.raw(&[0x20, 0x20, 0xf0]);
    a.raw(&[0x4c, 0x08, 0xf0]);
    a.0.resize(0x20, 0xea);
    a.raw(&[0xa9, 0x05, 0x85, 0x80, 0xa5, 0x80, 0x60]);
    a.image()
}

fn go_raw(session: &mut A2600Session, sink: &mut Sink) -> (RunOutcome, Option<Vec<u8>>) {
    let mut effects = Sink::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: sink,
        effects: &mut effects,
    };
    let outcome = session.run_frame(control(ExecutionPhase::Retained), &mut out);
    let picture = match &out.video {
        VideoOut::Software(frame) => Some(frame.pixels.to_vec()),
        _ => None,
    };
    (outcome, picture)
}

/// Run to the next stop.
pub(super) fn go(session: &mut A2600Session) -> StopReason {
    match go_raw(session, &mut Sink::default()).0 {
        RunOutcome::Stopped(reason) => reason,
        other @ RunOutcome::FrameDone => panic!("expected a stop, ran {other:?}"),
    }
}

fn pc_of(session: &A2600Session) -> u64 {
    register(session, "PC")
}

fn register(session: &A2600Session, name: &str) -> u64 {
    session
        .registers(CPU)
        .unwrap()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap()
        .value
}

pub(super) fn execute(pc: u32) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Instruction { pc },
    }
}

fn access(address: u64, kind: AccessKind, value: Option<u64>) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(crate::debug::a2600::BUS),
            addresses: address..=address,
            kind,
            lanes: u8::from(kind != AccessKind::Execute),
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn instruction() -> StepUnit {
    StepUnit::Instruction { master: CPU }
}

#[test]
fn an_execute_rule_stops_before_the_instruction_and_a_step_runs_it() {
    let mut session = boot(caller());
    let rule = session.set_rule(execute(0xf005)).unwrap();
    let stop = go(&mut session);
    assert_eq!(stop.stops.len(), 1);
    assert_eq!(stop.stops[0].rule_id, rule);
    assert_eq!(stop.stops[0].detail, StopDetail::Instruction { pc: 0xf005 });
    assert_eq!(
        stop.stops[0].location.as_ref().unwrap().bytes,
        [0x20, 0x20, 0xf0]
    );
    assert!(!stop.field_finalized);
    assert_eq!((pc_of(&session), register(&session, "S")), (0xf005, 0xff));
    // The 13-bit decode makes the mirrors one location: no second stop here.
    let armed = session.step(instruction()).unwrap();
    let after = go(&mut session);
    assert_eq!(after.stops.len(), 1);
    assert_eq!(after.stops[0].rule_id, armed);
    assert_eq!(after.stops[0].detail, StopDetail::Step(instruction()));
    assert_eq!((pc_of(&session), register(&session, "S")), (0xf020, 0xfd));
    assert!(!after.step_pending);
}

#[test]
fn a_rule_in_any_mirror_finds_the_same_instruction() {
    let mut session = boot(caller());
    session.set_rule(execute(0x1020)).unwrap();
    assert_eq!(
        go(&mut session).stops[0].detail,
        StopDetail::Instruction { pc: 0xf020 }
    );
}

#[test]
fn step_over_runs_a_call_and_step_out_leaves_it() {
    let mut session = boot(caller());
    let rule = session.set_rule(execute(0xf005)).unwrap();
    go(&mut session);
    session.clear_rule(rule).unwrap();
    session.step(StepUnit::Over { master: CPU }).unwrap();
    let stop = go(&mut session);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Step(StepUnit::Over { master: CPU })
    );
    assert_eq!((pc_of(&session), register(&session, "S")), (0xf008, 0xff));
    // The subroutine ran: its store is in RIOT RAM.
    let mut ram = [0];
    session.peek(crate::debug::a2600::RAM, 0, &mut ram).unwrap();
    assert_eq!(ram, [5]);

    let mut inside = boot(caller());
    inside.set_rule(execute(0xf024)).unwrap();
    go(&mut inside);
    assert_eq!(register(&inside, "S"), 0xfd);
    inside.step(StepUnit::Out { master: CPU }).unwrap();
    let stop = go(&mut inside);
    assert_eq!(
        stop.stops[0].detail,
        StopDetail::Step(StepUnit::Out { master: CPU })
    );
    assert_eq!((pc_of(&inside), register(&inside, "S")), (0xf008, 0xff));

    let mut to = boot(caller());
    let rule = to.set_rule(execute(0xf005)).unwrap();
    go(&mut to);
    to.clear_rule(rule).unwrap();
    to.step(StepUnit::RunTo {
        master: CPU,
        pc: 0xf026,
    })
    .unwrap();
    go(&mut to);
    assert_eq!(pc_of(&to), 0xf026);
}

#[test]
fn access_rules_see_reads_and_writes_with_their_value() {
    let mut session = boot(caller());
    session
        .set_rule(access(0x80, AccessKind::Write, Some(5)))
        .unwrap();
    let stop = go(&mut session);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            kind: AccessKind::Write,
            address: 0x80,
            value: Some(5),
            ..
        }
    ));
    // A write of another value does not match, and the read comes next.
    let mut other = boot(caller());
    other
        .set_rule(access(0x80, AccessKind::Write, Some(6)))
        .unwrap();
    other
        .set_rule(access(0x80, AccessKind::Read, None))
        .unwrap();
    let stop = go(&mut other);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Access {
            kind: AccessKind::Read,
            address: 0x80,
            value: Some(5),
            ..
        }
    ));
    // The execute kind of an access rule is an instruction start.
    let mut exec = boot(caller());
    exec.set_rule(access(0xf024, AccessKind::Execute, None))
        .unwrap();
    go(&mut exec);
    assert_eq!(pc_of(&exec), 0xf024);
}

#[test]
fn conditions_read_registers_beam_and_live_memory() {
    let conditional = |condition: &str| Rule {
        source: CPU,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(0xf024),
            options: RuleOptions {
                condition: Some(condition.into()),
                ..RuleOptions::default()
            },
        },
    };
    let mut session = boot(caller());
    let rule = session
        .set_rule(conditional(
            "cpu.A == 5 && peek8(a2600, $80) == 5 && scanline < 3 && cpu.S == $fd",
        ))
        .unwrap();
    let stop = go(&mut session);
    assert_eq!(stop.stops[0].rule_id, rule);
    assert_eq!(session.rule_status(rule).unwrap().matches, 1);

    let mut never = boot(caller());
    let rule = never.set_rule(conditional("cpu.A == 9")).unwrap();
    let (outcome, _) = go_raw(&mut never, &mut Sink::default());
    assert_eq!(outcome, RunOutcome::FrameDone);
    assert_eq!(never.rule_status(rule).unwrap().matches, 0);

    assert_eq!(
        never.set_rule(conditional("cpu.A ==")),
        Err(DebugError::InvalidCondition { offset: 8 })
    );
    // A division by zero disables the rule and records why.
    let mut broken = boot(caller());
    let rule = broken.set_rule(conditional("1 / 0")).unwrap();
    let (outcome, _) = go_raw(&mut broken, &mut Sink::default());
    assert_eq!(outcome, RunOutcome::FrameDone);
    let status = broken.rule_status(rule).unwrap();
    assert!(status.disabled);
    assert_eq!(status.unavailable, 1);
}

#[test]
fn rules_are_validated_and_refused_under_a_claim() {
    let mut session = boot(caller());
    assert_eq!(
        session.set_rule(execute(0x1_0000)),
        Err(DebugError::InvalidTarget)
    );
    let mut pre = access(0x80, AccessKind::Read, None);
    if let RuleSelector::Access { phase, .. } = &mut pre.selector {
        *phase = AccessPhase::Pre;
    }
    assert_eq!(session.set_rule(pre), Err(DebugError::Unsupported));
    let field = Rule {
        source: CPU,
        selector: RuleSelector::Field { index: 1 },
    };
    assert_eq!(session.set_rule(field), Err(DebugError::InvalidTarget));
    assert_eq!(session.clear_rule(99), Err(DebugError::UnknownRule));
    assert_eq!(
        session.step(StepUnit::Over {
            master: top_host_api::SourceId(0)
        }),
        Err(DebugError::InvalidTarget)
    );

    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(session.set_rule(execute(0xf005)), Err(DebugError::Refused));
    assert_eq!(session.step(instruction()), Err(DebugError::Refused));
    assert!(session.pause_handle().is_err());
    // Opening the debugger leaves the claim.
    session.set_integrity_mode(false).unwrap();
    assert!(session.active_integrity_claim().is_none());
    session.set_rule(execute(0xf005)).unwrap();
}

#[test]
fn the_listing_decodes_the_live_mapping() {
    let session = boot(caller());
    let rows = session.listing(CPU, 0xf020, 4).unwrap();
    let text: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(text, ["LDA #$05", "STA $80", "LDA $80", "RTS"]);
    let rows = session.listing(CPU, 0xf005, 2).unwrap();
    assert_eq!((rows[0].text.as_str(), rows[0].pc), ("JSR $F020", 0xf005));
    assert_eq!(rows[1].pc, 0xf008);
    assert_eq!(
        session.listing(CPU, 0x1_0000, 1),
        Err(DebugError::InvalidTarget)
    );
}

/// Fields of a kernel, with the stops of the armed rules resumed. Every field's
/// state, digests, cut and picture, and all the sound.
fn drive(session: &mut A2600Session, fields: usize) -> Driven {
    let mut sink = Sink::default();
    let mut done = Vec::new();
    let mut stops = 0;
    while done.len() < fields {
        let (outcome, picture) = go_raw(session, &mut sink);
        let finished = match &outcome {
            RunOutcome::FrameDone => true,
            RunOutcome::Stopped(reason) => {
                stops += reason.stops.len();
                reason.field_finalized
            }
        };
        if finished {
            done.push((
                (
                    session.state_hash().unwrap(),
                    session.digests(),
                    session.cut(),
                ),
                picture,
            ));
        }
    }
    assert!(stops > 0, "the rules never stopped");
    (done, sink.pcm)
}

type Field2 = (top_state::StateHash, Option<FrameDigests>, Time);
type Driven = (Vec<(Field2, Option<Vec<u8>>)>, Vec<(u64, [i16; 2])>);

#[test]
fn stops_leave_the_machine_the_pictures_and_the_sound_unchanged() {
    let mut plain = boot(kernel(true));
    let mut sink = Sink::default();
    let expected: Vec<_> = (0..4)
        .map(|_| {
            let field = run_with(&mut plain, ExecutionPhase::Retained, &mut sink);
            ((field.hash, field.digests, field.cut), field.picture)
        })
        .collect();

    let mut armed = boot(kernel(true));
    // The top of the frame loop, the VSYNC writes and the colour register.
    armed.set_rule(execute(0xf009)).unwrap();
    armed
        .set_rule(access(0x00, AccessKind::Write, None))
        .unwrap();
    armed
        .set_rule(access(u64::from(COLUPF), AccessKind::Write, None))
        .unwrap();
    let (fields, pcm) = drive(&mut armed, 4);
    assert_eq!(fields, expected);
    assert_eq!(pcm, sink.pcm);
}

#[test]
fn steps_by_line_and_beam_stop_on_their_clock() {
    let mut session = boot(kernel(false));
    session.step(StepUnit::Line).unwrap();
    let stop = go(&mut session);
    assert_eq!(session.cut().edge, LINE_TICKS);
    assert!(matches!(
        stop.stops[0].detail,
        StopDetail::Line { raster: 1 }
    ));
    let beam = session.beam().unwrap();
    assert_eq!((beam.line, beam.clock), (1, 0));
    session.step(StepUnit::Line).unwrap();
    go(&mut session);
    assert_eq!(session.cut().edge, 2 * LINE_TICKS);

    // The first field ends at the VSYNC fall in line 3, so line 2 is inside it.
    let mut beam = boot(kernel(false));
    let target = StepUnit::Beam(BeamTarget::Position {
        line: 2,
        clock: 100,
    });
    beam.step(target).unwrap();
    let stop = go(&mut beam);
    assert_eq!(stop.stops[0].detail, StopDetail::Step(target));
    assert_eq!(beam.cut().edge, 2 * LINE_TICKS + 100 * 45);
    let at = beam.beam().unwrap();
    assert_eq!((at.line, at.clock), (2, 100));
    assert_eq!(
        beam.step(StepUnit::Beam(BeamTarget::Position {
            line: 3,
            clock: 228
        })),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn line_steps_over_an_rsync_strobe_stop_at_clock_zero() {
    let mut session = boot(rsync_lines());
    let mut previous = session.cut().edge;
    for _ in 0..8 {
        session.step(StepUnit::Line).unwrap();
        let stop = go(&mut session);
        assert!(
            matches!(stop.stops[0].detail, StopDetail::Line { .. }),
            "{:?}",
            stop.stops
        );
        // The line end a step computed before the strobe moved: the step hands
        // control back at the strobe, computes it again, and stops at the wrap.
        assert_eq!(session.beam().unwrap().clock, 0);
        let edge = session.cut().edge;
        assert!(edge > previous && edge - previous <= 2 * LINE_TICKS);
        previous = edge;
    }

    // Stepping with RSYNC in the line changes nothing the run does: the field
    // that the steps interrupted ends where an uninterrupted one ends.
    let mut plain = boot(rsync_lines());
    let expected = run(&mut plain);
    let mut stepped = boot(rsync_lines());
    stepped.step(StepUnit::Line).unwrap();
    go(&mut stepped);
    stepped.step(StepUnit::Field).unwrap();
    let (outcome, picture) = go_raw(&mut stepped, &mut Sink::default());
    assert!(matches!(outcome, RunOutcome::Stopped(_)));
    assert_eq!(stepped.cut(), expected.cut);
    assert_eq!(stepped.digests(), expected.digests);
    assert_eq!(stepped.state_hash().unwrap(), expected.hash);
    assert_eq!(picture, expected.picture);
}

#[test]
fn a_run_to_wsync_stops_after_the_strobe_write() {
    let mut session = boot(kernel(false));
    let target = StepUnit::Beam(BeamTarget::Wsync);
    session.step(target).unwrap();
    let stop = go(&mut session);
    assert_eq!(stop.stops[0].detail, StopDetail::Step(target));
    // The first strobe is the first of the three VSYNC lines at `$F00D`.
    assert!(!stop.step_pending);
    assert!(session.cut().edge > 0);
}

#[test]
fn a_step_field_completes_the_field_a_line_step_interrupted() {
    let mut plain = boot(kernel(false));
    let expected = run(&mut plain);

    let mut session = boot(kernel(false));
    session.step(StepUnit::Line).unwrap();
    go(&mut session);
    session.step(StepUnit::Field).unwrap();
    let (outcome, picture) = go_raw(&mut session, &mut Sink::default());
    let RunOutcome::Stopped(stop) = outcome else {
        panic!("a step field ends in a stop");
    };
    assert!(stop.field_finalized);
    assert_eq!(stop.stops[0].detail, StopDetail::Step(StepUnit::Field));
    assert_eq!(session.cut(), expected.cut);
    assert_eq!(session.digests(), expected.digests);
    assert_eq!(session.state_hash().unwrap(), expected.hash);
    assert_eq!(picture, expected.picture);
}

#[test]
fn the_pause_handle_stops_a_run_at_the_cut_or_after_the_field() {
    let mut session = boot(kernel(false));
    let handle = session.pause_handle().unwrap();
    handle.request();
    let stop = go(&mut session);
    assert!(stop.stops.is_empty() && !stop.field_finalized);
    assert_eq!(session.cut().edge, 0);
    // Without a request the run goes on.
    let first = run(&mut session);
    handle.request_field_boundary();
    let (outcome, picture) = go_raw(&mut session, &mut Sink::default());
    let RunOutcome::Stopped(stop) = outcome else {
        panic!("a field pause ends in a stop");
    };
    assert!(stop.field_finalized && stop.stops.is_empty() && !stop.step_pending);
    assert!(picture.is_some());
    assert!(session.cut().edge > first.cut.edge);
}

#[test]
fn a_loaded_state_forgets_the_stopped_field() {
    let mut session = boot(kernel(false));
    let image = bytes(&mut session, StateContext::SameInstance);
    session.step(StepUnit::Line).unwrap();
    go(&mut session);
    assert!(session.partial.is_some());
    session
        .load_state(StateContext::SameInstance, StateSource::Bytes(&image))
        .unwrap();
    assert!(session.partial.is_none());
    assert!(!session.armed());
    assert_eq!(session.cut().edge, 0);
}

/// A one-channel 8-bit 8 kHz recording of eight samples.
fn short_tape() -> TapeMedia {
    let data = [255u8, 255, 0, 0, 255, 0, 255, 0];
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + u32::try_from(data.len()).unwrap()).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 1, 0]);
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 8, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    wav.extend_from_slice(&data);
    TapeMedia::Wav(wav.into())
}

fn supercharger() -> A2600Session {
    // A BIOS that spins on a NOP sled, so every field ends at the ceiling.
    let mut bios = vec![0xea; 2048];
    bios[0x7fc..0x7fe].copy_from_slice(&0xf800_u16.to_le_bytes());
    let config = Config {
        scheme: Scheme::Ar,
        ..Config::default()
    };
    A2600Session::new_supercharger(
        A2600Settings::new(config),
        &short_tape(),
        bios.into(),
        INSTANCE,
    )
    .unwrap()
}

/// A Supercharger whose BIOS spins at its reset target and loader entries, on
/// a one-load tape that marks RIOT RAM $81 and spins at $F104.
fn fast_supercharger(fast: bool) -> A2600Session {
    let mut bios = vec![0xea; 2048];
    for (offset, target) in [(0x5c1, 0xfdc1_u16), (0x000, 0xf800), (0x00a, 0xf80a)] {
        let [low, high] = target.to_le_bytes();
        bios[offset..offset + 3].copy_from_slice(&[0x4c, low, high]);
    }
    bios[0x7fc..0x7fe].copy_from_slice(&0xfdc1_u16.to_le_bytes());
    let program = top_core::a2600::cart::tape::test_program(
        0,
        0xf100,
        0x09,
        0x06,
        &[0xa9, 0xa5, 0x85, 0x81, 0x4c, 0x04, 0xf1],
    );
    let config = Config {
        scheme: Scheme::Ar,
        fast_tape_load: fast,
        ..Config::default()
    };
    A2600Session::new_supercharger(
        A2600Settings::new(config),
        &TapeMedia::A26(program.into()),
        bios.into(),
        INSTANCE,
    )
    .unwrap()
}

#[test]
fn the_fast_load_is_machine_altering_and_a_claim_refuses_it() {
    let mut session = fast_supercharger(true);
    assert!(matches!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
    assert!(
        session
            .integrity()
            .options
            .contains(&(A2600_FAST_LOAD_KEY.into(), "on".into()))
    );
    // The setting is fixed at power-on: a live change is refused under a claim
    // and unsupported otherwise.
    let change = |session: &mut A2600Session| {
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: A2600_FAST_LOAD_KEY.into(),
                value: "off".into(),
            },
        })
    };
    assert_eq!(change(&mut session), Err(EventError::Unsupported));
    // A stock Supercharger takes a claim, and the option off is no enhancement.
    let mut stock = fast_supercharger(false);
    assert!(stock.integrity().enhancements.is_empty());
    stock
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(change(&mut stock), Err(EventError::Refused));
}

#[test]
fn a_fast_load_session_replays_and_rewinds_to_the_same_hashes() {
    let mut recorder = fast_supercharger(true);
    recorder.begin_movie().unwrap();
    let mut expected = Vec::new();
    for _ in 0..4 {
        let field = run(&mut recorder);
        expected.push((field.hash, field.cut));
    }
    // The load ran: the guest marked RIOT RAM $81 after the loader cleared it.
    assert_eq!(recorder.system.a2600_peek(0x81), 0xa5);
    let movie = recorder.finish_movie().unwrap();
    let mut player = fast_supercharger(true);
    movie.restore_start(&mut player).unwrap();
    let mut cursor = 0;
    for (field, want) in expected.iter().enumerate() {
        movie.replay_due(&mut player, &mut cursor).unwrap();
        let got = run(&mut player);
        assert_eq!((got.hash, got.cut), *want, "field {field}");
    }
    // A session without the option is a different machine: it never takes the
    // recording, and it runs the real loader, which spins in the BIOS.
    let mut stock = fast_supercharger(false);
    assert!(movie.restore_start(&mut stock).is_err());
    run(&mut stock);
    assert!((0xfdc1..=0xfdc3).contains(&stock.system.a2600_registers().pc));
}

#[test]
fn a_supercharger_session_offers_the_deck_and_records_its_keys() {
    assert!(boot(jam()).media().is_none());
    let mut session = supercharger();
    {
        let deck = session.media().unwrap();
        assert_eq!(
            (deck.ejected(), deck.image_count(), deck.image_index()),
            (false, 1, 0)
        );
        assert_eq!(deck.set_ejected(true), Err(ControlError::Unsupported));
        // There is no second load to cue to.
        assert_eq!(deck.set_image_index(1), Err(ControlError::Refused));
        let status = deck.tape().unwrap();
        assert_eq!((status.loads, status.length, status.rate), (1, 8, 8_000));
        assert!(!status.playing);
    }
    run(&mut session);
    session.begin_movie().unwrap();
    session.media().unwrap().tape_key(TapeKey::Play).unwrap();
    let recorded = run(&mut session);
    assert!(session.media().unwrap().tape().unwrap().playing);
    let movie = session.finish_movie().unwrap();
    assert_eq!(movie.events.len(), 1);
    assert_eq!(
        movie.events[0].event.kind,
        HostEventKind::AtariTape(TapeKey::Play)
    );
    // A replay presses the key at the same tick and ends in the same state.
    let mut player = supercharger();
    movie.restore_start(&mut player).unwrap();
    let mut cursor = 0;
    movie.replay_due(&mut player, &mut cursor).unwrap();
    let replayed = run(&mut player);
    assert_eq!((replayed.hash, replayed.cut), (recorded.hash, recorded.cut));
}

/// `testroms/a2600/beam.s` assembled with ca65, without the fill and the vectors.
/// One shared expression (`beam_code.in`) feeds this test and the event viewer test
/// in `top-ui`; the image checksum is in `SHA256SUMS`.
const BEAM_CODE: &[u8] = include!("../../../../testroms/a2600/beam_code.in");

fn beam() -> Box<[u8]> {
    Asm(BEAM_CODE.to_vec()).image()
}

#[test]
fn the_event_viewer_places_each_chip_access_on_its_colour_clock() {
    use top_host_api::A2600Region;
    let mut session = boot(beam());
    assert_eq!(session.a2600_events_tracking(), Some(false));
    assert_eq!(session.a2600_events_view(), Err(DebugError::Unavailable));
    session.set_a2600_events(true).unwrap();
    for _ in 0..3 {
        run(&mut session);
    }
    let view = session.a2600_events_view().unwrap();
    let field = view
        .fields
        .iter()
        .rev()
        .find(|field| field.field_index.is_some() && field.complete)
        .expect("a finished field");
    // The kernel lines of the fixture: a write lands on the colour clock after
    // its CPU cycle, which is three clocks per cycle.
    let signature = [
        ("COLUBK", 18),
        ("COLUPF", 33),
        ("SWCHB", 45),
        ("TIM64T", 57),
        ("WSYNC", 72),
    ];
    let matching: Vec<_> = field
        .lines
        .iter()
        .filter(|line| {
            let on_line: Vec<_> = field
                .events
                .iter()
                .filter(|event| event.line == line.line)
                .map(|event| (event.register().unwrap_or(""), event.clock))
                .collect();
            on_line == signature
        })
        .collect();
    // Nine kernel lines start with the loop's branch. The tenth is the first,
    // which follows the setup, and may be cut by the field.
    assert!(matching.len() >= 8, "{} lines match", matching.len());
    for line in matching {
        assert_eq!(
            (line.cycles, line.clocks, line.wsync, line.held()),
            (24, Some(228), true, Some(52))
        );
        assert_eq!(line.region, A2600Region::Kernel);
    }
    let regions = field.regions();
    assert_eq!(regions.len(), 4);
    let kernel = regions
        .iter()
        .find(|total| total.region == A2600Region::Kernel)
        .unwrap();
    assert_eq!(kernel.lines, 10);
    // Turning capture off releases the history.
    session.set_a2600_events(false).unwrap();
    assert_eq!(session.a2600_events_view(), Err(DebugError::Unavailable));
}

#[test]
fn a_power_cycle_restarts_the_event_history() {
    let mut session = boot(beam());
    session.set_a2600_events(true).unwrap();
    run(&mut session);
    run(&mut session);
    let before = session.a2600_events_view().unwrap().epoch;
    session.reset(ResetKind::PowerOn).unwrap();
    run(&mut session);
    let after = session.a2600_events_view().unwrap();
    assert_ne!(after.epoch, before);
    assert!(after.fields.iter().all(|field| field.lines.len() < 700));
}

#[test]
fn capturing_events_never_changes_the_machine() {
    let mut plain = boot(beam());
    let mut watched = boot(beam());
    watched.set_a2600_events(true).unwrap();
    for _ in 0..3 {
        let (a, b) = (run(&mut plain), run(&mut watched));
        assert_eq!((a.hash, a.cut), (b.hash, b.cut));
    }
}

/// Edits, freezes, search and last-writer tracking (`docs/debug-mutation.md` §4.4).
mod edits {
    use super::*;
    use crate::debug::a2600::{BUS, CART_RAM, RAM, RIOT, ROM, TIA_WRITES};
    use top_host_api::{
        LastWriter, MemorySearchEndian, MemorySearchFormat, MemorySearchInitial,
        MemorySearchRefinement, MemorySearchRequest, MemorySearchSignedness, MemorySearchWidth,
        MutationChange, MutationOrigin, RegisterPoke, WriterOrigin,
    };

    /// Stopped before `LDA $80` with the 5 that the subroutine stored there, and no
    /// rule left armed.
    fn at_load() -> A2600Session {
        let mut session = boot(caller());
        let rule = session.set_rule(execute(0xf024)).unwrap();
        go(&mut session);
        session.clear_rule(rule).unwrap();
        session
    }

    fn ram(session: &A2600Session) -> Vec<u8> {
        let mut bytes = vec![0; 0x80];
        session.peek(RAM, 0, &mut bytes).unwrap();
        bytes
    }

    fn byte_search(initial: MemorySearchInitial) -> MemorySearchRequest {
        MemorySearchRequest {
            space: RAM,
            address: 0,
            len: 0x80,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Big,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial,
        }
    }

    #[test]
    fn an_edit_lands_in_ram_and_the_next_instruction_reads_it() {
        let mut session = at_load();
        assert_eq!(ram(&session)[0], 5);
        assert_eq!(session.outside_writes(), 0);
        session.edit_memory(RAM, 0, &[9]).unwrap();
        assert_eq!(ram(&session)[0], 9);
        assert_eq!(session.outside_writes(), 1);
        // The same bytes again change nothing and count nothing.
        session.edit_memory(RAM, 0, &[9]).unwrap();
        assert_eq!(session.outside_writes(), 1);
        // A logical write resolves through the 13-bit decode to the same storage.
        session.edit_memory(BUS, 0x1080, &[3]).unwrap_err();
        session.edit_memory(BUS, 0x0180, &[4]).unwrap();
        assert_eq!(ram(&session)[0], 4);
        session.step(instruction()).unwrap();
        go(&mut session);
        assert_eq!(register(&session, "A"), 4);
    }

    #[test]
    fn a_register_poke_redirects_the_next_instruction() {
        let mut session = at_load();
        let poke = |name, value| RegisterPoke {
            master: CPU,
            name,
            value,
        };
        session.poke_register(poke("A", 0x42)).unwrap();
        assert_eq!(register(&session, "A"), 0x42);
        // Skip `LDA $80` and run the `RTS` after it, which returns to the loop.
        session.poke_register(poke("PC", 0xf026)).unwrap();
        assert_eq!(session.outside_writes(), 2);
        session.step(instruction()).unwrap();
        go(&mut session);
        assert_eq!((pc_of(&session), register(&session, "S")), (0xf008, 0xff));
        assert_eq!(register(&session, "A"), 0x42);
        // A value wider than its register, an unknown name and another CPU are refused.
        assert_eq!(
            session.poke_register(poke("A", 0x100)),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            session.poke_register(RegisterPoke {
                master: top_host_api::SourceId(9),
                name: "A",
                value: 1,
            }),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            session.poke_register(poke("Z", 1)),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(session.outside_writes(), 2);
    }

    #[test]
    fn a_pc_poke_at_a_granted_fetch_is_not_seen_by_rules_at_the_new_address() {
        let mut session = at_load();
        session
            .poke_register(RegisterPoke {
                master: CPU,
                name: "PC",
                value: 0xf026,
            })
            .unwrap();
        // The `RTS` runs, because the fetch reads `PC` when it strobes, but the event
        // that announced the fetch named the old address and is not raised again.
        session.set_rule(execute(0xf026)).unwrap();
        run(&mut session);
        assert_eq!(register(&session, "S"), 0xff);
    }

    #[test]
    fn a_register_poke_inside_an_instruction_is_refused_and_changes_nothing() {
        let mut session = boot(caller());
        // Just after the operand fetch of `STA $80`: the instruction is in flight.
        session
            .set_rule(access(0xf023, AccessKind::Read, None))
            .unwrap();
        go(&mut session);
        let poke = RegisterPoke {
            master: CPU,
            name: "A",
            value: 1,
        };
        assert_eq!(session.poke_register(poke), Err(DebugError::Unavailable));
        assert_eq!(session.outside_writes(), 0);
        assert_eq!(register(&session, "A"), 5);
    }

    #[test]
    fn refusals_apply_nothing_and_count_nothing() {
        let mut session = at_load();
        let before = ram(&session);
        for (space, address, bytes, error) in [
            (ROM, 0, vec![1], DebugError::Refused),
            (TIA_WRITES, 0, vec![1], DebugError::Refused),
            (RIOT, 0, vec![1], DebugError::Refused),
            // The TIA, the RIOT registers and the cartridge window are ports.
            (BUS, 0x0000, vec![1], DebugError::Refused),
            (BUS, 0x0280, vec![1], DebugError::Refused),
            (BUS, 0x1000, vec![1], DebugError::Refused),
            // One refused byte refuses the whole range, even after a RAM byte.
            (BUS, 0x00ff, vec![1, 2], DebugError::Refused),
            (BUS, 0xffff, vec![1, 2], DebugError::InvalidTarget),
            (RAM, 0x7f, vec![1, 2], DebugError::InvalidTarget),
            // This cartridge has no RAM.
            (CART_RAM, 0, vec![1], DebugError::InvalidTarget),
            (AddressSpace(99), 0, vec![1], DebugError::Unsupported),
        ] {
            assert_eq!(
                session.edit_memory(space, address, &bytes),
                Err(error),
                "{space:?} {address:#x}"
            );
        }
        assert_eq!(ram(&session), before);
        assert_eq!(session.outside_writes(), 0);
        assert!(session.mutation_transcript().unwrap().entries.is_empty());
    }

    #[test]
    fn undo_and_redo_follow_the_head_until_the_machine_runs() {
        let mut session = at_load();
        session.edit_memory(RAM, 0, &[9]).unwrap();
        let log = session.mutation_transcript().unwrap();
        assert!(log.can_undo && !log.can_redo);
        assert_eq!(log.entries.len(), 1);
        assert_eq!(log.entries[0].origin, MutationOrigin::UserEdit);
        assert!(matches!(
            &log.entries[0].changes[..],
            [MutationChange::Memory { space, address: 0, before, after }]
                if *space == RAM && before == &[5] && after == &[9]
        ));
        session.undo_mutation().unwrap();
        assert_eq!(ram(&session)[0], 5);
        let log = session.mutation_transcript().unwrap();
        assert!(!log.can_undo && log.can_redo);
        session.redo_mutation().unwrap();
        assert_eq!(ram(&session)[0], 9);
        // The guest may have changed the bytes, so a run makes the entries historical.
        session.step(instruction()).unwrap();
        go(&mut session);
        let log = session.mutation_transcript().unwrap();
        assert!(!log.can_undo && !log.can_redo);
        assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    }

    #[test]
    fn a_freeze_reasserts_its_bytes_at_each_field_start() {
        let mut session = boot(caller());
        run(&mut session);
        assert_eq!(ram(&session)[0], 5);
        assert_eq!(
            session.add_freeze(BUS, 0x80, 1),
            Err(DebugError::Refused),
            "a logical range would follow bank changes"
        );
        assert_eq!(
            session.add_freeze(RAM, 0x7f, 2),
            Err(DebugError::InvalidTarget)
        );
        let id = session.add_freeze(RAM, 0, 1).unwrap();
        // Admission changes and counts nothing.
        assert_eq!(session.outside_writes(), 0);
        session.edit_memory(RAM, 0, &[9]).unwrap();
        run(&mut session);
        assert_eq!(ram(&session)[0], 5, "the freeze put its byte back");
        assert_eq!(session.outside_writes(), 2);
        let log = session.mutation_transcript().unwrap();
        assert_eq!(log.entries.last().unwrap().origin, MutationOrigin::Freeze);
        // A field that finds the bytes equal counts nothing.
        run(&mut session);
        assert_eq!(session.outside_writes(), 2);
        session.remove_freeze(id).unwrap();
        assert!(session.freezes().is_empty());
        assert_eq!(session.remove_freeze(id), Err(DebugError::InvalidTarget));
    }

    /// A 3E cartridge: four banks of 2 KiB and the fixed bank that holds the code,
    /// with 32 KiB of RAM behind the select writes.
    fn cart_ram_session() -> A2600Session {
        let mut image = vec![0xea; 5 * 2048];
        // `JMP $F800` and the vectors of the fixed bank.
        image[0x2000..0x2003].copy_from_slice(&[0x4c, 0x00, 0xf8]);
        for vector in image[0x2000 + 0x7fa..].chunks_exact_mut(2) {
            vector.copy_from_slice(&0xf800_u16.to_le_bytes());
        }
        let settings = A2600Settings {
            crop: Crop::Layout(Layout::Hz60),
            ..A2600Settings::new(Config {
                scheme: top_core::a2600::Scheme::ThreeE,
                ..Config::default()
            })
        };
        A2600Session::new(settings, image.into(), None, INSTANCE).unwrap()
    }

    #[test]
    fn a_reassertion_of_several_chunks_counts_and_undoes_as_one_edit() {
        let mut session = cart_ram_session();
        let frozen = session.system.a2600_cart_ram()[..5000].to_vec();
        session.add_freeze(CART_RAM, 0, 5000).unwrap();
        // Two edits that move more than 4096 bytes away from the frozen image.
        session.edit_memory(CART_RAM, 0, &[0xaa; 4096]).unwrap();
        session.edit_memory(CART_RAM, 4096, &[0xbb; 904]).unwrap();
        assert_eq!(session.outside_writes(), 2);
        let edited = session.system.a2600_cart_ram()[..5000].to_vec();
        assert_ne!(edited, frozen);

        session.reassert_freezes();
        assert_eq!(session.system.a2600_cart_ram()[..5000], frozen[..]);
        // One accounting update, and a transcript entry per 4096 changed bytes.
        assert_eq!(session.outside_writes(), 3);
        let log = session.mutation_transcript().unwrap();
        let chunks: Vec<_> = log
            .entries
            .iter()
            .filter(|entry| entry.origin == MutationOrigin::Freeze)
            .collect();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[1].seq, chunks[0].seq + 1);
        assert!(log.can_undo && !log.can_redo);

        // Undo puts back both chunks, not the last one alone.
        session.undo_mutation().unwrap();
        assert_eq!(session.system.a2600_cart_ram()[..5000], edited[..]);
        assert_eq!(session.outside_writes(), 4);
        let log = session.mutation_transcript().unwrap();
        assert!(!log.can_undo && log.can_redo);
        session.redo_mutation().unwrap();
        assert_eq!(session.system.a2600_cart_ram()[..5000], frozen[..]);
        assert_eq!(session.outside_writes(), 5);
        // A redo undoes like any entry, and an undone head offers no second undo.
        session.undo_mutation().unwrap();
        assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    }

    #[test]
    fn a_freeze_arms_the_probe_and_a_search_does_not() {
        use top_host_api::{
            MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
            MemorySearchSignedness, MemorySearchWidth, Probe as _,
        };

        let mut session = boot(caller());
        assert!(!session.armed());
        let request = MemorySearchRequest {
            space: RAM,
            address: 0,
            len: 32,
            format: MemorySearchFormat {
                width: MemorySearchWidth::Byte,
                endian: MemorySearchEndian::Little,
                signedness: MemorySearchSignedness::Unsigned,
            },
            initial: MemorySearchInitial::Unknown,
        };
        session.memory_search_start(request).unwrap();
        assert!(session.memory_search_page(0, 1).is_ok());
        assert!(!session.armed());

        let id = session.add_freeze(RAM, 0, 1).unwrap();
        assert!(session.armed());
        run(&mut session);
        assert!(session.armed());
        session.remove_freeze(id).unwrap();
        assert!(!session.armed());
    }

    #[test]
    fn a_power_cycle_drops_the_search_and_the_undo_head() {
        let mut session = boot(caller());
        run(&mut session);
        session
            .memory_search_start(byte_search(MemorySearchInitial::Unknown))
            .unwrap();
        session.edit_memory(RAM, 0, &[9]).unwrap();
        assert!(session.mutation_transcript().unwrap().can_undo);
        session.reset(ResetKind::PowerOn).unwrap();
        // The reboot re-seeds the RAM: the sample and the entry describe the old boot.
        let log = session.mutation_transcript().unwrap();
        assert!(!log.can_undo && !log.can_redo);
        assert_eq!(log.entries.len(), 1);
        assert_eq!(
            session.memory_search_refine(MemorySearchRefinement::Changed),
            Err(DebugError::Unavailable)
        );
        assert_eq!(session.undo_mutation(), Err(DebugError::Unavailable));
    }

    #[test]
    fn a_search_refines_over_samples_and_freezes_a_current_result() {
        let mut session = at_load();
        let first = session
            .memory_search_start(byte_search(MemorySearchInitial::Unknown))
            .unwrap();
        assert_eq!(first.total, 0x80);
        session.edit_memory(RAM, 0, &[7]).unwrap();
        let second = session
            .memory_search_refine(MemorySearchRefinement::Changed)
            .unwrap();
        assert_eq!(second.total, 1);
        let page = session.memory_search_page(0, 8).unwrap();
        assert_eq!((page.rows[0].address, page.rows[0].value), (0, 7));
        assert_eq!(
            session.freeze_memory_search_result(&first.revision, 0),
            Err(DebugError::Unavailable),
            "a result from an earlier sample is stale"
        );
        session
            .freeze_memory_search_result(&second.revision, 0)
            .unwrap();
        assert_eq!(session.freezes()[0].bytes, [7]);
        session.memory_search_clear().unwrap();
        assert_eq!(
            session.memory_search_page(0, 8),
            Err(DebugError::Unavailable)
        );
        // A cartridge without RAM has nothing to search.
        let mut request = byte_search(MemorySearchInitial::Unknown);
        request.space = CART_RAM;
        assert_eq!(
            session.memory_search_start(request),
            Err(DebugError::Unavailable)
        );
    }

    #[test]
    fn last_writer_names_the_instruction_and_never_an_edit() {
        let mut session = boot(caller());
        assert_eq!(session.last_writer_tracking(), Some(false));
        assert_eq!(
            session.peek(TIA_WRITES, 0, &mut [0]),
            Err(DebugError::Unavailable),
            "the shadow needs the tracker"
        );
        session.set_last_writer_tracking(true).unwrap();
        assert_eq!(session.last_writer_tracking(), Some(true));
        run(&mut session);
        let Ok(LastWriter::Covered { write, .. }) = session.last_writer(RAM, 0) else {
            panic!("the subroutine wrote `$80`");
        };
        assert_eq!(write.origin, WriterOrigin::Instruction { pc: 0xf022 });
        assert_eq!((write.source, write.value), (CPU, 5));
        assert!(matches!(
            session.last_writer(RAM, 1),
            Ok(LastWriter::UnknownBeforeCoverage { .. })
        ));
        assert_eq!(
            session.last_writer_storage(BUS, 0x0180),
            Some((RAM, 0)),
            "the stack page mirrors RIOT RAM"
        );
        assert_eq!(session.last_writer_storage(BUS, 0x1000), None);
        // An edit is not a write of the program.
        session.edit_memory(RAM, 0, &[9]).unwrap();
        let Ok(LastWriter::Covered { write, .. }) = session.last_writer(RAM, 0) else {
            panic!("still covered");
        };
        assert_eq!(write.value, 5);
        // The shadow reads once tracking is on.
        let mut shadow = [0xff; 4];
        session.peek(TIA_WRITES, 0, &mut shadow).unwrap();
    }

    #[test]
    fn tracking_leaves_the_machine_where_an_untracked_run_leaves_it() {
        let mut plain = boot(caller());
        let mut tracked = boot(caller());
        tracked.set_last_writer_tracking(true).unwrap();
        for _ in 0..3 {
            assert_eq!(run(&mut plain).hash, run(&mut tracked).hash);
        }
        tracked.set_last_writer_tracking(false).unwrap();
        assert_eq!(run(&mut plain).hash, run(&mut tracked).hash);
    }

    #[test]
    fn the_riot_registers_and_the_spaces_are_named() {
        let session = boot(caller());
        assert_eq!(session.memory_len(RIOT), Some(8));
        assert_eq!(session.memory_len(TIA_WRITES), Some(0x40));
        assert_eq!(session.memory_len(RAM), Some(0x80));
        assert!(session.address_spaces().iter().any(|&(id, _)| id == RIOT));
        let mut registers = [0; 8];
        session.peek(RIOT, 0, &mut registers).unwrap();
        assert_eq!(
            session.peek(RIOT, 0, &mut [0; 9]),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(session.editable_spaces(), [RAM]);
    }

    #[test]
    fn a_claim_refuses_edits_and_entering_one_drops_freezes_and_tracking() {
        let mut session = boot(caller());
        session.add_freeze(RAM, 0, 1).unwrap();
        session.set_last_writer_tracking(true).unwrap();
        session.set_integrity_mode(true).unwrap();
        assert!(session.freezes().is_empty());
        assert_eq!(session.last_writer_tracking(), Some(false));
        assert_eq!(session.edit_memory(RAM, 0, &[1]), Err(DebugError::Refused));
        assert_eq!(
            session.poke_register(RegisterPoke {
                master: CPU,
                name: "A",
                value: 1,
            }),
            Err(DebugError::Refused)
        );
        assert_eq!(session.add_freeze(RAM, 0, 1), Err(DebugError::Refused));
        assert_eq!(session.mutation_transcript(), None);
    }

    #[test]
    fn an_edit_ends_a_recording_and_the_cold_boot_timeline() {
        let mut session = boot(caller());
        session.begin_movie().unwrap();
        assert!(session.movie.is_some());
        run(&mut session);
        session.edit_memory(RAM, 0, &[9]).unwrap();
        assert!(session.movie.is_none());
        assert_eq!(
            session.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
    }
}

/// Trace, Code/Data Logger and profiler (`docs/debug-atari-2600.md`).
mod collectors {
    use super::*;
    use crate::debug::a2600::{RAM, ROM};
    use top_core::a2600::Scheme;
    use top_host_api::{
        CdlConfig, CdlFlags, ProfileAddress, TraceConfig, TraceCpuMask, TraceRegisters,
    };

    fn trace_config(registers: bool) -> TraceConfig {
        TraceConfig {
            capacity: 64,
            cpus: TraceCpuMask::M6507,
            capture_registers: registers,
        }
    }

    fn cdl_config() -> CdlConfig {
        CdlConfig {
            cpus: TraceCpuMask::M6507,
        }
    }

    /// `caller()` stopped before its `JMP $F008`, the first instruction after the return.
    fn at_loop(session: &mut A2600Session) {
        session.set_rule(execute(0xf008)).unwrap();
        go(session);
    }

    fn flags(session: &A2600Session, space: AddressSpace, offset: u64) -> CdlFlags {
        session.cdl_read(space, offset, 1).unwrap()[0]
    }

    /// Two 4 KiB banks. Each starts with `LDA $1FF9` (select bank 1) and `JMP $F010`.
    /// Bank 1 has `NOP` and a `JMP` to itself at `$F010`, bank 0 has `JAM`.
    fn banked() -> A2600Session {
        let mut image = vec![0xea_u8; 8192];
        for bank in 0..2 {
            let base = bank * 4096;
            image[base..base + 6].copy_from_slice(&[0xad, 0xf9, 0x1f, 0x4c, 0x10, 0xf0]);
            image[base + 0xffc..base + 0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        }
        image[0x10] = 0x02;
        image[0x1010..0x1014].copy_from_slice(&[0xea, 0x4c, 0x10, 0xf0]);
        let config = Config {
            scheme: Scheme::F8,
            ..Config::default()
        };
        let settings = A2600Settings {
            config,
            ..settings()
        };
        A2600Session::new(settings, image.into(), None, INSTANCE).unwrap()
    }

    #[test]
    fn a_trace_keeps_each_instruction_once_with_its_bytes_and_registers() {
        let mut session = boot(caller());
        assert_eq!(session.trace_cpus(), TraceCpuMask::M6507);
        assert_eq!(
            session.default_trace_config().unwrap().cpus,
            TraceCpuMask::M6507
        );
        session.set_trace_logging(Some(trace_config(true))).unwrap();
        assert_eq!(session.trace_config(), Some(trace_config(true)));
        assert!(session.armed());
        at_loop(&mut session);
        let view = session.trace_log().unwrap();
        // The stop replays the pass up to its cut, which must record nothing twice.
        let pcs: Vec<_> = view.entries.iter().map(|e| e.pc).collect();
        assert_eq!(
            pcs,
            [
                0xf000, 0xf001, 0xf002, 0xf004, 0xf005, 0xf020, 0xf022, 0xf024, 0xf026
            ]
        );
        assert_eq!(view.total_recorded, 9);
        assert!(view.entries.iter().all(|e| e.source == CPU));
        let seqs: Vec<_> = view.entries.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, (0..9).collect::<Vec<_>>());
        assert!(
            view.entries
                .windows(2)
                .all(|w| w[0].cut.edge < w[1].cut.edge)
        );
        let at = |pc| view.entries.iter().find(|e| e.pc == pc).unwrap();
        assert_eq!(at(0xf005).instruction_bytes(), [0x20, 0x20, 0xf0]);
        assert_eq!(at(0xf004).instruction_bytes(), [0x9a]);
        // The registers an instruction sees: `TXS` after `LDX #$FF`, `LDA $80` after the
        // subroutine stored the 5 and the call pushed the return address.
        let Some(TraceRegisters::Mos6502 { x, .. }) = at(0xf004).registers else {
            panic!("registers were asked for");
        };
        assert_eq!(x, 0xff);
        let Some(TraceRegisters::Mos6502 { a, s, .. }) = at(0xf024).registers else {
            panic!("registers were asked for");
        };
        assert_eq!((a, s), (5, 0xfd));
    }

    #[test]
    fn a_trace_without_registers_and_the_ring_bound() {
        let mut session = boot(caller());
        let mut config = trace_config(false);
        config.capacity = 4;
        session.set_trace_logging(Some(config)).unwrap();
        at_loop(&mut session);
        let view = session.trace_log().unwrap();
        assert_eq!(view.entries.len(), 4);
        assert_eq!((view.total_recorded, view.dropped), (9, 5));
        assert!(view.entries.iter().all(|e| e.registers.is_none()));
        assert_eq!(view.entries[3].pc, 0xf026);
        let epoch = view.epoch;
        session.clear_trace_log().unwrap();
        let view = session.trace_log().unwrap();
        assert!(view.entries.is_empty());
        assert_ne!(view.epoch, epoch);
        // Only the 6507 can be traced, and a bad capacity is refused.
        let mut other = trace_config(false);
        other.cpus = TraceCpuMask::BOTH;
        assert_eq!(
            session.set_trace_logging(Some(other)),
            Err(DebugError::InvalidTarget)
        );
        other = trace_config(false);
        other.capacity = 0;
        assert_eq!(
            session.set_trace_logging(Some(other)),
            Err(DebugError::InvalidTarget)
        );
        session.set_trace_logging(None).unwrap();
        assert_eq!(session.trace_config(), None);
        assert!(session.trace_log().unwrap().config.is_none());
        assert_eq!(session.clear_trace_log(), Err(DebugError::Unavailable));
    }

    #[test]
    fn the_logger_classifies_code_operands_and_data_per_storage_byte() {
        let mut session = boot(caller());
        assert_eq!(session.cdl_config(), None);
        assert!(session.cdl_summary().unwrap().config.is_none());
        assert_eq!(
            session.set_cdl_logging(Some(CdlConfig {
                cpus: TraceCpuMask::BOTH
            })),
            Err(DebugError::InvalidTarget)
        );
        session.set_cdl_logging(Some(cdl_config())).unwrap();
        assert_eq!(session.cdl_config(), Some(cdl_config()));
        at_loop(&mut session);
        let code = |offset| flags(&session, ROM, offset);
        assert_eq!(code(0x000), CdlFlags::CODE);
        assert_eq!(code(0x003), CdlFlags::OPERAND);
        assert_eq!(code(0x005), CdlFlags::CODE);
        assert_eq!(code(0x006), CdlFlags::OPERAND);
        assert_eq!(code(0x020), CdlFlags::CODE);
        assert_eq!(code(0x023), CdlFlags::OPERAND);
        assert_eq!(code(0x026), CdlFlags::CODE);
        // The `JMP` at `$F008` has started, but its bytes have not been fetched.
        assert_eq!(code(0x008), CdlFlags::NONE);
        // The reset vector is data the CPU read.
        assert!(code(0xffc).contains(CdlFlags::DATA_READ));
        // `STA $80` and `LDA $80`, and the stack the call pushed and the return pulled.
        let ram = |offset| flags(&session, RAM, offset);
        assert_eq!(ram(0), CdlFlags::DATA_WRITE | CdlFlags::DATA_READ);
        assert_eq!(ram(0x7f), CdlFlags::DATA_WRITE | CdlFlags::DATA_READ);
        let summary = session.cdl_summary().unwrap();
        let rom = summary.spaces.iter().find(|s| s.space == ROM).unwrap();
        assert_eq!((rom.code_bytes, rom.operand_bytes), (9, 6));
        assert!(summary.spaces.iter().all(|s| s.space != CART_RAM_SPACE));
        assert_eq!(summary.ram_code_writes, 0);
        assert_eq!(
            session.cdl_read(ROM, 0x1000, 1),
            Err(DebugError::InvalidTarget)
        );
        let epoch = summary.epoch;
        session.clear_cdl().unwrap();
        assert_eq!(flags(&session, ROM, 0), CdlFlags::NONE);
        assert_ne!(session.cdl_summary().unwrap().epoch, epoch);
        session.set_cdl_logging(None).unwrap();
        assert_eq!(session.cdl_read(ROM, 0, 1), Err(DebugError::Unavailable));
    }

    const CART_RAM_SPACE: AddressSpace = crate::debug::a2600::CART_RAM;

    #[test]
    fn the_logged_run_exports_as_dasm_source_with_the_program_names() {
        let mut session = banked();
        assert_eq!(session.cdl_export_source(), Err(DebugError::Unavailable));
        session.set_cdl_logging(Some(cdl_config())).unwrap();
        session.set_rule(execute(0xf011)).unwrap();
        go(&mut session);
        let mut symbols = top_probe::a2600::A2600Symbols::default();
        symbols.add_map("game.map", "a2600 1:F010 Spin\n").unwrap();
        session.set_symbols(symbols);
        let source = session.cdl_export_source().unwrap();
        // The jump ran from bank 1 and reached the named `NOP`. The hotspot
        // read leaves the window, so it stays a number.
        for text in [
            "; ---- bank 1 (image offset $1000) ----\n",
            "        lda $1FF9\n",
            "        jmp Spin\n",
            "Spin\n        nop\n",
        ] {
            assert!(source.contains(text), "{text:?} missing from\n{source}");
        }
    }

    #[test]
    fn coverage_and_profile_follow_the_bank_the_program_ran_in() {
        let mut session = banked();
        session.set_cdl_logging(Some(cdl_config())).unwrap();
        session.set_a2600_profiler(true).unwrap();
        session.set_rule(execute(0xf011)).unwrap();
        go(&mut session);
        // `$F010` in bank 1 is image offset `$1010`. Bank 0 never ran there.
        assert_eq!(flags(&session, ROM, 0x1010), CdlFlags::CODE);
        assert_eq!(flags(&session, ROM, 0x0010), CdlFlags::NONE);
        // The `JMP $F010` at `$F003` ran from bank 1. The `NOP` after it has not been
        // staged, because its cost waits for the next opcode fetch.
        let view = session.a2600_profiler_view().unwrap();
        let jump = ProfileAddress {
            pc: 0xf003,
            bank: Some(1),
        };
        assert!(view.m6507.pcs.iter().any(|row| row.address == jump));
        assert!(
            view.m6507
                .pcs
                .iter()
                .all(|row| row.address.pc != 0xf003 || row.address.bank == Some(1))
        );
    }

    #[test]
    fn the_profiler_splits_self_and_inclusive_time_at_a_call() {
        let mut session = boot(caller());
        assert_eq!(session.a2600_profiler_enabled(), Some(false));
        assert_eq!(session.a2600_profiler_view(), Err(DebugError::Unavailable));
        session.set_a2600_profiler(true).unwrap();
        assert_eq!(session.a2600_profiler_enabled(), Some(true));
        at_loop(&mut session);
        let view = session.a2600_profiler_view().unwrap();
        let cpu = &view.m6507;
        let function = |pc| {
            cpu.functions
                .iter()
                .find(|f| f.entry.pc == pc)
                .unwrap_or_else(|| panic!("no function at {pc:#x}"))
        };
        // The return is not staged until the next opcode fetch, so the stop before the
        // `JMP` leaves the subroutine at its three instructions.
        let root = function(0xf000);
        assert_eq!(root.self_cost.executions, 5);
        assert_eq!(root.self_cost.ticks, 135 * (2 + 2 + 2 + 2 + 6));
        assert!(root.approximate_self.executions > 0);
        let routine = function(0xf020);
        assert_eq!(routine.entries, 1);
        assert_eq!(routine.self_cost.executions, 3);
        assert_eq!(routine.self_cost.ticks, 135 * (2 + 3 + 3));
        assert_eq!(routine.approximate_self.executions, 0);
        assert_eq!(
            root.inclusive_cost.ticks,
            root.self_cost.ticks + routine.self_cost.ticks
        );
        assert_eq!(cpu.total.executions, 8);
        assert_eq!(view.through, Some(session.cut()));
        let epoch = view.epoch;
        session.clear_a2600_profiler().unwrap();
        assert_eq!(
            session
                .a2600_profiler_view()
                .unwrap()
                .m6507
                .total
                .executions,
            0
        );
        assert_ne!(session.a2600_profiler_view().unwrap().epoch, epoch);
        session.set_a2600_profiler(false).unwrap();
        assert_eq!(session.clear_a2600_profiler(), Err(DebugError::Unavailable));
    }

    #[test]
    fn collectors_leave_the_machine_where_an_uncollected_run_leaves_it() {
        let mut plain = boot(caller());
        let mut observed = boot(caller());
        observed
            .set_trace_logging(Some(trace_config(true)))
            .unwrap();
        observed.set_cdl_logging(Some(cdl_config())).unwrap();
        observed.set_a2600_profiler(true).unwrap();
        for _ in 0..2 {
            assert_eq!(run(&mut plain).hash, run(&mut observed).hash);
        }
        // A field is thousands of instructions: the trace keeps the newest, and the
        // profiler and logger have seen all of them.
        let view = observed.trace_log().unwrap();
        assert_eq!(view.entries.len(), 64);
        assert!(view.total_recorded > 1000);
        assert!(
            observed
                .a2600_profiler_view()
                .unwrap()
                .m6507
                .total
                .executions
                > 1000
        );
        observed.set_trace_logging(None).unwrap();
        observed.set_cdl_logging(None).unwrap();
        observed.set_a2600_profiler(false).unwrap();
        assert!(!observed.armed());
        assert_eq!(run(&mut plain).hash, run(&mut observed).hash);
    }

    #[test]
    fn an_integrity_claim_drops_every_collector_and_refuses_new_ones() {
        let mut session = boot(caller());
        session
            .set_trace_logging(Some(trace_config(false)))
            .unwrap();
        session.set_cdl_logging(Some(cdl_config())).unwrap();
        session.set_a2600_profiler(true).unwrap();
        session.set_integrity_mode(true).unwrap();
        assert_eq!(session.trace_config(), None);
        assert_eq!(session.cdl_config(), None);
        assert_eq!(session.a2600_profiler_enabled(), Some(false));
        assert_eq!(
            session.set_trace_logging(Some(trace_config(false))),
            Err(DebugError::Refused)
        );
        assert_eq!(session.set_a2600_profiler(true), Err(DebugError::Refused));
        assert_eq!(session.cdl_summary(), Err(DebugError::Refused));
    }
}

mod debug_render {
    use super::*;
    use top_host_api::{
        A2600_RENDER_HBLANK, A2600RenderFrame, A2600RenderObject, A2600RenderOptions,
        EnhancementClass,
    };

    const ON: A2600RenderOptions = A2600RenderOptions {
        enabled: true,
        raw: false,
        visible: [true; 7],
    };

    fn pack(object: A2600RenderObject) -> u32 {
        let [red, green, blue] = object.colour();
        u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
    }

    /// The frame of the second field, so the first one's fragment is behind us.
    fn frame(session: &mut A2600Session) -> A2600RenderFrame {
        run(session);
        run(session);
        session.a2600_render_frame().unwrap()
    }

    #[test]
    fn it_is_off_until_asked_and_never_touches_the_canonical_field() {
        let mut off = boot(kernel(false));
        assert_eq!(off.a2600_render(), Some(A2600RenderOptions::OFF));
        run(&mut off);
        assert_eq!(off.a2600_render_frame(), Err(DebugError::Unavailable));

        let mut plain = boot(kernel(false));

        let mut shown = boot(kernel(false));
        shown.set_a2600_render(ON).unwrap();
        for _ in 0..3 {
            let (plain, shown) = (run(&mut plain), run(&mut shown));
            assert_eq!(shown.digests, plain.digests);
            assert_eq!(shown.hash, plain.hash);
            assert_eq!(shown.cut, plain.cut);
            assert_eq!(shown.picture, plain.picture);
        }
        assert!(shown.a2600_render_frame().is_ok());
    }

    #[test]
    fn a_stop_mid_field_leaves_the_field_and_the_debug_frame_as_a_straight_run_does() {
        // The colour write of the kernel's setup lands in every field, so each
        // field stops inside its retained prefix and resumes. The render records
        // its tags across the stop (`Staged::span` and the warming path), and the
        // field, its sound and the frame come out as without a stop.
        let mut plain = boot(kernel(false));
        plain.set_a2600_render(ON).unwrap();
        let expected: Vec<_> = (0..3)
            .map(|_| {
                let field = run(&mut plain);
                ((field.hash, field.digests, field.cut), field.picture)
            })
            .collect();

        let mut stopped = boot(kernel(false));
        stopped.set_a2600_render(ON).unwrap();
        stopped
            .set_rule(access(u64::from(COLUPF), AccessKind::Write, None))
            .unwrap();
        let (fields, _) = drive(&mut stopped, 3);
        assert_eq!(fields, expected);

        let (shown, straight) = (
            stopped.a2600_render_frame().unwrap(),
            plain.a2600_render_frame().unwrap(),
        );
        assert_eq!(shown, straight);
        // And it is a real frame: the playfield of the kernel in a middle row.
        assert_eq!(shown.width, 160);
        let mid = shown.height as usize / 2;
        let row = &shown.pixels[mid * 160..(mid + 1) * 160];
        assert_eq!(row[16..48], [pack(A2600RenderObject::Playfield); 32]);
        assert_eq!(row[0], pack(A2600RenderObject::Background));
    }

    #[test]
    fn objects_wear_their_fixed_colours_and_toggles_hide_them() {
        let mut session = boot(kernel(false));
        session.set_a2600_render(ON).unwrap();
        let picture = frame(&mut session);
        assert_eq!(picture.width, 160);
        let mid = picture.height as usize / 2;
        let row = &picture.pixels[mid * 160..(mid + 1) * 160];
        // PF1 = $FF fills playfield cells 4 to 11: colour clocks 84 to 115.
        assert_eq!(row[16..48], [pack(A2600RenderObject::Playfield); 32]);
        assert_eq!(row[0], pack(A2600RenderObject::Background));

        let mut hidden = ON;
        hidden.visible[A2600RenderObject::Playfield as usize] = false;
        session.set_a2600_render(hidden).unwrap();
        let picture = session.a2600_render_frame().unwrap();
        let row = &picture.pixels[mid * 160..(mid + 1) * 160];
        assert_eq!(row[16..48], [pack(A2600RenderObject::Background); 32]);
    }

    #[test]
    fn the_raw_view_shows_every_colour_clock_and_the_blanking() {
        let mut session = boot(kernel(false));
        session
            .set_a2600_render(A2600RenderOptions { raw: true, ..ON })
            .unwrap();
        let raw = frame(&mut session);
        assert_eq!(raw.width, 228);
        assert!(raw.height >= 262);
        assert_eq!(raw.first_raster, 0);
        let (first, count) = raw.window;
        assert!(count > 0 && usize::from(first + count) <= raw.height as usize);
        // Inside the picture window, colour clock 0 is horizontal blank.
        let at = (usize::from(first) + usize::from(count) / 2) * 228;
        let [red, green, blue] = A2600_RENDER_HBLANK;
        assert_eq!(
            raw.pixels[at],
            u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
        );
    }

    #[test]
    fn it_reports_informed_presentation_and_refuses_integrity_claims() {
        let mut session = boot(kernel(false));
        session.set_a2600_render(ON).unwrap();
        assert!(
            session
                .integrity()
                .enhancements
                .contains(&EnhancementClass::InformedPresentation)
        );
        assert!(matches!(
            session.enter_integrity_claim(IntegrityClaim::Hardcore),
            Err(DebugError::IntegrityOption(_))
        ));
        // Entering the debugger's integrity mode drops the render first.
        session.set_integrity_mode(true).unwrap();
        assert_eq!(session.a2600_render(), Some(A2600RenderOptions::OFF));
        assert!(session.integrity().enhancements.is_empty());
        assert_eq!(session.set_a2600_render(ON), Err(DebugError::Refused));
        session.set_integrity_mode(false).unwrap();
        session.set_a2600_render(ON).unwrap();
        session.set_a2600_render(A2600RenderOptions::OFF).unwrap();
        assert_eq!(session.a2600_render_frame(), Err(DebugError::Unavailable));
    }
}

/// The guest-fault detectors (`debug/a2600_faults.rs`) on the fixtures of
/// `testroms/a2600/faults.s`. Each constant is the assembled code of one variant,
/// without the fill and the vectors; the image checksums are in `SHA256SUMS`.
mod faults {
    use super::*;
    use top_core::a2600::Scheme;
    use top_host_api::{
        A2600EventTarget,
        guest::{GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind},
    };

    const FAULTS_0: &[u8] = &[
        0x78, 0xd8, 0xa2, 0x00, 0x8a, 0xa8, 0xca, 0x9a, 0x48, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x00,
        0xa2, 0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x24, 0x0c, 0x30, 0x00, 0xa5, 0x0c, 0x10, 0x00, 0xa5, 0x0c,
        0x29, 0x80, 0xf0, 0x00, 0xa5, 0x00, 0x29, 0xc0, 0xd0, 0x00, 0xa9, 0x00, 0x85, 0x02, 0xa2,
        0x1d, 0x9a, 0x08, 0xa2, 0xff, 0x9a, 0xa9, 0x00, 0x85, 0x02, 0x85, 0x2a, 0x85, 0x2b, 0x85,
        0x02, 0xa9, 0x10, 0x85, 0x20, 0xa9, 0x00, 0x85, 0x02, 0x20, 0x79, 0xf0, 0x85, 0x02, 0xa2,
        0xbb, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa9, 0x22, 0x8d, 0x96, 0x02,
        0xad, 0x84, 0x02, 0xd0, 0xfb, 0x85, 0x02, 0x85, 0x02, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0b,
        0xf0, 0xa9, 0x01, 0x48, 0x68, 0x60,
    ];

    const FAULTS_1: &[u8] = &[
        0x78, 0xd8, 0xa2, 0x00, 0x8a, 0xa8, 0xca, 0x9a, 0x48, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x00,
        0xa2, 0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa2, 0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2,
        0x1f, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0b, 0xf0,
    ];

    const FAULTS_2: &[u8] = &[
        0x78, 0xd8, 0xa2, 0x00, 0x8a, 0xa8, 0xca, 0x9a, 0x48, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x00,
        0xa2, 0x02, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x26, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa2, 0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2,
        0x1e, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0b, 0xf0,
    ];

    const FAULTS_3: &[u8] = &[
        0x78, 0xd8, 0xa2, 0x00, 0x8a, 0xa8, 0xca, 0x9a, 0x48, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x00,
        0xa2, 0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa5, 0x00, 0xf0, 0x00, 0xa9, 0x00, 0x85, 0x02, 0xa2, 0xbf, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9,
        0x00, 0x85, 0x01, 0x4c, 0x0b, 0xf0,
    ];

    const FAULTS_4: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa5, 0x80, 0xa9, 0x02, 0x85, 0x00, 0xa2, 0x03, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa2,
        0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca,
        0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x07, 0xf0,
    ];

    const FAULTS_5: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa2, 0x00, 0xbd, 0xf8, 0xff, 0xa9, 0x02, 0x85, 0x00, 0xa2,
        0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca,
        0xd0, 0xfb, 0xa2, 0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e,
        0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0a, 0xf0,
    ];

    const FAULTS_6: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0x02, 0xa9, 0x02, 0x85, 0x00, 0xa2, 0x03, 0x85, 0x02, 0xca,
        0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa2, 0xc0,
        0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca, 0xd0,
        0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x06, 0xf0,
    ];

    const FAULTS_7: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa2, 0x82, 0x9a, 0x48, 0x48, 0x48, 0x4c, 0x0b, 0xf0, 0xa9,
        0x02, 0x85, 0x00, 0xa2, 0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2,
        0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa2, 0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02,
        0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0e,
        0xf0,
    ];

    const FAULTS_8: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa9, 0x0d, 0x8d, 0x94, 0x02, 0xea, 0xea, 0xea, 0xea, 0xea,
        0xad, 0x84, 0x02, 0x4c, 0x12, 0xf0, 0xa9, 0x02, 0x85, 0x00, 0xa2, 0x03, 0x85, 0x02, 0xca,
        0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa2, 0xc0,
        0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca, 0xd0,
        0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x15, 0xf0,
    ];

    const FAULTS_9: &[u8] = &[
        0x78, 0xd8, 0xa2, 0x00, 0x8a, 0xa8, 0xca, 0x9a, 0x48, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x00,
        0xa2, 0x03, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0x85, 0x02, 0xa9, 0x00, 0x85, 0x2a, 0xa9, 0x10, 0x85, 0x20, 0xa9, 0x00,
        0x85, 0x02, 0xa2, 0xbe, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e,
        0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x0b, 0xf0,
    ];

    const FAULTS_10: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0x4c, 0xf7, 0xff, 0xa9, 0x02, 0x85, 0x00, 0xa2, 0x03, 0x85,
        0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb,
        0xa2, 0xc0, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02,
        0xca, 0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x08, 0xf0,
    ];

    const FAULTS_11: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa2, 0x82, 0x9a, 0x20, 0x0e, 0xf0, 0x4c, 0x0b, 0xf0, 0x20,
        0x12, 0xf0, 0x60, 0x4c, 0x12, 0xf0, 0xa9, 0x02, 0x85, 0x00, 0xa2, 0x03, 0x85, 0x02, 0xca,
        0xd0, 0xfb, 0xa9, 0x00, 0x85, 0x00, 0xa2, 0x25, 0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa2, 0xc0,
        0x85, 0x02, 0xca, 0xd0, 0xfb, 0xa9, 0x02, 0x85, 0x01, 0xa2, 0x1e, 0x85, 0x02, 0xca, 0xd0,
        0xfb, 0xa9, 0x00, 0x85, 0x01, 0x4c, 0x15, 0xf0,
    ];

    /// The image of a variant: the code at `$F000`, the vectors, and for the F8
    /// variants two copies of the bank. `hot` adds the `JMP` opcode at `$FFF9`
    /// that jumps through the NMI vector to `$F008`.
    fn rom(code: &[u8], f8: bool, hot: bool) -> Box<[u8]> {
        let mut bank = vec![0xea; 4096];
        bank[..code.len()].copy_from_slice(code);
        for vector in bank[0xffa..].chunks_exact_mut(2) {
            vector.copy_from_slice(&0xf000_u16.to_le_bytes());
        }
        if hot {
            bank[0xff9] = 0x4c;
            bank[0xffa..0xffc].copy_from_slice(&0xf008_u16.to_le_bytes());
        }
        let image = if f8 {
            [bank.clone(), bank].concat()
        } else {
            bank
        };
        image.into()
    }

    fn boot_scheme(rom: Box<[u8]>, scheme: Scheme) -> A2600Session {
        let settings = A2600Settings {
            crop: Crop::Layout(Layout::Hz60),
            ..A2600Settings::new(Config {
                scheme,
                ..Config::default()
            })
        };
        A2600Session::new(settings, rom, None, INSTANCE).unwrap()
    }

    /// What the detectors report in `fields` fields from power-on.
    fn collect(rom: Box<[u8]>, scheme: Scheme, fields: usize) -> Vec<GuestDiagnostic> {
        let mut session = boot_scheme(rom, scheme);
        session.set_a2600_faults(true).unwrap();
        let mut found = Vec::new();
        for _ in 0..fields {
            run(&mut session);
            found.extend(session.take_guest_diagnostics());
        }
        found
    }

    fn only(found: &[GuestDiagnostic], kind: Kind) -> GuestDiagnostic {
        let mut of_kind = found.iter().filter(|d| d.kind == kind);
        let first = *of_kind
            .next()
            .unwrap_or_else(|| panic!("{kind:?} in {found:?}"));
        assert!(of_kind.next().is_none(), "{kind:?} reports once");
        first
    }

    fn plain(code: &[u8]) -> Box<[u8]> {
        rom(code, false, false)
    }

    #[test]
    fn the_idioms_report_nothing() {
        let found = collect(plain(FAULTS_0), Scheme::Rom4K, 6);
        assert_eq!(found, []);
    }

    #[test]
    fn a_steady_field_of_the_wrong_length_reports_its_lines() {
        let found = collect(plain(FAULTS_1), Scheme::Rom4K, 5);
        assert_eq!(found.len(), 1, "{found:?}");
        let d = only(&found, Kind::A2600FieldLines);
        assert_eq!(d.address, 263);
        assert_eq!(
            d.detail,
            GuestDetail::FieldLines {
                lines: 263,
                previous: 0,
                pal: false
            }
        );
    }

    #[test]
    fn a_two_line_vsync_pulse_reports_its_length() {
        let found = collect(plain(FAULTS_2), Scheme::Rom4K, 5);
        assert_eq!(found.len(), 1, "{found:?}");
        let d = only(&found, Kind::A2600VsyncLength);
        assert_eq!(d.address, 2);
        assert!(d.cause.is_some_and(|cause| cause.pc.is_some()));
    }

    #[test]
    fn a_branch_on_undriven_bits_reports_the_read_and_the_branch() {
        let found = collect(plain(FAULTS_3), Scheme::Rom4K, 6);
        let d = only(&found, Kind::A2600UndrivenBits);
        let cause = d.cause.unwrap();
        // The load reads CXM0P, and the report names the BEQ that follows it.
        assert_eq!(cause.address, 0);
        assert_eq!(d.address, cause.pc.unwrap() + 2);
        assert!(found.iter().all(|d| d.kind == Kind::A2600UndrivenBits));
    }

    #[test]
    fn a_read_of_ram_before_its_first_write_reports_the_address() {
        let found = collect(plain(FAULTS_4), Scheme::Rom4K, 3);
        let d = only(&found, Kind::A2600UninitialisedRam);
        assert_eq!(d.address, 0x80);
        assert_eq!(d.cause.unwrap().pc, Some(0xf005));
    }

    #[test]
    fn an_indexed_access_that_switches_the_bank_reports_the_hotspot() {
        let found = collect(rom(FAULTS_5, true, false), Scheme::F8, 3);
        let d = only(&found, Kind::A2600DummyBankSwitch);
        assert_eq!((d.address, d.detail), (0x1ff8, GuestDetail::IndexedCycle));
    }

    #[test]
    fn a_dummy_cycle_that_switches_the_bank_reports_the_hotspot() {
        let found = collect(rom(FAULTS_10, true, true), Scheme::F8, 3);
        let d = only(&found, Kind::A2600DummyBankSwitch);
        assert_eq!((d.address, d.detail), (0x1ff8, GuestDetail::DummyCycle));
        assert_eq!(d.cause.unwrap().pc, Some(0xfff7));
    }

    /// The bank switches that the event viewer attributes in `fields` fields.
    fn switches(rom: Box<[u8]>, scheme: Scheme, fields: usize) -> Vec<(A2600EventTarget, u16)> {
        let mut session = boot_scheme(rom, scheme);
        session.set_a2600_events(true).unwrap();
        for _ in 0..fields {
            run(&mut session);
        }
        let view = session.a2600_events_view().unwrap();
        // A cartridge event exists only because its cycle switched.
        assert!(
            view.fields
                .iter()
                .flat_map(|field| &field.events)
                .all(|event| event.target != A2600EventTarget::Cartridge || event.bank_switch)
        );
        view.fields
            .iter()
            .flat_map(|field| &field.events)
            .filter(|event| event.bank_switch)
            .map(|event| (event.target, event.address))
            .collect()
    }

    #[test]
    fn the_event_viewer_attributes_a_cartridge_hotspot_to_the_cycle_that_switches() {
        // FAULTS_5 reads the F8 hotspot once at boot with an indexed load, and the image
        // is two copies of the bank, so the loop never reads it again.
        let seen = switches(rom(FAULTS_5, true, false), Scheme::F8, 2);
        assert_eq!(seen, [(A2600EventTarget::Cartridge, 0x1ff8)]);
    }

    #[test]
    fn the_event_viewer_attributes_a_hotspot_in_tia_space_to_its_tia_event() {
        // 3F: STA $3F selects ROM bank 1 into the low window. The code sits in the
        // fixed last 2 KiB, which the console sees at $F800, and loops through the
        // field tail of FAULTS_5. Every TIA write below $40 selects a bank in 3F, so the
        // tail's VSYNC and WSYNC writes switch as well: they are TIA events too, and the
        // first switch is the STA $3F.
        let mut code = vec![0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa9, 0x01, 0x85, 0x3f];
        let start = code.len();
        code.extend_from_slice(&FAULTS_5[10..]);
        let jump = code.len() - 2;
        code[jump..].copy_from_slice(&(0xf800_u16 + u16::try_from(start).unwrap()).to_le_bytes());
        let mut image = vec![0xea; 8192];
        image[6144..6144 + code.len()].copy_from_slice(&code);
        for vector in image[8192 - 6..].chunks_exact_mut(2) {
            vector.copy_from_slice(&0xf800_u16.to_le_bytes());
        }
        let seen = switches(image.into(), Scheme::ThreeF, 2);
        assert_eq!(seen.first(), Some(&(A2600EventTarget::Tia, 0x3f)));
        assert!(
            seen.iter()
                .all(|&(target, _)| target == A2600EventTarget::Tia)
        );
    }

    #[test]
    fn a_halting_opcode_reports_its_address() {
        let found = collect(plain(FAULTS_6), Scheme::Rom4K, 2);
        let d = only(&found, Kind::A2600Jam);
        assert_eq!((d.address, d.cause.unwrap().value), (0xf005, 2));
    }

    #[test]
    fn a_push_below_the_stack_reports_the_instruction() {
        let found = collect(plain(FAULTS_7), Scheme::Rom4K, 2);
        let d = only(&found, Kind::A2600StackOverflow);
        // The third PHA takes the pointer from $80 to $7F.
        assert_eq!(d.address, 0xf00a);
    }

    #[test]
    fn a_call_below_the_stack_reports_the_instruction() {
        let found = collect(plain(FAULTS_11), Scheme::Rom4K, 2);
        let d = only(&found, Kind::A2600StackOverflow);
        // The first JSR leaves the pointer at $80 and ends the TXS exemption. The
        // second one, at $F00E, pushes its high byte at $0180 and takes the
        // pointer to $7E: the report names it, and only once. The callee holds,
        // so nothing returns through the low byte the TIA mirror swallowed.
        assert_eq!(d.address, 0xf00e);
        assert!(found.iter().all(|d| d.kind == Kind::A2600StackOverflow));
    }

    #[test]
    fn a_read_of_intim_in_the_wrap_cycle_reports_the_instruction() {
        let found = collect(plain(FAULTS_8), Scheme::Rom4K, 2);
        let d = only(&found, Kind::A2600TimerWrapRead);
        assert_eq!(d.address, 0xf00f);
    }

    #[test]
    fn a_motion_write_just_after_hmove_reports_the_register() {
        let found = collect(plain(FAULTS_9), Scheme::Rom4K, 4);
        let d = only(&found, Kind::A2600HmoveRace);
        assert_eq!(d.detail, GuestDetail::Register(0x20));
        assert_eq!(d.cause.unwrap().address, 0x2a);
    }

    #[test]
    fn each_rule_reports_once_until_it_is_armed_again() {
        let mut session = boot_scheme(plain(FAULTS_3), Scheme::Rom4K);
        session.set_a2600_faults(true).unwrap();
        let mut total = 0;
        for _ in 0..6 {
            run(&mut session);
            total += session.take_guest_diagnostics().len();
        }
        assert_eq!(total, 1);
        assert_eq!(session.a2600_faults_view().unwrap().found.len(), 1);
        session.clear_a2600_faults().unwrap();
        assert!(session.a2600_faults_view().unwrap().found.is_empty());
        for _ in 0..3 {
            run(&mut session);
            total += session.take_guest_diagnostics().len();
        }
        assert_eq!(total, 2);
    }

    #[test]
    fn the_detectors_are_off_until_asked_and_forget_when_stopped() {
        let mut session = boot_scheme(plain(FAULTS_3), Scheme::Rom4K);
        assert_eq!(session.a2600_faults_tracking(), Some(false));
        assert_eq!(session.a2600_faults_view(), Err(DebugError::Unavailable));
        for _ in 0..3 {
            run(&mut session);
        }
        assert_eq!(session.take_guest_diagnostics(), []);
        session.set_a2600_faults(true).unwrap();
        assert_eq!(session.a2600_faults_tracking(), Some(true));
        for _ in 0..3 {
            run(&mut session);
        }
        assert!(!session.a2600_faults_view().unwrap().found.is_empty());
        session.set_a2600_faults(false).unwrap();
        assert_eq!(session.a2600_faults_view(), Err(DebugError::Unavailable));
    }

    #[test]
    fn the_detectors_never_change_the_machine() {
        let mut plain_session = boot_scheme(plain(FAULTS_0), Scheme::Rom4K);
        let mut watched = boot_scheme(plain(FAULTS_0), Scheme::Rom4K);
        watched.set_a2600_faults(true).unwrap();
        for _ in 0..4 {
            let (a, b) = (run(&mut plain_session), run(&mut watched));
            assert_eq!((a.hash, a.cut), (b.hash, b.cut));
        }
    }

    #[test]
    fn the_ram_rule_starts_at_power_on_and_after_a_power_cycle() {
        let mut session = boot_scheme(plain(FAULTS_4), Scheme::Rom4K);
        for _ in 0..2 {
            run(&mut session);
        }
        // Started mid-session: the RAM has a history that the detectors never saw.
        session.set_a2600_faults(true).unwrap();
        assert!(!session.a2600_faults_view().unwrap().ram_armed);
        for _ in 0..2 {
            run(&mut session);
        }
        assert_eq!(session.take_guest_diagnostics(), []);
        session.reset(ResetKind::PowerOn).unwrap();
        run(&mut session);
        run(&mut session);
        assert!(session.a2600_faults_view().unwrap().ram_armed);
        let found = session.take_guest_diagnostics();
        assert_eq!(only(&found, Kind::A2600UninitialisedRam).address, 0x80);
    }
}

/// The names and source lines of a program's sidecars, shown by the debugger. They are
/// display only, so a run with them is the run without.
mod symbols {
    use super::*;
    use crate::debug::a2600::{RAM, ROM};
    use alloc::string::{String, ToString};
    use top_core::a2600::Scheme;
    use top_host_api::SourceView;
    use top_probe::a2600::A2600Symbols;

    /// A DASM symbol file and listing of `caller()`, written the way DASM 2.20 prints
    /// them. The macro `SETUP` expands to the two rows of line 12.
    const SYMBOLS: &str = concat!(
        "--- Symbol List (sorted by symbol)\n",
        "Loop                     f008              (R )\n",
        "Start                    f000              (R )\n",
        "Sub                      f020              (R )\n",
        "--- End of Symbol List.\n",
    );
    const LISTING: &str = concat!(
        "------- FILE test.asm LEVEL 1 PASS 2\n",
        "      1  f000\t\t\t\t\t      org\t$F000\n",
        "      2  f000\t\t\t\t   Start\n",
        "      3  f000\t\t       78\t\t      sei\n",
        "      4  f001\t\t       d8\t\t      cld\n",
        "      5  f002\t\t       a2 ff\t\t      ldx\t#$FF\n",
        "      6  f004\t\t       9a\t\t      txs\n",
        "      7  f005\t\t       20 20 f0 \t      jsr\tSub\n",
        "      8  f008\t\t\t\t   Loop\n",
        "      9  f008\t\t       4c 08 f0 \t      jmp\tLoop\n",
        "     10  f00b\t\t\t\t\t      org\t$F020\n",
        "     11  f020\t\t\t\t   Sub\n",
        "     12  f020\t\t       a9 05\t\t      lda\t#5\n",
        "     12  f022\t\t       85 80\t\t      sta\t$80\n",
        "     13  f024\t\t       a5 80\t\t      lda\t$80\n",
        "     14  f026\t\t       60\t\t      rts\n",
    );
    const SOURCE: &str = "\torg $F000\nStart\n\tsei\n\tcld\n\tldx #$FF\n\ttxs\n\tjsr Sub\nLoop\n\tjmp Loop\n\torg $F020\nSub\n\tSETUP\n\tlda $80\n\trts\n";

    fn program() -> A2600Symbols {
        let mut symbols = A2600Symbols::default();
        symbols
            .add_dasm("test.sym", SYMBOLS, Some(("test.lst", LISTING)))
            .unwrap();
        symbols
            .source_mut()
            .set_text("test.asm", Ok(SOURCE.to_string()));
        symbols
    }

    fn named(name: &str, offset: u32) -> (String, u32) {
        (name.to_string(), offset)
    }

    #[test]
    fn names_label_the_location_the_stop_and_the_listing() {
        let mut session = boot(caller());
        session.set_symbols(program());
        session.set_rule(execute(0xf005)).unwrap();
        let stop = go(&mut session);
        assert_eq!(
            stop.stops[0].location.as_ref().unwrap().label,
            Some(named("Start", 5))
        );
        assert_eq!(
            session.location(CPU).unwrap().label,
            Some(named("Start", 5))
        );
        let rows = session.listing(CPU, 0xf005, 2).unwrap();
        assert_eq!(rows[0].label, Some(named("Start", 5)));
        assert_eq!(rows[0].target, Some(named("Sub", 0)));
        assert_eq!(rows[1].label, Some(named("Loop", 0)));
    }

    #[test]
    fn trace_and_coverage_rows_are_named_by_their_bank_and_offset() {
        let mut session = boot(caller());
        session.set_symbols(program());
        assert_eq!(
            session.symbol_at(CPU, 0xf024, Some(0)),
            Some(named("Sub", 4))
        );
        // The mirror of the cartridge window is the same byte.
        assert_eq!(
            session.symbol_at(CPU, 0x1024, Some(0)),
            Some(named("Sub", 4))
        );
        assert_eq!(session.space_symbol(ROM, 0x22), Some(named("Sub", 2)));
        assert_eq!(session.space_symbol(RAM, 0), None);
        // Another CPU has no names here.
        assert_eq!(
            session.symbol_at(crate::debug::a2600::TIA, 0xf024, Some(0)),
            None
        );
    }

    #[test]
    fn the_profiler_names_the_functions_it_finds() {
        let mut session = boot(caller());
        session.set_symbols(program());
        session.set_a2600_profiler(true).unwrap();
        session.set_rule(execute(0xf008)).unwrap();
        go(&mut session);
        let view = session.a2600_profiler_view().unwrap();
        let symbol = |pc| {
            view.m6507
                .functions
                .iter()
                .find(|function| function.entry.pc == pc)
                .and_then(|function| function.symbol.as_deref())
        };
        assert_eq!(symbol(0xf020), Some("Sub"));
        assert_eq!(symbol(0xf000), Some("Start"));
    }

    #[test]
    fn a_source_step_runs_to_the_next_line_not_the_next_instruction() {
        let mut session = boot(caller());
        session.set_symbols(program());
        let rule = session.set_rule(execute(0xf005)).unwrap();
        go(&mut session);
        session.clear_rule(rule).unwrap();
        let source = StepUnit::Source { master: CPU };
        // The call enters the subroutine, whose first line is 12.
        session.step(source).unwrap();
        let stop = go(&mut session);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(source));
        assert_eq!(pc_of(&session), 0xf020);
        assert_eq!(
            stop.stops[0].location.as_ref().unwrap().label,
            Some(named("Sub", 0))
        );
        // Line 12 is two instructions, `LDA #5` and `STA $80`. The step leaves both.
        session.step(source).unwrap();
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf024);
        session.step(source).unwrap();
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf026);
    }

    #[test]
    fn a_source_step_with_no_lines_is_one_instruction() {
        let mut session = boot(caller());
        let rule = session.set_rule(execute(0xf005)).unwrap();
        go(&mut session);
        session.clear_rule(rule).unwrap();
        let source = StepUnit::Source { master: CPU };
        session.step(source).unwrap();
        let stop = go(&mut session);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(source));
        assert_eq!(pc_of(&session), 0xf020);
    }

    #[test]
    fn the_source_excerpt_follows_the_program_counter() {
        let mut session = boot(caller());
        session.set_symbols(program());
        let SourceView::Excerpt {
            file,
            current_line,
            lines,
            diagnostic,
        } = session.source_view(CPU, Some(0xf024), false).unwrap()
        else {
            panic!("no excerpt");
        };
        assert_eq!(
            (file.as_str(), current_line, diagnostic),
            ("test.asm", 13, None)
        );
        let row = lines.iter().find(|row| row.line == 13).unwrap();
        assert_eq!(row.text, "\tlda $80");
        // A line that produced code can hold a breakpoint, one that did not cannot.
        let breakable = |line| lines.iter().find(|row| row.line == line).unwrap().can_break;
        assert!(breakable(12) && breakable(13) && breakable(14));
        assert!(!breakable(8) && !breakable(10));
        assert!(lines.iter().all(|row| row.listing.is_empty()));

        // With the disassembly interleaved, line 12 shows both its instructions.
        let SourceView::Excerpt { lines, .. } =
            session.source_view(CPU, Some(0xf024), true).unwrap()
        else {
            panic!("no excerpt");
        };
        let macro_row = lines.iter().find(|row| row.line == 12).unwrap();
        let shown: Vec<_> = macro_row.listing.iter().map(|row| row.pc).collect();
        assert_eq!(shown, [0xf020, 0xf022]);

        // A byte no row covers has no line, and says so.
        assert!(matches!(
            session.source_view(CPU, Some(0xf030), false),
            Some(SourceView::Unavailable(_))
        ));
    }

    #[test]
    fn a_missing_source_file_is_reported_with_its_reason() {
        let mut session = boot(caller());
        let mut symbols = program();
        symbols
            .source_mut()
            .set_text("test.asm", Err("Cannot read source test.asm (gone)".into()));
        session.set_symbols(symbols);
        let Some(SourceView::Excerpt {
            lines, diagnostic, ..
        }) = session.source_view(CPU, Some(0xf024), false)
        else {
            panic!("no excerpt");
        };
        assert!(lines.is_empty());
        assert_eq!(
            diagnostic.as_deref(),
            Some("Cannot read source test.asm (gone)")
        );
    }

    #[test]
    fn a_program_with_no_sidecars_has_no_names_and_no_source() {
        let session = boot(caller());
        assert_eq!(session.source_view(CPU, Some(0xf000), true), None);
        assert_eq!(session.symbol_at(CPU, 0xf000, Some(0)), None);
        assert_eq!(session.listing(CPU, 0xf000, 1).unwrap()[0].label, None);
    }

    #[test]
    fn names_never_change_what_a_run_does() {
        let run = |symbols: Option<A2600Symbols>| {
            let mut session = boot(caller());
            if let Some(symbols) = symbols {
                session.set_symbols(symbols);
            }
            session.set_rule(execute(0xf008)).unwrap();
            let stop = go(&mut session);
            (stop.cut, pc_of(&session), register(&session, "S"))
        };
        assert_eq!(run(None), run(Some(program())));
    }
    fn source_line(file: &str, line: u32) -> Rule {
        Rule {
            source: CPU,
            selector: RuleSelector::SourceLine {
                file: file.into(),
                line,
                bound_line: None,
            },
        }
    }

    #[test]
    fn a_source_line_breakpoint_stops_at_the_addresses_the_line_produced() {
        let mut session = boot(caller());
        session.set_symbols(program());
        // The macro line produced two instructions, and the rule stops at both.
        let rule = session.set_rule(source_line("test.asm", 12)).unwrap();
        let stop = go(&mut session);
        assert_eq!(stop.stops[0].rule_id, rule);
        assert_eq!(pc_of(&session), 0xf020);
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf022);
        session.clear_rule(rule).unwrap();
        let rule = session.set_rule(source_line("test.asm", 13)).unwrap();
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf024);
        let (id, listed) = session.rules().into_iter().next().unwrap();
        assert_eq!(id, rule);
        assert_eq!(
            listed.selector,
            RuleSelector::SourceLine {
                file: "test.asm".into(),
                line: 13,
                bound_line: Some(13),
            }
        );
    }

    #[test]
    fn a_source_line_with_no_code_binds_to_the_next_line_that_has_some() {
        let mut session = boot(caller());
        session.set_symbols(program());
        // Line 8 is a label alone. The next line with code is the jump on line 9.
        let rule = session.set_rule(source_line("test.asm", 8)).unwrap();
        let (_, listed) = session.rules().into_iter().next().unwrap();
        assert_eq!(
            listed.selector,
            RuleSelector::SourceLine {
                file: "test.asm".into(),
                line: 8,
                bound_line: Some(9),
            }
        );
        // The same line asked for twice is the same rule.
        assert_eq!(session.set_rule(source_line("test.asm", 9)).unwrap(), rule);
        assert_eq!(session.rules().len(), 1);
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf008);
    }

    #[test]
    fn a_source_line_breakpoint_needs_a_known_line_of_a_known_file() {
        let mut session = boot(caller());
        assert_eq!(
            session.set_rule(source_line("test.asm", 3)),
            Err(DebugError::InvalidTarget)
        );
        session.set_symbols(program());
        for (file, line) in [("other.asm", 3), ("test.asm", 0), ("test.asm", 15)] {
            assert_eq!(
                session.set_rule(source_line(file, line)),
                Err(DebugError::InvalidTarget),
                "{file}:{line}"
            );
        }
        let wrong_cpu = Rule {
            source: crate::debug::a2600::TIA,
            ..source_line("test.asm", 3)
        };
        assert_eq!(session.set_rule(wrong_cpu), Err(DebugError::InvalidTarget));
        // New sidecars end the breakpoints bound to the old ones.
        let rule = session.set_rule(source_line("test.asm", 3)).unwrap();
        session.set_symbols(program());
        assert_eq!(session.clear_rule(rule), Err(DebugError::UnknownRule));
        assert!(session.rules().is_empty());
        assert!(!session.armed());
    }

    /// The `$F8` image of the collectors' tests: both banks start with `LDA $1FF9`
    /// (select bank 1) and `JMP $F010`, and bank 1 has a `NOP` and a jump to itself
    /// at `$F010`.
    fn two_banks() -> A2600Session {
        let mut image = vec![0xea_u8; 8192];
        for bank in 0..2 {
            let base = bank * 4096;
            image[base..base + 6].copy_from_slice(&[0xad, 0xf9, 0x1f, 0x4c, 0x10, 0xf0]);
            image[base + 0xffc..base + 0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        }
        image[0x10] = 0x02;
        image[0x1010..0x1014].copy_from_slice(&[0xea, 0x4c, 0x10, 0xf0]);
        let config = Config {
            scheme: Scheme::F8,
            ..Config::default()
        };
        let settings = A2600Settings {
            config,
            ..settings()
        };
        let mut session = A2600Session::new(settings, image.into(), None, INSTANCE).unwrap();
        let mut symbols = A2600Symbols::default();
        symbols
            .add_dasm(
                "banks.sym",
                concat!(
                    "--- Symbol List (sorted by symbol)\n",
                    "Entry0                   f000              (R )\n",
                    "Entry1                   f000              (R )\n",
                    "Spin                     f010              (R )\n",
                    "--- End of Symbol List.\n",
                ),
                Some(("banks.lst", BANKS_LISTING)),
            )
            .unwrap();
        session.set_symbols(symbols);
        session
    }

    /// Two banks of one source file, at one bus address (`$F000`). The first bank is
    /// at image offset 0 and the second at `$1000`.
    const BANKS_LISTING: &str = concat!(
        "------- FILE banks.asm LEVEL 1 PASS 2\n",
        "      1  1000\t\t\t\t\t      org\t$1000\n",
        "      2  1000\t\t\t\t   Entry0\n",
        "      3  1000\t\t       ad f9 1f \t      lda\t$1FF9\n",
        "      4  1003\t\t       4c 10 f0 \t      jmp\t$F010\n",
        "      5  2000\t\t\t\t\t      org\t$2000\n",
        "      6  2000\t\t\t\t   Entry1\n",
        "      7  2000\t\t       ad f9 1f \t      lda\t$1FF9\n",
        "      8  2003\t\t       4c 10 f0 \t      jmp\t$F010\n",
        "      9  2010\t\t\t\t   Spin\n",
        "     10  2010\t\t       ea\t\t      nop\n",
    );

    #[test]
    fn a_source_line_breakpoint_stops_only_in_the_bank_its_code_is_in() {
        let mut session = two_banks();
        // Line 4 is the jump of bank 0. Bank 1 is mapped by the time any jump runs,
        // so a breakpoint on it never stops there.
        session.set_rule(source_line("banks.asm", 4)).unwrap();
        let (outcome, _) = go_raw(&mut session, &mut Sink::default());
        assert!(matches!(outcome, RunOutcome::FrameDone), "{outcome:?}");
        // Line 8 is the jump of bank 1, at the same bus address.
        let mut session = two_banks();
        let bank1 = session.set_rule(source_line("banks.asm", 8)).unwrap();
        let stop = go(&mut session);
        assert_eq!(stop.stops[0].rule_id, bank1);
        assert_eq!(pc_of(&session), 0xf003);
    }

    #[test]
    fn a_source_line_breakpoint_follows_the_bank_switch_that_maps_its_code() {
        let mut session = two_banks();
        // The `NOP` of line 10 is only in bank 1, which the first instruction maps.
        session.set_rule(source_line("banks.asm", 10)).unwrap();
        go(&mut session);
        assert_eq!(pc_of(&session), 0xf010);
    }
}
