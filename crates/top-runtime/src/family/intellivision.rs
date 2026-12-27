// SPDX-License-Identifier: MPL-2.0
//! The ECS adds two hand controllers or a single keyboard to the console pair.

use top_host_api::{DevicePath, SaveDecl};
use top_session::intv::{
    COMPUTER_KEYS, HAND, INTV_COMPUTER, INTV_HAND, INTV_MUSIC, KEYS, MUSIC_KEYS, SAVES,
};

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
];

/// Both keyboards occupy the ECS pair and are selected on port 2. Before launch the
/// default console declares just its own ports on the mapping page (ADR-0067 K9).
pub const ECS_PORTS: &[PortDecl] = &[
    PORTS[0],
    PORTS[1],
    PortDecl {
        path: DevicePath::port(2),
        label: "ECS left controller or keyboard",
        devices: &[
            DEVICES[0],
            DeviceDecl {
                id: INTV_COMPUTER,
                label: "ECS Computer Keyboard",
                controls: None,
                keys: Some(&COMPUTER_KEYS),
            },
            DeviceDecl {
                id: INTV_MUSIC,
                label: "ECS Music Synthesizer",
                controls: None,
                keys: Some(&MUSIC_KEYS),
            },
        ],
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
        for (ecs, declared) in [(false, RUNTIME.ports()), (true, ECS_PORTS)] {
            let mut session = crate::launch::intv::tests::session(ecs);
            assert_eq!(check_ports(declared, session.ports()), Ok(()));
            for port in declared {
                for device in port.devices {
                    let ports = session.ports();
                    let number = port.path.port;
                    let offered = ports.devices(number).iter().find(|d| d.id == device.id);
                    assert_eq!(offered.unwrap().label, device.label);
                    ports.set_device(number, device.id).unwrap();
                    assert_eq!(ports.device(number), Some(device.id));
                    assert_eq!(check_ports(declared, ports), Ok(()));
                }
            }
        }
    }

    #[test]
    fn only_the_console_pair_has_controls_and_keypads_before_launch() {
        let ports = RUNTIME.ports();
        assert_eq!(ports.len(), 2);
        for port in ports {
            assert!(port.devices[0].controls.is_some());
            assert!(port.devices[0].keys.is_some());
        }
    }

    #[test]
    fn the_save_list_stands() {
        assert_eq!(check_saves("intv", &SAVES), Ok(()));
    }
}
