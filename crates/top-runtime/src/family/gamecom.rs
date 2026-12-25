// SPDX-License-Identifier: MPL-2.0
//! Game.com: the keys and the touch screen of the console, on port 0, and the
//! memory that the console keeps.

use top_host_api::{
    DevicePath, SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::gamecom::{GAMECOM_CONSOLE, devices::CONSOLE};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{config::Config, launch::gamecom as launch};

pub(super) struct Gamecom;

impl FamilyRuntime for Gamecom {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        launch::console(launch::model(config, key))
    }
}

/// The RAM that the lithium cell keeps (U-4451). Its place in the list is that
/// of [`EXTENDED_RAM`](top_session::gamecom::EXTENDED_RAM).
pub(crate) const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "extended-ram",
    label: "Console memory",
    owner: SaveOwner::Console,
    size: SaveSize::Fixed(0x2000),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Fill(0),
}];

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

    use super::{
        super::{check_ports, check_saves},
        *,
    };
    use crate::{HostPointer, PortStatus};

    #[test]
    fn the_memory_is_declared_as_the_console_has_it() {
        check_saves("gamecom", SAVES).unwrap();
        let session = crate::launch::gamecom::tests::console(&[]);
        let ram = session.extended_ram();
        assert_eq!(
            SAVES[0].size,
            SaveSize::Fixed(u32::try_from(ram.len()).unwrap())
        );
        assert!(ram.iter().all(|&byte| byte == 0));
    }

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
