// SPDX-License-Identifier: MPL-2.0
//! Durable console profile and flash saves of the Pocket family (ADR-0019
//! "Power and confirmed persistence", MCU §§19–21, SYS §9, Flash §7).
//!
//! The module is the whole host-side protocol without any I/O: the sealed
//! member formats, the manifest and transaction store behind a small
//! [`Files`] interface, the publication [`Fence`] and the [`Writer`] state
//! machine that decides what may be written and when. `top-session` captures
//! images from confirmed cuts, `top-runtime` supplies the files. The machine
//! never sees any of this: no clock, no file and no thread is involved.
//!
//! # Used in
//!
//! Neo Geo Pocket and Pocket Color sessions. The shared-card precedent is
//! the Neo Geo CD memory card (ADR-0016): a confirmed-only, generation
//! checked, atomic writer that detaches on a divergent restore.
//!
//! # Overview
//!
//! One **console profile** exists per physical model and is shared by every
//! game and BIOS revision on that model. One **flash save** exists per
//! cartridge, keyed independently of the model by the full base hash, the
//! normalization and the resolved geometry. A save point commits both as one
//! **transaction** named by a fresh, store-wide id. The profile member and
//! the flash member of a transaction both carry that id as their generation.
//!
//! # Formats
//!
//! Every member is a sealed envelope, with big-endian integers:
//!
//! ```text
//! magic[4] | version u16 | body | generation u64 | SHA-256 of all preceding bytes
//! ```
//!
//! `NPRF` v1 holds the profile body: model u8 (0 Pocket, 1 Color), host
//! anchor u64 (the host time that belongs to the calendar, in seconds since the
//! Unix epoch, never sampled again on retry; 0 if no calendar was saved),
//! work RAM (u32 length, 12 KiB), shared RAM (u32
//! length, 4 KiB) and the 18 battery bytes of [`crate::rtc::Backup`]. `NPFD`
//! v1 holds the flash body defined in `top-cart::ngp`, which this module
//! treats as opaque bytes plus the 32-byte cartridge key. `NPMF` v1 is the
//! manifest: next transaction id u64, count u32 and per transaction its id,
//! model, profile hash and an optional cartridge key and hash.
//!
//! # Store layout and protocol
//!
//! Members are immutable and named after their transaction
//! (`profile-<model>-<id>.nprf`, `flash-<key>-<id>.npfd`). One manifest
//! (`ngp-saves.manifest`) maps each profile and cartridge key to its
//! transactions. It keeps the latest two transactions of every key, so the
//! previous complete publication stays available, and every member those
//! transactions name.
//!
//! 1. Capture both images from one confirmed cut and queue the immutable
//!    bytes with the head ids they were based on ([`Expected`]).
//! 2. Under the store lock, reread the manifest and compare **both** heads.
//!    A mismatch is a conflict and detaches the writer before anything is
//!    replaced. Otherwise stage and sync both members under the fresh id,
//!    then publish the manifest with one atomic replacement last.
//! 3. A retry after an error checks first whether the manifest already holds
//!    the attempted transaction, then reuses the same captured bytes.
//! 4. A load verifies the pair inside each originating transaction. The
//!    shared profile can legitimately be newer than a cartridge's last
//!    transaction (game B saved after game A): the profile head and the
//!    cartridge head are chosen independently, each from its own latest
//!    complete transaction. A missing or corrupt member recovers the previous
//!    complete transaction with a warning. A store with no usable
//!    publication, or a corrupt manifest, is refused and never overwritten.
//!    Orphan members of a crashed publication are ignored and reported.
//!
//! # Behaviour and quirks
//!
//! 1. **Confirmed only.** [`Writer::confirm`] takes images of confirmed cuts,
//!    strictly increasing. A live machine cursor or a speculative frame is
//!    never a save source.
//! 2. **Dirty tracking.** Only work RAM, shared RAM and the flash records make
//!    an image dirty. A moving calendar phase alone does not: the profile
//!    keeps the phase and the anchor of the same confirmed image, so a later
//!    boot advances the clock correctly from them. The terminal cut writes
//!    whenever anything differs, so the anchor of a shutdown is current.
//! 3. **Power fence.** A BIOS shutdown marker (`$50` written to `$B6` from
//!    powered-on operation) and a frontend close fence publication: the last
//!    confirmed cut at or before the entry stays queued as the fallback and
//!    nothing newer is accepted. The marker fence lifts after 61,440,000
//!    ticks (five emulated seconds) or at a `$05` wake write. A close takes
//!    the same budget from its request and ends in an abrupt close when the
//!    BIOS does not confirm the shutdown by the deadline tick, inclusive.
//! 4. **Terminal cut.** A confirmed BIOS shutdown at or before the deadline
//!    queues the final images, including completed writes, and ends the
//!    writer after they are durable.
//! 5. **Detach.** A restore from a foreign or uncertain timeline revokes the
//!    queued write authority, notifies once and keeps both images private
//!    until unload. Nothing reattaches the writer.
//! 6. **Profile-only transactions.** When the flash images equal the durable
//!    ones, a transaction names only the profile and leaves the cartridge
//!    head, so a game that did not save does not rewrite or advance its
//!    flash member. Both members of a full transaction carry the transaction
//!    id as their generation, and a conflict is a head that is not the one
//!    the writer loaded or last committed.
//!
//! # Known unknowns
//!
//! - U-1332: the BIOS off path and the measured request-to-shutdown length per
//!   firmware, which bound the five-second close budget.
//!
//! # References
//!
//! \[1] ADR-0019, "RTC lifecycle" and "Power and confirmed persistence".
//! \[2] ADR-0016, the Neo Geo CD shared memory card.
//! \[3] `top-cart::ngp`, Flash §7 (durable diff over the normalized base).
//!
//! Provenance. Written from ADR-0019 and the project's own NGCD card writer.
//! No reference emulator source was read for this module.

