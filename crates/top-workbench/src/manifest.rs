// SPDX-License-Identifier: MPL-2.0
//! What a replay must rebuild, per seat (ADR-0042 §2.4).
//!
//! ```text
//! manifest := 0 | 1 identity seats:list(seat)
//! seat     := system:text law entries:list(entry) consoles:list(console)
//! law      := core:text profile:text epoch:u32 schema:u64 field_cut:u8
//! console  := name:text media:list(medium) firmware:list(medium)
//!             durable:list(image) boot:list(pair) ports:list(u32)
//! medium   := role:text scheme:u8 digest:32 size:u64
//! image    := role:text sha256:32 bytes
//! pair     := key:text value:bytes
//! ```
//!
//! `identity` is that of the bench file. `entries` has the bytes of
//! [`top_host_api::wire`], sorted. The bench never interprets a text key.
//!
//! This crate has no SHA-256. Whoever opens a movie to play it recomputes the
//! digest of every durable image and compares the seat digests of the
//! identity with those of [`SeatManifest::law_bytes`],
//! [`SeatManifest::media_bytes`] and [`SeatManifest::options_bytes`].

use alloc::{string::String, vec::Vec};

use top_host_api::{
    clock::is_start_key,
    entry_binds,
    wire::{Entry, WireError, decode_entries, encode_entries},
};

use crate::{
    BenchIdentity,
    wire::{FileError, Reader, put_bytes, put_len, put_text},
};

/// The machines of a movie.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Manifest {
    /// Nothing is known yet. Only a converter writes it. The movie does not
    /// play until the user binds it to machines.
    Unbound,
    /// A version 1 movie: the bench is known and what its seats held is not.
    /// It has no bytes in version 2.
    Unknown(BenchIdentity),
    Bound {
        identity: BenchIdentity,
        /// One row per seat of the identity.
        seats: Vec<SeatManifest>,
    },
}

/// One object on the bench.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeatManifest {
    pub system: String,
    pub law: ReplayLaw,
    /// Every active option, hack, cheat, patch and pack. The order in memory
    /// does not matter: the bytes are sorted.
    pub entries: Vec<Entry>,
    /// One, or several for a fused link session.
    pub consoles: Vec<Console>,
}

/// What a seat's results depend on besides its inputs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayLaw {
    pub core: String,
    /// The permanent tag of the execution profile, `exact` for a family with
    /// only one.
    pub profile: String,
    /// The behaviour epoch.
    pub epoch: u32,
    /// The digest of the state schema.
    pub schema: u64,
    /// The family's convention of where a field ends.
    pub field_cut: u8,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Console {
    pub name: String,
    /// In order: a disc change names an index of this list.
    pub media: Vec<Medium>,
    pub firmware: Vec<Medium>,
    /// The durable storage the machine started with. Empty means pristine.
    pub durable: Vec<DurableImage>,
    /// The family's boot record, by keys that the family chooses.
    pub boot: Vec<(String, Vec<u8>)>,
    /// The seat's event ports that belong to this console, in its own port
    /// order. Empty means all of them.
    pub ports: Vec<u32>,
}

/// What a medium's digest is of. Values are never reused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum DigestScheme {
    /// SHA-256 of the image bytes as loaded.
    Sha256 = 1,
    /// The fingerprint that the family binds into its state identity.
    Fingerprint = 2,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Medium {
    pub role: String,
    pub scheme: DigestScheme,
    pub digest: [u8; 32],
    pub size: u64,
}

/// A save memory, a memory card or flash. For storage that lies over a
/// third-party image, `bytes` are the difference and never the contents.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DurableImage {
    pub role: String,
    /// Of `bytes`.
    pub sha256: [u8; 32],
    pub bytes: Vec<u8>,
}

impl Manifest {
    /// The bench that recorded the movie, unless it is unbound.
    #[must_use]
    pub const fn identity(&self) -> Option<&BenchIdentity> {
        match self {
            Self::Unbound => None,
            Self::Unknown(identity) | Self::Bound { identity, .. } => Some(identity),
        }
    }

    pub(crate) fn put(&self, out: &mut Vec<u8>) {
        match self {
            // The writer refuses an unknown one before this.
            Self::Unbound | Self::Unknown(_) => out.push(0),
            Self::Bound { identity, seats } => {
                out.push(1);
                identity.put(out);
                put_len(out, seats.len());
                for seat in seats {
                    seat.put(out);
                }
            }
        }
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        Ok(if from.flag()? {
            Self::Bound {
                identity: BenchIdentity::read(from)?,
                seats: from.list(SeatManifest::read)?,
            }
        } else {
            Self::Unbound
        })
    }
}

