// SPDX-License-Identifier: MPL-2.0
//! The Nintendo 64: four controller ports, the connector in each controller
//! and the reset button (ADR-0059).

use top_host_api::{DevicePath, SaveDecl};
use top_session::n64::{CONSOLE, CONTROLLER, N64_CONTROLLER, N64_NOTHING, SAVES};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub(super) struct N64;

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: N64_CONTROLLER,
        label: "Controller",
        controls: Some(&CONTROLLER),
        keys: None,
    },
    DeviceDecl {
        id: N64_NOTHING,
        label: "Disconnected",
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
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console buttons",
            controls: Some(&CONSOLE),
            keys: None,
        }],
    },
];

impl FamilyRuntime for N64 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        &SAVES
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::CoreSession as _;

    use super::{
        super::{check_ports, check_saves},
        *,
    };

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::n64::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in 0..4 {
            for device in DEVICES {
                session.ports().set_device(port, device.id).unwrap();
                assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
            }
        }
        // The Rumble Pak has a motor and nothing to map, so its socket is not
        // in the list.
        assert!(top_session::n64::RUMBLE_PAK.controls.is_empty());
    }

    #[test]
    fn the_save_list_stands() {
        assert_eq!(check_saves("n64", &SAVES), Ok(()));
    }
}
