// SPDX-License-Identifier: MPL-2.0
//! Neo Geo prepared-image packing format, version 1 (the container is the project's own).
//!
//! # Used in
//!
//! Fixtures and oracle runs for the Neo Geo cartridge family (M-NG). The
//! synthetic cartridge in `testroms/neogeo` is packed with this format.
//! I-NG-ORACLE0 stores oracle region dumps in it and I-NG-PREP1 loads it.
//!
//! # Overview
//!
//! A prepared image holds the *normalized* regions of one cartridge: the
//! bytes the core consumes after every static load transform has run, not the
//! raw set members. The container is this project's own. It is not `.neo` and it
//! imports no other format. It stores:
//!
//! - the six regions P, S, M1, V-A, V-B and C, each optional;
//! - the cartridge RAM size in bytes (`0` for no cartridge RAM);
//! - a recipe id naming the transformation recipe that produced the bytes;
//! - one SHA-256 per region and one over the manifest.
//!
//! The container is region-agnostic: it never interprets bytes. Which byte
//! order, plane interleave or padding a normalized region has belongs to the
//! cartridge spec (S-NG-CART) and to the prepare step (I-NG-PREP1). A fixture
//! therefore carries any bytes, and the recipe id says how to read them. The
//! compatibility identity of a cartridge is the manifest digest, that is the
//! recipe id plus the region hashes. Raw member hashes are provenance and
//! live elsewhere.
//!
//! # Layout
//!
//! All integers are little-endian. There is no padding or alignment.
//!
//! ```text
//! offset  size  field
//!  0       8    magic "TOPNGPI\0"
//!  8       2    format version (1)
//! 10       2    flags, must be 0
//! 12       4    cartridge RAM size in bytes
//! 16       2    recipe id length n, 1..=64
//! 18       2    region count r, 0..=6
//! 20       n    recipe id, bytes in [a-z0-9._-]
//! 20+n     40*r region table, ascending tag order, no duplicates:
//!                1 tag (1 P, 2 S, 3 M1, 4 V-A, 5 V-B, 6 C)
//!                3 reserved, must be 0
//!                4 byte length
//!               32 SHA-256 of the region bytes
//! ...      32    manifest digest: SHA-256 of every byte above
//! ...            region payloads, in table order, back to back
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A region absent from the table differs from a present region of length
//!    zero. Both round-trip. Whether an absent V-B means "shared with V-A" is
//!    a board matter for S-NG-CART, not for the container.
//! 2. Encoding is canonical: the same image always yields the same bytes
//!    whatever order regions were set in, so the encoded file hash is stable.
//! 3. Decoding is strict. It rejects a bad magic, a version it does not know,
//!    non-zero flags or reserved bytes, a recipe outside the grammar, a
//!    table that is out of order or repeats a tag, a manifest digest that
//!    does not match, a region whose bytes do not match their hash, and any
//!    truncated or trailing bytes. It checks the declared payload length
//!    against the input before allocating, so a small file cannot request a
//!    large buffer.
//! 4. The version is append-only. A change to the layout or the meaning of a
//!    field takes a new version number, and version 1 decoding never changes.
//!
//! # Known unknowns
//!
//! None for the container. Region semantics are open in U-2415..U-2429 (CART).
//!
//! # References
//!
//! Designed for this project from the issue text of I-NG-TOOL0 (#827) and the
//! plan section "Fases → 0" (D5, D6). No other format or emulator source was
//! consulted. Confidence: this is a project design, not a hardware fact.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

/// Magic bytes at offset 0 of every prepared image.
pub const MAGIC: [u8; 8] = *b"TOPNGPI\0";
/// The only format version this module reads and writes.
pub const FORMAT_VERSION: u16 = 1;
/// Longest recipe id, in bytes.
pub const RECIPE_MAX: usize = 64;

const HEADER_BYTES: usize = 20;
const ENTRY_BYTES: usize = 40;
const DIGEST_BYTES: usize = 32;

/// A cartridge region, in canonical table order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Region {
    /// 68000 program ROM.
    P = 1,
    /// Fix-layer ROM.
    S = 2,
    /// Z80 program ROM.
    M1 = 3,
    /// ADPCM-A sample ROM.
    VA = 4,
    /// ADPCM-B sample ROM.
    VB = 5,
    /// Sprite ROM.
    C = 6,
}

impl Region {
    /// All regions in table order.
    pub const ALL: [Region; 6] = [
        Region::P,
        Region::S,
        Region::M1,
        Region::VA,
        Region::VB,
        Region::C,
    ];

    /// Short name used in manifests and messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Region::P => "P",
            Region::S => "S",
            Region::M1 => "M1",
            Region::VA => "VA",
            Region::VB => "VB",
            Region::C => "C",
        }
    }

    fn from_tag(tag: u8) -> Option<Region> {
        Region::ALL.into_iter().find(|r| *r as u8 == tag)
    }
}

