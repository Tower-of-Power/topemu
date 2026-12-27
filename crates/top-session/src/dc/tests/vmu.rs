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
