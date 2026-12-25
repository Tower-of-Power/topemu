// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::fmt::Write as _;
use sha2::{Digest, Sha256};
use top_core::gb::{
    CartError, CartInspect, DurableExtra, DurableImport, DurableSnapshot, GbCart, GbExt,
    MBC6_FLASH_BYTES, MBC6_HIDDEN_BYTES, MapperKind, cart::RtcWarning, decode_huc3_rtc,
    decode_mbc3_rtc, decode_mbc6_save, decode_tama5_rtc,
};
use top_host_api::Effect;

use super::{GbSession, RtcInputs};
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
    baseline: Option<DurableSnapshot>,
    queued: Option<GbSaveWrite>,
    flight: Option<GbSaveWrite>,
    next_id: u64,
    detached: bool,
    /// The player was told that the save is detached.
    detach_told: bool,
    needs_anchor_write: bool,
}

impl Saves {
    pub(super) const fn rtc_seeded(&mut self, epoch: Option<u64>) {
        self.needs_anchor_write = epoch.is_some();
    }

    pub(super) const fn has_baseline(&self) -> bool {
        self.baseline.is_some()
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
        self.needs_anchor_write = false;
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

    /// Seed battery data at open. The codecs validate and normalize footer
    /// registers. Apply the normalized elapsed-time event separately, once.
    ///
    /// # Errors
    /// Refuses a running, locked or previously seeded session, batteryless
    /// media, and malformed flash or EEPROM data.
    pub fn import_save(
        &mut self,
        bytes: &[u8],
        host_epoch: Option<u64>,
    ) -> Result<DurableImport, CartError> {
        self.import_save_ordered(bytes, host_epoch, GbEepromOrder::Little)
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
        self.import_save_ordered(bytes, None, raw_order)
    }

    fn import_save_ordered(
        &mut self,
        bytes: &[u8],
        host_epoch: Option<u64>,
        raw_order: GbEepromOrder,
    ) -> Result<DurableImport, CartError> {
        if self.cut().edge != 0
            || self.gate.forced
            || self.rtc != RtcInputs::default()
            || self.saves.detached
            || self.saves.baseline.is_some()
            || !self.system.gb_cart().config().battery
        {
            return Err(CartError::InvalidImportCut);
        }
        let config = self.system.gb_cart().config();
        let eeprom;
        let bytes = if config.mapper.eeprom_bytes() == 0 {
            bytes
        } else {
            eeprom = gb_eeprom_decode(bytes, raw_order)?;
            eeprom.as_slice()
        };
        let footer = &bytes[bytes.len().min(config.ram_bytes)..];
        let (start, reopen, warning) = normalize(config.mapper, footer, host_epoch);
        let mut report = self.system.gb_import_durable(bytes, None)?;
        self.saves.baseline = initial_snapshot(self.system.gb_cart(), Some(bytes));
        if let Some((elapsed, anchor)) = reopen {
            self.system.gb_advance_rtc_offline(elapsed)?;
            self.rtc = RtcInputs {
                start: Some(start.unwrap_or(0)),
                reopen: Some((elapsed, anchor)),
            };
            self.saves.needs_anchor_write = host_epoch.is_some();
            report.anchor = (anchor != 0).then_some(anchor);
            report.warning = warning;
        }
        self.rewind = None;
        Ok(report)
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
        self.import_save(&joined, None)
    }

    /// Export the current branch's durable data without giving it writer
    /// authority. The caller chooses the epoch for the exported RTC footer.
    ///
    /// # Errors
    /// Rejects inconsistent flash or EEPROM geometry.
    pub fn export_save(&self, epoch: u64) -> Result<Option<Vec<u8>>, CartError> {
        self.snapshot()
            .map(|snapshot| self.encode_save(&snapshot, epoch))
            .transpose()
    }

    /// Export raw MBC7 EEPROM words in the requested byte order.
    ///
    /// # Errors
    /// Refuses other mappers or invalid EEPROM geometry.
    pub fn export_eeprom_raw(&self, order: GbEepromOrder) -> Result<Vec<u8>, CartError> {
        if self.system.gb_cart().config().mapper.eeprom_bytes() == 0 {
            return Err(CartError::InvalidDurableSave);
        }
        let snapshot = self.snapshot().ok_or(CartError::InvalidDurableSave)?;
        gb_eeprom_interchange(&snapshot.sram, order)
    }

    fn encode_save(&self, snapshot: &DurableSnapshot, epoch: u64) -> Result<Vec<u8>, CartError> {
        if self.system.gb_cart().config().mapper.eeprom_bytes() != 0 {
            gb_eeprom_encode(&snapshot.sram, GbEepromOrder::Little)
        } else {
            snapshot.encode(epoch)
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

    fn snapshot(&self) -> Option<DurableSnapshot> {
        let cart = self.system.gb_cart();
        if !cart.config().battery {
            return None;
        }
        cart.durable_snapshot()
            .or_else(|| self.saves.baseline.clone())
            .or_else(|| initial_snapshot(cart, None))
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
        if self.saves.detached {
            return;
        }
        let dirty = self.system.gb_cart().dirty_generation();
        if dirty.is_none() && !self.saves.needs_anchor_write {
            return;
        }
        if let Some(snapshot) = self.snapshot()
            && let Ok(image) = self.encode_save(
                &snapshot,
                self.writer_epoch.unwrap_or_else(|| self.rtc.anchor()),
            )
        {
            self.saves.queue(image);
            // The immutable session queue now owns the exact image and retries
            // it until publication, even if the core's token changes later.
            if let Some(generation) = dirty {
                let _ = self.system.gb_confirm_saved(generation);
            }
            self.saves.baseline = Some(snapshot);
        }
    }

    /// Supply the host epoch for subsequent *confirmed* writes. This affects
    /// footer metadata only. Emulation uses the recorded reopening event.
    pub const fn set_save_epoch(&mut self, epoch: Option<u64>) {
        self.writer_epoch = epoch;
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

pub(crate) type NormalizedRtc = (Option<u64>, Option<(u64, u64)>, Option<RtcWarning>);

pub(crate) fn normalize(mapper: MapperKind, footer: &[u8], epoch: Option<u64>) -> NormalizedRtc {
    let (elapsed, anchor, warning, old) = match mapper {
        MapperKind::Huc3 => {
            let decoded = decode_huc3_rtc(footer, epoch);
            (
                decoded.elapsed_seconds,
                decoded.anchor,
                decoded.warning,
                decode_huc3_rtc(footer, None).anchor,
            )
        }
        MapperKind::Tama5 => {
            let decoded = decode_tama5_rtc(footer, epoch, tama5_default());
            (
                decoded.elapsed_seconds,
                decoded.anchor,
                decoded.warning,
                decode_tama5_rtc(footer, None, tama5_default()).anchor,
            )
        }
        mapper if mapper.has_mbc3_clock() => {
            let decoded = decode_mbc3_rtc(footer, epoch);
            (
                decoded.elapsed_seconds,
                decoded.anchor,
                decoded.warning,
                decode_mbc3_rtc(footer, None).anchor,
            )
        }
        _ => return (None, None, None),
    };
    (old, Some((elapsed, anchor.unwrap_or(0))), warning)
}

fn tama5_default() -> [u8; 64] {
    let mut pages = [0; 64];
    pages[7] = 1;
    pages[9] = 1;
    pages[0x1a] = 1;
    pages
}

pub(crate) fn initial_snapshot(cart: &GbCart, imported: Option<&[u8]>) -> Option<DurableSnapshot> {
    let config = cart.config();
    if !config.battery {
        return None;
    }
    let bytes = imported.unwrap_or_default();
    let footer = &bytes[bytes.len().min(config.ram_bytes)..];
    let extra = match config.mapper {
        MapperKind::Huc3 => DurableExtra::Huc3(Box::new(decode_huc3_rtc(footer, None).registers)),
        MapperKind::Tama5 => {
            DurableExtra::Tama5(decode_tama5_rtc(footer, None, tama5_default()).registers)
        }
        MapperKind::Mbc6 => {
            let storage = cart.ram_block()?.bytes().get(config.ram_bytes..)?;
            debug_assert_eq!(storage.len(), MBC6_FLASH_BYTES + MBC6_HIDDEN_BYTES);
            DurableExtra::Mbc6 {
                flash_and_hidden: Box::from(storage),
                protected: decode_mbc6_save(bytes).is_some_and(|save| save.sector_zero_protected),
            }
        }
        _ => DurableExtra::None,
    };
    let sram = if config.mapper == MapperKind::Mbc2 {
        cart.ram_bytes().iter().map(|byte| byte & 15).collect()
    } else {
        Box::from(cart.ram_bytes())
    };
    Some(DurableSnapshot {
        generation: 0,
        sram,
        rtc: cart.rtc_snapshot(),
        extra,
    })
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
