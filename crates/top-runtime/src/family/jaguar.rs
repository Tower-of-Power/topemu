// SPDX-License-Identifier: MPL-2.0
//! The Atari Jaguar: two controller ports and four Team Tap sockets per port
//! (ADR-0067 §10, step 12).
//!
//! Directions, action buttons, rotaries and mice stay on the Jaguar layout
//! (`keeps_older_controls() == true`). The twelve keypad keys on standard pads,
//! rotaries and connected Team Tap sockets are declared through [`KEYPAD`] and
//! travel as [`HostEventKind::Keys`](top_host_api::HostEventKind::Keys).

use top_core::jag::Controller;
use top_host_api::DevicePath;
use top_session::jag::KEYPAD;

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Jaguar;

struct Jaguar;

const EMPTY: DeviceDecl = DeviceDecl {
    id: Controller::Empty as u32,
    label: "Empty",
    controls: None,
    keys: None,
};

const PAD: DeviceDecl = DeviceDecl {
    id: Controller::Pad as u32,
    label: "Standard pad",
    controls: None,
    keys: Some(&KEYPAD),
};

const TEAM_TAP: DeviceDecl = DeviceDecl {
    id: Controller::TeamTap as u32,
    label: "Team Tap",
    controls: None,
    keys: None,
};

const ROTARY: DeviceDecl = DeviceDecl {
    id: Controller::Rotary as u32,
    label: "Rotary",
    controls: None,
    keys: Some(&KEYPAD),
};

const ROTARY_ID: DeviceDecl = DeviceDecl {
    id: Controller::RotaryId as u32,
    label: "Rotary (ID)",
    controls: None,
    keys: Some(&KEYPAD),
};

const MOUSE_ST: DeviceDecl = DeviceDecl {
    id: Controller::MouseSt as u32,
    label: "Atari ST mouse",
    controls: None,
    keys: None,
};

const MOUSE_AMIGA: DeviceDecl = DeviceDecl {
    id: Controller::MouseAmiga as u32,
    label: "Amiga mouse",
    controls: None,
    keys: None,
};

const MOUSE_AMIGA_ST: DeviceDecl = DeviceDecl {
    id: Controller::MouseAmigaSt as u32,
    label: "Amiga mouse (ST adapter)",
    controls: None,
    keys: None,
};

/// Standard pad is first so an unconfigured port defaults to a pad with keypad.
const PORT_ONE_DEVICES: &[DeviceDecl] = &[PAD, EMPTY, TEAM_TAP, ROTARY, ROTARY_ID];

const PORT_TWO_DEVICES: &[DeviceDecl] = &[
    PAD,
    EMPTY,
    TEAM_TAP,
    ROTARY,
    ROTARY_ID,
    MOUSE_ST,
    MOUSE_AMIGA,
    MOUSE_AMIGA_ST,
];

/// Empty is first so sockets stay hidden when no Team Tap is plugged in.
const TAP_SOCKET_DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: 0,
        label: "Empty",
        controls: None,
        keys: None,
    },
    DeviceDecl {
        id: 1,
        label: "Standard pad",
        controls: None,
        keys: Some(&KEYPAD),
    },
];

const fn tap_socket(port: u32, socket: u8, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath {
            port,
            sockets: [socket, 0, 0],
        },
        label,
        devices: TAP_SOCKET_DEVICES,
    }
}

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Port 1",
        devices: PORT_ONE_DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Port 2",
        devices: PORT_TWO_DEVICES,
    },
    tap_socket(0, 1, "Port 1 · Socket 1"),
    tap_socket(0, 2, "Port 1 · Socket 2"),
    tap_socket(0, 3, "Port 1 · Socket 3"),
    tap_socket(0, 4, "Port 1 · Socket 4"),
    tap_socket(1, 1, "Port 2 · Socket 1"),
    tap_socket(1, 2, "Port 2 · Socket 2"),
    tap_socket(1, 3, "Port 2 · Socket 3"),
    tap_socket(1, 4, "Port 2 · Socket 4"),
];

