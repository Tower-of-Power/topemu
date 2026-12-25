// SPDX-License-Identifier: MPL-2.0
//! The Magnavox Odyssey outside a session (ADR-0047): two player control units,
//! the two knobs of the console and the rifle.

use top_host_api::DevicePath;
use top_session::odyssey::{
    CONSOLE_CONTROLS, PLAYER_CONTROLS, PLAYER_UNIT, RIFLE_CONTROLS, RIFLE_UNIT,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Odyssey;

struct Odyssey;

const UNITS: &[DeviceDecl] = &[DeviceDecl {
    id: PLAYER_UNIT,
    label: "Player Control Unit",
    controls: Some(&PLAYER_CONTROLS),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Player 1",
        devices: UNITS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Player 2",
        devices: UNITS,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console",
            controls: Some(&CONSOLE_CONTROLS),
            keys: None,
        }],
    },
    PortDecl {
        path: DevicePath::port(2),
        label: "Accessory jack",
        devices: &[DeviceDecl {
            id: RIFLE_UNIT,
            label: "Rifle",
            controls: Some(&RIFLE_CONTROLS),
            keys: None,
        }],
    },
];

impl FamilyRuntime for Odyssey {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_core::odyssey::Config;
    use top_host_api::PortSet as _;
    use top_session::OdysseySession;

    use super::{super::check_ports, *};

    #[test]
    fn the_list_is_what_the_session_answers() {
        for rifle in [false, true] {
            let config = Config {
                rifle,
                ..Config::default()
            };
            let session = OdysseySession::boot(config, NonZeroU64::MIN).unwrap();
            assert_eq!(check_ports(PORTS, &session), Ok(()));
            for port in PORTS.iter().filter(|port| port.path != DevicePath::CONSOLE) {
                let offered = session.devices(port.path.port);
                assert_eq!(offered[0].label, port.devices[0].label);
            }
        }
    }
}
