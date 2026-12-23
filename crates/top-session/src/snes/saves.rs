// SPDX-License-Identifier: MPL-2.0
//! Confirmed-write SRAM persistence for [`super::SnesSession`].
//!
//! Battery save identity ([`SnesSaveKey`]) lives in its own durable-storage
//! namespace qualified by the normalized canonical PRG digest and SRAM layout,
//! separate from console board row, clock profile, IPL firmware, or power-on
//! seed (ADR-0028 §8). Only completed, retained, non-speculative fields confirm
//! dirty SRAM pages to the persistence writer.

use alloc::{string::String, vec::Vec};
use core::fmt::Write as _;
use sha2::{Digest, Sha256};
use top_core::{
    gb::{CartError, DurableImport, DurableSnapshot, GbCart},
    snes::{Snes, SnesDebugExt, SnesExt},
};
use top_host_api::Time;

use crate::{
    gb::{GbEepromOrder, GbSaveWrite, gb_eeprom_decode, gb_eeprom_encode},
    persistence::{SaveRam, SaveWrite, WriteAck},
};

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

pub(super) struct SgbSaves {
    key: SnesSaveKey,
    baseline: Option<DurableSnapshot>,
    queued: Option<GbSaveWrite>,
    flight: Option<GbSaveWrite>,
    next_id: u64,
    needs_anchor_write: bool,
    rtc_anchor: u64,
    writer_epoch: Option<u64>,
    imported: bool,
}

impl SgbSaves {
    pub(super) const fn new(key: SnesSaveKey) -> Self {
        Self {
            key,
            baseline: None,
            queued: None,
            flight: None,
            next_id: 0,
            needs_anchor_write: false,
            rtc_anchor: 0,
            writer_epoch: None,
            imported: false,
        }
    }

    pub(super) const fn key(&self) -> SnesSaveKey {
        self.key
    }

    fn queue(&mut self, image: Vec<u8>) {
        let write = GbSaveWrite::new(self.next_id, image);
        self.next_id = self.next_id.wrapping_add(1);
        self.queued = Some(write);
        self.needs_anchor_write = false;
    }

    fn take(&mut self) -> Option<GbSaveWrite> {
        if self.flight.is_some() {
            return None;
        }
        let write = self.queued.take()?;
        self.flight = Some(write.clone());
        Some(write)
    }

    fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        let Some(flight) = self.flight.take_if(|write| write.id() == id) else {
            return false;
        };
        if ack == WriteAck::Incomplete && self.queued.is_none() {
            self.queued = Some(flight);
        }
        true
    }
}

pub(super) fn encode_sgb_save(
    cart: &GbCart,
    snapshot: &DurableSnapshot,
    epoch: u64,
) -> Result<Vec<u8>, CartError> {
    if cart.config().mapper.eeprom_bytes() != 0 {
        gb_eeprom_encode(&snapshot.sram, GbEepromOrder::Little)
    } else {
        snapshot.encode(epoch)
    }
}

pub(super) fn initial_sgb_digest(
    system: &top_core::System<Snes>,
    battery_backed: bool,
) -> [u8; 32] {
    if !battery_backed {
        return Sha256::digest([]).into();
    }
    let encoded = system
        .snes_sgb_cart()
        .filter(|cart| cart.config().battery)
        .and_then(|cart| {
            let snapshot = crate::gb::initial_snapshot(cart, None)?;
            encode_sgb_save(cart, &snapshot, 0).ok()
        });
    Sha256::digest(encoded.as_deref().unwrap_or(&[])).into()
}