impl FamilyRuntime for Jaguar {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn keeps_older_controls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{num::NonZeroU64, sync::Arc};

    use top_core::jag::{Firmware, JagOptions};
    use top_host_api::{
        AudioSink, CoreSession as _, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
        HostEventKind, KeySet, PcmBatch, RunControl, RunOutcome, VideoOut,
        wire::{decode_event, encode_event},
    };
    use top_session::jag::JagSession;

    use super::{super::check_ports, *};
    use crate::input::{
        Button, Control, ControlChange, Input, Layout, ProfileBindings, ScriptedInput,
        declared_devices,
    };

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    fn boot_jag() -> JagSession {
        let console = &[0, 0x20, 0, 0, 0, 0xe0, 0, 8, 0x60, 0xfe, 0x4e, 0x71];
        JagSession::boot_with_options(
            Firmware::synthetic(console),
            None,
            Arc::from([]),
            0,
            NonZeroU64::MIN,
            ("Jaguar", &Default::default()),
            JagOptions::default(),
        )
        .unwrap()
    }

    fn step_field(session: &mut JagSession) {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        let ctl = RunControl {
            video: false,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    }

    fn state_bytes(session: &mut JagSession) -> Vec<u8> {
        crate::session::save_file(session).unwrap()
    }

    #[test]
    fn ports_match_session_across_all_devices_and_team_tap_sockets() {
        let mut session = boot_jag();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for device in PORT_ONE_DEVICES {
            session.ports().set_device(0, device.id).unwrap();
            assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        }
        // Disconnect one Team Tap socket and confirm `check_ports` still matches.
        session
            .ports()
            .set_device(0, Controller::TeamTap as u32)
            .unwrap();
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::JagTapSocket {
                    port: 0,
                    socket: 2,
                    connected: false,
                },
            })
            .unwrap();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for device in PORT_TWO_DEVICES {
            session.ports().set_device(1, device.id).unwrap();
            assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        }
    }

    fn replay_jag_events(script: &[(u64, HostEventKind)]) -> Vec<u8> {
        let decoded: Vec<_> = script
            .iter()
            .map(|(field, kind)| {
                let mut bytes = Vec::new();
                encode_event(
                    &HostEvent {
                        at: None,
                        kind: kind.clone(),
                    },
                    &mut bytes,
                );
                let mut slice = bytes.as_slice();
                let ev = decode_event(&mut slice).unwrap();
                assert!(slice.is_empty());
                (*field, ev)
            })
            .collect();
        let mut session = boot_jag();
        step_field(&mut session);
        for field in 0..3u64 {
            let cut = session.cut();
            for (_, ev) in decoded.iter().filter(|(f, _)| *f == field) {
                session
                    .push_event(HostEvent {
                        at: Some(cut),
                        kind: ev.kind.clone(),
                    })
                    .unwrap();
            }
            step_field(&mut session);
        }
        state_bytes(&mut session)
    }

    #[test]
    fn old_and_new_recordings_reach_the_same_state_on_port_and_team_tap() {
        let old = [
            (
                0,
                HostEventKind::AtariKeypad {
                    port: 0,
                    rows: [0b101, 0, 0, 0b010],
                },
            ),
            (
                1,
                HostEventKind::JagAttach {
                    port: 0,
                    device: Controller::TeamTap as u8,
                },
            ),
            (
                1,
                HostEventKind::JagTapKeypad {
                    port: 0,
                    socket: 2,
                    rows: [0, 0b010, 0, 0b100],
                },
            ),
            (
                2,
                HostEventKind::JagTapKeypad {
                    port: 0,
                    socket: 2,
                    rows: [0; 4],
                },
            ),
        ];
        let sock3 = DevicePath {
            port: 0,
            sockets: [3, 0, 0],
        };
        let new = [
            (
                0,
                HostEventKind::Keys {
                    path: DevicePath::port(0),
                    down: KeySet::EMPTY.with(0).with(2).with(10),
                },
            ),
            (
                1,
                HostEventKind::JagAttach {
                    port: 0,
                    device: Controller::TeamTap as u8,
                },
            ),
            (
                1,
                HostEventKind::Keys {
                    path: sock3,
                    down: KeySet::EMPTY.with(4).with(11),
                },
            ),
            (
                2,
                HostEventKind::Keys {
                    path: sock3,
                    down: KeySet::EMPTY,
                },
            ),
        ];
        assert_eq!(replay_jag_events(&old), replay_jag_events(&new));
    }

    #[test]
    fn latch_handles_direct_keypads_legacy_bindings_and_picker_neutrality() {
        let mut session = boot_jag();
        step_field(&mut session);

        // Field 0: legacy `input.jag-keypad.0.16` (1 -> key 0x17 / T) + port 2 numpad `#` (0x58).
        let mut script = ScriptedInput::default();
        for control in [Control::Key(0x17), Control::Key(0x58)] {
            script.push(
                0,
                ControlChange {
                    control,
                    pressed: true,
                },
            );
        }
        // Field 1: release `1`, then controller 0 opens picker (R3), moves Right to `2`
        // (code 1), and presses South (B) + Up. Guest pad 0 must stay neutral.
        script.push(
            1,
            ControlChange {
                control: Control::Key(0x17),
                pressed: false,
            },
        );
        for control in [
            Control::Gamepad(0, Button::R3),
            Control::Gamepad(0, Button::Right),
            Control::Gamepad(0, Button::B),
            Control::Gamepad(0, Button::Up),
        ] {
            script.push(
                1,
                ControlChange {
                    control,
                    pressed: true,
                },
            );
        }
        let mut input = Input::for_layout(script, Layout::Jaguar.defaults(), Layout::Jaguar);
        let mut profiles = ProfileBindings::default();
        assert!(
            profiles
                .declared
                .read("input.jag-keypad.0.16", r#"{"Key":23}"#)
        );
        input.set_profiles(profiles);
        input.observe_declared(&declared_devices(session.ports()));

        let mut events0 = Vec::new();
        input
            .latch(0, session.cut(), [Some(1), Some(1)], |ev| {
                events0.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events0.contains(&HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY.with(0),
        }));
        assert!(events0.contains(&HostEventKind::Keys {
            path: DevicePath::port(1),
            down: KeySet::EMPTY.with(11),
        }));
        step_field(&mut session);

        let mut events1 = Vec::new();
        input
            .latch(1, session.cut(), [Some(1), Some(1)], |ev| {
                events1.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events1.contains(&HostEventKind::Pad {
            port: 0,
            buttons: 0
        }));
        assert!(events1.contains(&HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY.with(1),
        }));
    }

    #[test]
    fn latch_handles_team_tap_panel_and_host_keypads() {
        let mut session = boot_jag();
        step_field(&mut session);
        session
            .ports()
            .set_device(0, Controller::TeamTap as u32)
            .unwrap();
        let mut script = ScriptedInput::default();
        // Team Tap on port 1 maps sockets 1..4 to slots 0, 2, 3, 4 while port 2 keeps
        // slot 1 (`multitap_pad(0, socket - 1, false)`). Port 1 socket 1 takes the
        // number row (`1` = 0x1e) and port 2 takes the numpad (`#` = 0x58).
        for control in [
            Control::Key(0x1e),
            Control::Key(0x58),
            Control::Gamepad(1, Button::X),
            Control::Gamepad(2, Button::L),
            Control::Gamepad(3, Button::L),
            Control::Gamepad(4, Button::R),
        ] {
            script.push(
                0,
                ControlChange {
                    control,
                    pressed: true,
                },
            );
        }
        let mut input = Input::for_layout(script, Layout::Jaguar.defaults(), Layout::Jaguar);
        input.observe_declared(&declared_devices(session.ports()));

        let sock = |s| DevicePath {
            port: 0,
            sockets: [s, 0, 0],
        };
        input.set_panel_keys(sock(2), KeySet::EMPTY.with(7));
        let mut events = Vec::new();
        input
            .latch(0, session.cut(), [Some(2), Some(1)], |ev| {
                events.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events.contains(&HostEventKind::Keys {
            path: sock(1),
            down: KeySet::EMPTY.with(0),
        }));
        assert!(events.contains(&HostEventKind::Keys {
            path: sock(2),
            down: KeySet::EMPTY.with(3).with(7),
        }));
        assert!(events.contains(&HostEventKind::Keys {
            path: sock(3),
            down: KeySet::EMPTY.with(3),
        }));
        assert!(events.contains(&HostEventKind::Keys {
            path: sock(4),
            down: KeySet::EMPTY.with(5),
        }));
        assert!(events.contains(&HostEventKind::Keys {
            path: DevicePath::port(1),
            down: KeySet::EMPTY.with(8).with(11),
        }));
        assert!(!events.iter().any(|ev| matches!(
            ev,
            HostEventKind::AtariKeypad { .. } | HostEventKind::JagTapKeypad { .. }
        )));
    }

    #[test]
    fn saved_pad_slot_remapping_moves_default_keypad_buttons_while_keeping_overrides() {
        let mut session = boot_jag();
        step_field(&mut session);
        // Swap controller slots between Port 1 (slot 1) and Port 2 (slot 0).
        let mut bindings = Layout::Jaguar.defaults();
        for binding in &mut bindings {
            if let Control::Gamepad(slot, button) = binding.control {
                binding.control = Control::Gamepad(1 - slot, button);
            }
        }
        let mut script = ScriptedInput::default();
        // Field 0: Port 1 default `4` follows slot 1; Port 1 custom override `6` stays
        // on slot 2; Port 2 default `4` follows slot 0.
        for control in [
            Control::Gamepad(1, Button::L),
            Control::Gamepad(2, Button::R),
            Control::Gamepad(0, Button::L),
        ] {
            script.push(
                0,
                ControlChange {
                    control,
                    pressed: true,
                },
            );
            script.push(
                1,
                ControlChange {
                    control,
                    pressed: false,
                },
            );
        }
        // Field 1: slot 1 opens Port 1's key picker (R3) and presses South (B) + Up.
        for control in [
            Control::Gamepad(1, Button::R3),
            Control::Gamepad(1, Button::B),
            Control::Gamepad(1, Button::Up),
        ] {
            script.push(
                1,
                ControlChange {
                    control,
                    pressed: true,
                },
            );
        }
        let mut input = Input::for_layout(script, bindings, Layout::Jaguar);
        let mut profiles = ProfileBindings::default();
        assert!(
            profiles
                .declared
                .read("input.jag-keypad.0.digit-6", r#"[{"Gamepad":[2,"R"]}]"#)
        );
        input.set_profiles(profiles);
        input.observe_declared(&declared_devices(session.ports()));

        let mut events0 = Vec::new();
        input
            .latch(0, session.cut(), [Some(1), Some(1)], |ev| {
                events0.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events0.contains(&HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY.with(3).with(5),
        }));
        assert!(events0.contains(&HostEventKind::Keys {
            path: DevicePath::port(1),
            down: KeySet::EMPTY.with(3),
        }));
        step_field(&mut session);

        let mut events1 = Vec::new();
        input
            .latch(1, session.cut(), [Some(1), Some(1)], |ev| {
                events1.push(ev.kind.clone());
                session.push_event(ev)
            })
            .unwrap();
        assert!(events1.contains(&HostEventKind::Pad {
            port: 0,
            buttons: 0,
        }));
        assert!(events1.contains(&HostEventKind::Keys {
            path: DevicePath::port(0),
            down: KeySet::EMPTY.with(0),
        }));
    }
}
