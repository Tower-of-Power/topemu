// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy outside a session (ADR-0046).

use top_host_api::{
    DevicePath, SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::vb::{PAD, VB_PAD};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &VirtualBoy;

struct VirtualBoy;

/// The controller is wired to the console, so nothing else fits its port.
const PORTS: &[PortDecl] = &[PortDecl {
    path: DevicePath::port(0),
    label: "Controller port",
    devices: &[DeviceDecl {
        id: VB_PAD,
        label: "Controller",
        controls: Some(&PAD),
        keys: None,
    }],
}];

/// The battery RAM of a game pak. Its place in the list is that of
/// [`PAK_SAVE`](top_session::vb::PAK_SAVE).
pub(crate) const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "cartridge",
    label: "Cartridge memory",
    owner: SaveOwner::Content { role: "cartridge" },
    size: SaveSize::Fixed(0x2000),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Fill(0),
}];

impl FamilyRuntime for VirtualBoy {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        family::{check_ports, check_saves},
        launch::vb::boot,
    };

    #[test]
    fn the_ports_are_those_of_the_session() {
        let session = boot(vec![0; 0x400].into(), None, []).unwrap();
        check_ports(PORTS, &session).unwrap();
    }

    #[test]
    fn the_save_is_the_memory_of_the_pak() {
        check_saves("vb", SAVES).unwrap();
        let session = boot(vec![0; 0x400].into(), None, []).unwrap();
        let ram = session.battery_ram().unwrap();
        assert_eq!(
            SAVES[0].size,
            SaveSize::Fixed(u32::try_from(ram.len()).unwrap())
        );
        assert!(ram.iter().all(|&byte| byte == 0));
    }
}