impl SnesSession {
    /// Durable-storage save key when this board carries battery-backed SRAM.
    #[must_use]
    pub fn save_key(&self) -> Option<SnesSaveKey> {
        self.saves
            .as_ref()
            .map(SnesSaves::key)
            .or_else(|| self.sgb_saves.as_ref().map(SgbSaves::key))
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

    /// Seed durable Super Game Boy cartridge storage at cold boot using the
    /// same codec as [`crate::gb::GbSession::import_save`] (RTC footers, MBC6
    /// container, MBC7 EEPROM, pure Pocket Camera SRAM, MBC2, plain SRAM).
    ///
    /// # Errors
    /// Refuses non-SGB sessions, non-zero cuts, active claims/movies, already
    /// imported or batteryless media, and malformed durable save data.
    pub fn import_sgb_save(
        &mut self,
        bytes: &[u8],
        host_epoch: Option<u64>,
    ) -> Result<DurableImport, CartError> {
        if self.cut() != Time::snes_master(0)
            || self.claim.is_some()
            || self.movie.is_some()
            || !self.has_sgb()
        {
            return Err(CartError::InvalidImportCut);
        }
        let Some(sgb_saves) = self.sgb_saves.as_ref() else {
            return Err(CartError::InvalidImportCut);
        };
        if sgb_saves.imported || sgb_saves.needs_anchor_write {
            return Err(CartError::InvalidImportCut);
        }
        let config = self
            .debug
            .system
            .snes_sgb_cart()
            .ok_or(CartError::InvalidImportCut)?
            .config();
        if !config.battery {
            return Err(CartError::InvalidImportCut);
        }
        let eeprom;
        let decoded = if config.mapper.eeprom_bytes() == 0 {
            bytes
        } else {
            eeprom = gb_eeprom_decode(bytes, GbEepromOrder::Little)?;
            eeprom.as_slice()
        };
        let footer = &decoded[decoded.len().min(config.ram_bytes)..];
        let (_, reopen, warning) = crate::gb::normalize(config.mapper, footer, host_epoch);
        let mut report = self.debug.system.snes_sgb_import_durable(decoded, None)?;
        let (baseline, digest) = self
            .debug
            .system
            .snes_sgb_cart()
            .and_then(|cart| {
                let snapshot = crate::gb::initial_snapshot(cart, Some(decoded))?;
                let encoded = encode_sgb_save(cart, &snapshot, 0).ok()?;
                Some((snapshot, Sha256::digest(&encoded).into()))
            })
            .unzip();
        if let Some((elapsed, anchor)) = reopen {
            self.debug.system.snes_sgb_advance_rtc_offline(elapsed)?;
            if let Some(saves) = self.sgb_saves.as_mut() {
                saves.rtc_anchor = anchor;
                saves.needs_anchor_write = host_epoch.is_some();
            }
            report.anchor = (anchor != 0).then_some(anchor);
            report.warning = warning;
        }
        if let Some(saves) = self.sgb_saves.as_mut() {
            saves.baseline = baseline;
            saves.imported = true;
        }
        if let Some(digest) = digest {
            self.initial_sram_sha256 = digest;
        }
        self.clear_rewind();
        self.refresh_identity();
        Ok(report)
    }

    /// Export the embedded Super Game Boy cartridge's durable save image
    /// without mutating confirmation state.
    ///
    /// # Errors
    /// Rejects inconsistent flash or EEPROM geometry.
    pub fn export_sgb_save(&self, epoch: u64) -> Result<Option<Vec<u8>>, CartError> {
        let Some(saves) = self.sgb_saves.as_ref() else {
            return Ok(None);
        };
        let Some(cart) = self.debug.system.snes_sgb_cart() else {
            return Ok(None);
        };
        if !cart.config().battery {
            return Ok(None);
        }
        let snapshot = cart
            .durable_snapshot()
            .or_else(|| saves.baseline.clone())
            .or_else(|| crate::gb::initial_snapshot(cart, None));
        snapshot
            .map(|snap| encode_sgb_save(cart, &snap, epoch))
            .transpose()
    }

    /// Supply the host epoch used in footers of subsequent confirmed SGB writes.
    pub fn set_sgb_save_epoch(&mut self, epoch: Option<u64>) {
        if let Some(saves) = self.sgb_saves.as_mut() {
            saves.writer_epoch = epoch;
        }
    }

    /// Take the next immutable confirmed Super Game Boy save write, if any.
    pub fn take_sgb_save_write(&mut self) -> Option<GbSaveWrite> {
        self.sgb_saves.as_mut()?.take()
    }

    /// Acknowledge a previously taken Super Game Boy save write.
    pub fn acknowledge_sgb_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.sgb_saves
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
            saves.confirm(self.debug.system.snes_sram());
        }
        if let Some(saves) = &mut self.sgb_saves {
            let confirmed = self.debug.system.snes_sgb_cart().and_then(|cart| {
                let dirty = cart.dirty_generation();
                if dirty.is_none() && !saves.needs_anchor_write {
                    return None;
                }
                let snapshot = cart
                    .durable_snapshot()
                    .or_else(|| saves.baseline.clone())
                    .or_else(|| crate::gb::initial_snapshot(cart, None))?;
                let epoch = saves.writer_epoch.unwrap_or(saves.rtc_anchor);
                let image = encode_sgb_save(cart, &snapshot, epoch).ok()?;
                Some((dirty, snapshot, image))
            });
            if let Some((dirty, snapshot, image)) = confirmed {
                saves.queue(image);
                if let Some(generation) = dirty {
                    let _ = self.debug.system.snes_sgb_confirm_saved(generation);
                }
                saves.baseline = Some(snapshot);
            }
        }
        if let (Some(xband_saves), Some(xband_sram)) =
            (&mut self.xband_saves, self.debug.system.snes_xband_sram())
        {
            xband_saves.confirm(xband_sram);
        }
    }
}