mod mem;
mod store;
mod writer;

use crate::rtc::Backup;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

pub use mem::MemFiles;
pub use store::{
    Attempt, Commit, CommitError, Committed, Expected, FileError, Files, LoadError, Loaded,
    Manifest, Store, Txn, Warning,
};
pub use writer::{
    Confirm, Fence, Job, Lineage, Notice, Outcome, Phase, Pumped, Skipped, Terminal, Writer,
};

/// Opaque work RAM of the profile, `$4000–6FFF`.
pub const WORK_LEN: usize = 0x3000;
/// RAM shared with the sound CPU, `$7000–7FFF`.
pub const SHARED_LEN: usize = 0x1000;
/// Five emulated seconds: the close budget and the marker fence timeout.
pub const FENCE_TICKS: u64 = 61_440_000;
/// How long the host holds Power to switch the console on: 30 default fields,
/// half a second. Both World BIOS images ignore a press of 25 fields and act on one of 26 (U-1329).
pub const RELEASE_TICKS: u64 = 30 * 204_970;
/// How long a close holds Power, 40 default fields. A running BIOS counts the
/// `VBlanks` that find the button down and shuts down at the 31st, and a release
/// clears the count (U-1329). The switch-on hold is one field too short.
pub const CLOSE_HOLD_TICKS: u64 = 40 * 204_970;
/// When the host presses Power after a cold boot or a reset: 90 default fields
/// later. By then the stock BIOS has opened the Power gate (`$B3` bit 2) and
/// halted in its battery-insertion wait (U-1329).
pub const POWER_ON_TICKS: u64 = 90 * 204_970;

pub const PROFILE_MAGIC: [u8; 4] = *b"NPRF";
pub const FLASH_MAGIC: [u8; 4] = *b"NPFD";
pub const MANIFEST_MAGIC: [u8; 4] = *b"NPMF";
/// Current version of every member and manifest format.
pub const VERSION: u16 = 1;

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

/// The parts of a verified envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unsealed<'a> {
    pub version: u16,
    pub body: &'a [u8],
    pub generation: u64,
}

const HEADER: usize = 4 + 2;
const TRAILER: usize = 8 + 32;

