// SPDX-License-Identifier: MPL-2.0
//! Authored TMS9995 instructions and synthetic metadata at the resolved
//! socket boundary. The runtime checks real files separately.

use alloc::vec::Vec;
use top_core::pyuta::{FIRMWARE_LEN, FIRMWARE_SHA1, INPUT_CAPACITY};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, AudioSink, DeviceInput, DevicePath, Effect,
    EffectSink, KeySet, PyutaProbeExt, Rule, RuleAction, RuleSelector, SourceId, StepUnit,
    StopDetail, wire,
};

use super::*;

const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn console(cart: Option<Vec<u8>>) -> PyutaSession {
    let mut image = vec![0; FIRMWARE_LEN];
    // Internal workspace, program at 0200. Set backdrop 7 (the nominal
    // composite and component tables differ), start a tone, then sample
    // every input row and all three cartridge windows before IDLE.
    image[..4].copy_from_slice(&[0xf0, 0, 2, 0]);
    let mut code = Vec::new();
    for (port, data) in [
        (0xe002, 7_u16),
        (0xe002, 0x87),
        (0xe200, 0x8e),
        (0xe200, 0x0f),
        (0xe200, 0x90),
    ] {
        code.extend([0x0200, data << 8, 0xd800, port]);
    }
    for (reg, addr) in (1_u16..).zip([0xe800, 0xea00, 0xec00, 0xee00, 0x4000, 0x8000, 0xa000]) {
        code.extend([0xd020 | (reg << 6), addr]);
    }
    // LI R12,0 / SBO 0 / TB 0 / SBO -1 / IDLE. The final control
    // strobe shares its address with the first external CRU bit.
    code.extend([0x020c, 0, 0x1d00, 0x1f00, 0x1dff, 0x0340]);
    for (word, dest) in code.into_iter().zip(image[512..].chunks_exact_mut(2)) {
        dest.copy_from_slice(&word.to_be_bytes());
    }
    let boot = PyutaBoot {
        firmware: Firmware::resolve(Some((image.into(), FIRMWARE_SHA1))).unwrap(),
        cartridge: cart.map(|bytes| Cartridge::new(bytes.into(), &[]).unwrap()),
    };
    PyutaSession::boot(boot, NonZeroU64::MIN).unwrap()
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Sound {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {
        panic!("no external effects");
    }
}

fn run(session: &mut PyutaSession, ctl: RunControl) -> (RunOutcome, Sound, Vec<u8>) {
    let mut sound = Sound::default();
    let mut outputs = FrameOutputs {
        audio: &mut sound,
        effects: &mut NoEffects,
        video: VideoOut::None,
    };
    let result = session.run_frame(ctl, &mut outputs);
    let pixels = match outputs.video {
        VideoOut::Software(frame) => {
            assert_eq!((frame.width, frame.height), (284, 192));
            assert_eq!(frame.pitch, 284 * 4);
            frame.pixels.to_vec()
        }
        VideoOut::None => Vec::new(),
        _ => panic!("expected software frame"),
    };
    (result, sound, pixels)
}

fn field(session: &mut PyutaSession) -> (FrameDigests, Sound, Vec<u8>) {
    let (result, sound, pixels) = run(session, RUN);
    assert_eq!(result, RunOutcome::FrameDone);
    (session.digests().unwrap(), sound, pixels)
}

fn disc(port: u32, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path: DevicePath::port(port),
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}

fn keys(down: KeySet) -> HostEventKind {
    HostEventKind::Keys {
        path: DevicePath::CONSOLE,
        down,
    }
}

fn push(session: &mut PyutaSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

#[test]
fn pyuta_boot_reads_the_empty_slot_and_each_original_rom_window() {
    for (size, expected) in [
        (0, [0xff, 0xff, 0xff]),
        (8192, [0xff, 1, 1]),
        (16384, [0xff, 1, 2]),
        (32768, [1, 3, 4]),
    ] {
        let mut bytes = vec![0; size];
        for (marker, bank) in (1_u8..).zip(bytes.chunks_mut(8192)) {
            bank.fill(marker);
        }
        let mut session = console((size > 0).then_some(bytes));
        assert_eq!(session.cut(), Time::md(0));
        field(&mut session);
        let view = session.pyuta_view();
        assert_eq!(view.wp, 0xf000);
        assert_eq!([5, 6, 7].map(|i| view.workspace[i] >> 8), expected);
        assert_eq!(session.cut(), Time::md(FIELD_TICKS));
        assert_eq!(
            session.execution(),
            Some(top_host_api::ExecutionReport::EXACT)
        );
    }
}

#[test]
fn pyuta_composite_raster_and_mono_pcm_share_one_field_boundary() {
    let mut session = console(None);
    let av = session.av_info();
    assert_eq!((av.width, av.height), (284, 192));
    assert_eq!(av.aspect, ASPECT);
    assert_eq!(
        av.fps.numerator * FIELD_TICKS,
        av.fps.denominator.get() * TICKS_PER_SECOND
    );
    assert_eq!(av.sample_rate.numerator, 48_000);
    let (_, first, _) = field(&mut session);
    assert_eq!((first.first, first.frames[0]), (0, [0, 0]));
    let (_, second, pixels) = field(&mut session);
    assert_eq!(second.first, first.frames.len() as u64);
    assert!((801..=802).contains(&second.frames.len()));
    assert!(second.frames.iter().all(|[l, r]| l == r));
    assert!(second.frames.windows(2).any(|p| p[0] != p[1]));
    assert_eq!(pixels.len(), 284 * 192 * 4);
    assert!(
        pixels
            .chunks_exact(4)
            .all(|p| { u32::from_ne_bytes(p.try_into().unwrap()) & 0x00ff_ffff == 0x0033_dde6 })
    );
    let native = session.field().unwrap();
    assert!(native.info.complete && native.info.aligned);
    assert_eq!(native.lines.len(), 192);
    assert_eq!(native.codes.len(), 284 * 192);
    assert_eq!(native.info.end, session.cut());
    let speculative = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RUN
    };
    let (result, sound, pixels) = run(&mut session, speculative);
    assert_eq!(result, RunOutcome::FrameDone);
    assert!(pixels.is_empty() && sound.frames.is_empty());
    assert!(session.retained_picture().is_none());
}

#[test]
fn pyuta_handsets_and_panel_are_independent_and_replay_at_the_cut() {
    DISC.validate().unwrap();
    PANEL.validate().unwrap();
    let mut session = console(None);
    let mut recording = Vec::new();
    let down = KeySet::EMPTY.with(0).with(1).with(8).with(9);
    for kind in [disc(0, 0x91), disc(1, 0x120), keys(down)] {
        let event = HostEvent {
            at: Some(session.cut()),
            kind,
        };
        wire::encode_event(&event, &mut recording);
        session.push_event(event).unwrap();
    }
    assert_eq!(session.key_state(DevicePath::CONSOLE), Some(down));
    assert_eq!(
        session.device_state(DevicePath::port(1)).unwrap().actions,
        0x120
    );
    assert_eq!(session.pyuta_view().contacts, [0; 4]);
    let queued = session.state_hash().unwrap();
    let output = field(&mut session);
    let view = session.pyuta_view();
    assert_eq!(view.contacts, [0xc4, 0x0c, 0x30, 0x18]);
    assert_eq!(
        [1, 2, 3, 4].map(|i| view.workspace[i] >> 8),
        [0xc4, 0x0c, 0x30, 0x18]
    );
    let hash = session.state_hash().unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    let mut events = recording.as_slice();
    while !events.is_empty() {
        session
            .push_event(wire::decode_event(&mut events).unwrap())
            .unwrap();
    }
    assert_eq!(session.state_hash().unwrap(), queued);
    assert_eq!(field(&mut session), output);
    assert_eq!(session.state_hash().unwrap(), hash);
    for kind in [keys(KeySet::EMPTY), disc(0, 0), disc(1, 0)] {
        push(&mut session, kind).unwrap();
    }
    field(&mut session);
    assert_eq!(session.pyuta_view().contacts, [0; 4]);
}

#[test]
fn pyuta_replacing_complete_samples_releases_every_contact_at_the_same_cut() {
    let mut session = console(None);
    let panel = (0..12).fold(KeySet::EMPTY, KeySet::with);
    let all = [disc(0, 0x1f1), disc(1, 0x1f1), keys(panel)];
    for kind in all {
        push(&mut session, kind).unwrap();
    }
    assert_eq!(session.system().pyuta_contacts().rows(), [0xfc; 4]);
    assert_eq!(session.key_state(DevicePath::CONSOLE), Some(panel));
    for kind in [disc(0, 0), keys(KeySet::EMPTY), disc(1, 0)] {
        push(&mut session, kind).unwrap();
    }
    assert_eq!(session.system().pyuta_contacts().rows(), [0; 4]);
    field(&mut session);
    assert_eq!(session.pyuta_view().workspace[1..5], [0; 4]);
}

#[test]
fn pyuta_invalid_paths_samples_and_queue_overflow_are_atomic() {
    let mut session = console(None);
    field(&mut session);
    let before = session.state_hash().unwrap();
    for kind in [
        disc(2, 1),
        disc(0, 2),
        keys(KeySet::EMPTY.with(12)),
        HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY,
        },
        HostEventKind::Device {
            path: DevicePath {
                port: 0,
                sockets: [0, 1, 0],
            },
            input: DeviceInput::default(),
        },
    ] {
        assert!(push(&mut session, kind).is_err());
    }
    for (tick, err) in [
        (0, EventError::Past),
        (FIELD_TICKS + 1, EventError::Refused),
    ] {
        assert_eq!(
            session.push_event(HostEvent {
                at: Some(Time::md(tick)),
                kind: disc(0, 1)
            }),
            Err(err)
        );
    }
    assert_eq!(session.state_hash().unwrap(), before);
    for n in 0..INPUT_CAPACITY - 1 {
        push(&mut session, disc(0, u32::from(n % 2 == 0))).unwrap();
    }
    let full = session.state_hash().unwrap();
    assert_eq!(
        push(&mut session, keys(KeySet::EMPTY.with(0).with(1))),
        Err(EventError::Full)
    );
    assert_eq!(session.state_hash().unwrap(), full);
    push(&mut session, disc(0, 0)).unwrap();
    field(&mut session);
    assert_eq!(session.pyuta_view().contacts, [0; 4]);
}

