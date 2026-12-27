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

const FLOPPY_BYTES: usize = 1_261_568;

fn floppy_tag(byte: u8) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(vec![byte; FLOPPY_BYTES]).into()
}

fn boot(setting: u8, floppy: Option<u8>) -> MartySession {
    boot_program(&[0xba, 0, 0x30, 0xb0, setting, 0xee], floppy)
}

pub(super) fn boot_program(program: &[u8], floppy: Option<u8>) -> MartySession {
    let mut system = vec![0; Part::System.size()];
    // Reset at physical FFFFF0h, then far jump to F800:0000.
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf8]);
    let code = &mut system[0x3_8000..];
    code[..program.len()].copy_from_slice(program);
    code[program.len()..][..4].copy_from_slice(&[0xfa, 0xf4, 0xeb, 0xfd]); // CLI, HLT, JMP back to HLT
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
            let image = FloppyImage::open(&vec![byte; FLOPPY_BYTES])
                .unwrap()
                .remove(0);
            Disk::new(image, true)
        }),
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
    };
    MartySession::boot(launch, ClockSource::Host, NonZeroU64::MIN, SaveSet::new()).unwrap()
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
            assert_eq!(
                result,
                Err(StateError::OtherUnit {
                    at: DevicePath::port(2),
                    unit: floppy.map(floppy_tag),
                })
            );
        } else {
            assert!(result.is_err());
        }
        assert_eq!(session.state_hash().unwrap(), before);
        assert!(session.retained_picture().is_some());
    }
    let file = session.save_bytes(StateContext::File).unwrap();
    let mut empty = boot(1, None);
    let empty_before = empty.state_hash().unwrap();
    assert_eq!(
        empty.load_bytes(StateContext::File, &file),
        Err(StateError::OtherUnit {
            at: DevicePath::port(2),
            unit: Some(floppy_tag(1)),
        })
    );
    assert_eq!(empty.state_hash().unwrap(), empty_before);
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

fn write_date() -> Vec<u8> {
    // IN AL, DX / TEST AL, 80h / JZ back to IN. Select digit 12 (year
    // tens), load 9 and release the clock. RAM stays at its power-on fill.
    let mut program = vec![0xba, 0x70, 0, 0xec, 0xa8, 0x80, 0x74, 0xfb];
    for (port, value) in [
        (0x80, 0x80),
        (0x70, 12),
        (0x80, 0x81),
        (0x80, 0x80),
        (0x70, 9),
        (0x80, 0x82),
        (0x80, 0x80),
    ] {
        program.extend([0xba, port, 0, 0xb0, value, 0xee]);
    }
    program
}

#[test]
fn marty_a_guest_date_write_alone_marks_settings_due_but_ticking_does_not() {
    let mut session = boot_program(&write_date(), None);
    let before = session.save_bytes(StateContext::SameInstance).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let clock = session.confirmed_clock();
    assert_eq!(clock.chip.digits[12], 9);
    assert_eq!(clock.revision, 1);
    let offer = session.saves().offer(SETTINGS).unwrap();
    assert!(offer.image.iter().all(|byte| *byte == 0));
    session
        .saves()
        .acknowledge(offer.key, offer.write, crate::WriteAck::Complete);
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.confirmed_clock().revision, clock.revision);
    assert!(session.saves().waiting().next().is_none());

    session
        .load_bytes(StateContext::SameInstance, &before)
        .unwrap();
    assert!(session.saves().waiting().next().is_none());
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.confirmed_clock().revision, clock.revision + 1);
    assert!(session.saves().offer(SETTINGS).is_some());
}

#[test]
fn marty_loading_an_older_date_preserves_a_pending_clock_only_write() {
    let mut session = boot_program(&write_date(), None);
    let before = session.save_bytes(StateContext::File).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    let written = session.confirmed_clock();
    assert_eq!(written.chip.digits[12], 9);
    session.load_bytes(StateContext::File, &before).unwrap();
    assert_ne!(session.system().machine().clock().kept(), written.chip);
    assert_eq!(
        session.saves().detached(SETTINGS),
        Some(DetachReason::Loaded)
    );
    assert_eq!(session.saves().detached(BACKUP), None);
    let offer = session.saves().offer(SETTINGS).unwrap();
    assert_eq!(&*offer.image, session.saves().image(SETTINGS).unwrap());
    assert_eq!(session.confirmed_clock(), written);
}

#[test]
fn marty_power_cycle_keeps_elapsed_time_without_another_date_write() {
    use top_host_api::clock::ClockBase;

    // Check setting zero. On the first boot set it and write the date.
    // On subsequent boots halt immediately.
    let mut program = vec![
        0xba, 0, 0x30, 0xec, 0x84, 0xc0, 0x74, 2, 0xfa, 0xf4, 0xb0, 1, 0xee,
    ];
    program.extend(write_date());
    let mut session = boot_program(&program, None);
    run(&mut session, ExecutionPhase::Retained);
    let first = session.confirmed_clock();
    assert_eq!(first.revision, 1);
    let mut base = ClockBase::new(100, first.cut, first.revision);
    let offer = session.saves().offer(SETTINGS).unwrap();
    session
        .saves()
        .acknowledge(offer.key, offer.write, crate::WriteAck::Complete);
    run(&mut session, ExecutionPhase::Retained);
    let before = session.confirmed_clock();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.confirmed_clock(), before);
    run(&mut session, ExecutionPhase::Retained);
    let after = session.confirmed_clock();
    assert_eq!(after.cut.edge, 3 * Grid::FIELD);
    assert_eq!(after.chip.digits[12], 9);
    assert!(!base.follow(200, after.cut, after.revision));
    assert_eq!(base.stamp(200, after.cut, HZ), 100);
    assert!(session.saves().waiting().next().is_none());
}

#[test]
fn marty_shows_native_rgb_spans_with_gaps_and_field_parity() {
    use av::{Aperture, FrameSink, Parity, PixelCode, SourceId, Span, VideoStandard};

    let mut picture = Picture::new();
    let (mut writer, painter) = picture.begin();
    let rgb = PixelCode::rgb888(SourceId::MartyVideo, Some([0x12, 0x34, 0x56]));
    for (raster, dot) in [(12, 300), (12, 302), (14, 301)] {
        let origin = u64::from(raster) * Grid::LINE;
        let span = Span {
            raster,
            start: origin + dot * 1206,
            period: 1206,
        };
        writer.raster_span(origin, span, &[rgb]);
    }
    let field = writer.finish(av::FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start: 0,
        end: Grid::FIELD,
        parity: Parity::Even,
        aligned: true,
        start_cut: None,
    });
    painter.show(&field);
    let frame = picture.frame().unwrap();
    assert_eq!((frame.width, frame.height), (3, 3));
    assert_eq!(frame.field.unwrap().parity, Parity::Even);
    let pixels: Vec<_> = frame
        .pixels
        .chunks_exact(4)
        .map(|p| u32::from_ne_bytes(p.try_into().unwrap()))
        .collect();
    let colour = 0x0012_3456;
    assert_eq!(pixels, [colour, 0, colour, 0, 0, 0, 0, colour, 0]);
}
