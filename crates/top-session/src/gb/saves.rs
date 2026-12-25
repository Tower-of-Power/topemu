// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::fmt::Write as _;
use sha2::{Digest, Sha256};
use top_core::gb::{
    CartError, DurableImport, DurableSnapshot, GbCart, GbExt, MBC6_FLASH_BYTES, MapperKind,
};
use top_host_api::{
    Effect,
    clock::{CivilTime, ClockChoice, ClockStart},
};

use super::{GbSession, clock::CartClock, video::NATIVE_HZ};
use crate::WriteAck;

/// An immutable save captured at a confirmed cut. The host writes it with
/// one atomic replacement per key and acknowledges only after publication.
#[derive(Clone, Debug)]
pub struct GbSaveWrite {
    id: u64,
    image: Vec<u8>,
}

impl GbSaveWrite {
    pub(crate) const fn new(id: u64, image: Vec<u8>) -> Self {
        Self { id, image }
    }

    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.image
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.image
    }
}

#[derive(Default)]
pub(super) struct Saves {
    opened: bool,
    initial: Option<Box<[u8]>>,
    queued: Option<GbSaveWrite>,
    flight: Option<GbSaveWrite>,
    next_id: u64,
    detached: bool,
    /// The player was told that the save is detached.
    detach_told: bool,
}

impl Saves {
    pub(super) fn initial(&self) -> Option<&[u8]> {
        self.initial.as_deref()
    }

    pub(super) fn detach(&mut self) {
        self.detached = true;
    }

    fn queue(&mut self, image: Vec<u8>) {
        let write = GbSaveWrite {
            id: self.next_id,
            image,
        };
        self.next_id = self.next_id.wrapping_add(1);
        self.queued = Some(write);
    }

    fn acknowledge(&mut self, id: u64, ack: WriteAck) -> bool {
        let Some(flight) = self.flight.take_if(|write| write.id == id) else {
            return false;
        };
        if ack == WriteAck::Incomplete && self.queued.is_none() {
            self.queued = Some(flight);
        }
        true
    }
}

impl GbSession {
    /// Filename stem scoped by normalized content, hardware profile and save
    /// geometry. The host supplies the user's profile directory.
    #[must_use]
    pub fn save_filename(&self) -> Option<&str> {
        self.save_key.as_deref()
    }

    /// Start the clock of a cartridge that has no save yet.
    ///
    /// # Errors
    /// Refuses a running, locked or previously seeded session.
    pub fn start_clock(&mut self, choice: ClockChoice) -> Result<(), CartError> {
        self.check_open()?;
        self.clock = CartClock::open(&mut self.system, None, choice)?.1;
        self.clock.follow(self.system.gb_cart(), self.system.cut());
        self.saves.opened = true;
        self.rewind = None;
        Ok(())
    }

