// SPDX-License-Identifier: MPL-2.0
//! Session tests on synthetic, hand-assembled programs. They exercise the
//! detected-field delivery, state, rewind, run-ahead, movies, persistence and
//! presentation without any retail image.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use top_core::a2600::{BootBanks, Config, Controller, LINE_TICKS, MAX_FIELD_TICKS, Revision};
use top_host_api::{
    AudioSink, CoreSession, DebugError, EffectSink, EventError, ExecutionPhase, FrameOutputs,
    HostEvent, HostEventKind, PcmBatch, PortSet, ResetKind, RunControl, RunOutcome, StateContext,
    StateError, StateSink, StateSource, Time, VideoOut,
};

use super::*;
use crate::{IntegrityClaim, WriteAck};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const VSYNC: u8 = 0x00;
const VBLANK: u8 = 0x01;
const WSYNC: u8 = 0x02;
const COLUPF: u8 = 0x08;
const COLUBK: u8 = 0x09;
const PF1: u8 = 0x0e;

/// A tiny 6502 emitter. Branch targets are absolute offsets in the image.
struct Asm(Vec<u8>);

impl Asm {
    fn at(&self) -> usize {
        self.0.len()
    }
    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }
    fn branch(&mut self, op: u8, target: usize) -> &mut Self {
        let offset = i8::try_from(target.cast_signed() - (self.at().cast_signed() + 2)).unwrap();
        self.raw(&[op, offset.to_le_bytes()[0]])
    }
    fn image(self) -> Box<[u8]> {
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

fn boot(rom: Box<[u8]>) -> A2600Session {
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
            (lines * LINE_TICKS, LINE_TICKS / 2)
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
            !info.aligned || ticks.abs_diff(nominal) >= tolerance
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
    for field in 0..9 {
        if field == 4 {
            let at = session.cut().edge + 20_000;
            pad(&mut session, at, 1 << 5).unwrap();
        }
        let f = run(&mut session);
        history.push((f.hash, f.digests, f.cut));
    }
    assert!(session.rewind_available() >= 4);
    // Back four fields: the machine is the one that ended field index 4.
    session.rewind(4).unwrap();
    assert_eq!(session.cut(), history[4].2);
    assert_eq!(session.state_hash().unwrap(), history[4].0);
    assert!(session.retained_picture().is_none());
    for (field, want) in history.iter().enumerate().skip(5) {
        let f = run(&mut session);
        assert_eq!((f.hash, f.digests, f.cut), *want, "field {field}");
    }
    // A rewind reaches a cut the ring no longer holds: refused, unchanged.
    let hash = session.state_hash().unwrap();
    assert_eq!(session.rewind(0), Err(StateError::Invalid));
    assert_eq!(session.rewind(1000), Err(StateError::Invalid));
    assert_eq!(session.state_hash().unwrap(), hash);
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
    for key in [A2600_STANDARD_KEY, A2600_POWER_ON_KEY, "a2600_tv_type"] {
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
            .all(|row| row.category.as_deref() == Some("a2600_display"))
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
    assert_eq!(apply_a2600_rom_patches(&mut image, &patches), 1);
    assert_eq!(image[at + 1], 38);
    assert_eq!(apply_a2600_rom_patches(&mut image, &patches), 0);
    let rom_settings = A2600Settings {
        patched_rom: true,
        crop: Crop::Layout(Layout::Hz60),
        ..A2600Settings::new(Config::default())
    };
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
