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
    boot_with_disk(
        program,
        floppy.map(|byte| disk(byte, true)),
        ClockSource::Host,
    )
}

fn disk(byte: u8, protected: bool) -> Disk {
    let image = FloppyImage::open(&vec![byte; FLOPPY_BYTES])
        .unwrap()
        .remove(0);
    Disk::new(image, protected)
}

fn boot_disk(floppy: Option<Disk>) -> MartySession {
    // Isolate floppy lineage from the saved clock when the test rewinds.
    boot_with_disk(&[], floppy, ClockSource::Fixed)
}

fn boot_with_disk(program: &[u8], floppy: Option<Disk>, source: ClockSource) -> MartySession {
    boot_with_ram(program, floppy, source, RamSize::default())
}

fn boot_with_ram(
    program: &[u8],
    floppy: Option<Disk>,
    source: ClockSource,
    ram: RamSize,
) -> MartySession {
    let launch = synthetic_launch(Model::Console, program, floppy, ram);
    MartySession::boot(launch, source, NonZeroU64::MIN, SaveSet::new()).unwrap()
}

fn synthetic_launch(model: Model, program: &[u8], floppy: Option<Disk>, ram: RamSize) -> Launch {
    let mut system = vec![0; Part::System.size()];
    // Reset at physical FFFFF0h, then far jump to F800:0000.
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf8]);
    let code = &mut system[0x3_8000..];
    code[..program.len()].copy_from_slice(program);
    code[program.len()..][..4].copy_from_slice(&[0xfa, 0xf4, 0xeb, 0xfd]); // CLI, HLT, JMP back to HLT
    let zeros = vec![0; Part::Os.size()];
    let roms = Roms::for_model(model, |part| match part {
        Part::System => Some(&system[..]),
        part => Some(&zeros[..part.size()]),
    })
    .unwrap();
    Launch {
        ram,
        roms,
        serial_rom: blank_serial_rom(),
        battery: Battery::default(),
        clock: Start::Date(CivilTime::Y2000),
        floppy,
        units: [Unit::Console(Buttons::NONE), Unit::Empty],
        power: PowerOn {
            seed: 0,
            profile: FillProfile::Zeros,
        },
        enhancements: Enhancements::STOCK,
    }
}

#[test]
fn marty_car_session_keeps_the_drive_absent_across_resets_and_state_loads() {
    use top_host_api::{MARTY_PORTS, MartyProbeExt};

    // Enable drive IRQ, request a sector and store the status word at 0500h.
    let code = [
        0x31, 0xc0, 0x8e, 0xd8, 0xba, 8, 2, 0xb0, 1, 0xee, 0xba, 0, 2, 0xb0, 0x80, 0xee, 0xed,
        0xa3, 0, 5,
    ];
    let start = |model, floppy| {
        MartySession::boot(
            synthetic_launch(model, &code, floppy, RamSize::Standard),
            ClockSource::Fixed,
            NonZeroU64::MIN,
            SaveSet::new(),
        )
    };
    assert!(matches!(
        start(Model::Car, Some(disk(1, false))),
        Err(StateError::IncompatibleOption(_))
    ));
    let mut car = start(Model::Car, None).unwrap();
    let mut home = start(Model::Console, Some(disk(1, false))).unwrap();
    run(&mut car, ExecutionPhase::Retained);
    let file = car.save_bytes(StateContext::File).unwrap();
    let other = home.save_bytes(StateContext::File).unwrap();
    for (session, foreign) in [(&mut car, &other), (&mut home, &file)] {
        let before = session.state_hash().unwrap();
        let digests = session.digests();
        let cut = session.cut();
        assert_eq!(
            session.load_bytes(StateContext::File, foreign),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.cut(), cut);
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.digests(), digests);
    }
    assert!(car.retained_picture().is_some());
    assert!(home.saves().image(FLOPPY).is_some());
    let before = car.state_hash().unwrap();
    car.reset(ResetKind::PowerOn).unwrap();
    car.load_bytes(StateContext::File, &file).unwrap();
    assert_eq!(car.state_hash().unwrap(), before);
    assert_eq!(car.options().value(MODEL_KEY), Some("car"));
    assert_eq!(car.info().systems, ["FM Towns Car Marty"]);
    assert!(car.info().content_types.is_empty());
    assert!(car.system().machine().disk().is_none());
    assert!(car.marty_io().unwrap().floppy.is_none());
    assert_eq!(&car.system().machine().main_ram()[0x500..0x502], &[0xff; 2]);
    let mut ports = [0; 15];
    car.peek(MARTY_PORTS, 0x0200, &mut ports).unwrap();
    assert_eq!(ports, [0xff; 15]);
    assert!(car.saves().image(FLOPPY).is_none());
    assert!(car.saves().offer(FLOPPY).is_none());
    assert!(car.saves().image(SETTINGS).is_some());
    assert!(car.saves().image(BACKUP).is_some());
}

