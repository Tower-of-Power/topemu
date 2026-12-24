// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use top_core::coleco::{BoardProfile, Model};
use top_host_api::ControlError;

use super::*;

const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

/// Sets backdrop colour 4, then copies the controller ports to RAM for ever:
/// `$7000` and `$7001` the joystick halves, `$7002` the first keypad half.
fn firmware() -> Firmware {
    let code = [
        0xf3, // $00: DI
        0x3e, 0x04, 0xd3, 0xbf, 0x3e, 0x87, 0xd3, 0xbf, // $01: register 7 = 4
        0xd3, 0xc0, // $09: OUT ($C0),A
        0xdb, 0xfc, 0x32, 0x00, 0x70, // $0B: connector one
        0xdb, 0xff, 0x32, 0x01, 0x70, // $10: connector two
        0xd3, 0x80, // $15: OUT ($80),A
        0xdb, 0xfc, 0x32, 0x02, 0x70, // $17: keypad half
        0x18, 0xeb, // $1C: JR $09
    ];
    let mut rom = vec![0; 0x2000];
    rom[..code.len()].copy_from_slice(&code);
    rom.into()
}

fn session(video: VideoStandard) -> ColecoSession {
    ColecoSession::boot(
        ColecoBoot {
            config: Config {
                profile: BoardProfile::new(Model::ColecoVision, video),
                ..Config::default()
            },
            firmware: Some(firmware()),
            cartridge: Cartridge::Empty,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Frames(u64, usize);

impl top_host_api::AudioSink for Frames {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0 = batch.first;
        self.1 += batch.frames.len();
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

/// Run one field and return its picture size, its pixels and its sound.
fn run(session: &mut ColecoSession) -> ([u32; 2], Vec<u32>, Frames) {
    let mut frames = Frames(0, 0);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut frames,
        effects: &mut NoEffects,
    };
    assert!(matches!(
        session.run_frame(RETAIN, &mut out),
        RunOutcome::FrameDone
    ));
    let VideoOut::Software(frame) = out.video else {
        panic!("no picture");
    };
    let pixels = frame
        .pixels
        .chunks(frame.pitch as usize)
        .take(frame.height as usize)
        .flat_map(|row| row.chunks_exact(4).take(frame.width as usize))
        .map(|pixel| u32::from_ne_bytes(pixel.try_into().unwrap()) & 0x00ff_ffff)
        .collect();
    let size = [frame.width, frame.height];
    (size, pixels, frames)
}

fn event(session: &mut ColecoSession, kind: HostEventKind) -> Result<(), EventError> {
    session.push_event(HostEvent { at: None, kind })
}

fn ports(session: &ColecoSession) -> [u8; 3] {
    [0, 1, 2].map(|at| session.system().machine().board().memory().read_ram(at))
}

#[test]
fn a_field_has_a_picture_and_its_sound() {
    for (video, frames) in [(VideoStandard::Ntsc, 801), (VideoStandard::Pal, 956)] {
        let mut session = session(video);
        run(&mut session);
        let (size, pixels, sound) = run(&mut session);
        let info = session.av_info();
        assert_eq!(size, [284, 192]);
        assert_eq!([info.width, info.height], size);
        assert_eq!(pixels.len(), 284 * 192);
        assert!(pixels.iter().all(|&pixel| pixel == 0x0054_55ed));
        assert!((frames..=frames + 1).contains(&sound.1), "{}", sound.1);
        assert_eq!(
            sound.0 + sound.1 as u64,
            session.system().coleco_audio_position()
        );
        assert!(session.digests().is_some());
        assert_eq!(session.cut().edge, 2 * video.field_ticks());
    }
}

#[test]
fn the_pad_and_the_keypad_share_one_unit() {
    let mut session = session(VideoStandard::Ntsc);
    run(&mut session);
    assert_eq!(ports(&session), [0x7f; 3]);
    // Up and B, then A, with key 5 held throughout.
    let pad = |buttons| HostEventKind::Pad { port: 0, buttons };
    event(&mut session, pad((1 << 4) | 1)).unwrap();
    let rows = [0, 0b010, 0, 0];
    event(&mut session, HostEventKind::AtariKeypad { port: 0, rows }).unwrap();
    run(&mut session);
    assert_eq!(ports(&session), [0x3e, 0x7f, 0x73]);
    event(&mut session, pad(1 << 8)).unwrap();
    run(&mut session);
    assert_eq!(ports(&session), [0x7f, 0x7f, 0x33]);
    assert_eq!(
        event(
            &mut session,
            HostEventKind::Pad {
                port: 2,
                buttons: 0
            }
        ),
        Err(EventError::Unsupported)
    );
}

#[test]
fn every_unit_can_be_chosen_while_the_console_runs() {
    let mut session = session(VideoStandard::Ntsc);
    let ids: Vec<u32> = session.devices(0).iter().map(|device| device.id).collect();
    assert_eq!(
        ids,
        [
            COLECO_NONE,
            COLECO_HAND,
            COLECO_SUPER_ACTION,
            COLECO_DRIVING,
            COLECO_ROLLER
        ]
    );
    for id in ids {
        session.set_device(1, id).unwrap();
        assert_eq!(session.device(1), Some(id));
        run(&mut session);
        assert_eq!(session.device(1), Some(id));
        let both = id == COLECO_ROLLER;
        assert_eq!(session.device(0), Some(if both { id } else { COLECO_HAND }));
    }
    assert_eq!(session.set_device(0, 9), Err(ControlError::Invalid));
    assert_eq!(
        session.set_device(2, COLECO_HAND),
        Err(ControlError::Invalid)
    );
}

#[test]
fn a_wheel_turns_by_the_steps_of_the_event() {
    let mut session = session(VideoStandard::Ntsc);
    session.set_device(0, COLECO_DRIVING).unwrap();
    // Encoder pins of one turn, and the pedal on the fire line.
    for (steps, fire, expected) in [
        (0, true, 0x3f),
        (1, false, 0x5f),
        (3, false, 0x7f),
        (-1, false, 0x6f),
        (-3, false, 0x7f),
        (i16::MAX, false, 0x7f),
    ] {
        let kind = HostEventKind::AtariDriving {
            port: 0,
            steps,
            fire,
        };
        event(&mut session, kind).unwrap();
        run(&mut session);
        // One more field in case the last step fell after the last read.
        run(&mut session);
        // D7 is the one-shot, which can still run after a falling edge.
        assert_eq!(ports(&session)[0] & 0x7f, expected, "{steps} steps");
    }
}

#[test]
fn a_state_continues_the_run_it_was_saved_in() {
    let mut session = session(VideoStandard::Ntsc);
    for _ in 0..3 {
        run(&mut session);
    }
    let bytes = session.save_bytes(StateContext::File).unwrap();
    event(
        &mut session,
        HostEventKind::Pad {
            port: 1,
            buttons: 1,
        },
    )
    .unwrap();
    run(&mut session);
    let changed = session.state_hash().unwrap();
    session.load_bytes(StateContext::File, &bytes).unwrap();
    assert!(session.retained_picture().is_none());
    event(
        &mut session,
        HostEventKind::Pad {
            port: 1,
            buttons: 1,
        },
    )
    .unwrap();
    run(&mut session);
    assert_eq!(session.state_hash().unwrap(), changed);

    // A damaged file and one of another console leave the machine alone.
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(session.load_bytes(StateContext::File, &damaged).is_err());
    assert!(session.load_bytes(StateContext::File, &bytes[1..]).is_err());
    let mut other = self::session(VideoStandard::Pal);
    assert!(other.load_bytes(StateContext::File, &bytes).is_err());
    assert_eq!(session.state_hash().unwrap(), changed);
}

#[test]
fn the_power_switch_keeps_the_units_plugged_in() {
    let mut session = session(VideoStandard::Ntsc);
    session.set_device(1, COLECO_SUPER_ACTION).unwrap();
    event(
        &mut session,
        HostEventKind::Pad {
            port: 1,
            buttons: 1,
        },
    )
    .unwrap();
    run(&mut session);
    assert_eq!(ports(&session)[1], 0x3f);
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.cut().edge, 0);
    assert_eq!(session.device(1), Some(COLECO_SUPER_ACTION));
    run(&mut session);
    assert_eq!(ports(&session)[1], 0x7f);
}

#[test]
fn the_reset_button_restarts_the_program_and_keeps_the_time() {
    let mut session = session(VideoStandard::Ntsc);
    for _ in 0..3 {
        run(&mut session);
    }
    let cut = session.cut();
    session.reset(ResetKind::Soft).unwrap();
    assert_eq!(session.cut(), cut);
    let pc = |session: &ColecoSession| session.system.machine().cpu_registers().pc;
    run(&mut session);
    // Held for the whole field.
    assert_eq!(pc(&session), 0);
    run(&mut session);
    assert_ne!(pc(&session), 0);
    let late = HostEvent {
        at: Some(cut),
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    assert_eq!(session.push_event(late), Err(EventError::Past));
}

#[test]
fn a_console_without_firmware_is_refused() {
    let boot = ColecoBoot {
        config: Config::default(),
        firmware: None,
        cartridge: Cartridge::Empty,
    };
    assert!(ColecoSession::boot(boot, NonZeroU64::MIN).is_err());
}
