// SPDX-License-Identifier: MPL-2.0
//! Confirmed-write SRAM persistence for [`super::SnesSession`].
//!
//! Battery save identity ([`SnesSaveKey`]) lives in its own durable-storage
//! namespace qualified by the normalized canonical PRG digest and SRAM layout,
//! separate from console board row, clock profile, IPL firmware, or power-on
//! seed (ADR-0028 §8). Only completed, retained, non-speculative fields confirm
//! dirty SRAM pages to the persistence writer.

use alloc::string::String;
use core::fmt::Write as _;

use crate::persistence::{SaveRam, SaveWrite, WriteAck};

use super::SnesSession;

/// Durable-storage-qualified SRAM identity, independent of machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesSaveKey {
    pub normalized_prg_sha256: [u8; 32],
    pub sram_bytes: usize,
    pub mapper_family: u8,
}

impl SnesSaveKey {
    /// Stable battery-save filename shared across compatible board rows and IPLs.
    #[must_use]
    pub fn filename(&self) -> String {
        let mut out = String::from("snes-");
        for byte in self.normalized_prg_sha256 {
            let _ = write!(out, "{byte:02x}");
        }
        let _ = write!(out, "-m{}-{}b.srm", self.mapper_family, self.sram_bytes);
        out
    }
}

pub(super) struct SnesSaves {
    key: SnesSaveKey,
    ram: SaveRam,
}

impl SnesSaves {
    pub(super) fn new(key: SnesSaveKey, initial: &[u8]) -> Self {
        Self {
            key,
            ram: SaveRam::new(initial),
        }
    }

    pub(super) const fn key(&self) -> SnesSaveKey {
        self.key
    }

    pub(super) fn persisted(&self) -> &[u8] {
        &self.ram.persisted
    }

    pub(super) fn confirm(&mut self, image: &[u8]) {
        if image.len() == self.ram.confirmed.len() {
            self.ram.confirm(image);
        }
    }

    pub(super) fn offer(&mut self) -> Option<&SaveWrite> {
        self.ram.offer()
    }

    pub(super) fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        self.ram.acknowledge(id, ack)
    }
}

impl SnesSession {
    /// Durable-storage save key when this board carries battery-backed SRAM.
    #[must_use]
    pub fn save_key(&self) -> Option<SnesSaveKey> {
        self.saves.as_ref().map(SnesSaves::key)
    }

    /// Stable filename for this cartridge's battery-backed SRAM, separate from
    /// machine identity (board row, clocks, IPL).
    #[must_use]
    pub fn battery_save_filename(&self) -> Option<String> {
        Some(self.save_key()?.filename())
    }

    /// Last acknowledged SRAM image, or the initial image loaded at boot.
    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        self.saves.as_ref().map_or(&[], SnesSaves::persisted)
    }

    /// Offer newly confirmed SRAM pages to the persistence writer.
    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        self.saves.as_mut()?.offer()
    }

    /// Acknowledge a previously offered SRAM write batch.
    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.saves
            .as_mut()
            .is_some_and(|saves| saves.acknowledge(id, ack))
    }

    /// Durable-storage save key for the mounted SNES XBAND cartridge's 64 KiB
    /// SRAM, separate from the fitted game's save key (`xband.rs` note 10).
    #[must_use]
    pub fn xband_save_key(&self) -> Option<SnesSaveKey> {
        self.xband_saves.as_ref().map(SnesSaves::key)
    }

    /// Stable filename for the mounted SNES XBAND cartridge's 64 KiB SRAM.
    #[must_use]
    pub fn xband_battery_save_filename(&self) -> Option<String> {
        Some(self.xband_save_key()?.filename())
    }

    /// Last acknowledged XBAND SRAM image, or the initial image loaded at boot.
    #[must_use]
    pub fn persisted_xband_save(&self) -> Option<&[u8]> {
        self.xband_saves.as_ref().map(SnesSaves::persisted)
    }

    /// Offer newly confirmed XBAND SRAM pages to the persistence writer.
    pub fn xband_save_write(&mut self) -> Option<&SaveWrite> {
        self.xband_saves.as_mut()?.offer()
    }

    /// Acknowledge a previously offered XBAND SRAM write batch.
    pub fn acknowledge_xband_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.xband_saves
            .as_mut()
            .is_some_and(|saves| saves.acknowledge(id, ack))
    }

    /// Confirm live SRAM bytes after a completed, retained, non-speculative field.
    pub(super) fn confirm_retained_sram(&mut self) {
        if self.claim == Some(crate::IntegrityClaim::Verify) {
            return;
        }
        if let Some(saves) = &mut self.saves {
            let live = self
                .system
                .snes_sgb_cart_ram()
                .unwrap_or_else(|| self.system.snes_sram());
            saves.confirm(live);
        }
        if let (Some(xband_saves), Some(xband_sram)) =
            (&mut self.xband_saves, self.system.snes_xband_sram())
        {
            xband_saves.confirm(xband_sram);
        }
    }
}