    /// Seed battery data at open, and start the clock of the cartridge.
    ///
    /// # Errors
    /// Refuses a running, locked or previously seeded session, batteryless
    /// media, and malformed flash or EEPROM data.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
        choice: ClockChoice,
    ) -> Result<DurableImport, CartError> {
        self.import_save_ordered(bytes, choice, GbEepromOrder::Little)
    }

    fn check_open(&self) -> Result<(), CartError> {
        if self.cut().edge != 0 || self.gate.forced || self.saves.detached || self.saves.opened {
            return Err(CartError::InvalidImportCut);
        }
        Ok(())
    }

    /// Seed MBC7 EEPROM from a native container or raw words in the selected order.
    ///
    /// # Errors
    /// Refuses other mappers, an unavailable initial cut or invalid EEPROM data.
    pub fn import_eeprom_save(
        &mut self,
        bytes: &[u8],
        raw_order: GbEepromOrder,
    ) -> Result<DurableImport, CartError> {
        if self.system.gb_cart().config().mapper.eeprom_bytes() == 0 {
            return Err(CartError::InvalidDurableSave);
        }
        self.import_save_ordered(bytes, HEADLESS_CLOCK, raw_order)
    }

    fn import_save_ordered(
        &mut self,
        bytes: &[u8],
        choice: ClockChoice,
        raw_order: GbEepromOrder,
    ) -> Result<DurableImport, CartError> {
        self.check_open()?;
        let config = self.system.gb_cart().config();
        if !config.battery {
            return Err(CartError::InvalidImportCut);
        }
        let eeprom;
        let bytes = if config.mapper.eeprom_bytes() == 0 {
            bytes
        } else {
            eeprom = gb_eeprom_decode(bytes, raw_order)?;
            eeprom.as_slice()
        };
        let mut report = self.system.gb_import_durable(bytes)?;
        self.clock = CartClock::start(&mut self.system, Some(bytes), Some(&mut report), choice)?;
        self.clock.follow(self.system.gb_cart(), self.system.cut());
        self.saves.opened = true;
        self.saves.initial = Some(bytes.into());
        self.rewind = None;
        Ok(report)
    }

    /// Import durable save bytes (if any) and start the clock directly from a
    /// recorded [`ClockStart`] without calling `resolve` (ADR-0069 K7).
    ///
    /// # Errors
    /// Refuses a running, locked or previously seeded session, batteryless
    /// media when `bytes` is `Some`, and malformed save data.
    pub fn restore_clock_start(
        &mut self,
        bytes: Option<&[u8]>,
        start: ClockStart,
    ) -> Result<(), CartError> {
        self.check_open()?;
        if let Some(bytes) = bytes {
            let config = self.system.gb_cart().config();
            if !config.battery {
                return Err(CartError::InvalidImportCut);
            }
            let eeprom;
            let bytes = if config.mapper.eeprom_bytes() == 0 {
                bytes
            } else {
                eeprom = gb_eeprom_decode(bytes, GbEepromOrder::Little)?;
                eeprom.as_slice()
            };
            self.system.gb_import_durable(bytes)?;
            self.saves.initial = Some(bytes.into());
        }
        self.clock = CartClock::from_record(&mut self.system, start)?;
        self.saves.opened = true;
        self.rewind = None;
        Ok(())
    }

    /// Join the documented split MBC6 SRAM and flash interchange files.
    ///
    /// # Errors
    /// Refuses other mappers, incorrect component lengths or an unavailable
    /// initial import cut.
    pub fn import_mbc6_split(
        &mut self,
        ram: &[u8],
        flash: &[u8],
    ) -> Result<DurableImport, CartError> {
        let config = self.system.gb_cart().config();
        if config.mapper != MapperKind::Mbc6
            || ram.len() != config.ram_bytes
            || flash.len() != MBC6_FLASH_BYTES
        {
            return Err(CartError::InvalidDurableSave);
        }
        let mut joined = Vec::with_capacity(ram.len() + flash.len());
        joined.extend_from_slice(ram);
        joined.extend_from_slice(flash);
        self.import_save(&joined, HEADLESS_CLOCK)
    }

    /// Export the current branch's durable data without giving it writer
    /// authority. `epoch` is the host time to put beside a clock, in UTC
    /// seconds. Without it the clock part is that of the writer.
    ///
    /// # Errors
    /// Rejects inconsistent flash or EEPROM geometry.
    pub fn export_save(&self, epoch: Option<u64>) -> Result<Option<Vec<u8>>, CartError> {
        let cart = self.system.gb_cart();
        if !cart.config().battery {
            return Ok(None);
        }
        let snapshot = cart.durable_now();
        match epoch {
            Some(epoch) => encode_save(cart, &snapshot, epoch),
            None => self.encode_save(&snapshot),
        }
        .map(Some)
    }

    /// Export raw MBC7 EEPROM words in the requested byte order.
    ///
    /// # Errors
    /// Refuses other mappers or invalid EEPROM geometry.
    pub fn export_eeprom_raw(&self, order: GbEepromOrder) -> Result<Vec<u8>, CartError> {
        if self.system.gb_cart().config().mapper.eeprom_bytes() == 0 {
            return Err(CartError::InvalidDurableSave);
        }
        gb_eeprom_interchange(&self.system.gb_cart().durable_now().sram, order)
    }

    fn encode_save(&self, snapshot: &DurableSnapshot) -> Result<Vec<u8>, CartError> {
        let cart = self.system.gb_cart();
        if cart.config().mapper.eeprom_bytes() != 0 {
            encode_save(cart, snapshot, 0)
        } else {
            self.clock.encode(cart, snapshot, self.cut(), NATIVE_HZ)
        }
    }

    /// Take an immutable queued write. Call only when the host can retain or
    /// acknowledge the returned job. At most one job is in flight.
    pub fn take_save_write(&mut self) -> Option<GbSaveWrite> {
        if self.saves.flight.is_some() {
            return None;
        }
        let write = self.saves.queued.take()?;
        self.saves.flight = Some(write.clone());
        Some(write)
    }

    /// Mark a write complete or return it to the queue for retry.
    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.saves.acknowledge(id, ack)
    }

    /// The notice that battery writes stopped, once per session. A cartridge
    /// without a battery has nothing to lose and gives none.
    pub fn take_save_notice(&mut self) -> Option<Effect> {
        if !self.saves.detached || self.saves.detach_told || !self.system.gb_cart().config().battery
        {
            return None;
        }
        self.saves.detach_told = true;
        Some(crate::save_notice::detached(self.cut()))
    }

    pub(super) fn confirm_save(&mut self) {
        self.write_save(false);
    }

    /// The session ends: write a clock that only ticked since the last write.
    /// A cut that was only predicted is not written.
    pub fn save_clock(&mut self) {
        if !self.unconfirmed && self.clock.runs() {
            self.write_save(true);
        }
    }

    fn write_save(&mut self, force: bool) {
        let cart = self.system.gb_cart();
        if self.saves.detached || !cart.config().battery {
            return;
        }
        self.clock.follow(cart, self.system.cut());
        if !force && !cart.battery_dirty() {
            return;
        }
        let snapshot = cart.durable_now();
        if let Ok(image) = self.encode_save(&snapshot) {
            self.saves.queue(image);
            // The immutable session queue now owns the exact image and retries
            // it until publication, even if the core's token changes later.
            let _ = self.system.gb_confirm_saved(snapshot.generation);
        }
    }

    /// Tell the host's time now, in UTC seconds. It is for the stamp of the
    /// next save only.
    pub const fn set_save_epoch(&mut self, epoch: Option<u64>) {
        if let Some(utc) = epoch {
            self.clock.set_host_time(utc);
        }
    }
}

