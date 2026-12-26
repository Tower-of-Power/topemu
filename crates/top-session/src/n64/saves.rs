// SPDX-License-Identifier: MPL-2.0
//! What keeps its contents without power: the save memory of the cartridge and
//! the Controller Paks and Game Boy cartridges (ADR-0070).
//!
//! Each port has a card of its own (ADR-0070 U6). It lies beside the console
//! while the controller holds something else or is not there, and comes back
//! with what the program wrote.

use alloc::{boxed::Box, vec, vec::Vec};

use top_core::n64::{
    CONTROLLER_PAK_BYTES, FlashModel, MAX_CONTROLLER_PAK_BANKS, MAX_CONTROLLER_PAK_BYTES,
    N64Ext as _, Pak, SaveKind,
};
use top_host_api::{
    ControlError, DevicePath, PortSet as _, SaveDecl, SaveId,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};

use super::{
    N64_CONTROLLER, N64_NOTHING, N64Session, PORTS,
    input::{PortChoice, connector},
};
use crate::save_set::{Lineage, SaveSet};

pub(super) type Card = Box<[u8]>;

#[expect(
    clippy::cast_possible_truncation,
    reason = "the largest memory has 1,984 KiB"
)]
const fn length(bytes: usize) -> u32 {
    bytes as u32
}

const fn cartridge(
    key: &'static str,
    label: &'static str,
    extension: &'static str,
    most: usize,
) -> SaveDecl {
    SaveDecl {
        key,
        label,
        owner: SaveOwner::Content { role: "cartridge" },
        size: SaveSize::ByContent { most: length(most) },
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension,
        first: FirstImage::Fill(0xff),
    }
}

const EEPROM: u8 = 0;
const SRAM: u8 = 1;
const FLASH: u8 = 2;
const CARD: u8 = 3;

/// The save media of the console. The order is that of the file names: a new
/// row goes behind the others.
pub const SAVES: [SaveDecl; 5] = [
    cartridge(
        "eeprom",
        "Cartridge EEPROM",
        "eep",
        SaveKind::Eeprom16k.bytes(),
    ),
    cartridge("sram", "Cartridge RAM", "sra", SaveKind::SramBanked.bytes()),
    cartridge(
        "flash",
        "Cartridge flash memory",
        "fla",
        SaveKind::Flash(FlashModel::Mx29L1101A).bytes(),
    ),
    // Not formatted: the program offers to do it.
    SaveDecl {
        key: "controller-pak",
        label: "Controller Pak",
        owner: SaveOwner::Unit,
        size: SaveSize::UpTo(length(MAX_CONTROLLER_PAK_BYTES)),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "mpk",
        first: FirstImage::Fill(0),
    },
    SaveDecl {
        key: "transfer-pak",
        label: "Transfer Pak",
        owner: SaveOwner::Unit,
        // Includes the ROM digest and the largest battery (MBC6).
        size: SaveSize::UpTo(0x11_0000),
        form: SaveForm::Raw,
        clock: ClockPart::None,
        extension: "tpk",
        first: FirstImage::Generated,
    },
];

/// The save memory of a cartridge, if it has one.
#[must_use]
pub const fn cartridge_medium(kind: SaveKind) -> Option<SaveId> {
    let decl = match kind {
        SaveKind::None => return None,
        SaveKind::Eeprom4k | SaveKind::Eeprom16k => EEPROM,
        SaveKind::Sram | SaveKind::SramBanked => SRAM,
        SaveKind::Flash(_) => FLASH,
    };
    Some(SaveId {
        console: 0,
        decl,
        at: DevicePath::CONSOLE,
    })
}

/// The card of a port.
#[must_use]
pub const fn card_medium(port: u32) -> SaveId {
    SaveId {
        console: 0,
        decl: CARD,
        at: connector(port),
    }
}