#[test]
fn marty_floppy_rewind_confirms_only_retained_patches_and_flushes_before_detach() {
    assert_eq!(boot_disk(None).saves().image(FLOPPY), None);
    let mut session = boot_disk(Some(disk(7, false)));
    let original = session.save_bytes(StateContext::SameInstance).unwrap();
    let clean = [0, 1];
    assert_eq!(session.saves().image(FLOPPY), Some(&clean[..]));

    // One double-density track at 360 rpm, with a single changed cell.
    let mut patch = vec![0, 1, 0, 0, 3, 0x68, 1];
    patch.resize(7 + 10_416 + 1_302, 0);
    patch[12] = 0x27;
    let mut changed = disk(7, false);
    changed.load_overlay(&patch).unwrap();
    let state = boot_disk(Some(changed))
        .save_bytes(StateContext::SameInstance)
        .unwrap();
    session
        .load_bytes(StateContext::SameInstance, &state)
        .unwrap();
    run(&mut session, ExecutionPhase::Speculative);
    assert_eq!(session.saves().image(FLOPPY), Some(&clean[..]));
    assert!(session.saves().offer(FLOPPY).is_none());
    session
        .load_bytes(StateContext::SameInstance, &original)
        .unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.saves().offer(FLOPPY).is_none());
    session
        .load_bytes(StateContext::SameInstance, &state)
        .unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(session.saves().image(FLOPPY), Some(patch.as_slice()));
    assert_eq!(session.saves().detached(FLOPPY), None);
    let revision = session.system().machine().disk().unwrap().revision();
    run(&mut session, ExecutionPhase::Retained);
    assert_eq!(
        session.system().machine().disk().unwrap().revision(),
        revision
    );
    session.load_bytes(StateContext::File, &state).unwrap();
    assert_eq!(session.saves().detached(FLOPPY), None);
    session.load_bytes(StateContext::File, &original).unwrap();
    assert_eq!(session.saves().detached(FLOPPY), Some(DetachReason::Loaded));
    assert_eq!(session.saves().detached(BACKUP), None);
    assert_eq!(session.saves().detached(SETTINGS), None);
    assert_eq!(session.saves().image(FLOPPY), Some(&clean[..]));
    let pending = session.saves().offer(FLOPPY).unwrap();
    assert_eq!(&*pending.image, patch);
    session
        .saves()
        .acknowledge(FLOPPY, pending.write, crate::WriteAck::Complete);
    run(&mut session, ExecutionPhase::Retained);
    assert!(session.saves().offer(FLOPPY).is_none());
}

