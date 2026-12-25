// SPDX-License-Identifier: MPL-2.0
//! Durable storage for Neo Geo AES/MVS memory cards, MVS cabinet backup RAM,
//! uPD4990A battery state and cartridge battery RAM (ADR-0021 "Durable
//! storage", plan D9).
//!
//! # Used in
//!
//! Neo Geo AES and MVS cartridge sessions (`System<NeoGeo>`). The Neo Geo CD
//! shared memory card (`crate::ngcd`) and Neo Geo Pocket PERSIST1
//! (`top_core::ngp::persist`) are the precedents: a confirmed-only,
//! generation-checked, atomic writer that detaches every key of a session on a
//! conflict or divergent restore.
//!
//! # Overview
//!
//! Three independent durable stores share one manifest and transaction log:
//!
//! - **Cabinet** (MVS only): keyed by a host-created 16-byte [`CabinetId`].
//!   Holds the 64 KiB backup RAM image, the 55-byte uPD4990A battery snapshot,
//!   the SHA-256 of the BIOS that last wrote the image, and the host Unix
//!   timestamp anchor (in seconds) of the confirmed cut.
//! - **Memory card** (AES and MVS): user objects keyed by a host-created
//!   16-byte [`CardId`]. Holds the 2,048-byte JEIDA SRAM image and the card's
//!   physical write-protect switch. Multiple cards coexist independently and
//!   can be listed, inserted, ejected, switched, imported and exported.
//! - **Cartridge battery RAM** (optional, per fitted cartridge, S-NG-PROT R6):
//!   keyed by a SHA-256 [`CartRamKey`] derived from the recipe id and the
//!   normalized region digests.
//!
//! No wall clock, randomness or filesystem access happens inside this module
//! or inside `top-core`. Hosts implement [`Files`] (or use [`MemFiles`] for
//! tests) and supply the host timestamp anchor at confirmed cuts.
//!
//! # Member and manifest formats
//!
//! Every member and manifest is a sealed big-endian envelope:
//!
//! ```text
//! magic[4] | version u16 | body | generation u64 | SHA-256 of all preceding bytes
//! ```
//!
//! - `NPCB` v1 (`cabinet-<id>-<txn:016x>.npcb`): cabinet id (16), BIOS SHA-256
//!   (32), host anchor u64 (8), RTC battery (`Upd4990a::BATTERY_LEN` = 55),
//!   backup length u32 (must equal `BACKUP_RAM_BYTES` = 65,536), backup bytes.
//! - `NPMD` v1 (`card-<id>-<txn:016x>.npmd`): card id (16), write-protect u8
//!   (0 or 1), card length u32 (must equal `MEMCARD_BYTES` = 2,048), card bytes.
//! - `NPBR` v1 (`cartram-<key>-<txn:016x>.npbr`): key (32), length u32, bytes.
//! - `NPGM` v1 (`neogeo-saves.manifest`): next txn id u64, txn count u32, then
//!   each transaction in strictly ascending id order.
//!
//! # Behaviour and quirks
//!
//! 1. **Confirmed only.** [`Writer::confirm`] accepts snapshots of confirmed
//!    cuts only, strictly increasing. Live cursors and speculative run-ahead
//!    frames never enter the writer.
//! 2. **Per-key heads and atomic transactions.** A transaction carries only the
//!    keys that changed since the durable baseline. Each member of a
//!    transaction carries that transaction's id as its generation. Heads are
//!    tracked independently per [`CabinetId`], [`CardId`] and [`CartRamKey`],
//!    so game B advancing the shared cabinet does not advance game A's
//!    cartridge head, and saving card 1 does not rewrite card 2.
//! 3. **BIOS-change migration.** When opening an MVS cabinet with a different
//!    BIOS SHA-256 than the stored image records, [`BiosChangeNotice`] is
//!    surfaced and [`BiosChangePolicy`] selects whether to keep the old bytes
//!    untouched (default), start a fresh zero-filled generation on the same
//!    cabinet id (keeping the prior generation recoverable in the manifest), or
//!    allocate a new cabinet id leaving the old cabinet intact.
//! 4. **Conflict and detach.** Under the store lock, `publish` compares every
//!    head the commit expects before staging any member. On a conflict or a
//!    corrupt store, [`Writer`] detaches **every key of the session** before
//!    replacing anything and notifies once ([`Notice`]). A foreign restore
//!    likewise detaches every key for the rest of the session; nothing
//!    reattaches it. A retained rollback or run-ahead restore to the same
//!    confirmed timeline discards speculation and keeps ordinary confirmation.
//! 5. **Retry.** Transient write failures re-offer the exact captured bytes
//!    (including the original host anchor; never re-sampled). When the manifest
//!    replacement itself may have landed, the retry checks first whether that
//!    transaction is already recorded before writing again.
//! 6. **Recovery and orphans.** The manifest retains the latest two
//!    transactions per key so a missing or corrupt latest member recovers the
//!    previous complete publication with a warning. A corrupt manifest or a key
//!    with no usable retained transaction is refused without overwriting.
//!    Orphan member files from crashed writes are ignored and reported.
//! 7. **Dirty tracking.** For the cabinet, only `cabinet_id` and backup RAM
//!    bytes mark the image dirty, and a calendar that was set
//!    ([`Writer::touch_cabinet`]); a moving RTC phase or anchor alone does not.
//!    For cards, `card_id`, `write_protected` and the 2,048 bytes are compared.
//!    For cartridge RAM, `key` and bytes are compared.
//!
//! # Known unknowns
//!
//! - U-2452: Backup RAM layout and BIOS migration policy details.
//! - U-2453: uPD4990A power-on state and output phases.
//! - U-2460: Memory card detect, write-protect and hot insertion.
//!
//! # References
//!
//! \[1] ADR-0021, "Durable storage" (`docs/adr/0021-neo-geo-cartridge-family.md`).
//! \[2] S-NG-MVS backup RAM and BIOS change (`crates/top-neogeo/src/mvs.rs`, quirks 7–9).
//! \[3] S-NG-MVS uPD4990A battery model (`crates/top-neogeo/src/rtc.rs`, quirks 3, 7, 10, 17).
//! \[4] S-NG-MVS JEIDA memory card (`crates/top-neogeo/src/card.rs`, quirks 7, 9, 11).
//! \[5] Neo Geo CD confirmed card writer (`crate::ngcd`).
//! \[6] Neo Geo Pocket PERSIST1 protocol (`top_core::ngp::persist`).
//!
//! Provenance. Written from ADR-0021, S-NG-MVS and `TopEmu`'s own NGCD and NGP
//! persistence implementations. No external emulator source was read.

