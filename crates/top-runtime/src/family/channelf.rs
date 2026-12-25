// SPDX-License-Identifier: MPL-2.0
//! The Channel F: two hand controllers and the buttons of the panel.

use top_host_api::DevicePath;
use top_session::channelf::{CHANNELF_HAND, CONSOLE, HAND};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Channelf;

struct Channelf;

/// No other device was made for the controller ports.
const HANDS: &[DeviceDecl] = &[DeviceDecl {
    id: CHANNELF_HAND,
    label: "Hand Controller",
    controls: Some(&HAND),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Right controller",
        devices: HANDS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Left controller",
        devices: HANDS,
    },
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

impl FamilyRuntime for Channelf {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::CoreSession as _;

    use super::{super::check_ports, *};

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::channelf::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in &PORTS[..2] {
            let offered = session.ports().devices(port.path.port);
            assert_eq!(offered[0].label, port.devices[0].label);
        }
    }
}
