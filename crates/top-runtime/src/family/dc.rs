// SPDX-License-Identifier: MPL-2.0
//! The Dreamcast outside a session: four controller ports (ADR-0060).

use top_host_api::DevicePath;
use top_session::dc::{CONTROLLER, CONTROLS, EMPTY};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Dreamcast;

struct Dreamcast;

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: CONTROLLER,
        label: "Dreamcast controller",
        controls: Some(&CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: EMPTY,
        label: "Nothing",
        controls: None,
        keys: None,
    },
];

const fn port(port: u32, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath::port(port),
        label,
        devices: DEVICES,
    }
}

const PORTS: &[PortDecl] = &[
    port(0, "Controller port 1"),
    port(1, "Controller port 2"),
    port(2, "Controller port 3"),
    port(3, "Controller port 4"),
];

impl FamilyRuntime for Dreamcast {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::CoreSession as _;

    use super::*;
    use crate::family::check_ports;
    use crate::input::{
        Button, Control, ControlChange, Input, Layout, ScriptedInput, declared_devices,
        default_bindings,
    };

    #[test]
    fn desktop_controls_reach_the_controller_and_release() {
        let mut session = crate::launch::dc::tests::session();
        let mut desk = ScriptedInput::default();
        for control in [
            Control::Key(0x28), // Enter for Start
            Control::Gamepad(0, Button::Right),
            Control::Gamepad(0, Button::B),
            Control::Gamepad(0, Button::L),
        ] {
            for (field, pressed) in [(0, true), (1, false)] {
                desk.push(field, ControlChange { control, pressed });
            }
        }
        let mut input = Input::for_layout(desk, default_bindings(), Layout::Declared);
        for (field, actions, left) in [(0, 0x89, 255), (1, 0, 0)] {
            input.observe_declared(&declared_devices(session.ports()));
            let devices = [session.ports().device(0), session.ports().device(1)];
            input
                .latch(field, session.cut(), devices, |event| {
                    session.push_event(event)
                })
                .unwrap();
            let sample = session.ports().device_state(DevicePath::port(0)).unwrap();
            assert_eq!(sample.actions, actions);
            assert_eq!(sample.axes[..4], [128, 128, left, 0]);
        }
    }

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::dc::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in 0..4 {
            for device in DEVICES {
                session.ports().set_device(port, device.id).unwrap();
                assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
            }
        }
    }
}
