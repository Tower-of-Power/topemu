// SPDX-License-Identifier: MPL-2.0
//! Docked units through the public Dreamcast session and a synthetic Maple table.

use top_core::dc::VMU_FLASH_LEN;
use top_host_api::{AuxAudioSink, AuxPicture, controls::Hint};

use super::*;

const fn socket(port: u32, number: u8) -> DevicePath {
    DevicePath {
        port,
        sockets: [number, 0, 0],
    }
}

const A1: DevicePath = socket(0, 1);
const A2: DevicePath = socket(0, 2);
const D2: DevicePath = socket(3, 2);

const fn unit(path: DevicePath, tag: u8) -> VmuConfig<'static> {
    VmuConfig {
        path,
        unit: [tag; 32],
        flash: None,
    }
}

fn boot(rom: Box<[u8]>, units: &[VmuConfig<'_>]) -> Result<DcSession, BootError> {
    let profile = ConsoleProfile {
        cable: Cable::Vga,
        ..ConsoleProfile::default()
    };
    DcSession::boot_with_vmus(setup(profile, rom), NonZeroU64::MIN, &Serial, units)
}

fn press(path: DevicePath, actions: u32) -> HostEventKind {
    HostEventKind::Device {
        path,
        input: DeviceInput {
            actions,
            ..DeviceInput::default()
        },
    }
}

#[test]
fn controllers_own_two_ordered_sockets_with_independent_buttons() {
    assert_eq!(VMU_CONTROLS.validate(), Ok(()));
    for control in VMU_CONTROLS.controls {
        assert_eq!(control.hint, Hint::None);
    }
    let mut empty = vga();
    assert!(empty.aux().is_none());
    assert_eq!(empty.socket_device(A1), Some(EMPTY));
    assert_eq!(empty.socket_device(D2), None);
    assert_eq!(empty.socket_device(socket(0, 3)), None);
    assert_eq!(empty.socket_device(DevicePath::port(0)), None);
    assert_eq!(
        event(&mut empty, press(A1, 1)),
        Err(EventError::Unsupported)
    );
    drop(empty);

    let image = vec![0x5a; VMU_FLASH_LEN];
    let card = VmuConfig {
        flash: Some(&image),
        ..unit(A2, 2)
    };
    let mut session = boot(stripes(VGA), &[unit(D2, 3), card, unit(A1, 1)]).unwrap();
    assert_eq!(session.vmu_flash(A2), Some(image.as_slice()));
    assert_ne!(session.vmu_flash(A1), session.vmu_flash(A2));
    assert_eq!(session.device(3), Some(CONTROLLER));
    assert_eq!(session.set_device(3, EMPTY), Err(ControlError::Refused));
    assert_eq!(session.socket_device(socket(3, 1)), Some(EMPTY));
    assert_eq!(session.socket_device(D2), Some(VMU));
    assert_eq!(session.socket_devices(D2)[1].id, VMU);
    assert_eq!(session.controls(D2), Some(&VMU_CONTROLS));
    let tap = session.aux().unwrap();
    let paths: Vec<_> = tap.surfaces().iter().map(|info| info.path).collect();
    assert_eq!(paths, [A1, A2, D2]);
    assert!(tap.view(socket(3, 1)).is_none());
    let pad = session.device_state(DevicePath::port(3));
    for (wire, action) in [4, 5, 6, 7, 0, 8].into_iter().enumerate() {
        event(&mut session, press(D2, 1 << action)).unwrap();
        assert_eq!(session.device_state(D2).unwrap().actions, 1 << action);
        let held = session.system().machine().vmu(3, 1).unwrap().buttons();
        assert_eq!(held.wire_byte(), !(1_u8 << wire));
    }
    assert_eq!(event(&mut session, press(D2, 2)), Err(EventError::Refused));
    assert_eq!(session.device_state(D2).unwrap().actions, 1 << 8);
    assert_eq!(session.device_state(A1), Some(DeviceInput::default()));
    assert_eq!(session.device_state(DevicePath::port(3)), pad);
}

#[test]
fn a_launch_refuses_invalid_or_shared_units() {
    let first = unit(A1, 1);
    let mut short = unit(A2, 2);
    short.flash = Some(&[0; 16]);
    let nested = DevicePath {
        port: 0,
        sockets: [1, 2, 0],
    };
    for bad in [
        unit(A1, 2),
        unit(A2, 1),
        unit(A2, 0),
        unit(socket(4, 1), 2),
        unit(nested, 2),
        short,
    ] {
        let error = boot(stripes(VGA), &[first, bad]).err();
        assert_eq!(error, Some(BootError::Vmu(bad.path)));
    }
}

/// One Maple DMA on port A, addressed to socket 1. Discover the unit, set
/// the first panel bit, read FT3 buttons, then set the piezo duty cycle.
fn maple(sound: u32) -> Box<[u8]> {
    let mut table = vec![0, 0x0c00_2000, 0x0000_0101];
    table.extend([50, 0x0c00_2100, 0x3200_010c, 0x0400_0000, 0, 0x80]);
    table.extend([0; 47]);
    table.extend([1, 0x0c00_2200, 0x0100_0109, 0x0800_0000]);
    table.extend([0x8000_0002, 0x0c00_2300, 0x0200_010e, 0x0800_0000, sound]);
    let mut stores: Vec<_> = OFFSETS
        .map(|offset| REGS + offset)
        .into_iter()
        .zip(VGA)
        .collect();
    stores.extend((0xac00_0100..).step_by(4).zip(table));
    stores.extend([
        (0xa05f_6c8c, 0x6155_007f),
        (0xa05f_6c04, 0x0c00_0100),
        (0xa05f_6c14, 1),
        (0xa05f_6c18, 1),
    ]);
    program(&stores)
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Piezo(Vec<(u64, u64)>);

impl AuxAudioSink for Piezo {
    fn push(&mut self, batch: av::AuxAudioBatch<'_>) {
        assert_eq!(batch.path, A1);
        assert_eq!(batch.rate, 48_000);
        assert!(batch.samples.iter().any(|&value| value > 0));
        assert!(batch.samples.iter().any(|&value| value < 0));
        self.0.push((batch.first, batch.digest().unwrap()));
    }
}

fn drain(session: &mut DcSession) -> Piezo {
    let mut heard = Piezo::default();
    assert!(session.aux().unwrap().drain_audio(&mut heard));
    heard
}

#[test]
fn maple_outputs_reach_the_tap_independently_of_console_video_and_audio() {
    let units = [unit(A2, 2), unit(A1, 1)];
    let mut session = boot(maple(0x64c8), &units).unwrap();
    event(&mut session, press(A1, 1 << 4 | 1 << 8)).unwrap();
    let tap = session.aux().unwrap();
    tap.mark_presented(A1);
    tap.mark_presented(A2);
    after(&mut session, 3);
    let buttons = &session.system().machine().main_memory()[0x2208..0x220c];
    assert_eq!(buttons, [0xde, 0, 0, 0]);
    let tap = session.aux().unwrap();
    let view = tap.view(A1).unwrap();
    assert!(!view.unchanged);
    assert!(tap.view(A2).unwrap().unchanged);
    let raw = view.canonical.unwrap();
    assert_eq!(raw.pixels[0], 1);
    assert!(raw.pixels[1..].iter().all(|&dot| dot == 0));
    let AuxPicture::Software(frame) = view.picture else {
        panic!("missing LCD");
    };
    assert_eq!((frame.width, frame.height, frame.pitch), (48, 32, 192));
    let bottom_right = &frame.pixels[frame.pixels.len() - 4..];
    assert_eq!(bottom_right, 0x001c_2418_u32.to_ne_bytes());
    tap.mark_presented(A1);
    let heard = drain(&mut session);
    assert_eq!(heard.0.len(), 1);
    assert_eq!(drain(&mut session), Piezo::default());
    let digests = session.digests().unwrap();
    run(&mut session);
    assert!(session.aux().unwrap().view(A1).unwrap().unchanged);
    drop(session);

    let mut quiet = boot(maple(0), &units).unwrap();
    after(&mut quiet, 3);
    assert_eq!(quiet.digests(), Some(digests));
    assert_eq!(drain(&mut quiet), Piezo::default());
}

#[test]
fn speculative_fields_and_restores_do_not_leak_pictures_or_sound() {
    let mut session = boot(maple(0x64c8), &[unit(A1, 1)]).unwrap();
    let start = session.save_bytes(StateContext::SameInstance).unwrap();
    session.aux().unwrap().mark_presented(A1);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Heard(0, 0),
        effects: &mut NoEffects,
    };
    let ctl = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    let view = session.aux().unwrap().view(A1).unwrap();
    assert!(!view.unchanged);
    assert_eq!(view.canonical.unwrap().pixels[0], 0);
    assert_eq!(drain(&mut session), Piezo::default());

    session
        .load_bytes(StateContext::SameInstance, &start)
        .unwrap();
    after(&mut session, 3);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    let _ = drain(&mut session);
    run(&mut session);
    let expected = drain(&mut session);
    assert_eq!(expected.0.len(), 1);
    run(&mut session);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(drain(&mut session), Piezo::default());
    let tap = session.aux().unwrap();
    assert_eq!(tap.view(A1).unwrap().canonical.unwrap().pixels[0], 0);
    tap.mark_presented(A1);
    session.load_bytes(StateContext::File, &saved).unwrap();
    let view = session.aux().unwrap().view(A1).unwrap();
    assert!(!view.unchanged);
    assert_eq!(view.canonical.unwrap().pixels[0], 1);
    assert_eq!(session.state_hash().unwrap(), hash);
    run(&mut session);
    assert_eq!(drain(&mut session), expected);
}

/// Program one flash byte and write VMU block 1 through all four Maple
/// phases. Copy the DMA table from the ROM so the literal pool stays small.
fn write_batteries() -> Box<[u8]> {
    let mut table = vec![0, 0x0C00_2200, 0x0000_0101]; // DeviceRequest wakes the unit.
    for phase in 0..4 {
        table.extend([
            34,
            0x0C00_2000 + 32 * phase,
            0x2200_010C,
            0x0200_0000,
            0x0100_0000 | phase << 8,
        ]);
        table.extend([0x5A5A_5A5A; 32]);
    }
    table.extend([
        0x8000_0002,
        0x0C00_2100,
        0x0200_010D,
        0x0200_0000,
        0x0100_0400,
    ]);
    let stores = [
        (0xA020_0555, 0xAA),
        (0xA020_02AA, 0x55),
        (0xA020_0555, 0xA0),
        (0xA020_0100, 0x55),
        (0xAC00_0100, 0xA000_1000),
        (0xA05F_6C8C, 0x6155_007F),
        (0xA05F_6C04, 0x0C00_0100),
        (0xA05F_6C14, 1),
        (0xA05F_6C18, 1),
    ];
    let mut rom = program_with_access(&stores, &[], |code, address, _| match address {
        0xA020_0000..=0xA021_FFFF => code.push(0x2100), // MOV.B R0,@R1
        0xAC00_0100 => {
            // MOV R1,R2; MOV R0,R1; MOV #n,R3; EXTU.B R3,R3
            code.extend([
                0x6213,
                0x6103,
                0xE300 | u16::try_from(table.len()).unwrap(),
                0x633C,
            ]);
            // Copy one word, advance the destination, repeat until R3 is zero.
            code.extend([0x6016, 0x2202, 0x7204, 0x4310, 0x8BFA]);
        }
        _ => code.push(0x2102),
    });
    for (bytes, word) in rom[0x1000..].chunks_exact_mut(4).zip(table) {
        bytes.copy_from_slice(&u32::to_le_bytes(word));
    }
    rom
}

#[test]
fn only_retained_flash_and_maple_writes_reach_the_store() {
    use crate::save_set::{DetachReason, SaveKey};
    let mut session = DcSession::boot_saved(
        setup(ConsoleProfile::default(), write_batteries()),
        NonZeroU64::MIN,
        &Serial,
        None,
        &[unit(A1, 1), unit(A2, 2)],
        |_| None,
        None,
    )
    .unwrap();
    let before = session.save_bytes(StateContext::SameInstance).unwrap();
    assert_eq!(session.saves().waiting().count(), 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Heard(0, 0),
        effects: &mut NoEffects,
    };
    let ctl = RunControl {
        phase: ExecutionPhase::Speculative,
        ..RETAIN
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    assert_eq!(session.saves().waiting().count(), 0);
    session
        .load_bytes(StateContext::SameInstance, &before)
        .unwrap();
    run(&mut session);
    assert_eq!(session.saves().image(FLASH).unwrap()[0x100], 0x55);
    assert_eq!(&session.vmu_flash(A1).unwrap()[512..1024], &[0x5A; 512]);
    assert_eq!(session.saves().waiting().count(), 2);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.flash()[0x100], 0x55);
    assert_eq!(&session.vmu_flash(A1).unwrap()[512..1024], &[0x5A; 512]);
    session.load_bytes(StateContext::File, &before).unwrap();
    let saves = session.saves();
    assert_eq!(saves.detached(FLASH), Some(DetachReason::Loaded));
    assert_eq!(saves.detached(memory_unit(A1)), Some(DetachReason::Loaded));
    assert_eq!(saves.detached(memory_unit(A2)), None);
    assert_eq!(saves.offer(FLASH).unwrap().image[0x100], 0x55);
    let offer = saves.offer(memory_unit(A1)).unwrap();
    assert_eq!(offer.key, SaveKey::Unit([1; 32]));
    assert_eq!(&offer.image[512..1024], &[0x5A; 512]);
}

#[test]
fn a_date_write_dirties_only_its_battery_and_ticking_dirties_neither() {
    use crate::save_set::SaveKey;
    let rom = program(&[
        (0xA071_0008, 1),
        (0xA071_0004, 0x5678),
        (0xA071_0000, 0x6234),
    ]);
    let mut session = DcSession::boot_saved(
        setup(ConsoleProfile::default(), rom),
        NonZeroU64::MIN,
        &Serial,
        None,
        &[unit(A1, 1)],
        |_| None,
        Some(100),
    )
    .unwrap();
    run(&mut session);
    let waiting: Vec<_> = session.saves().waiting().map(|w| w.key).collect();
    assert_eq!(waiting, [SaveKey::Place(FLASH)]);
    session.follow_clocks(123);
    let (battery, stamp) = session.clock_for_save(FLASH, 130).unwrap();
    assert_eq!(battery.seconds, 0x6234_5678);
    assert_eq!(stamp, 123);
    let revision = session.saves().revision(FLASH);
    run(&mut session);
    assert_eq!(session.saves().revision(FLASH), revision);
    assert_eq!(session.saves().waiting().count(), 1);
    assert_eq!(session.clock_for_save(memory_unit(A1), 130).unwrap().1, 100);
}

fn insert_event(
    session: &mut DcSession,
    path: DevicePath,
    medium: [u8; 32],
    image: [u8; 32],
    away: u64,
) -> Result<(), EventError> {
    event(
        session,
        HostEventKind::Insert {
            path,
            device: VMU,
            medium,
            image,
            protected: false,
            away,
        },
    )
}

#[test]
fn live_vmu_insert_eject_swap_clock_away_and_state_unit_mismatch() {
    use crate::save_set::SaveKey;
    use top_core::dc::format_default_flash;

    let mut session = DcSession::boot_saved(
        setup(ConsoleProfile::default(), write_batteries()),
        NonZeroU64::MIN,
        &Serial,
        None,
        &[],
        |_| None,
        Some(1_000),
    )
    .unwrap();
    assert!(session.aux().is_none());

    let mut formatted = vec![0; VMU_FLASH_LEN];
    assert!(format_default_flash(formatted.as_mut_slice()));
    let (tag_a, tag_b) = ([0xA1; 32], [0xB2; 32]);

    // Raw 128 KiB image without a clock part requires away == 0.
    let raw_digest = session.saves().shelve(formatted.clone().into());
    assert_eq!(
        insert_event(&mut session, A1, tag_a, raw_digest, 1),
        Err(EventError::Refused)
    );
    insert_event(&mut session, A1, tag_a, raw_digest, 0).unwrap();
    assert_eq!(session.vmu_flash(A1), Some(formatted.as_slice()));
    assert_eq!(session.aux().unwrap().surfaces().len(), 1);

    // Deterministic flash + clock image applies `away` and preserves phase.
    let base_date = CivilTime::Y2000.seconds() + 300;
    let saved_clock = Battery {
        seconds: base_date,
        phase: 77,
    };
    let digest_b = session
        .saves()
        .shelve(pack_unit_image(&formatted, Some(saved_clock)).into());
    insert_event(&mut session, A2, tag_b, digest_b, 120).unwrap();
    let vmu_b = session.system().machine().vmu(0, 1).unwrap();
    assert_eq!(vmu_b.calendar(), CivilTime::new(base_date + 120).unwrap());
    assert_eq!(vmu_b.calendar_phase(), 77);

    // Invalid socket, occupied socket, unplugged controller and duplicate tag are refused.
    assert_eq!(
        insert_event(&mut session, DevicePath::port(0), [0xCC; 32], raw_digest, 0),
        Err(EventError::Unsupported)
    );
    for (path, medium) in [(A1, [0xCC; 32]), (D2, [0xCC; 32]), (A2, tag_a)] {
        assert_eq!(
            insert_event(&mut session, path, medium, raw_digest, 0),
            Err(EventError::Refused)
        );
    }

    // Save state with A1=tag_a, run so guest writes block 1 on A1, then eject A1.
    let state_with_a = session.save_bytes(StateContext::File).unwrap();
    run(&mut session);
    session.follow_clocks(1_010);
    assert_eq!(&session.vmu_flash(A1).unwrap()[512..1024], &[0x5A; 512]);
    let rev_a = session.saves().revision(SaveKey::Unit(tag_a)).unwrap();
    let eject = HostEventKind::Attach {
        path: A1,
        device: EMPTY,
    };
    event(&mut session, eject).unwrap();
    assert_eq!(session.vmu_flash(A1), None);
    assert_eq!(session.aux().unwrap().surfaces().len(), 1);
    assert!(
        session
            .saves()
            .waiting()
            .any(|w| w.key == SaveKey::Unit(tag_a) && w.out)
    );
    let (eject_bat, eject_stamp) = session
        .clock_for_revision(SaveKey::Unit(tag_a), rev_a, 1_015)
        .unwrap();
    assert_eq!(eject_stamp, 1_010);
    assert_eq!(
        session.load_bytes(StateContext::File, &state_with_a),
        Err(StateError::OtherUnit {
            at: A1,
            unit: Some(tag_a),
        })
    );

    // Early reinsertion restores the session's newest flash and clock + away.
    let (re_bat, _) = session.clock_for_reinsert(tag_a, 1_020).unwrap();
    assert_eq!(re_bat, eject_bat);
    let last_flash = session
        .saves()
        .image(SaveKey::Unit(tag_a))
        .unwrap()
        .to_vec();
    let re_digest = session
        .saves()
        .shelve(pack_unit_image(&last_flash, Some(re_bat)).into());
    insert_event(&mut session, A1, tag_a, re_digest, 10).unwrap();
    assert_eq!(&session.vmu_flash(A1).unwrap()[512..1024], &[0x5A; 512]);
    assert_eq!(
        session.system().machine().vmu(0, 0).unwrap().calendar(),
        CivilTime::new(re_bat.seconds + 10).unwrap()
    );
}
