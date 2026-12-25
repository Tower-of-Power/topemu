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
