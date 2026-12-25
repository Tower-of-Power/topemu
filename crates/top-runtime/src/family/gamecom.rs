// SPDX-License-Identifier: MPL-2.0
//! Game.com: the keys and the touch screen of the console, on port 0.

use top_host_api::DevicePath;
use top_session::gamecom::{GAMECOM_CONSOLE, devices::CONSOLE};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub(super) struct Gamecom;

impl FamilyRuntime for Gamecom {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
}

const PORTS: &[PortDecl] = &[PortDecl {
    path: DevicePath::port(0),
    label: "Console",
    devices: &[DeviceDecl {
        id: GAMECOM_CONSOLE,
        label: "Game.com keys and touch screen",
        controls: Some(&CONSOLE),
        keys: None,
    }],
}];

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_core::gamecom::{Media, Model};
    use top_host_api::{
        CoreSession as _,
        controls::{PointerRole, Surface},
    };
    use top_session::{GamecomPalette, GamecomSession};

    use super::{super::check_ports, *};
    use crate::{HostPointer, PortStatus};

    #[test]
    fn the_list_is_what_the_session_answers_and_the_stylus_is_the_host_pointer() {
        let mut session = GamecomSession::boot_media(
            Model::Original,
            Media {
                internal_rom: vec![0xff; 0x1000].into(),
                system_rom: vec![0; 0x4_0000].into(),
                cartridges: [None, None],
            },
            GamecomPalette::Grey,
            NonZeroU64::MIN,
        )
        .unwrap();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        assert_eq!(
            PortStatus::read(session.ports()).pointer,
            Some(HostPointer {
                port: 0,
                role: PointerRole::Contact,
                surface: Surface::Picture,
            })
        );
    }
}