/// Why an image could not be built, encoded or decoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreparedError {
    /// The recipe id is empty, too long or outside `[a-z0-9._-]`.
    InvalidRecipe,
    /// A region is larger than the 32-bit length field can express.
    RegionTooLarge(Region),
    /// The input does not start with the magic bytes.
    BadMagic,
    /// The version field is not [`FORMAT_VERSION`].
    UnsupportedVersion(u16),
    /// A flags or reserved field is not zero.
    ReservedNotZero,
    /// The input ends before the structure it declares.
    Truncated,
    /// Bytes remain after the last payload.
    TrailingBytes,
    /// A table tag names no region.
    UnknownRegion(u8),
    /// The table is not in ascending tag order or repeats a tag.
    RegionOrder,
    /// The manifest digest does not match the header and table bytes.
    ManifestMismatch,
    /// A region's bytes do not match the hash in the table.
    RegionHashMismatch(Region),
}

impl fmt::Display for PreparedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRecipe => f.write_str("recipe id must be 1..=64 bytes of [a-z0-9._-]"),
            Self::RegionTooLarge(r) => write!(f, "region {} exceeds 4 GiB", r.name()),
            Self::BadMagic => f.write_str("not a prepared Neo Geo image"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported prepared-image version {v}"),
            Self::ReservedNotZero => f.write_str("flags or reserved bytes are not zero"),
            Self::Truncated => f.write_str("prepared image is truncated"),
            Self::TrailingBytes => f.write_str("bytes follow the last region"),
            Self::UnknownRegion(t) => write!(f, "unknown region tag {t}"),
            Self::RegionOrder => f.write_str("region table is out of order or repeats a region"),
            Self::ManifestMismatch => f.write_str("manifest digest does not match"),
            Self::RegionHashMismatch(r) => write!(f, "region {} does not match its hash", r.name()),
        }
    }
}

impl std::error::Error for PreparedError {}

/// One manifest row: a region's length and SHA-256.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManifestEntry {
    /// The region.
    pub region: Region,
    /// Length in bytes.
    pub len: u32,
    /// SHA-256 of the region bytes.
    pub sha256: [u8; 32],
}

/// The identity of a prepared image: everything but the payload bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    /// Recipe id.
    pub recipe: String,
    /// Cartridge RAM size in bytes.
    pub cart_ram_bytes: u32,
    /// Present regions in table order.
    pub regions: Vec<ManifestEntry>,
}

