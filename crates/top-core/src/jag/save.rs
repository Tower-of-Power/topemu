// SPDX-License-Identifier: MPL-2.0
//! Host observation of fitted durable devices (ADR-0035).

use super::Jag;
use crate::System;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveKind {
    Cartridge,
    CdUnit,
    MemoryTrack,
}

impl SaveKind {
    pub const ALL: [Self; 3] = [Self::Cartridge, Self::CdUnit, Self::MemoryTrack];
}

/// One device's private working image at a retained core cut.
#[derive(Clone, Copy)]
pub struct SaveImage<'a> {
    pub generation: u64,
    pub bytes: &'a [u8],
}

impl System<Jag> {
    /// Borrow the fitted storage, if available.
    #[must_use]
    pub fn jag_save_image(&self, kind: SaveKind) -> Option<SaveImage<'_>> {
        use super::device::Device;
        let board = &self.machine.sys.board;
        match kind {
            SaveKind::Cartridge => board.cart.save_image(kind),
            SaveKind::CdUnit | SaveKind::MemoryTrack => board.cd.as_ref()?.save_image(kind),
        }
    }

    /// Initialize one private working image before the first guest edge.
    /// Returns false if the device or the image's layout is unavailable.
    pub fn jag_seed_save(&mut self, kind: SaveKind, bytes: &[u8]) -> bool {
        use super::device::Device;
        if self.cut().edge != 0 {
            return false;
        }
        let board = &mut self.machine.sys.board;
        match kind {
            SaveKind::Cartridge => board.cart.seed_save(kind, bytes),
            SaveKind::CdUnit | SaveKind::MemoryTrack => board
                .cd
                .as_mut()
                .is_some_and(|cd| cd.seed_save(kind, bytes)),
        }
    }
}
