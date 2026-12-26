// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::arcade::{REGISTRY, assemble_regions, test_board::GAME};
use top_host_api::{AddressSpace, AudioSink, Effect, EffectSink, SourceId};
fn boot(dips: &[u8]) -> Result<ArcadeSession, top_state::StateError> {
    let regions = assemble_regions(&REGISTRY.resolve(GAME.set).unwrap(), &[][..]).unwrap();
    ArcadeSession::boot(&GAME, &regions, dips, None, NonZeroU64::MIN)
}
#[derive(Default)]
struct Pcm {
    first: Vec<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.first.push(batch.first);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

const RETAINED: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn frame(session: &mut ArcadeSession, pcm: &mut Pcm) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: pcm,
        effects: &mut NoEffects,
    };
    let outcome = session.run_frame(RETAINED, &mut out);
    let shown = matches!(out.video, VideoOut::Software(_));
    assert_eq!(shown, outcome == RunOutcome::FrameDone);
    outcome
}

fn run(session: &mut ArcadeSession, frames: usize) -> Pcm {
    let mut pcm = Pcm::default();
    for _ in 0..frames {
        assert_eq!(frame(session, &mut pcm), RunOutcome::FrameDone);
    }
    pcm
}

fn push(session: &mut ArcadeSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn device(path: DevicePath, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}
#[test]
fn arcade_multi_bank_validation_and_dip_options() {
    for invalid in [&[][..], &[0, 0], &[4]] {
        assert!(boot(invalid).is_err());
    }
    let session = boot(&[3]).unwrap();
    assert_eq!(session.value(TEST_MODE), Some("on"));
    assert_eq!(session.value(COINAGE), Some("two"));
}
#[test]
fn arcade_jamma_and_probe_follow_nvram_across_reset() {
    let mut session = boot(&[0]).unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 1 | 512)).unwrap();
    push(&mut session, device(DevicePath::port(1), 8)).unwrap();
    assert_eq!(
        session.system.machine().inputs().players[1].bits,
        PlayerInput::RIGHT | PlayerInput::START
    );
    assert_eq!(run(&mut session, 2).frames.len(), 1600);
    session.reset(ResetKind::Soft).unwrap();
    let probe = session.probe().unwrap();
    let mut count = [0];
    probe.peek(AddressSpace(0), 0, &mut count).unwrap();
    assert_eq!(count, [1]);
    assert!(probe.peek(AddressSpace(0), 256, &mut count).is_err());
    assert_eq!(probe.registers(SourceId(0)).unwrap()[0].value, 1600);
}
#[test]
fn arcade_state_and_rewind_restore_picture_time_and_battery() {
    let mut session = boot(&[0]).unwrap();
    assert!(session.configure_rewind(1 << 22, 10));
    run(&mut session, 1);
    session.capture_rewind().unwrap();
    let picture = session.retained_picture().pixels.to_vec();
    let bytes = session.save_named_slot("one").unwrap();
    push(&mut session, device(DevicePath::CONSOLE, 1)).unwrap();
    let sound = run(&mut session, 1);
    session.capture_rewind().unwrap();
    assert_ne!(session.retained_picture().pixels, picture);
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().pixels, picture);
    assert_eq!(session.system.machine().nvram()[0], 0);
    run(&mut session, 2);
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, vec![800]);
    assert_eq!(sound.frames, replay.frames);
}

#[test]
fn frogger_portrait_raw_dips_and_pcm_follow_rewind() {
    let game = REGISTRY.game("frogger_diag").unwrap();
    let [main, sound] = frogger::diagnostic_programs();
    let regions = assemble_regions(
        &REGISTRY.resolve(game.set).unwrap(),
        &[("m", main.as_slice()), ("s", sound.as_slice())][..],
    )
    .unwrap();
    let mut session = ArcadeSession::boot(game, &regions, &[0x85], None, NonZeroU64::MIN).unwrap();
    assert_eq!(session.ticks_per_second().get(), 6_144_000);
    let av = session.av_info();
    assert_eq!(
        (av.width, av.height, av.aspect, av.fps),
        (224, 256, ratio(7, 8), ratio(2000, 33))
    );
    assert_eq!(session.value(TEST_MODE), None);
    assert_eq!(session.value("arcade_frogger_dip_1"), Some("0"));
    assert_eq!(session.value("arcade_frogger_dip_7"), Some("1"));
    assert_eq!(session.integrity().options.len(), 8);
    assert!(session.configure_rewind(1 << 22, 10));
    push(&mut session, device(DevicePath::CONSOLE, 1 | 256)).unwrap();
    push(
        &mut session,
        device(DevicePath::port(0), PlayerInput::UP.into()),
    )
    .unwrap();
    let first = run(&mut session, 1);
    assert_eq!(first.first, [0]);
    assert_eq!(first.frames.len(), 792);
    assert!(first.frames.iter().any(|s| s[0] != 0));
    assert!(first.frames.iter().all(|s| s[0] == s[1]));
    assert_eq!(session.cut().edge, 101_376);
    let picture = session.retained_picture();
    assert_eq!(picture.pitch, 896);
    for (i, pixel) in picture.pixels.chunks_exact(4).enumerate() {
        let expected: u32 = if i < 224 * 128 {
            0xff00_0047
        } else {
            0xff00_0000
        };
        assert_eq!(pixel, expected.to_ne_bytes());
    }
    let portrait = picture.pixels.to_vec();
    session.capture_rewind().unwrap();
    let slot = session.save_named_slot("one").unwrap();
    let expected = run(&mut session, 1);
    assert_eq!(expected.first, [792]);
    session.capture_rewind().unwrap();
    session.video.pixels.fill(0);
    session.rewind(1).unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    assert_eq!(run(&mut session, 1).frames, expected.frames);
    session.video.pixels.fill(0);
    session
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, portrait);
    let replay = run(&mut session, 1);
    assert_eq!(replay.first, expected.first);
    assert_eq!(replay.frames, expected.frames);
}

#[test]
fn cps2_pcm_indices_and_picture_survive_restore() {
    let game = REGISTRY.game("cps2_test").unwrap();
    let regions = top_core::arcade::romset::cps2::diagnostic_regions(&REGISTRY).unwrap();
    let mut session = ArcadeSession::boot(game, &regions, &[], None, NonZeroU64::MIN).unwrap();
    assert!(session.schema().is_empty());
    assert_eq!(session.ticks_per_second().get(), 240_000_000);
    let first = run(&mut session, 1);
    assert_eq!(first.first, [0]);
    assert_eq!(first.frames.len(), 805);
    assert_eq!(first.frames[0], [0, 0]);
    assert_eq!(first.frames[1], [0x1234, -292]);
    let picture = session.retained_picture();
    assert_eq!((picture.width, picture.height), (384, 224));
    assert_eq!(picture.aspect, ratio(4, 3));
    let pixels = picture.pixels.to_vec();
    let state = session.save_named_slot("cps2").unwrap();
    let next = run(&mut session, 1);
    assert_eq!(next.first, [805]);
    assert_eq!(next.frames.len(), 805);
    session
        .load_state(StateContext::File, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(session.retained_picture().pixels, pixels);
    let replay = run(&mut session, 1);
    assert_eq!(next.first, replay.first);
    assert_eq!(next.frames, replay.frames);
}