#[test]
fn pyuta_only_files_can_migrate_from_before_the_psg_gain_change() {
    use top_state::file::{self, FileMachine};
    use top_state::{Scratch, Stateful, Synced};

    let mut session = console(None);
    let boot = session.boot.clone();
    let machine = Machine::new(boot.firmware, boot.cartridge);
    let mut identity = machine.identity();
    identity.behaviour_epoch = 1;
    identity.fingerprint = machine.prior_file_fingerprint(1).unwrap();
    let mut old = Synced::new(machine, NonZeroU64::new(2).unwrap(), &identity).unwrap();
    old.set_cut(top_time::Time::md(0));
    let mut scratch = Scratch::new(old.sys.scalars());
    let bytes = old.sys.config().with_file_identity(|id| {
        let prior = file::Identity { release: 1, ..*id };
        let (bound, _) = file::buffer_requirements(&old, &prior, &mut scratch).unwrap();
        let mut bytes = vec![0; bound];
        let len = file::encode(&old, &prior, &mut bytes, &mut scratch).unwrap();
        bytes.truncate(len);
        bytes
    });

    let initial = session.state_hash().unwrap();
    field(&mut session);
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
    assert_eq!(file::image_epoch(&current).unwrap(), 2);
}

#[test]
fn pyuta_state_round_trip_preserves_queued_keys_and_rejects_foreign_media() {
    let mut session = console(Some(vec![4; 8192]));
    field(&mut session);
    let keys_down = KeySet::EMPTY.with(5).with(11);
    push(&mut session, keys(keys_down)).unwrap();
    let saved = session.save_bytes(StateContext::File).unwrap();
    let expected = field(&mut session);
    let after = session.state_hash().unwrap();
    let mut damaged = saved.clone();
    damaged.truncate(damaged.len() - 1);
    let other = console(Some(vec![5; 8192]))
        .save_bytes(StateContext::File)
        .unwrap();
    for invalid in [damaged, other] {
        assert!(session.load_bytes(StateContext::File, &invalid).is_err());
        assert_eq!(session.state_hash().unwrap(), after);
        assert_eq!(session.retained_picture().unwrap().pixels, expected.2);
    }
    session
        .load_state(StateContext::File, StateSource::Bytes(&saved))
        .unwrap();
    assert!(session.retained_picture().is_none());
    assert_eq!(session.key_state(DevicePath::CONSOLE), Some(keys_down));
    assert_eq!(field(&mut session), expected);
    assert_eq!(session.state_hash().unwrap(), after);
    assert_eq!(session.pyuta_view().contacts, [0, 0x80, 0x80, 0]);
}

