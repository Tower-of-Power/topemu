// SPDX-License-Identifier: MPL-2.0
//! JLP cartridge flash storage as a declared save medium (ADR-0070).

use top_core::intv::{Cartridge, JLP_MAX_FLASH_BYTES};
use top_host_api::{
    DevicePath, SaveDecl, SaveId,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};

use super::IntvSession;
use crate::save_set::{Lineage, SaveSet};

#[expect(
    clippy::cast_possible_truncation,
    reason = "JLP_MAX_FLASH_BYTES is 1,572,864 bytes"
)]
const MAX_FLASH_U32: u32 = JLP_MAX_FLASH_BYTES as u32;

/// The declared save media of the Intellivision family (ADR-0070 §2.2).
/// Order is permanent because the first row for a role has a shorter file name.
pub const SAVES: [SaveDecl; 1] = [SaveDecl {
    key: "jlp-flash",
    label: "JLP flash storage",
    owner: SaveOwner::Content { role: "cartridge" },
    size: SaveSize::ByContent {
        most: MAX_FLASH_U32,
    },
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "jlp",
    first: FirstImage::Fill(0xff),
}];

/// JLP flash storage on the cartridge: the first row of [`SAVES`].
pub const JLP_FLASH_SAVE: SaveId = SaveId {
    console: 0,
    decl: 0,
    at: DevicePath::CONSOLE,
};

/// Builds the initial [`SaveSet`] for a session starting with optional flash.
pub(super) fn set(flash: Option<&[u8]>) -> SaveSet {
    let mut set = SaveSet::new();
    if let Some(flash) = flash {
        set.add(JLP_FLASH_SAVE, flash);
    }
    set
}

impl IntvSession {
    /// Current JLP flash image at the cut, if the cartridge allocates flash.
    #[must_use]
    pub fn jlp_flash(&self) -> Option<&[u8]> {
        self.system
            .machine()
            .board()
            .cartridge()
            .and_then(Cartridge::flash)
    }

    /// What of the JLP flash still has to reach the disk (ADR-0070).
    #[must_use]
    pub const fn saves(&mut self) -> &mut SaveSet {
        &mut self.saves
    }

    /// Records the confirmed flash image at the end of a non-speculative field.
    pub(super) fn confirm_jlp_flash(&mut self) {
        if let Some(flash) = self
            .system
            .machine()
            .board()
            .cartridge()
            .and_then(Cartridge::flash)
        {
            self.saves.confirm(JLP_FLASH_SAVE, flash);
        }
    }

    /// Updates save-file lineage after restoring a savestate.
    pub(super) fn restored_jlp_flash(&mut self, lineage: Lineage) {
        if let Some(flash) = self
            .system
            .machine()
            .board()
            .cartridge()
            .and_then(Cartridge::flash)
        {
            self.saves.restored(JLP_FLASH_SAVE, flash, lineage);
        }
    }
}