mod mem;
mod store;
mod writer;

use alloc::{boxed::Box, string::String, vec::Vec};
use sha2::{Digest, Sha256};
use top_core::neogeo::{
    board::{BACKUP_RAM_BYTES, MEMCARD_BYTES},
    rtc::Upd4990a,
};

pub use mem::MemFiles;
pub use store::{
    Attempt, Commit, CommitError, Committed, Expected, FileError, Files, LoadError, Loaded,
    MANIFEST_NAME, Manifest, Store, Txn, Warning,
};
pub use writer::{
    Confirm, DurableBaseline, Job, Lineage, Notice, Outcome, Pumped, Skipped, Writer,
};

pub const CABINET_MAGIC: [u8; 4] = *b"NPCB";
pub const CARD_MAGIC: [u8; 4] = *b"NPMD";
pub const CART_RAM_MAGIC: [u8; 4] = *b"NPBR";
pub const MANIFEST_MAGIC: [u8; 4] = *b"NPGM";
/// Current format version for all members and the manifest.
pub const VERSION: u16 = 1;

const HEADER: usize = 4 + 2;
const TRAILER: usize = 8 + 32;

/// Host-assigned 16-byte identifier of one MVS cabinet instance.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct CabinetId(pub [u8; 16]);

/// Host-assigned 16-byte identifier of one JEIDA memory card user object.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct CardId(pub [u8; 16]);

/// SHA-256 key identifying one cartridge's battery-backed RAM image
/// (ADR-0021: recipe id + normalized region digests).
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct CartRamKey(pub [u8; 32]);