#[test]
fn pyuta_rewind_restores_picture_input_and_next_samples_then_branches() {
    let mut session = console(None);
    assert!(!session.configure_rewind(32, 4));
    assert!(session.configure_rewind(1 << 23, 4));
    let (_, _, picture) = field(&mut session);
    let original = session.state_hash().unwrap();
    let job = session.capture_rewind().unwrap().unwrap();
    if let Some(result) = job.compress() {
        assert!(session.accept_rewind(result));
    }
    assert!(session.capture_rewind().unwrap().is_none());
    push(&mut session, disc(1, 1)).unwrap();
    let next = field(&mut session);
    session.capture_rewind().unwrap();
    assert_eq!(session.rewind_available(), 1);
    assert!(session.rewind(2).is_err());
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().unwrap().pixels, picture);
    assert_eq!(session.state_hash().unwrap(), original);
    assert_eq!(
        session.device_state(DevicePath::port(1)).unwrap().actions,
        0
    );
    push(&mut session, disc(1, 1)).unwrap();
    assert_eq!(field(&mut session), next);
    session.capture_rewind().unwrap();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.rewind_available(), 0);
    assert!(session.retained_picture().is_none());
    assert_eq!(session.cut(), Time::md(0));
}

#[test]
fn pyuta_instruction_stop_keeps_the_pending_fetch_and_finishes_the_field_once() {
    let mut session = console(None);
    let expected = field(&mut console(None));
    let id = session
        .set_rule(Rule {
            source: SourceId(0),
            selector: RuleSelector::Instruction { pc: 0x200 },
        })
        .unwrap();
    let step = session.step(StepUnit::Field).unwrap();
    let (RunOutcome::Stopped(first), sound, pixels) = run(&mut session, RUN) else {
        panic!("missing instruction stop");
    };
    assert!(first.step_pending && !first.field_finalized);
    assert_eq!(first.stops[0].rule_id, id);
    assert!(sound.frames.is_empty() && pixels.is_empty());
    assert_eq!(session.pyuta_view().pc, 0x200);
    let (RunOutcome::Stopped(end), sound, pixels) = run(&mut session, RUN) else {
        panic!("missing field stop");
    };
    assert!(!end.step_pending && end.field_finalized);
    assert_eq!(end.stops[0].rule_id, step);
    assert_eq!((session.digests().unwrap(), sound, pixels), expected);
}