/// Wrap `body` in an envelope with its generation and SHA-256 trailer.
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
/// Wrong length, magic or checksum. The version is returned for the caller.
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
    let mut gen_bytes = [0; 8];
    gen_bytes.copy_from_slice(generation);
    Ok(Unsealed {
        version: u16::from_be_bytes([bytes[4], bytes[5]]),
        body: &rest[HEADER..],
        generation: u64::from_be_bytes(gen_bytes),
    })
}

/// SHA-256 of a sealed member, as the manifest records it.
#[must_use]
pub fn member_hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A reader over a body that refuses to run past its end.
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
        let mut out = [0; 8];
        out.copy_from_slice(b);
        Ok(u64::from_be_bytes(out))
    }
    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut out = [0; N];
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

/// The durable contents of one console profile (`NPRF` body).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileBody {
    /// 0 for the monochrome Pocket, 1 for the Color model.
    pub model: u8,
    /// The host time that belongs to `rtc`, in seconds since the Unix epoch, or
    /// 0 if no calendar was saved (ADR-0069 K2, S9).
    pub anchor: u64,
    pub work: Vec<u8>,
    pub shared: Vec<u8>,
    pub rtc: Backup,
}

impl ProfileBody {
    /// The canonical body bytes.
    #[must_use]
    pub fn to_body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 8 + 8 + self.work.len() + self.shared.len() + 18);
        out.push(self.model);
        out.extend_from_slice(&self.anchor.to_be_bytes());
        for part in [&self.work, &self.shared] {
            let len = u32::try_from(part.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_be_bytes());
            out.extend_from_slice(part);
        }
        out.extend_from_slice(&self.rtc.to_bytes());
        out
    }

    /// Seal this profile as generation `generation`.
    #[must_use]
    pub fn seal(&self, generation: u64) -> Vec<u8> {
        seal(PROFILE_MAGIC, VERSION, &self.to_body(), generation)
    }

    /// Decode a sealed `NPRF` member and return it with its generation.
    ///
    /// # Errors
    /// Any defect of the envelope, version, lengths or battery bytes.
    pub fn open(bytes: &[u8]) -> Result<(Self, u64), FormatError> {
        let sealed = unseal(PROFILE_MAGIC, bytes)?;
        if sealed.version != VERSION {
            return Err(FormatError::Version);
        }
        let mut c = Cursor::new(sealed.body);
        let model = c.u8()?;
        if model > 1 {
            return Err(FormatError::Value);
        }
        let anchor = c.u64()?;
        let mut parts = [Vec::new(), Vec::new()];
        for (part, want) in parts.iter_mut().zip([WORK_LEN, SHARED_LEN]) {
            let len = c.u32()? as usize;
            if len != want {
                return Err(FormatError::Length);
            }
            part.extend_from_slice(c.take(len)?);
        }
        let rtc = Backup::from_bytes(&c.array::<{ Backup::LEN }>()?).ok_or(FormatError::Value)?;
        c.finish()?;
        let [work, shared] = parts;
        Ok((
            Self {
                model,
                anchor,
                work,
                shared,
                rtc,
            },
            sealed.generation,
        ))
    }

    /// Whether the guest-visible RAM is the same. The calendar phase and the
    /// anchor are excluded: they move with every cut (quirk 2).
    #[must_use]
    pub fn same_content(&self, other: &Self) -> bool {
        self.model == other.model && self.work == other.work && self.shared == other.shared
    }
}

/// The durable flash image of one cartridge (`NPFD` body, built by
/// `top-cart::ngp`) with the key that names it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CartBody {
    /// SHA-256 over the base hash, normalization and geometry.
    pub key: [u8; 32],
    pub body: Vec<u8>,
}

impl CartBody {
    /// Seal this flash save as generation `generation`.
    #[must_use]
    pub fn seal(&self, generation: u64) -> Vec<u8> {
        seal(FLASH_MAGIC, VERSION, &self.body, generation)
    }
}