impl CartRamKey {
    /// Derive a deterministic cartridge battery RAM key from the recipe id and
    /// normalized region digests.
    #[must_use]
    pub fn derive(recipe_id: &str, region_digests: &[[u8; 32]]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"topemu-neogeo-cartram-v1");
        let id_len = u64::try_from(recipe_id.len()).unwrap_or(u64::MAX);
        hasher.update(id_len.to_be_bytes());
        hasher.update(recipe_id.as_bytes());
        let region_count = u64::try_from(region_digests.len()).unwrap_or(u64::MAX);
        hasher.update(region_count.to_be_bytes());
        for digest in region_digests {
            hasher.update(digest);
        }
        Self(hasher.finalize().into())
    }
}

/// Action to take when an MVS cabinet image was last run with a different BIOS
/// (ADR-0021 "Durable storage" rule 1, S-NG-MVS quirks 8–9).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BiosChangePolicy {
    /// Keep the stored 64 KiB backup RAM bytes untouched (default when no user
    /// chooses). The stored image is never edited just from opening.
    #[default]
    Keep,
    /// Boot with a fresh zero-filled 64 KiB backup RAM under the same cabinet
    /// id. The next confirmed save writes a new generation while keeping the
    /// prior generation recoverable in the manifest.
    FreshGeneration,
    /// Boot a brand new cabinet under a fresh [`CabinetId`], leaving the old
    /// cabinet's image and head untouched.
    NewCabinet(CabinetId),
}

/// Typed notification produced when an MVS cabinet's stored BIOS hash differs
/// from the BIOS being booted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BiosChangeNotice {
    pub cabinet_id: CabinetId,
    pub previous_bios_sha256: [u8; 32],
    pub current_bios_sha256: [u8; 32],
}

/// Why a sealed member or manifest was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatError {
    Truncated,
    Magic,
    Checksum,
    Version,
    /// A length field does not match the format.
    Length,
    /// A field holds a value the format does not allow.
    Value,
    /// Bytes remain after the last field.
    Trailing,
}

/// Verified parts of a sealed envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unsealed<'a> {
    pub version: u16,
    pub body: &'a [u8],
    pub generation: u64,
}

/// Wrap `body` in a sealed envelope with its generation and SHA-256 trailer.
#[must_use]
pub fn seal(magic: [u8; 4], version: u16, body: &[u8], generation: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + body.len() + TRAILER);
    out.extend_from_slice(&magic);
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&generation.to_be_bytes());
    let sum = Sha256::digest(&out);
    out.extend_from_slice(&sum);
    out
}

/// Verify the envelope of `bytes` and split it into its parts.
///
/// # Errors
/// Returns [`FormatError`] on truncation, wrong magic or checksum mismatch.
/// The caller checks `version`.
///
/// # Panics
/// Never panics: the header/trailer length guard guarantees all fixed-offset
/// slices are in bounds.
pub fn unseal(magic: [u8; 4], bytes: &[u8]) -> Result<Unsealed<'_>, FormatError> {
    if bytes.len() < HEADER + TRAILER {
        return Err(FormatError::Truncated);
    }
    if bytes[..4] != magic {
        return Err(FormatError::Magic);
    }
    let (rest, sum) = bytes.split_at(bytes.len() - 32);
    if Sha256::digest(rest).as_slice() != sum {
        return Err(FormatError::Checksum);
    }
    let (rest, generation) = rest.split_at(rest.len() - 8);
    let mut gen_bytes = [0u8; 8];
    gen_bytes.copy_from_slice(generation);
    Ok(Unsealed {
        version: u16::from_be_bytes([bytes[4], bytes[5]]),
        body: &rest[HEADER..],
        generation: u64::from_be_bytes(gen_bytes),
    })
}

