// SPDX-License-Identifier: MPL-2.0
//! Slot files on disk (ADR-0071 §8).
//!
//! A slot of 1 MiB or less is written as it is, in one of the two forms of
//! `top-session` ([`top_session::inspect_slot`]). A longer one is packed:
//!
//! ```text
//! magic     4 bytes  "TOPZ"
//! version   u16      1
//! codec     u8       1, raw deflate (RFC 1951)
//! zero      u8       0
//! length    u64      bytes of the slot
//! checksum  u64      XXH64 with seed 0 of the slot
//! front     u32      bytes of the front
//! front              an envelope of `top-session` with the number, content
//!                    hash, label and picture of the slot, and no file
//! frame*             until `length` bytes are out:
//!   raw     u32      bytes that the frame gives, 1 to 1 MiB
//!   packed  u32      bytes that follow, at most `raw`. Equal: not packed
//!   bytes
//! ```
//!
//! All integers are big-endian. A list reads the front alone ([`read_front`]).
//! [`open`] refuses a front that says something else than the slot. The packed
//! bytes may differ between builds, so nothing may compare or hash them.
use std::{
    borrow::Cow,
    fs::File,
    io::{self, Read},
    path::Path,
    thread,
};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use top_host_api::StateError;
use top_session::{Directory, inspect_slot, slot_file, slot_front, xxh64};

use crate::io_worker::atomic_replace;

const MAGIC: &[u8; 4] = b"TOPZ";
const VERSION: u16 = 1;
const DEFLATE: u8 = 1;
/// Magic, version, codec, zero, length, checksum and the front's length.
const HEAD: usize = 28;
/// The longest slot that is not packed, and the longest frame.
const FRAME: usize = 1 << 20;
/// More than any front with a label that a person wrote.
const MAX_FRONT: usize = 1 << 16;
/// No slot is longer. A file cannot ask for more memory than this.
const MAX_SLOT: u64 = 256 << 20;
/// Threads that pack one slot.
const WORKERS: usize = 4;

/// Write a slot to disk. The old file stays until the new one is complete. Not
/// for the core's thread: packing takes time.
///
/// # Errors
/// Reports a file that cannot be written.
pub fn write(path: &Path, slot: &[u8]) -> io::Result<()> {
    atomic_replace(path, &seal(slot))
}

/// What a list needs of a slot file, in a form that
/// [`inspect_slot`] reads: the front of a packed slot, and all of another
/// file. Damage behind the front shows when the slot is loaded.
///
/// # Errors
/// Reports a file that cannot be read, or a damaged head.
pub fn read_front(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = Vec::new();
    file.by_ref().take(HEAD as u64).read_to_end(&mut bytes)?;
    let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}"));
    let Some(head) = Head::read(&bytes).map_err(invalid)? else {
        file.read_to_end(&mut bytes)?;
        return Ok(bytes);
    };
    let mut front = vec![0; head.front];
    file.read_exact(&mut front)?;
    Ok(front)
}

/// The packed form of a slot longer than 1 MiB, and the slot itself otherwise.
/// So is one that has nothing to list, or is too long for the format.
#[must_use]
pub fn seal(slot: &[u8]) -> Cow<'_, [u8]> {
    seal_above(FRAME, slot)
}

/// [`seal`] with another limit, for tests with a small machine.
pub(crate) fn seal_above(limit: usize, slot: &[u8]) -> Cow<'_, [u8]> {
    if slot.len() <= limit || slot.len() as u64 > MAX_SLOT {
        return Cow::Borrowed(slot);
    }
    let front = inspect_slot(slot, &mut Directory::new(128)).and_then(|info| slot_front(&info));
    let Some(front) = front.ok().filter(|front| front.len() <= MAX_FRONT) else {
        return Cow::Borrowed(slot);
    };
    let mut out = Vec::with_capacity(HEAD + front.len() + slot.len() / 2);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_be_bytes());
    out.extend_from_slice(&[DEFLATE, 0]);
    out.extend_from_slice(&(slot.len() as u64).to_be_bytes());
    out.extend_from_slice(&xxh64(0, slot).to_be_bytes());
    put_length(&mut out, front.len());
    out.extend_from_slice(&front);

    let frames: Vec<_> = slot.chunks(FRAME).collect();
    let share = frames.len().div_ceil(WORKERS);
    thread::scope(|scope| {
        let workers: Vec<_> = frames
            .chunks(share)
            .map(|frames| {
                let work = move || frames.iter().map(|raw| pack(raw)).collect::<Vec<_>>();
                scope.spawn(work)
            })
            .collect();
        for (worker, frames) in workers.into_iter().zip(frames.chunks(share)) {
            // A frame that did not get shorter is stored.
            let packed = worker.join().unwrap_or_default();
            let packed = packed.into_iter().chain(std::iter::repeat(None));
            for (raw, packed) in frames.iter().zip(packed) {
                let bytes = packed.as_deref().unwrap_or(raw);
                put_length(&mut out, raw.len());
                put_length(&mut out, bytes.len());
                out.extend_from_slice(bytes);
            }
        }
    });
    Cow::Owned(out)
}

