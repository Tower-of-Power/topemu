// SPDX-License-Identifier: MPL-2.0
//! The `PlayStation` outside a session: two controller connectors, the buttons
//! on the console and the memory cards (ADR-0053, ADR-0070).

use top_host_api::{
    DevicePath, SaveDecl,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::psx::{CONSOLE_CONTROLS, DIGITAL_PAD, PAD_CONTROLS};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &PlayStation;

struct PlayStation;

const PADS: &[DeviceDecl] = &[DeviceDecl {
    id: DIGITAL_PAD,
    label: "Digital pad",
    controls: Some(&PAD_CONTROLS),
    keys: None,
}];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Controller port 1",
        devices: PADS,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Controller port 2",
        devices: PADS,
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

/// Row of the memory card.
pub(crate) const CARD: usize = 0;

/// A new card has nothing on it, and the console offers to format it.
pub(crate) const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "card",
    label: "Memory card",
    owner: SaveOwner::Unit,
    size: SaveSize::Fixed(0x2_0000),
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "mcr",
    first: FirstImage::Fill(0),
}];

impl FamilyRuntime for PlayStation {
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
    use crate::family::{check_ports, check_saves};

    #[test]
    fn the_lists_are_what_the_session_answers() {
        let session = crate::launch::psx::tests::session();
        assert_eq!(check_ports(PORTS, &session.session), Ok(()));
        assert_eq!(check_saves("psx", SAVES), Ok(()));
        for slot in 0..2 {
            let id = top_session::psx::card_id(slot);
            assert_eq!(usize::from(id.decl), CARD);
            assert_eq!(id.validate(SAVES), Ok(()));
        }
        let card = SAVES.iter().map(|save| save.size);
        assert!(card.eq([SaveSize::Fixed(
            crate::launch::psx::CARD_LEN.try_into().unwrap()
        )]));
    }
}
