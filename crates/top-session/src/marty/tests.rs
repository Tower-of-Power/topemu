// SPDX-License-Identifier: MPL-2.0
//! Synthetic 386 reset vector, settings write and halt. No external media.

use top_core::marty::{
    Battery, Buttons, Disk, FillProfile, FloppyImage, Part, PowerOn, Roms, Start, Unit,
    blank_serial_rom,
};
use top_host_api::{DeviceInput, DevicePath};
use top_time::civil::CivilTime;

use super::*;
use crate::save_set::DetachReason;

fn boot(setting: u8, floppy: Option<u8>) -> MartySession {
    let mut system = vec![0; Part::System.size()];
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf8]);
    system[0x3_8000..][..10]
        .copy_from_slice(&[0xba, 0, 0x30, 0xb0, setting, 0xee, 0xfa, 0xf4, 0xeb, 0xfd]);
    let zeros = vec![0; Part::Os.size()];
    let roms = Roms::new(|part| match part {
        Part::System => Some(&system[..]),
        part => Some(&zeros[..part.size()]),
    })
    .unwrap();
    let launch = Launch {
        roms,
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Date(CivilTime::Y2000),
        floppy: floppy.map(|byte| {
            let image = FloppyImage::open(&vec![byte; 1_261_568]).unwrap().remove(0);
            Disk::new(image, true)
        }),
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
    };
    MartySession::boot(launch, NonZeroU64::MIN, SaveSet::new()).unwrap()
}

#[derive(Default)]
struct Sound(Option<(u64, usize)>);

impl top_host_api::AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        self.0 = Some((batch.first, batch.frames.len()));
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn run(session: &mut MartySession, phase: ExecutionPhase) {
    let start = session.cut();
    let mut sound = Sound::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut sound,
        effects: &mut NoEffects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    if phase == ExecutionPhase::Speculative {
        assert!(matches!(out.video, VideoOut::None));
        assert_eq!(sound.0, None);
        return;
    }
    let VideoOut::Software(frame) = out.video else {
        panic!("no field")
    };
    assert_eq!(frame.pitch, frame.width * 4);
    assert_eq!(frame.pixels.len(), (frame.pitch * frame.height) as usize);
    let field = frame.field.unwrap();
    assert!(field.complete);
    assert_eq!(field.start, start);
    assert_eq!(field.end, Time::marty(start.edge + Grid::FIELD));
    let (first, count) = sound.0.unwrap();
    assert_eq!(first, position(start));
    assert_eq!(first + count as u64, position(field.end));
}

#[derive(Default)]
struct File(Vec<u8>);

impl StateSink for File {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn marty_fields_and_port_levels_replay_from_a_file() {
    let mut session = boot(0x53, Some(1));
    session.set_device(1, MOUSE).unwrap();
    let path = DevicePath::port(1);
    let mut input = DeviceInput {
        actions: 1,
        ..DeviceInput::default()
    };
    input.axes[0] = 17;
    session
        .push_event(HostEvent {
            at: Some(session.cut()),
            kind: HostEventKind::Device { path, input },
        })
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let mut state = File::default();
    assert_eq!(
        session.save_state(StateContext::File, &mut state),
        Ok(StateToken::Unmanaged)
    );
    run(&mut session, ExecutionPhase::Retained);
    let expected = (session.state_hash().unwrap(), session.digests().unwrap());
    session.set_device(1, SIX_BUTTON).unwrap();
    session
        .load_state(StateContext::File, StateSource::Bytes(&state.0))
        .unwrap();
    assert!(session.retained_picture().is_none());
    assert_eq!(session.digests(), None);
    assert_eq!(session.device(1), Some(MOUSE));
    let levels = session.device_state(path).unwrap();
    assert_eq!((levels.actions, levels.axes[0]), (1, 0));
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(
        (session.state_hash().unwrap(), session.digests().unwrap()),
        expected
    );
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut(), Time::marty(0));
    assert_eq!(session.system().machine().memory().setting(0), 0x53);
    assert_eq!(
        session.system().machine().disk().image().unwrap().bytes()[0],
        1
    );
    assert_eq!(session.device(1), Some(MOUSE));
}

#[test]
fn marty_refuses_foreign_firmware_floppy_and_damaged_state_atomically() {
    let mut session = boot(1, Some(1));
    run(&mut session, ExecutionPhase::Retained);
    let before = session.state_hash().unwrap();
    for (setting, floppy) in [(1, Some(2)), (1, None), (2, Some(1))] {
        let file = boot(setting, floppy)
            .save_bytes(StateContext::File)
            .unwrap();
        let result = session.load_bytes(StateContext::File, &file);
        if setting == 1 {
            let unit = floppy.map(|byte| {
                use sha2::{Digest as _, Sha256};
                Sha256::digest(vec![byte; 1_261_568]).into()
            });
            assert_eq!(
                result,
                Err(StateError::OtherUnit {
                    at: DevicePath::port(2),
                    unit
                })
            );
        } else {
            assert!(result.is_err());
        }
        assert_eq!(session.state_hash().unwrap(), before);
        assert!(session.retained_picture().is_some());
    }
    let file = session.save_bytes(StateContext::File).unwrap();
    assert!(
        session
            .load_bytes(StateContext::File, &file[..file.len() / 2])
            .is_err()
    );
    assert_eq!(session.state_hash().unwrap(), before);
    assert_eq!(
        session.save_bytes(StateContext::Netplay),
        Err(StateError::Unsupported)
    );
}

#[test]
fn marty_only_offers_retained_saves_and_preserves_a_pending_clock_on_detach() {
    let mut session = boot(0x53, None);
    let initial = session.save_bytes(StateContext::File).unwrap();
    let clock = session.confirmed_clock();
    run(&mut session, ExecutionPhase::Speculative);
    assert!(session.saves().waiting().next().is_none());
    assert_eq!(session.confirmed_clock(), clock);
    session
        .load_bytes(StateContext::SameInstance, &initial)
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let written = session.confirmed_clock();
    assert_ne!(written, clock);
    assert_eq!(session.saves().image(SETTINGS).unwrap()[0], 0x53);
    session.load_bytes(StateContext::File, &initial).unwrap();
    assert_eq!(
        session.saves().detached(SETTINGS),
        Some(DetachReason::Loaded)
    );
    assert_eq!(session.saves().detached(BACKUP), None);
    assert_eq!(session.saves().image(SETTINGS).unwrap()[0], 0);
    assert_eq!(session.saves().offer(SETTINGS).unwrap().image[0], 0x53);
    assert_eq!(session.confirmed_clock(), written);
}
