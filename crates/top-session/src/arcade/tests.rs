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
fn model1_session_keeps_independent_battery_eeprom_and_sample_phase() {
    use top_core::arcade::drivers::model1::RACING;
    let regions = assemble_regions(&REGISTRY.resolve(RACING.set).unwrap(), &[][..]).unwrap();
    let start = |eeprom: Option<&[u8]>| {
        ArcadeSession::boot_with_eeprom(
            &RACING,
            &regions,
            &[0xfe, 0xfd, 0xfb],
            None,
            eeprom,
            NonZeroU64::MIN,
        )
    };
    let mut cabinet = start(Some(&[0x52; 128])).unwrap();
    assert_eq!(cabinet.value("arcade_dip_a_sw1"), Some("on"));
    assert_eq!(cabinet.value("arcade_dip_b_sw2"), Some("on"));
    assert_eq!(cabinet.value("arcade_dip_c_sw3"), Some("on"));
    let av = cabinet.av_info();
    assert_eq!((av.width, av.height), (496, 384));
    assert_eq!(av.sample_rate, ratio(48_000, 1));
    cabinet.set_driving_inputs([0x7d, 0x39, 0x31]).unwrap();
    let pcm = run(&mut cabinet, 2);
    assert_eq!(pcm.first, [0, 834]);
    assert_eq!(pcm.frames.len(), 1668);
    assert_eq!(cabinet.cut(), Time::arcade(2 * 1_390_720));
    cabinet.reset(ResetKind::Soft).unwrap();
    let slot = cabinet.save_named_slot("panel").unwrap();
    let mut fresh = start(None).unwrap();
    assert_eq!(fresh.saves().image(EEPROM).unwrap(), &[0; 128]);
    fresh
        .load_state(StateContext::File, StateSource::Bytes(&slot))
        .unwrap();
    assert_eq!(fresh.saves().image(EEPROM).unwrap(), &[0x52; 128]);
    assert!(fresh.saves().detached(EEPROM).is_some());
    assert!(fresh.saves().detached(NVRAM).is_none());
    assert!(
        fresh
            .saves()
            .image(NVRAM)
            .unwrap()
            .iter()
            .all(|&b| b == 0xff)
    );
    let ArcadeMachine::Model1(c) = fresh.system.machine() else {
        panic!("wrong driver")
    };
    assert_eq!(c.driving_inputs(), Some([0x7d, 0x39, 0x31]));
}
