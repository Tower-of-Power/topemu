// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a Jaguar session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.
use top_core::jag::{Board, CartridgeBoard, Console, JagOptions, JagStandard, SaveKind};

use super::JagSession;
use crate::MediumIdentity;

fn identity((sha256, bytes): ([u8; 32], u64)) -> MediumIdentity {
    MediumIdentity { sha256, bytes }
}

impl JagSession {
    /// The image of the cartridge, without the header of a copier.
    #[must_use]
    pub fn cartridge_identity(&self) -> Option<MediumIdentity> {
        self.system.jag_cartridge_identity().map(identity)
    }

    /// The boot ROM and the wave ROM of the console.
    #[must_use]
    pub fn firmware_identities(&self) -> [Option<MediumIdentity>; 2] {
        self.system
            .jag_firmware_identities()
            .map(|image| image.map(identity))
    }

    /// The console whose boot ROM the machine started from.
    #[must_use]
    pub fn console_class(&self) -> Console {
        self.system.jag_console_class()
    }

    /// The television standard of the console.
    #[must_use]
    pub fn standard(&self) -> JagStandard {
        self.system.jag_profile().region
    }

    /// The options that are part of the machine.
    #[must_use]
    pub const fn machine_options(&self) -> JagOptions {
        self.system.jag_options()
    }

    /// The memory of a save device as the machine started with it.
    #[must_use]
    pub fn initial_save(&self, kind: SaveKind) -> Option<&[u8]> {
        self.saves[kind as usize]
            .as_ref()
            .map(|journal| journal.initial.as_slice())
    }

    /// The part of this machine that no movie can describe, by its name.
    #[must_use]
    pub fn unrecordable_part(&self) -> Option<&'static str> {
        if self.system.jag_profile().board == Board::Cd {
            return Some("Jaguar CD");
        }
        if self.system.jag_is_sideload() {
            return Some("development upload");
        }
        match self.system.jag_cartridge_board() {
            CartridgeBoard::Standard => None,
            CartridgeBoard::Skunkboard => Some("Skunkboard"),
            CartridgeBoard::GameDrive => Some("Jaguar GameDrive"),
        }
    }
}