/// A card with these contents (1 to [`MAX_CONTROLLER_PAK_BANKS`] banks of
/// [`CONTROLLER_PAK_BYTES`]), or a new 32 KiB one.
pub(super) fn card(contents: Option<Vec<u8>>) -> Result<Card, usize> {
    let contents = contents.unwrap_or_else(|| vec![0; CONTROLLER_PAK_BYTES]);
    let found = contents.len();
    let banks = found / CONTROLLER_PAK_BYTES;
    if found == 0 || found % CONTROLLER_PAK_BYTES != 0 || banks > MAX_CONTROLLER_PAK_BANKS {
        return Err(found);
    }
    Ok(contents.into_boxed_slice())
}

impl N64Session {
    /// The set with the media of a console that was just switched on.
    pub(super) fn first_saves(&self) -> SaveSet {
        let mut set = SaveSet::new();
        if let Some(id) = self.cartridge_medium {
            set.add(id, self.cartridge_save());
        }
        for (port, card) in (0..).zip(&self.cards) {
            set.add(card_medium(port), &card[..]);
        }
        set
    }

    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// Keep only confirmed contents when a card leaves the machine.
    pub(super) fn collect_cards(&mut self) {
        let machine = self.system.machine();
        for (port, card) in (0..).zip(&mut self.cards) {
            let contents = if self.speculative {
                self.saves.image(card_medium(port))
            } else {
                machine.pak(connector(port))
            };
            if let Some(bytes) = contents {
                card.copy_from_slice(bytes);
            }
        }
    }

    /// Tells the set what the program wrote, at a confirmed cut only.
    pub(super) fn confirm_saves(&mut self) {
        let machine = self.system.machine();
        if let Some(id) = self.cartridge_medium {
            self.saves.confirm(id, machine.save_bytes());
        }
        for port in 0..PORTS {
            if let Some(bytes) = machine.pak(connector(port)) {
                self.saves.confirm(card_medium(port), bytes);
            }
        }
        for port in 0..PORTS {
            self.update_transfer(port, None);
        }
    }

    /// Tells the set what a state brought. The card of a port that has none in
    /// the state stays as it was.
    pub(super) fn saves_restored(&mut self, lineage: Lineage) {
        let machine = self.system.machine();
        if let Some(id) = self.cartridge_medium {
            self.saves.restored(id, machine.save_bytes(), lineage);
        }
        for port in 0..PORTS {
            if let Some(bytes) = machine.pak(connector(port)) {
                self.saves.restored(card_medium(port), bytes, lineage);
            }
        }
        for port in 0..PORTS {
            self.update_transfer(port, Some(lineage));
        }
    }

    /// What is in a port now.
    pub(super) fn choice(&self, port: u32) -> PortChoice {
        let machine = self.system.machine();
        if machine.controller(DevicePath::port(port)).is_none() {
            PortChoice::Nothing
        } else if machine.pak(connector(port)).is_some() {
            PortChoice::ControllerPak
        } else if machine.motor(connector(port)).is_some() {
            PortChoice::RumblePak
        } else {
            PortChoice::Controller
        }
    }

    /// Plugs in what the player chose for a port. What is there already stays.
    ///
    /// # Errors
    /// Refuses a port that the console does not have.
    pub(super) fn choose(&mut self, port: u32, choice: PortChoice) -> Result<(), ControlError> {
        if port >= PORTS {
            return Err(ControlError::Invalid);
        }
        self.remove_transfer(port)?;
        let before = self.choice(port);
        if choice == before {
            return Ok(());
        }
        if choice == PortChoice::Nothing {
            return self.set_device(port, N64_NOTHING);
        }
        self.collect_cards();
        self.set_device(port, N64_CONTROLLER)?;
        let pak = match choice {
            PortChoice::ControllerPak => Some(Pak::Memory(&self.cards[port as usize])),
            PortChoice::RumblePak => Some(Pak::Rumble),
            PortChoice::Nothing | PortChoice::Controller => None,
        };
        self.system
            .n64_set_pak(connector(port), pak)
            .map_err(|_| ControlError::Invalid)?;
        if before == PortChoice::ControllerPak || choice == PortChoice::ControllerPak {
            self.forget_rewind();
        }
        self.read_motors();
        Ok(())
    }
}
