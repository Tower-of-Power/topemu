// SPDX-License-Identifier: MPL-2.0
//! The Magnavox Odyssey outside a session (ADR-0047): two player control units
//! and the two knobs of the console.

use top_host_api::DevicePath;
use top_session::odyssey::{CONSOLE_CONTROLS, PLAYER_CONTROLS, PLAYER_UNIT};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub(super) struct Odyssey;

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
        let session = OdysseySession::boot(Config::default(), NonZeroU64::MIN).unwrap();
        assert_eq!(check_ports(PORTS, &session), Ok(()));
        for port in [0, 1] {
            assert_eq!(session.devices(port)[0].label, UNITS[0].label);
        }
    }
}