#[test]
fn marty_foreign_write_protection_alone_detaches_only_the_floppy() {
    for protected in [true, false] {
        let mut session = boot_disk(Some(disk(1, !protected)));
        let state = boot_disk(Some(disk(1, protected)))
            .save_bytes(StateContext::File)
            .unwrap();
        session.load_bytes(StateContext::File, &state).unwrap();
        let check = |session: &mut MartySession| {
            let machine = session.system().machine();
            let expected = [u8::from(protected), 1];
            assert_eq!(
                machine.peek_io().floppy.unwrap().drive().protected,
                protected
            );
            assert_eq!(machine.disk().unwrap().protected(), protected);
            assert_eq!(machine.disk().unwrap().overlay(), expected);
            let saves = session.saves();
            assert_eq!(saves.image(FLOPPY), Some(&expected[..]));
            assert_eq!(saves.detached(FLOPPY), Some(DetachReason::Loaded));
            assert_eq!(saves.detached(SETTINGS), None);
            assert_eq!(saves.detached(BACKUP), None);
            assert!(saves.waiting().next().is_none());
        };
        check(&mut session);
        session.reset(ResetKind::PowerOn).unwrap();
        run(&mut session, ExecutionPhase::Retained);
        check(&mut session);
    }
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
        session
            .system()
            .machine()
            .disk()
            .unwrap()
            .image()
            .unwrap()
            .bytes()[0],
        1
    );
    assert_eq!(session.device(1), Some(MOUSE));
}