/// The slot in a file, packed or not.
///
/// # Errors
/// Refuses a damaged packed file, and one of an unknown version or codec. A
/// file that is not packed is the slot, and is not checked here.
pub fn open(bytes: &[u8]) -> Result<Cow<'_, [u8]>, StateError> {
    let Some(head) = Head::read(bytes)? else {
        return Ok(Cow::Borrowed(bytes));
    };
    let (front, mut rest) = bytes[HEAD..]
        .split_at_checked(head.front)
        .ok_or(StateError::Invalid)?;
    // It grows with what the frames give, whatever the head asks for.
    let mut slot = Vec::new();
    while slot.len() < head.length {
        let raw = take_length(&mut rest)?;
        let packed = take_length(&mut rest)?;
        let fits = raw <= FRAME.min(head.length - slot.len());
        if raw == 0 || packed > raw || !fits {
            return Err(StateError::Invalid);
        }
        let (packed, after) = rest.split_at_checked(packed).ok_or(StateError::Invalid)?;
        rest = after;
        unpack(packed, raw, &mut slot)?;
    }
    if !rest.is_empty() || xxh64(0, &slot) != head.checksum {
        return Err(StateError::Invalid);
    }
    let same = {
        let (mut outer, mut inner) = (Directory::new(1), Directory::new(128));
        inspect_slot(front, &mut outer)? == inspect_slot(&slot, &mut inner)?
    };
    if !same {
        return Err(StateError::Invalid);
    }
    Ok(Cow::Owned(slot))
}

/// The session's own file in a slot file of any form, for a program that loads
/// it without a [`Runtime`](crate::Runtime).
///
/// # Errors
/// As [`open`], and for a damaged envelope inside.
pub fn session_file(bytes: &[u8]) -> Result<Vec<u8>, StateError> {
    slot_file(&open(bytes)?).map(<[u8]>::to_vec)
}

struct Head {
    length: usize,
    checksum: u64,
    front: usize,
}

impl Head {
    /// `None` for a file that is not packed.
    fn read(bytes: &[u8]) -> Result<Option<Self>, StateError> {
        let Some(rest) = bytes.strip_prefix(MAGIC) else {
            return Ok(None);
        };
        let (version, rest) = rest.split_first_chunk().ok_or(StateError::Invalid)?;
        let (codec, rest) = rest.split_first_chunk::<2>().ok_or(StateError::Invalid)?;
        if u16::from_be_bytes(*version) != VERSION || *codec != [DEFLATE, 0] {
            return Err(StateError::Incompatible);
        }
        let (length, rest) = rest.split_first_chunk().ok_or(StateError::Invalid)?;
        let (checksum, mut rest) = rest.split_first_chunk().ok_or(StateError::Invalid)?;
        let length = u64::from_be_bytes(*length);
        let front = take_length(&mut rest)?;
        if length > MAX_SLOT || front > MAX_FRONT {
            return Err(StateError::Invalid);
        }
        Ok(Some(Self {
            length: usize::try_from(length).map_err(|_| StateError::Invalid)?,
            checksum: u64::from_be_bytes(*checksum),
            front,
        }))
    }
}

fn put_length(out: &mut Vec<u8>, length: usize) {
    let length = u32::try_from(length).expect("a front or a frame, both of at most 1 MiB");
    out.extend_from_slice(&length.to_be_bytes());
}

fn take_length(bytes: &mut &[u8]) -> Result<usize, StateError> {
    let (length, rest) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    *bytes = rest;
    usize::try_from(u32::from_be_bytes(*length)).map_err(|_| StateError::Invalid)
}

/// `None` if the packed form is not shorter.
fn pack(raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0; raw.len() - 1];
    let mut codec = Compress::new(Compression::fast(), false);
    let status = codec.compress(raw, &mut out, FlushCompress::Finish).ok()?;
    if status != Status::StreamEnd {
        return None;
    }
    out.truncate(usize::try_from(codec.total_out()).ok()?);
    Some(out)
}

fn unpack(packed: &[u8], raw: usize, slot: &mut Vec<u8>) -> Result<(), StateError> {
    if packed.len() == raw {
        slot.extend_from_slice(packed);
        return Ok(());
    }
    let start = slot.len();
    slot.resize(start + raw, 0);
    let mut codec = Decompress::new(false);
    let status = codec
        .decompress(packed, &mut slot[start..], FlushDecompress::Finish)
        .map_err(|_| StateError::Invalid)?;
    let whole = codec.total_in() == packed.len() as u64 && codec.total_out() == raw as u64;
    if status != Status::StreamEnd || !whole {
        return Err(StateError::Invalid);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
