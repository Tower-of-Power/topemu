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

fn synthetic(name: &str) -> ArcadeSession {
    use alloc::boxed::Box;
    use top_core::arcade::{LoadOp, RegionId, RomEntry, RomFlags, RomSetDef, Signature};

    let game = REGISTRY.game(name).unwrap();
    // Write the narrow-mode bit at reset, then halt.
    let code = [0x09, 0x80, 0xf4, 0, 0xf3, 1, 0xff, 0x31, 0, 0];
    let sig = Signature::of(&code);
    let set = Box::leak(Box::new(RomSetDef {
        regions: game.set.regions,
        entries: Box::leak(Box::new([RomEntry {
            name: "test",
            region: RegionId::MainCpu,
            offset: 0xf_fff0,
            length: code.len(),
            op: LoadOp::Raw,
            crc32: sig.crc32,
            sha1: sig.sha1,
            flags: RomFlags::NONE,
        }])),
        ..RomSetDef::empty("synthetic")
    }));
    let regions =
        assemble_regions(&REGISTRY.resolve(set).unwrap(), &[("test", &code[..])][..]).unwrap();
    ArcadeSession::boot(game, &regions, &[15], None, NonZeroU64::MIN).unwrap()
}

#[test]
fn radm_device_samples_crop_and_audio_continue_after_restore() {
    devices::DRIVING.validate().unwrap();
    devices::ARCADE_CABINET.validate().unwrap();
    let mut session = synthetic("radm");
    let path = DevicePath::port(0);
    assert_eq!(session.frame_number(), 0);
    assert_eq!(session.device(0), Some(WHEEL));
    assert!(session.set_device(0, JOYSTICK).is_err());
    assert!(session.set_device(1, JOYSTICK).is_err());
    assert_eq!(session.set_device(0, WHEEL), Ok(()));
    assert!(session.controls(DevicePath::port(1)).is_none());
    assert_eq!(session.device_state(path).unwrap().axes[0], 128);
    let mut input = DeviceInput {
        actions: 48,
        ..DeviceInput::default()
    };
    input.axes[..3].copy_from_slice(&[121, 255, 17]);
    push(&mut session, HostEventKind::Device { path, input }).unwrap();
    let switches = (1 << devices::BOARD_TEST) | 256 | 1;
    push(&mut session, device(DevicePath::CONSOLE, switches)).unwrap();
    assert_eq!(session.device_state(path).unwrap(), input);
    let mut bad = input;
    bad.axes[1] = 256;
    assert!(push(&mut session, HostEventKind::Device { path, input: bad }).is_err());
    assert_eq!(session.device_state(path).unwrap(), input);
    let sound = run(&mut session, 3);
    assert_eq!(session.cut().edge, 1_610_795);
    assert_eq!(session.frame_number(), 2);
    assert_eq!(sound.first, [0, 800, 1600]);
    assert_eq!(sound.frames.len(), 2400);
    let image = session.retained_picture();
    assert_eq!(
        (image.width, image.height, image.pitch),
        (320, 224, 416 * 4)
    );
    assert_eq!(session.av_info().max_width, 416);
    let bytes = session.save_named_slot("panel").unwrap();
    push(&mut session, device(path, 0)).unwrap();
    session.reset(ResetKind::Soft).unwrap();
    session
        .load_state(StateContext::File, StateSource::Bytes(&bytes))
        .unwrap();
    assert_eq!(session.retained_picture().width, 320);
    assert_eq!(session.device_state(path).unwrap(), input);
    assert_eq!(
        session.device_state(DevicePath::CONSOLE).unwrap().actions,
        switches
    );
    assert_eq!(run(&mut session, 1).first, [2400]);
}

#[test]
fn system32_expansion_ports_and_four_independent_starts() {
    let mut session = synthetic("spidmanu");
    for port in 0..4 {
        let path = DevicePath::port(port);
        session.controls(path).unwrap().validate().unwrap();
        push(&mut session, device(path, 1 << port)).unwrap();
    }
    let buttons = 0xf0f;
    push(&mut session, device(DevicePath::CONSOLE, buttons)).unwrap();
    for port in 0..4 {
        let state = session.device_state(DevicePath::port(port)).unwrap();
        assert_eq!(state.actions, 1 << port);
    }
    assert_eq!(
        session.device_state(DevicePath::CONSOLE).unwrap().actions,
        buttons
    );
    assert!(session.controls(DevicePath::port(4)).is_none());
}