#[test]
fn marty_fitted_ram_survives_power_cycles_and_foreign_states_are_atomic() {
    use top_host_api::{DebugError, MARTY_BUS, MARTY_MAIN_RAM, MARTY_PORTS};

    // OUT 05E8h, 0 via DX, then read the size and its open neighbour into AX.
    // Store both bytes at 0500h so the guest and the probe can be compared.
    let program = [
        0x31, 0xc0, 0x8e, 0xd8, 0xba, 0xe8, 0x05, 0xee, 0xed, 0xa3, 0, 5,
    ];
    let start = |ram| boot_with_ram(&program, None, ClockSource::Fixed, ram);
    for (ram, other, key, size, port) in [
        (
            RamSize::Standard,
            RamSize::Expanded,
            "2mib",
            0x20_0000,
            0xff,
        ),
        (RamSize::Expanded, RamSize::Standard, "4mib", 0x40_0000, 4),
    ] {
        let mut session = start(ram);
        run(&mut session, ExecutionPhase::Retained);
        let mut bytes = [0; 2];
        session.peek(MARTY_PORTS, 0x05e8, &mut bytes).unwrap();
        assert_eq!(bytes, [port, 0xff]);
        session.peek(MARTY_MAIN_RAM, 0x500, &mut bytes).unwrap();
        assert_eq!(bytes, [port, 0xff]);
        assert_eq!(session.memory_len(MARTY_MAIN_RAM), Some(size));
        session.peek(MARTY_BUS, size - 1, &mut bytes).unwrap();
        assert_eq!(bytes, [0, 0xff]);
        assert_eq!(
            session.peek(MARTY_MAIN_RAM, size - 1, &mut bytes),
            Err(DebugError::InvalidTarget)
        );
        let before = session.state_hash().unwrap();
        let digests = session.digests().unwrap();
        let file = session.save_bytes(StateContext::File).unwrap();
        let foreign = start(other).save_bytes(StateContext::File).unwrap();
        assert_eq!(
            session.load_bytes(StateContext::File, &foreign),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.digests(), Some(digests));
        assert!(session.retained_picture().is_some());

        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(session.options().value(RAM_KEY), Some(key));
        assert_eq!(session.memory_len(MARTY_MAIN_RAM), Some(size));
        session.load_bytes(StateContext::File, &file).unwrap();
        assert_eq!(session.state_hash().unwrap(), before);
    }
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

#[test]
fn marty_enhancements_report_machine_altering_and_refuse_integrity_claims() {
    use top_host_api::{
        MartyAddress, MartyBreakpointKind, MartyProbeExt, StepUnit, entry_list, refused_class,
    };

    let boot_enh = |enhancements: Enhancements| {
        let mut launch = synthetic_launch(Model::Console, &[], None, RamSize::Standard);
        launch.enhancements = enhancements;
        MartySession::boot(launch, ClockSource::Fixed, NonZeroU64::MIN, SaveSet::new()).unwrap()
    };

    // Stock session reports all five options at default and admits Hardcore/Ranked/Verify.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut stock = boot_enh(Enhancements::STOCK);
        assert_eq!(stock.options().value(SPRITE_LIMIT_OFF_KEY), Some("off"));
        assert_eq!(stock.options().value(CD_SPEED_KEY), Some("1x"));
        assert_eq!(stock.options().value(CPU_CLOCK_KEY), Some("1x"));
        let report = stock.integrity();
        assert!(report.enhancements.is_empty());
        let entries = entry_list(stock.options().schema(), &report);
        assert_eq!(refused_class(claim, &entries), None);
        assert_eq!(stock.enter_integrity_claim(claim), Ok(()));
        assert_eq!(stock.active_integrity_claim(), Some(claim));
        assert!(stock.integrity_mode());
        // Active claim refuses debugger breakpoints/steps and state loads.
        assert_eq!(
            stock.marty_add_breakpoint(MartyAddress::Physical(0), MartyBreakpointKind::Execute, 1),
            Err(DebugError::Refused)
        );
        assert_eq!(
            stock.step(StepUnit::Instruction {
                master: top_host_api::MARTY_CPU
            }),
            Err(DebugError::Refused)
        );
        let saved = stock.save_bytes(StateContext::File).unwrap();
        assert_eq!(
            stock.load_bytes(StateContext::File, &saved),
            Err(StateError::Refused)
        );
        stock.leave_integrity_claim();
        assert_eq!(stock.active_integrity_claim(), None);
        assert_eq!(
            stock.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
    }

    // Running a frame invalidates cold-boot claim admission.
    let mut mid_run = boot_enh(Enhancements::STOCK);
    run(&mut mid_run, ExecutionPhase::Retained);
    assert_eq!(
        mid_run.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );

    // VerifyGate enforces movie-only input and rejects live tampering.
    let mut verified = boot_enh(Enhancements::STOCK);
    let hold = verified.enter_verify().unwrap();
    assert!(verified.holds_verify());
    let input = HostEventKind::Device {
        path: DevicePath::port(0),
        input: DeviceInput {
            actions: 1,
            ..DeviceInput::default()
        },
    };
    crate::verify::proof::only_the_movie_reaches(&mut verified, hold, &input, true);

    // Each enhancement independently marks MachineAltering and refuses all three claims.
    for (enhancements, expected_reason) in [
        (
            Enhancements {
                sprite_limit_off: true,
                ..Enhancements::STOCK
            },
            SPRITE_LIMIT_OFF_CLAIM_REFUSAL,
        ),
        (
            Enhancements {
                cd_speed: CdSpeed::X4,
                ..Enhancements::STOCK
            },
            CD_SPEED_CLAIM_REFUSAL,
        ),
        (
            Enhancements {
                cpu_clock: CpuClock::X2,
                ..Enhancements::STOCK
            },
            CPU_CLOCK_CLAIM_REFUSAL,
        ),
    ] {
        let mut session = boot_enh(enhancements);
        let report = session.integrity();
        assert_eq!(report.enhancements, [EnhancementClass::MachineAltering]);
        let entries = entry_list(session.options().schema(), &report);
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            assert_eq!(
                refused_class(claim, &entries),
                Some(EnhancementClass::MachineAltering)
            );
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityOption(expected_reason))
            );
        }
        assert_eq!(
            session.enter_verify().unwrap_err(),
            DebugError::IntegrityOption(expected_reason)
        );
        assert!(!session.holds_verify());
        assert_eq!(session.active_integrity_claim(), None);

        // Cross-config state load between stock and enhanced is refused atomically.
        let mut stock = boot_enh(Enhancements::STOCK);
        let enhanced_file = session.save_bytes(StateContext::File).unwrap();
        let before = stock.state_hash().unwrap();
        assert_eq!(
            stock.load_bytes(StateContext::File, &enhanced_file),
            Err(StateError::Incompatible)
        );
        assert_eq!(stock.state_hash().unwrap(), before);
    }
}
