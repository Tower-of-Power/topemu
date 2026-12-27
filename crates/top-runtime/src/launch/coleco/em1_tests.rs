// SPDX-License-Identifier: MPL-2.0
//! Synthetic 6507 programs on the switch-selected module. The adapter
//! implementation is single-source for the fitted chips (U-4016).

use top_core::a2600::{A2600Ext, Controller, LINE_TICKS, Scheme};
use top_host_api::{
    AudioSink, CoreSession, DeviceInput, DevicePath, EffectSink, EventError, ExecutionPhase,
    FrameOutputs, HostEvent, HostEventKind, PcmBatch, PortSet, ResetKind, RunControl, RunOutcome,
    StateContext, StateSource, Time, VideoOut,
};
use top_session::{A2600Session, coleco::Em1Session};

use super::*;
use crate::{
    input::{
        Button, ConsoleAction, Control, ControlChange, Declares, Input, InputProvider, Layout,
        declared_devices,
    },
    session::{RuntimeSession, StateBytes},
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn host(video: VideoStandard) -> SelectedFirmware {
    // Even one Z80 instruction would move PC from zero to the HALT.
    let mut bytes = vec![0; 8192];
    bytes[..4].copy_from_slice(&[0xc3, 3, 0, 0x76]);
    SelectedFirmware {
        profile: BoardProfile::new(Model::ColecoVision, video),
        bytes: bytes.into(),
        path: "synthetic".into(),
    }
}

/// Each field stores the actual port reads in RIOT RAM and draws a ramp
/// while a square wave plays. 3 sync + 192 picture + 67 or 117 more lines.
fn cartridge(tail: u8) -> Vec<u8> {
    let code = [
        0xa9, 2, 0x85, 0, // raise VSYNC
        0x85, 2, 0x85, 2, 0x85, 2, // three WSYNCs
        0xa9, 0, 0x85, 0, 0x85, 1, // lower VSYNC and VBLANK
        0xad, 0x80, 2, 0x85, 0x80, // SWCHA
        0xad, 0x82, 2, 0x85, 0x81, // SWCHB
        0xa5, 0x0c, 0x85, 0x82, // INPT4
        0xa5, 0x0d, 0x85, 0x83, // INPT5
        0xa9, 4, 0x85, 0x15, 0xa9, 15, 0x85, 0x19, // AUDC0, AUDV0
        0xa2, 192, 0x86, 9, 0x85, 2, 0xca, 0xd0, 0xf9, // COLUBK, WSYNC, DEX, BNE
        0xa2, tail, 0x85, 2, 0xca, 0xd0, 0xfb, // WSYNC, DEX, BNE
        0x4c, 0, 0xf0, // next field
    ];
    let mut rom = vec![0xea; 4096];
    rom[..code.len()].copy_from_slice(&code);
    rom[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
    rom
}

fn start() -> Em1Session {
    open_em1(
        &cartridge(67),
        &host(VideoStandard::Ntsc),
        None,
        None,
        INSTANCE,
    )
    .unwrap()
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Output {
    picture: Vec<u8>,
    sound: Vec<(u64, [i16; 2])>,
}

impl AudioSink for Output {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.sound
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn play(session: &mut impl CoreSession) -> Output {
    let mut output = Output::default();
    let mut out = FrameOutputs {
        audio: &mut output,
        video: VideoOut::None,
        effects: &mut Effects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("no module picture");
    };
    assert_eq!(frame.width, 160);
    output.picture = frame.pixels.to_vec();
    output
}

fn save(session: &mut impl CoreSession, context: StateContext) -> Vec<u8> {
    let mut bytes = StateBytes(Vec::new());
    session.save_state(context, &mut bytes).unwrap();
    bytes.0
}

#[test]
fn em1_switch_passes_tia_picture_sound_and_field_cadence_on_both_boards() {
    for (video, tail, lines, hz) in [
        (VideoStandard::Ntsc, 67, 262, 161_079_525),
        (VideoStandard::Pal, 117, 312, 159_610_272),
    ] {
        let image = cartridge(tail);
        let mut session = open_em1(&image, &host(video), Some("a26"), None, INSTANCE).unwrap();
        assert_eq!(session.unit().settings().config.scheme, Scheme::Rom4K);
        assert!(session.info().name.contains("Expansion Module #1"));
        assert_eq!(session.ticks_per_second().get(), hz);
        assert_eq!(
            session.fixed_vsync_field().unwrap().ticks,
            lines * LINE_TICKS
        );
        let mut stock =
            A2600Session::new(*session.unit().settings(), image.into(), None, INSTANCE).unwrap();
        assert_eq!(play(&mut session), play(&mut stock));
        let first = session.cut();
        let field = play(&mut session);
        assert_eq!(field, play(&mut stock));
        assert_eq!(session.frame_digests().unwrap(), stock.digests().unwrap());
        assert!(
            field
                .picture
                .chunks_exact(4)
                .any(|p| p != &field.picture[..4])
        );
        assert!(field.sound.iter().any(|(_, pair)| pair[0] != 0));
        assert!(field.sound.iter().all(|(_, pair)| pair[0] == pair[1]));
        let cadence = session.take_field_cadence().unwrap();
        assert!(cadence.aligned);
        assert_eq!(cadence.ticks, lines * LINE_TICKS);
        assert_eq!(session.cut().edge - first.edge, cadence.ticks);
        assert!(session.take_field_cadence().is_none());
        assert_eq!(session.host().cpu_registers().pc, 0);
        assert_eq!(session.host().board().video().next_dot(), (0, 0, 0));
        assert!(session.host().board().module().is_none());
        assert_eq!(session.host().board().cartridge().kind(), None);
    }
}

#[test]
fn em1_hand_controllers_and_panel_reach_the_module_only() {
    struct Desk;
    impl InputProvider for Desk {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for (port, button) in [(0, Button::Up), (0, Button::B), (1, Button::Right)] {
                change(ControlChange {
                    control: Control::Gamepad(port, button),
                    pressed: true,
                });
            }
        }
    }

    let mut session = start();
    session
        .controls(DevicePath::port(0))
        .unwrap()
        .validate()
        .unwrap();
    let layout = Layout::Atari2600;
    let mut input = Input::for_layout(Desk, layout.defaults(), layout).declares(Declares::Mixed);
    input.observe_declared(&declared_devices(session.ports()));
    input.observe_console(session.console_switches());
    input.console_action(ConsoleAction::ToggleLeftDifficulty);
    input.console_action(ConsoleAction::ToggleColour);
    input.console_action(ConsoleAction::GameReset);
    input.console_action(ConsoleAction::Select);
    let devices = [session.port_one_device(), session.port_two_device()];
    input
        .latch(0, session.cut(), devices, |event| session.push_event(event))
        .unwrap();
    play(&mut session);
    play(&mut session);
    let read = |address| session.system().a2600_peek(address);
    assert_eq!(read(0x80), 0xe7);
    assert_eq!(read(0x81), 0x74);
    assert_eq!([read(0x82) & 0x80, read(0x83) & 0x80], [0, 0x80]);
    assert_eq!(
        session.device_state(DevicePath::port(0)).unwrap().actions,
        0x11
    );
    assert_eq!(
        session.device_state(DevicePath::port(1)).unwrap().actions,
        0x80
    );
    assert!(session.keys(DevicePath::port(0)).is_none());
    assert_eq!(
        session.host().board().controllers(),
        ControllerBay::Separate([PortDevice::Empty; 2])
    );
    let switches = session.console_switches().unwrap();
    assert!(switches.reset && switches.select && !switches.colour);
    assert_eq!(switches.difficulty_a, [true, false]);
    assert_eq!(session.reset(ResetKind::Soft), Err(EventError::Unsupported));
    session.reset(ResetKind::PowerOn).unwrap();
    play(&mut session);
    assert_eq!(session.console_switches(), Some(switches));
}

#[test]
fn em1_pending_changes_and_output_replay_across_file_and_positional_loads() {
    let mut live = start();
    play(&mut live);
    let cut = live.cut();
    live.push_event(HostEvent {
        at: Some(Time::md(cut.edge + 101)),
        kind: HostEventKind::AtariSwitches {
            reset: false,
            select: true,
            color: true,
            difficulty_a: [false, true],
        },
    })
    .unwrap();
    let images =
        [StateContext::File, StateContext::SameBinary].map(|ctx| (ctx, save(&mut live, ctx)));
    let expected = play(&mut live);
    let hash = live.state_hash().unwrap();
    assert_eq!(live.system().a2600_peek(0x81), 0xbd);
    for (ctx, bytes) in images {
        let mut copy = start();
        copy.load_state(ctx, StateSource::Bytes(&bytes)).unwrap();
        assert_eq!(copy.cut(), cut);
        assert!(copy.restored_picture().is_none());
        assert_eq!(play(&mut copy), expected);
        assert_eq!(copy.state_hash().unwrap(), hash);
        assert_eq!(copy.frame_digests(), live.frame_digests());
    }
}

#[test]
fn em1_refuses_foreign_and_damaged_states_without_mutation() {
    let mut session = start();
    play(&mut session);
    let image = cartridge(67);
    let mut foreign = host(VideoStandard::Ntsc);
    foreign.bytes = vec![1; 8192].into();
    let mut other = open_em1(&image, &foreign, None, None, INSTANCE).unwrap();
    let mut pal = open_em1(&image, &host(VideoStandard::Pal), None, None, INSTANCE).unwrap();
    let mut different = open_em1(
        &cartridge(68),
        &host(VideoStandard::Ntsc),
        None,
        None,
        INSTANCE,
    )
    .unwrap();
    let mut stock =
        A2600Session::new(*session.unit().settings(), image.into(), None, INSTANCE).unwrap();
    let mut console = boot_session(&[0; 8192], &foreign, INSTANCE).unwrap();
    for ctx in [StateContext::File, StateContext::SameBinary] {
        let before = save(&mut session, ctx);
        assert!(stock.load_state(ctx, StateSource::Bytes(&before)).is_err());
        assert!(
            console
                .load_state(ctx, StateSource::Bytes(&before))
                .is_err()
        );
        for bytes in [
            save(&mut other, ctx),
            save(&mut pal, ctx),
            save(&mut different, ctx),
            save(&mut stock, ctx),
            save(&mut console, ctx),
            before[..before.len() - 1].to_vec(),
        ] {
            assert!(session.load_state(ctx, StateSource::Bytes(&bytes)).is_err());
            assert_eq!(save(&mut session, ctx), before);
            assert!(session.restored_picture().is_some());
        }
    }
}

#[test]
fn em1_rejects_bad_media_and_unwired_contacts() {
    let firmware = host(VideoStandard::Ntsc);
    assert!(open_em1(&[], &firmware, None, None, INSTANCE).is_err());
    assert!(open_em1(&cartridge(67), &firmware, None, Some(Scheme::F8), INSTANCE).is_err());
    let mut session = start();
    let before = session.state_hash().unwrap();
    for kind in [
        HostEventKind::Pad {
            port: 0,
            buttons: 1,
        },
        HostEventKind::Keys {
            path: DevicePath::port(0),
            down: top_host_api::KeySet([1, 0, 0, 0]),
        },
    ] {
        assert_eq!(
            session.push_event(HostEvent { at: None, kind }),
            Err(EventError::Unsupported)
        );
    }
    for jack in [Controller::SaveKey, Controller::AtariVox] {
        let device = jack.code();
        assert!(session.set_device(1, device.into()).is_err());
        assert!(
            session
                .push_event(HostEvent {
                    at: None,
                    kind: HostEventKind::AtariAttach { port: 1, device },
                })
                .is_err()
        );
    }
    for (port, actions) in [(2, 1), (0, 1 << 8)] {
        let event = HostEventKind::Device {
            path: DevicePath::port(port),
            input: DeviceInput {
                actions,
                ..DeviceInput::default()
            },
        };
        assert!(
            session
                .push_event(HostEvent {
                    at: None,
                    kind: event
                })
                .is_err()
        );
    }
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn em1_live_paddle_swap_changes_only_the_right_jack() {
    let mut session = start();
    play(&mut session);
    let cut = session.cut();
    let path = DevicePath::port(1);
    session.set_device(1, top_session::A2600_PADDLES).unwrap();
    assert_eq!(session.cut(), cut);
    assert_eq!(
        session.controls(path),
        Some(&top_session::A2600_PADDLE_PAIR)
    );
    let mut input = DeviceInput {
        actions: 1,
        ..DeviceInput::default()
    };
    input.axes[..2].copy_from_slice(&[1000, 50_000]);
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Device { path, input },
        })
        .unwrap();
    play(&mut session);
    assert_eq!(session.device_state(path), Some(input));
    assert_eq!(session.system().a2600_peek(0x80), 0xf7);
    assert_eq!(session.port_one_device(), Some(top_session::A2600_JOYSTICK));
    session.set_device(1, top_session::A2600_JOYSTICK).unwrap();
    play(&mut session);
    assert_eq!(session.device_state(path), Some(DeviceInput::default()));
    assert_eq!(session.system().a2600_peek(0x80), 0xff);
}