/// Both images of one confirmed cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Capture {
    pub profile: ProfileBody,
    /// Absent for a session without a cartridge: the explicit empty member.
    pub cart: Option<CartBody>,
}

impl Capture {
    /// Dirty tracking: whether the guest-visible bytes differ.
    #[must_use]
    pub fn same_content(&self, other: &Self) -> bool {
        self.profile.same_content(&other.profile) && self.cart == other.cart
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn profile(model: u8, fill: u8) -> ProfileBody {
        ProfileBody {
            model,
            anchor: 1_000,
            work: alloc::vec![fill; WORK_LEN],
            shared: alloc::vec![fill ^ 0xff; SHARED_LEN],
            rtc: Backup {
                control: 1,
                fields: [0x24, 0x06, 0x15, 0x10, 0x29, 0x59, 3],
                alarm: [0; 4],
                selected: 0,
                line: false,
                phase: 77,
            },
        }
    }

    #[test]
    fn a_profile_round_trips_with_its_generation() {
        let body = profile(1, 7);
        let bytes = body.seal(42);
        assert_eq!(ProfileBody::open(&bytes), Ok((body, 42)));
    }

    #[test]
    fn every_flipped_byte_is_refused() {
        let bytes = profile(0, 3).seal(1);
        for i in (0..bytes.len()).step_by(97).chain([0, 5, bytes.len() - 1]) {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(ProfileBody::open(&bad).is_err(), "byte {i}");
        }
        assert_eq!(
            ProfileBody::open(&bytes[..bytes.len() - 1]).err(),
            Some(FormatError::Checksum)
        );
        assert_eq!(
            ProfileBody::open(&bytes[..10]).err(),
            Some(FormatError::Truncated)
        );
    }

    #[test]
    fn a_resealed_defect_is_refused_by_the_format() {
        let ok = profile(0, 1);
        // Wrong model, version, lengths and trailing bytes, each with a
        // valid checksum so only the format check can refuse them.
        let mut body = ok.to_body();
        body[0] = 2;
        assert_eq!(
            ProfileBody::open(&seal(PROFILE_MAGIC, VERSION, &body, 1)).err(),
            Some(FormatError::Value)
        );
        assert_eq!(
            ProfileBody::open(&seal(PROFILE_MAGIC, 2, &ok.to_body(), 1)).err(),
            Some(FormatError::Version)
        );
        let mut short = ok.clone();
        short.work.pop();
        assert_eq!(
            ProfileBody::open(&seal(PROFILE_MAGIC, VERSION, &short.to_body(), 1)).err(),
            Some(FormatError::Length)
        );
        let mut long = ok.to_body();
        long.push(0);
        assert_eq!(
            ProfileBody::open(&seal(PROFILE_MAGIC, VERSION, &long, 1)).err(),
            Some(FormatError::Trailing)
        );
        let mut line = ok.clone();
        line.rtc.line = true;
        assert_eq!(
            ProfileBody::open(&seal(PROFILE_MAGIC, VERSION, &line.to_body(), 1)).err(),
            Some(FormatError::Value)
        );
        assert_eq!(
            ProfileBody::open(&seal(FLASH_MAGIC, VERSION, &ok.to_body(), 1)).err(),
            Some(FormatError::Magic)
        );
    }

    #[test]
    fn the_calendar_phase_alone_is_not_dirty() {
        let a = profile(1, 5);
        let mut b = a.clone();
        b.rtc.phase += 1;
        b.anchor += 60;
        assert!(a.same_content(&b));
        b.work[0] ^= 1;
        assert!(!a.same_content(&b));
        let cap = |p: &ProfileBody, cart| Capture {
            profile: p.clone(),
            cart,
        };
        let cart = CartBody {
            key: [1; 32],
            body: alloc::vec![1, 2, 3],
        };
        assert!(cap(&a, None).same_content(&cap(&a, None)));
        assert!(!cap(&a, None).same_content(&cap(&a, Some(cart.clone()))));
        let mut other = cart.clone();
        other.body.push(4);
        assert!(!cap(&a, Some(cart)).same_content(&cap(&a, Some(other))));
    }
}
