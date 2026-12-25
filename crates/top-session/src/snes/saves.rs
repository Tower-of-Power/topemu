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
    gb::{CartError, DurableImport},
    snes::{Snes, SnesDebugExt, SnesExt},
};
use top_host_api::{Time, clock::ClockChoice};

use crate::{
    gb::{CartClock, GbEepromOrder, GbSaveWrite, encode_save, gb_eeprom_decode},
    persistence::{SaveRam, SaveWrite, WriteAck},
};

use super::{SnesSession, rtc::master_hz};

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
    queued: Option<GbSaveWrite>,
    flight: Option<GbSaveWrite>,
    next_id: u64,
    pub(super) clock: CartClock,
    opened: bool,
}

impl SgbSaves {
    pub(super) fn new(key: SnesSaveKey) -> Self {
        Self {
            key,
            queued: None,
            flight: None,
            next_id: 0,
            clock: CartClock::default(),
            opened: false,
        }
    }

    pub(super) const fn key(&self) -> SnesSaveKey {
        self.key
    }

    fn queue(&mut self, image: Vec<u8>) {
        let write = GbSaveWrite::new(self.next_id, image);
        self.next_id = self.next_id.wrapping_add(1);
        self.queued = Some(write);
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
        .and_then(|cart| encode_save(cart, &cart.durable_now(), 0).ok());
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
    /// container, MBC7 EEPROM, pure Pocket Camera SRAM, MBC2, plain SRAM), and
    /// start the clock of the cartridge.
    ///
    /// # Errors
    /// Refuses non-SGB sessions, non-zero cuts, active claims/movies, already
    /// imported or batteryless media, and malformed durable save data.
    pub fn import_sgb_save(
        &mut self,
        bytes: &[u8],
        choice: ClockChoice,
    ) -> Result<DurableImport, CartError> {
        self.open_sgb_save(Some(bytes), choice)?
            .ok_or(CartError::InvalidImportCut)
    }

    /// Start the clock of a Super Game Boy cartridge that has no save yet. A
    /// cartridge without a battery needs none.
    ///
    /// # Errors
    /// Refuses non-zero cuts, active claims/movies and a second start.
    pub fn start_sgb_clock(&mut self, choice: ClockChoice) -> Result<(), CartError> {
        if self.sgb_saves.is_some() {
            self.open_sgb_save(None, choice)?;
        }
        Ok(())
    }

    fn open_sgb_save(
        &mut self,
        bytes: Option<&[u8]>,
        choice: ClockChoice,
    ) -> Result<Option<DurableImport>, CartError> {
        let saves = self.sgb_saves.as_mut();
        let system = &mut self.debug.system;
        let (Some(saves), Some(cart)) = (saves, system.snes_sgb_cart()) else {
            return Err(CartError::InvalidImportCut);
        };
        if system.cut() != Time::snes_master(0)
            || self.claim.is_some()
            || self.movie.is_some()
            || saves.opened
        {
            return Err(CartError::InvalidImportCut);
        }
        let eeprom;
        let decoded = match bytes {
            Some(bytes) if cart.config().mapper.eeprom_bytes() != 0 => {
                eeprom = gb_eeprom_decode(bytes, GbEepromOrder::Little)?;
                Some(eeprom.as_slice())
            }
            bytes => bytes,
        };
        let mut report = decoded
            .map(|file| system.snes_sgb_import_durable(file))
            .transpose()?;
        // The digest names the save, before its clock goes on.
        if report.is_some()
            && let Some(cart) = system.snes_sgb_cart()
            && let Ok(image) = encode_save(cart, &cart.durable_now(), 0)
        {
            self.initial_sram_sha256 = Sha256::digest(&image).into();
        }
        saves.clock = CartClock::start(system, decoded, report.as_mut(), choice)?;
        if let Some(cart) = system.snes_sgb_cart() {
            saves.clock.follow(cart, system.cut());
        }
        saves.opened = true;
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
        if self.sgb_saves.is_none() {
            return Ok(None);
        }
        let Some(cart) = self.debug.system.snes_sgb_cart() else {
            return Ok(None);
        };
        if !cart.config().battery {
            return Ok(None);
        }
        encode_save(cart, &cart.durable_now(), epoch).map(Some)
    }

    /// Tell the host's time now, in UTC seconds. It is for the stamp of the
    /// next Super Game Boy save only.
    pub fn set_sgb_save_epoch(&mut self, epoch: Option<u64>) {
        if let (Some(saves), Some(utc)) = (self.sgb_saves.as_mut(), epoch) {
            saves.clock.set_host_time(utc);
        }
    }

    /// The session ends: write a Super Game Boy clock that only ticked since
    /// the last write.
    pub fn save_sgb_clock(&mut self) {
        let runs = |saves: &SgbSaves| saves.clock.runs();
        if self.claim != Some(crate::IntegrityClaim::Verify)
            && self.sgb_saves.as_ref().is_some_and(runs)
        {
            self.write_sgb_save(true);
        }
    }

    fn write_sgb_save(&mut self, force: bool) {
        let system = &mut self.debug.system;
        let (Some(saves), Some(cart)) = (&mut self.sgb_saves, system.snes_sgb_cart()) else {
            return;
        };
        let cut = system.cut();
        saves.clock.follow(cart, cut);
        if !force && !cart.battery_dirty() {
            return;
        }
        let snapshot = cart.durable_now();
        let image = if cart.config().mapper.eeprom_bytes() != 0 {
            encode_save(cart, &snapshot, 0)
        } else {
            let rate = master_hz(system.snes_board().pal());
            saves.clock.encode(cart, &snapshot, cut, rate)
        };
        if let Ok(image) = image {
            saves.queue(image);
            let _ = system.snes_sgb_confirm_saved(snapshot.generation);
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
        self.write_sgb_save(false);
        if let (Some(xband_saves), Some(xband_sram)) =
            (&mut self.xband_saves, self.debug.system.snes_xband_sram())
        {
            xband_saves.confirm(xband_sram);
        }
    }
}