/// SHA-256 of a sealed member, as recorded in the manifest.
#[must_use]
pub fn member_hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use core::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Bounds-checked big-endian reader over a decoded body.
pub(crate) struct Cursor<'a> {
    bytes: &'a [u8],
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }
    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], FormatError> {
        if self.bytes.len() < len {
            return Err(FormatError::Truncated);
        }
        let (head, tail) = self.bytes.split_at(len);
        self.bytes = tail;
        Ok(head)
    }
    pub(crate) fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.take(1)?[0])
    }
    pub(crate) fn u32(&mut self) -> Result<u32, FormatError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub(crate) fn u64(&mut self) -> Result<u64, FormatError> {
        let b = self.take(8)?;
        let mut out = [0u8; 8];
        out.copy_from_slice(b);
        Ok(u64::from_be_bytes(out))
    }
    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    pub(crate) fn finish(self) -> Result<(), FormatError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(FormatError::Trailing)
        }
    }
}

/// Durable contents of one MVS cabinet instance (`NPCB` body).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CabinetBody {
    pub id: CabinetId,
    /// SHA-256 of the guest-order BIOS image that last ran on this cabinet.
    pub bios_sha256: [u8; 32],
    /// Host Unix timestamp (seconds) of the confirmed cut. Never re-sampled on retry.
    pub anchor: u64,
    /// Canonical uPD4990A battery snapshot (`Upd4990a::to_battery_bytes`).
    pub rtc: [u8; Upd4990a::BATTERY_LEN],
    /// 64 KiB MVS backup RAM image (`BACKUP_RAM_BYTES`).
    pub backup: Box<[u8]>,
}

impl CabinetBody {
    /// Encode the canonical `NPCB` body bytes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut out =
            Vec::with_capacity(16 + 32 + 8 + Upd4990a::BATTERY_LEN + 4 + self.backup.len());
        out.extend_from_slice(&self.id.0);
        out.extend_from_slice(&self.bios_sha256);
        out.extend_from_slice(&self.anchor.to_be_bytes());
        out.extend_from_slice(&self.rtc);
        let len = u32::try_from(self.backup.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&self.backup);
        out
    }

    /// Seal this cabinet image as generation `generation`.
    #[must_use]
    pub fn seal(&self, generation: u64) -> Vec<u8> {
        seal(CABINET_MAGIC, VERSION, &self.to_body(), generation)
    }

    /// Decode and validate a sealed `NPCB` member.
    ///
    /// # Errors
    /// Returns [`FormatError`] on envelope, version, length or RTC validation failure.
    pub fn open(bytes: &[u8]) -> Result<(Self, u64), FormatError> {
        let sealed = unseal(CABINET_MAGIC, bytes)?;
        if sealed.version != VERSION {
            return Err(FormatError::Version);
        }
        let mut c = Cursor::new(sealed.body);
        let id = CabinetId(c.array::<16>()?);
        let bios_sha256 = c.array::<32>()?;
        let anchor = c.u64()?;
        let rtc = c.array::<{ Upd4990a::BATTERY_LEN }>()?;
        if Upd4990a::from_battery_bytes(&rtc).is_none() {
            return Err(FormatError::Value);
        }
        let len = c.u32()? as usize;
        if len != BACKUP_RAM_BYTES {
            return Err(FormatError::Length);
        }
        let backup = c.take(len)?.to_vec().into_boxed_slice();
        c.finish()?;
        Ok((
            Self {
                id,
                bios_sha256,
                anchor,
                rtc,
                backup,
            },
            sealed.generation,
        ))
    }

    /// Dirty tracking: only cabinet identity and backup RAM contents trigger a
    /// write. A moving RTC phase, anchor, or BIOS hash alone does not rewrite
    /// the stored image (ADR-0021 "Durable storage" rules 1–2).
    #[must_use]
    pub fn same_content(&self, other: &Self) -> bool {
        self.id == other.id && self.backup == other.backup
    }
}

/// Durable contents of one 2 KiB JEIDA memory card user object (`NPMD` body).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardBody {
    pub id: CardId,
    pub write_protected: bool,
    pub bytes: [u8; MEMCARD_BYTES],
}

impl CardBody {
    /// A brand-new zero-filled card (S-NG-MVS card quirk 11: zero fill).
    #[must_use]
    pub const fn new_blank(id: CardId) -> Self {
        Self {
            id,
            write_protected: false,
            bytes: [0u8; MEMCARD_BYTES],
        }
    }

