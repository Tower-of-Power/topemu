// SPDX-License-Identifier: MPL-2.0
//! The Intellivision has two hand controllers and room for two more on the ECS.

use top_host_api::{DevicePath, SaveDecl};
use top_session::intv::{HAND, INTV_HAND, KEYS, SAVES};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Intellivision;

struct Intellivision;

const DEVICES: &[DeviceDecl] = &[DeviceDecl {
    id: INTV_HAND,
    label: "Hand Controller",
    controls: Some(&HAND),
    keys: Some(&KEYS),
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Left controller",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Right controller",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(2),
        label: "ECS left controller",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(3),
        label: "ECS right controller",
        devices: DEVICES,
    },
];

impl FamilyRuntime for Intellivision {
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
        let mut session = crate::launch::intv::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in PORTS {
            // The console has one device, so there is nothing else to plug in.
            let [device] = port.devices else {
                panic!("{port:?}");
            };
            let offered = session.ports().devices(port.path.port);
            assert_eq!(offered[0].label, device.label);
        }
    }

    #[test]
    fn the_save_list_stands() {
        assert_eq!(check_saves("intv", &SAVES), Ok(()));
    }
}