impl SeatManifest {
    /// What the seat's `law` digest hashes: the encoded law. The digest is the
    /// first 16 bytes of the SHA-256.
    #[must_use]
    pub fn law_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.law.put(&mut out);
        out
    }

    /// What the seat's `media` digest hashes with SHA-256: per console the
    /// encoded media, the encoded firmware, and the encoded role and the
    /// digest of each durable image.
    #[must_use]
    pub fn media_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for console in &self.consoles {
            put_media(&mut out, &console.media);
            put_media(&mut out, &console.firmware);
            for image in &console.durable {
                put_text(&mut out, &image.role);
                out.extend(image.sha256);
            }
        }
        out
    }

    /// What the seat's `options` digest hashes with SHA-256: the encoded list
    /// of the entries that bind ([`entry_binds`]), then per console the encoded
    /// boot record and ports. The start of a clock is left out ([`is_start_key`],
    /// ADR-0069 M2), so a bench file loads on another day.
    #[must_use]
    pub fn options_bytes(&self) -> Vec<u8> {
        let binding: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry_binds(entry) && !is_start_key(&entry.id))
            .cloned()
            .collect();
        let mut out = Vec::new();
        encode_entries(&binding, &mut out);
        for console in &self.consoles {
            let boot = console.boot.iter().filter(|(key, _)| !is_start_key(key));
            console.put_boot_and_ports(&boot.collect::<Vec<_>>(), &mut out);
        }
        out
    }

    fn put(&self, out: &mut Vec<u8>) {
        put_text(out, &self.system);
        self.law.put(out);
        encode_entries(&self.entries, out);
        put_len(out, self.consoles.len());
        for console in &self.consoles {
            put_text(out, &console.name);
            put_media(out, &console.media);
            put_media(out, &console.firmware);
            put_len(out, console.durable.len());
            for image in &console.durable {
                put_text(out, &image.role);
                out.extend(image.sha256);
                put_bytes(out, &image.bytes);
            }
            console.put_boot_and_ports(&console.boot.iter().collect::<Vec<_>>(), out);
        }
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        Ok(Self {
            system: from.text()?,
            law: ReplayLaw {
                core: from.text()?,
                profile: from.text()?,
                epoch: from.u32()?,
                schema: from.u64()?,
                field_cut: from.u8()?,
            },
            entries: read_entries(from)?,
            consoles: from.list(Console::read)?,
        })
    }
}

impl ReplayLaw {
    fn put(&self, out: &mut Vec<u8>) {
        put_text(out, &self.core);
        put_text(out, &self.profile);
        out.extend(self.epoch.to_be_bytes());
        out.extend(self.schema.to_be_bytes());
        out.push(self.field_cut);
    }
}

impl Console {
    fn put_boot_and_ports(&self, boot: &[&(String, Vec<u8>)], out: &mut Vec<u8>) {
        put_len(out, boot.len());
        for (key, value) in boot {
            put_text(out, key);
            put_bytes(out, value);
        }
        put_len(out, self.ports.len());
        out.extend(self.ports.iter().flat_map(|port| port.to_be_bytes()));
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        Ok(Self {
            name: from.text()?,
            media: from.list(read_medium)?,
            firmware: from.list(read_medium)?,
            durable: from.list(|from| {
                Ok(DurableImage {
                    role: from.text()?,
                    sha256: from.array()?,
                    bytes: from.bytes()?.to_vec(),
                })
            })?,
            boot: from.list(|from| Ok((from.text()?, from.bytes()?.to_vec())))?,
            ports: from.list(Reader::u32)?,
        })
    }
}

fn put_media(out: &mut Vec<u8>, media: &[Medium]) {
    put_len(out, media.len());
    for medium in media {
        put_text(out, &medium.role);
        out.push(medium.scheme as u8);
        out.extend(medium.digest);
        out.extend(medium.size.to_be_bytes());
    }
}

fn read_medium(from: &mut Reader<'_>) -> Result<Medium, FileError> {
    Ok(Medium {
        role: from.text()?,
        scheme: match from.u8()? {
            1 => DigestScheme::Sha256,
            2 => DigestScheme::Fingerprint,
            _ => return Err(FileError::Malformed),
        },
        digest: from.array()?,
        size: from.u64()?,
    })
}

/// Equal sets have equal bytes, so a list out of order is not one of ours.
fn read_entries(from: &mut Reader<'_>) -> Result<Vec<Entry>, FileError> {
    let entries = decode_entries(&mut from.0).map_err(|error| match error {
        WireError::Truncated => FileError::Truncated,
        WireError::UnknownTag(tag) => FileError::UnknownEntry(tag),
        WireError::Malformed => FileError::Malformed,
    })?;
    // Both enums are declared in the order of their bytes.
    let key = |entry: &Entry| (entry.class as u8, entry.kind as u8);
    if entries.is_sorted_by(|a, b| (key(a), &a.id) <= (key(b), &b.id)) {
        Ok(entries)
    } else {
        Err(FileError::Malformed)
    }
}