    /// Borrow the raw 2,048-byte card image for export.
    #[must_use]
    pub const fn export_raw(&self) -> &[u8; MEMCARD_BYTES] {
        &self.bytes
    }

    /// Build a card object from a raw 2,048-byte image.
    ///
    /// # Errors
    /// Returns [`FormatError::Length`] if `raw.len() != MEMCARD_BYTES`.
    pub fn import_raw(id: CardId, raw: &[u8], write_protected: bool) -> Result<Self, FormatError> {
        let bytes: [u8; MEMCARD_BYTES] = raw.try_into().map_err(|_| FormatError::Length)?;
        Ok(Self {
            id,
            write_protected,
            bytes,
        })
    }

    /// Encode the canonical `NPMD` body bytes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + 1 + 4 + MEMCARD_BYTES);
        out.extend_from_slice(&self.id.0);
        out.push(u8::from(self.write_protected));
        let len = u32::try_from(MEMCARD_BYTES).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }

    /// Seal this card image as generation `generation`.
    #[must_use]
    pub fn seal(&self, generation: u64) -> Vec<u8> {
        seal(CARD_MAGIC, VERSION, &self.to_body(), generation)
    }

    /// Decode and validate a sealed `NPMD` member.
    ///
    /// # Errors
    /// Returns [`FormatError`] on envelope, version, flag or length failure.
    pub fn open(bytes: &[u8]) -> Result<(Self, u64), FormatError> {
        let sealed = unseal(CARD_MAGIC, bytes)?;
        if sealed.version != VERSION {
            return Err(FormatError::Version);
        }
        let mut c = Cursor::new(sealed.body);
        let id = CardId(c.array::<16>()?);
        let write_protected = match c.u8()? {
            0 => false,
            1 => true,
            _ => return Err(FormatError::Value),
        };
        let len = c.u32()? as usize;
        if len != MEMCARD_BYTES {
            return Err(FormatError::Length);
        }
        let data = c.array::<MEMCARD_BYTES>()?;
        c.finish()?;
        Ok((
            Self {
                id,
                write_protected,
                bytes: data,
            },
            sealed.generation,
        ))
    }
}

/// Durable battery RAM image of one cartridge (`NPBR` body, S-NG-PROT R6).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CartRamBody {
    pub key: CartRamKey,
    pub bytes: Vec<u8>,
}

impl CartRamBody {
    /// Encode the canonical `NPBR` body bytes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + 4 + self.bytes.len());
        out.extend_from_slice(&self.key.0);
        let len = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }

    /// Seal this cartridge RAM image as generation `generation`.
    #[must_use]
    pub fn seal(&self, generation: u64) -> Vec<u8> {
        seal(CART_RAM_MAGIC, VERSION, &self.to_body(), generation)
    }

    /// Decode and validate a sealed `NPBR` member.
    ///
    /// # Errors
    /// Returns [`FormatError`] on envelope, version or length failure.
    pub fn open(bytes: &[u8]) -> Result<(Self, u64), FormatError> {
        let sealed = unseal(CART_RAM_MAGIC, bytes)?;
        if sealed.version != VERSION {
            return Err(FormatError::Version);
        }
        let mut c = Cursor::new(sealed.body);
        let key = CartRamKey(c.array::<32>()?);
        let len = c.u32()? as usize;
        let data = c.take(len)?.to_vec();
        c.finish()?;
        Ok((Self { key, bytes: data }, sealed.generation))
    }
}