/// The start of a clock for a program that does not say which: the same at
/// each start.
const HEADLESS_CLOCK: ClockChoice = ClockChoice::Fixed(CivilTime::Y2000);

/// The save file of a cartridge, with the host time beside its clock.
pub(crate) fn encode_save(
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

pub(super) fn filename(system: &top_core::System<top_core::gb::Gb>) -> Option<String> {
    let cart = system.gb_cart();
    let config = cart.config();
    if !config.battery {
        return None;
    }
    let mut stem = String::new();
    for byte in Sha256::digest(cart.rom()) {
        let _ = write!(stem, "{byte:02x}");
    }
    let profile = system.gb_profile() as u8;
    let mapper = config.mapper as u8;
    let ram = config.ram_bytes;
    let _ = write!(stem, "-{profile:02x}-{mapper:02x}-{ram:x}.sav");
    Some(stem)
}

/// Word order for raw MBC7 EEPROM interchange (R-CART quirk 5).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GbEepromOrder {
    #[default]
    Little,
    Big,
}

/// Convert raw 93LC56 or 93LC66 EEPROM interchange bytes to or from the
/// canonical little-endian word stream. The order conversion is symmetric.
///
/// # Errors
/// Refuses any size except 256 or 512 bytes.
pub fn gb_eeprom_interchange(bytes: &[u8], order: GbEepromOrder) -> Result<Vec<u8>, CartError> {
    if !matches!(bytes.len(), 256 | 512) {
        return Err(CartError::InvalidDurableSave);
    }
    let mut result = vec![0; bytes.len()];
    for (out, word) in result.chunks_exact_mut(2).zip(bytes.chunks_exact(2)) {
        match order {
            GbEepromOrder::Little => out.copy_from_slice(word),
            GbEepromOrder::Big => out.copy_from_slice(&[word[1], word[0]]),
        }
    }
    Ok(result)
}

const EEPROM_TAG: [u8; 5] = *b"GBEE\x01";

/// Encode native EEPROM storage with an explicit little-endian word tag.
///
/// # Errors
/// Refuses any size except a 93LC56 or 93LC66 payload.
pub fn gb_eeprom_encode(bytes: &[u8], order: GbEepromOrder) -> Result<Vec<u8>, CartError> {
    let canonical = gb_eeprom_interchange(bytes, order)?;
    let mut image = EEPROM_TAG.to_vec();
    image.push(0); // Version 1 word-order tag for LE16.
    image.extend(canonical);
    Ok(image)
}

/// Import native EEPROM storage or raw .sav bytes in the selected order.
///
/// # Errors
/// Refuses an unrecognized header, word order or capacity.
pub fn gb_eeprom_decode(bytes: &[u8], raw_order: GbEepromOrder) -> Result<Vec<u8>, CartError> {
    if matches!(bytes.len(), 256 | 512) {
        return gb_eeprom_interchange(bytes, raw_order);
    }
    let body = bytes
        .strip_prefix(&EEPROM_TAG)
        .ok_or(CartError::InvalidDurableSave)?;
    let (tag, payload) = body.split_first().ok_or(CartError::InvalidDurableSave)?;
    let word_order = match tag {
        0 => GbEepromOrder::Little,
        1 => GbEepromOrder::Big,
        _ => return Err(CartError::InvalidDurableSave),
    };
    gb_eeprom_interchange(payload, word_order)
}