#[test]
fn pyuta_cru_stops_exclude_memory_and_control_strobes_at_the_same_address() {
    let mut session = console(None);
    let cpu = SourceId(0);
    let cru = session.io_space(cpu).unwrap();
    assert_eq!(session.io_address_mask(cpu), 0x7fff);
    let rule = |kind, last| Rule {
        source: cpu,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(cru),
            addresses: 0..=last,
            kind,
            lanes: 1,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    };
    assert!(session.set_rule(rule(AccessKind::Read, 0x8000)).is_err());
    let write = session.set_rule(rule(AccessKind::Write, 0x7fff)).unwrap();
    let read = session.set_rule(rule(AccessKind::Read, 0)).unwrap();
    let start = session.save_bytes(StateContext::File).unwrap();
    let expected = field(&mut console(None));
    for _ in 0..2 {
        session.load_bytes(StateContext::File, &start).unwrap();
        for (id, bit, data) in [(write, 0, 1), (read, 0, 0), (write, 0x7fff, 1)] {
            let RunOutcome::Stopped(stop) = run(&mut session, RUN).0 else {
                panic!("missing CRU stop");
            };
            assert_eq!(stop.stops.len(), 1);
            assert_eq!(stop.stops[0].rule_id, id);
            assert!(matches!(
                stop.stops[0].detail,
                StopDetail::Access { address, value, space, .. }
                    if address == bit && value == Some(data)
                        && space == AccessSpace::Architectural(cru)
            ));
        }
        assert_eq!(field(&mut session), expected);
    }
}

#[test]
fn pyuta_debug_reads_preserve_status_timer_and_both_word_byte_stops_resume() {
    let mut session = console(None);
    let expected = field(&mut console(None));
    let id = session
        .set_rule(Rule {
            source: SourceId(0),
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(AddressSpace(1)),
                addresses: 0x202..=0x203,
                kind: AccessKind::Read,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    for expected_addr in [0x202, 0x203] {
        let (result, audio, pixels) = run(&mut session, RUN);
        let RunOutcome::Stopped(reason) = result else {
            panic!("missing byte stop")
        };
        assert!(audio.frames.is_empty() && pixels.is_empty());
        assert_eq!(reason.stops[0].rule_id, id);
        assert!(
            matches!(reason.stops[0].detail, StopDetail::Access { address, .. } if address == expected_addr)
        );
    }
    session.clear_rule(id).unwrap();
    session.step(StepUnit::Line).unwrap();
    assert!(matches!(run(&mut session, RUN).0, RunOutcome::Stopped(_)));
    assert_eq!(session.cut(), Time::md(LINE_TICKS));
    assert_eq!(field(&mut session), expected);
    let before = session.state_hash().unwrap();
    let mut data = [0; 2];
    let view = session.probe().unwrap().pyuta_ext().unwrap().pyuta_view();
    assert_ne!(view.video_status & 0x80, 0);
    for _ in 0..2 {
        session.peek(AddressSpace(1), 0xe002, &mut data).unwrap();
        assert_eq!(data[0], view.video_status);
        session.peek(AddressSpace(1), 0xfffa, &mut data).unwrap();
        assert_eq!(u16::from_be_bytes(data), view.decrementer);
        session.peek(AddressSpace(2), 0x0f70, &mut data).unwrap();
        assert_eq!(data, [0; 2]);
    }
    assert!(session.peek(AddressSpace(1), 0xffff, &mut data).is_err());
    assert_eq!(session.state_hash().unwrap(), before);
}