/// Durable images captured from one confirmed cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Capture {
    /// MVS cabinet image (`None` on AES or when no cabinet update is carried).
    pub cabinet: Option<CabinetBody>,
    /// Memory card image captured at this cut (when a card is mounted).
    pub card: Option<CardBody>,
    /// Battery-backed cartridge RAM images per fitted slot.
    pub cart_rams: Vec<CartRamBody>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    pub(crate) fn cabinet(id: u8, bios: u8, fill: u8) -> CabinetBody {
        CabinetBody {
            id: CabinetId([id; 16]),
            bios_sha256: [bios; 32],
            anchor: 1_800_000_000,
            rtc: Upd4990a::inert().to_battery_bytes(0),
            backup: vec![fill; BACKUP_RAM_BYTES].into_boxed_slice(),
        }
    }

    pub(crate) fn card(id: u8, fill: u8, wp: bool) -> CardBody {
        CardBody {
            id: CardId([id; 16]),
            write_protected: wp,
            bytes: [fill; MEMCARD_BYTES],
        }
    }

    #[test]
    fn cabinet_card_and_cart_ram_round_trip_with_generation() {
        let cab = cabinet(1, 0xaa, 0x55);
        let cab_bytes = cab.seal(7);
        assert_eq!(CabinetBody::open(&cab_bytes), Ok((cab, 7)));

        let mc = card(2, 0x33, true);
        let mc_bytes = mc.seal(9);
        assert_eq!(CardBody::open(&mc_bytes), Ok((mc, 9)));

        let ram = CartRamBody {
            key: CartRamKey::derive("synthetic-r6", &[[0x11; 32]]),
            bytes: vec![0x77; 64],
        };
        let ram_bytes = ram.seal(11);
        assert_eq!(CartRamBody::open(&ram_bytes), Ok((ram, 11)));
    }

    #[test]
    fn corrupted_or_resealed_defects_are_refused() {
        let cab = cabinet(1, 1, 2);
        let sealed = cab.seal(1);
        let mut flipped = sealed.clone();
        flipped[10] ^= 1;
        assert_eq!(
            CabinetBody::open(&flipped).err(),
            Some(FormatError::Checksum)
        );
        assert_eq!(
            CabinetBody::open(&sealed[..8]).err(),
            Some(FormatError::Truncated)
        );
        assert_eq!(
            CabinetBody::open(&seal(CARD_MAGIC, VERSION, &cab.to_body(), 1)).err(),
            Some(FormatError::Magic)
        );
        assert_eq!(
            CabinetBody::open(&seal(CABINET_MAGIC, 2, &cab.to_body(), 1)).err(),
            Some(FormatError::Version)
        );
        let mut bad_rtc = cab.clone();
        bad_rtc.rtc[7] = 0xff; // invalid command nibble
        assert_eq!(
            CabinetBody::open(&bad_rtc.seal(1)).err(),
            Some(FormatError::Value)
        );
        let mut short_backup = cab.clone();
        short_backup.backup = vec![0; 16].into_boxed_slice();
        assert_eq!(
            CabinetBody::open(&short_backup.seal(1)).err(),
            Some(FormatError::Length)
        );
        let mut trailing = cab.to_body();
        trailing.push(0);
        assert_eq!(
            CabinetBody::open(&seal(CABINET_MAGIC, VERSION, &trailing, 1)).err(),
            Some(FormatError::Trailing)
        );

        let mc = card(1, 0xaa, false);
        let mut bad_wp = mc.to_body();
        bad_wp[16] = 2;
        assert_eq!(
            CardBody::open(&seal(CARD_MAGIC, VERSION, &bad_wp, 1)).err(),
            Some(FormatError::Value)
        );
        assert_eq!(
            CardBody::import_raw(CardId([1; 16]), &[0; 10], false).err(),
            Some(FormatError::Length)
        );
    }

    #[test]
    fn cabinet_dirty_check_ignores_anchor_rtc_phase_and_bios_hash() {
        let a = cabinet(1, 0x11, 0x42);
        let mut b = a.clone();
        b.anchor += 120;
        b.bios_sha256 = [0x22; 32];
        b.rtc = Upd4990a::inert().to_battery_bytes(500_000_000);
        assert!(a.same_content(&b));
        b.backup[0] ^= 1;
        assert!(!a.same_content(&b));
    }

    #[test]
    fn cart_ram_key_is_deterministic_and_sensitive_to_recipe_and_regions() {
        let k1 = CartRamKey::derive("set-a", &[[1; 32], [2; 32]]);
        let k2 = CartRamKey::derive("set-a", &[[1; 32], [2; 32]]);
        let k3 = CartRamKey::derive("set-b", &[[1; 32], [2; 32]]);
        let k4 = CartRamKey::derive("set-a", &[[2; 32], [1; 32]]);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
    }
}