impl Manifest {
    /// SHA-256 of the encoded header and table. This is the compatibility
    /// identity of the image.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(self.head_bytes()).into()
    }

    /// Canonical text rendering, one line per fact, for review and golden
    /// files. Hashes are lower-case hex.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "topemu-neogeo-prepared {FORMAT_VERSION}\nrecipe {}\ncart-ram {}\n",
            self.recipe, self.cart_ram_bytes
        );
        for e in &self.regions {
            let _ = writeln!(out, "{} {} {}", e.region.name(), e.len, hex(&e.sha256));
        }
        let _ = writeln!(out, "manifest {}", hex(&self.digest()));
        out
    }

    /// The header, recipe and table exactly as stored.
    fn head_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES + self.recipe.len() + ENTRY_BYTES * 6);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&self.cart_ram_bytes.to_le_bytes());
        out.extend_from_slice(&u16::try_from(self.recipe.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(&u16::try_from(self.regions.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(self.recipe.as_bytes());
        for e in &self.regions {
            out.push(e.region as u8);
            out.extend_from_slice(&[0; 3]);
            out.extend_from_slice(&e.len.to_le_bytes());
            out.extend_from_slice(&e.sha256);
        }
        out
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn valid_recipe(recipe: &str) -> bool {
    !recipe.is_empty()
        && recipe.len() <= RECIPE_MAX
        && recipe.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

/// The normalized regions of one cartridge plus the recipe that made them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedImage {
    recipe: String,
    cart_ram_bytes: u32,
    regions: BTreeMap<Region, Vec<u8>>,
}

impl PreparedImage {
    /// An image with no regions.
    ///
    /// # Errors
    /// [`PreparedError::InvalidRecipe`] when `recipe` is outside the grammar.
    pub fn new(recipe: &str, cart_ram_bytes: u32) -> Result<Self, PreparedError> {
        if !valid_recipe(recipe) {
            return Err(PreparedError::InvalidRecipe);
        }
        Ok(Self {
            recipe: recipe.to_owned(),
            cart_ram_bytes,
            regions: BTreeMap::new(),
        })
    }

    /// Set or replace a region.
    ///
    /// # Errors
    /// [`PreparedError::RegionTooLarge`] when the bytes exceed `u32::MAX`.
    pub fn set_region(&mut self, region: Region, bytes: Vec<u8>) -> Result<(), PreparedError> {
        if u32::try_from(bytes.len()).is_err() {
            return Err(PreparedError::RegionTooLarge(region));
        }
        self.regions.insert(region, bytes);
        Ok(())
    }

    /// The recipe id.
    #[must_use]
    pub fn recipe(&self) -> &str {
        &self.recipe
    }

    /// Cartridge RAM size in bytes.
    #[must_use]
    pub fn cart_ram_bytes(&self) -> u32 {
        self.cart_ram_bytes
    }

    /// A region's bytes, or `None` when the region is absent.
    #[must_use]
    pub fn region(&self, region: Region) -> Option<&[u8]> {
        self.regions.get(&region).map(Vec::as_slice)
    }

    /// The manifest of the current contents.
    #[must_use]
    pub fn manifest(&self) -> Manifest {
        Manifest {
            recipe: self.recipe.clone(),
            cart_ram_bytes: self.cart_ram_bytes,
            regions: self
                .regions
                .iter()
                .map(|(region, bytes)| ManifestEntry {
                    region: *region,
                    // `set_region` bounds every length.
                    len: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                    sha256: Sha256::digest(bytes).into(),
                })
                .collect(),
        }
    }

    /// The canonical encoding.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let manifest = self.manifest();
        let mut out = manifest.head_bytes();
        let digest: [u8; 32] = Sha256::digest(&out).into();
        out.extend_from_slice(&digest);
        for bytes in self.regions.values() {
            out.extend_from_slice(bytes);
        }
        out
    }

    /// Decode and verify an encoded image.
    ///
    /// # Errors
    /// Any [`PreparedError`] listed in the module header's decoding rules.
    pub fn decode(input: &[u8]) -> Result<Self, PreparedError> {
        let mut cur = Cursor { rest: input };
        if cur.take(8)? != MAGIC {
            return Err(PreparedError::BadMagic);
        }
        let version = cur.u16()?;
        if version != FORMAT_VERSION {
            return Err(PreparedError::UnsupportedVersion(version));
        }
        if cur.u16()? != 0 {
            return Err(PreparedError::ReservedNotZero);
        }
        let cart_ram_bytes = cur.u32()?;
        let recipe_len = usize::from(cur.u16()?);
        let count = usize::from(cur.u16()?);
        if count > Region::ALL.len() {
            return Err(PreparedError::RegionOrder);
        }
        let recipe = std::str::from_utf8(cur.take(recipe_len)?)
            .map_err(|_| PreparedError::InvalidRecipe)?
            .to_owned();
        if !valid_recipe(&recipe) {
            return Err(PreparedError::InvalidRecipe);
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let tag = cur.u8()?;
            if cur.take(3)? != [0; 3] {
                return Err(PreparedError::ReservedNotZero);
            }
            let len = cur.u32()?;
            let mut sha256 = [0u8; 32];
            sha256.copy_from_slice(cur.take(32)?);
            let region = Region::from_tag(tag).ok_or(PreparedError::UnknownRegion(tag))?;
            if entries
                .last()
                .is_some_and(|p: &ManifestEntry| p.region >= region)
            {
                return Err(PreparedError::RegionOrder);
            }
            entries.push(ManifestEntry {
                region,
                len,
                sha256,
            });
        }
        let manifest = Manifest {
            recipe: recipe.clone(),
            cart_ram_bytes,
            regions: entries,
        };
        let head_len = input.len() - cur.rest.len();
        if cur.take(DIGEST_BYTES)? != Sha256::digest(&input[..head_len]).as_slice() {
            return Err(PreparedError::ManifestMismatch);
        }
        // Bound the payload by the input before touching any buffer.
        let mut total = 0usize;
        for e in &manifest.regions {
            total = total
                .checked_add(e.len as usize)
                .ok_or(PreparedError::Truncated)?;
        }
        match cur.rest.len().cmp(&total) {
            std::cmp::Ordering::Less => return Err(PreparedError::Truncated),
            std::cmp::Ordering::Greater => return Err(PreparedError::TrailingBytes),
            std::cmp::Ordering::Equal => {}
        }
        let mut image = Self {
            recipe,
            cart_ram_bytes,
            regions: BTreeMap::new(),
        };
        for e in &manifest.regions {
            let bytes = cur.take(e.len as usize)?;
            if Sha256::digest(bytes).as_slice() != e.sha256 {
                return Err(PreparedError::RegionHashMismatch(e.region));
            }
            image.regions.insert(e.region, bytes.to_vec());
        }
        Ok(image)
    }
}

struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], PreparedError> {
        if self.rest.len() < n {
            return Err(PreparedError::Truncated);
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, PreparedError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, PreparedError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, PreparedError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}
