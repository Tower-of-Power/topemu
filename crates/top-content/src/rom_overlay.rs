// SPDX-License-Identifier: MPL-2.0
//! ROM overlays — a pack of form `bytes` or `patch` as one link of the patch
//! chain.
//!
//! # Used in
//!
//! Host-side content loading in `top-content`. This is not hardware
//! behaviour: the format is this project's own, specified by ADR-0043 §4.4.
//! No pack or patch loader of another program was consulted.
//!
//! # Overview
//!
//! [`apply`] takes the image beneath the overlay and returns the image above
//! it. A chain is a loop over its links in entry order, and a patch of the
//! hacks library may stand between two of them. The first image is the one
//! [`patch::base_image`] gives.
//!
//! # Behaviour and quirks
//!
//! 1. **Base** (§2.3). The SHA-1 of the image directly beneath has to be one
//!    of the pack's `rom-sha1`. There is no way around a refusal.
//! 2. **`bytes`** (§4.4, frozen). `at` counts from the start of that image,
//!    in the byte order that is hashed. Ranges apply in manifest order, so a
//!    later one wins. A range that ends past the end of the image as the
//!    ranges before it left it needs `grow = true`, which fills any gap with
//!    zeros.
//! 3. **`patch`** (§4.4). An IPS, BPS or UPS file, applied as [`patch`] does.
//!    Format 1 names these three, so a VCDIFF file is refused.
//! 4. **Checksum** (§4.4, frozen). `md-checksum = "fix"` writes the sum of
//!    the big-endian words from offset 0x200 at 0x18E, after every range. The
//!    bytes are part of the result. It needs a Mega Drive cartridge stored in
//!    bus order, of an even length that holds the 512-byte header.
//! 5. **Result** (§4.2). A `result` of the manifest is compared with the
//!    SHA-1 of the finished image.
//! 6. **Limit**. No image is larger than [`patch::MAX_OUTPUT_BYTES`].
//!
//! # Known unknowns
//!
//! - None recorded.
//!
//! # References
//!
//! 1. ADR-0043, "Graphics packs, content overlays and FMV replacement",
//!    §2.3, §4.2, §4.4 and §4.6.
//! 2. `testroms/fix_checksum.py`, the calculation of the checksum.

use std::fmt;

use sha1::{Digest, Sha1};
use top_cart::{Format, Image};

use crate::{
    Family,
    pack::{Asset, Body, ByteRange, GameIdentity, Overlay, Pack, PackError},
    patch::{self, PatchError, PatchFormat},
};

/// Where the Mega Drive header keeps its checksum.
const MD_CHECKSUM: usize = 0x18e;
const MD_HEADER: usize = 0x200;
const TOO_LARGE: OverlayProblem = OverlayProblem::Size(PatchError::OutputTooLarge);

/// Why an overlay did not apply.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayError {
    /// The pack's `name`.
    pub pack: String,
    pub problem: OverlayProblem,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OverlayProblem {
    /// A file of the pack cannot be read.
    Pack(PackError),
    /// A graphics pack.
    NotAnOverlay,
    /// An overlay of files or sectors.
    NeedsDisc,
    /// The ROM is not one the overlay lists.
    OtherRom {
        found: [u8; 20],
        listed: Vec<ListedRom>,
    },
    /// A range ends past the end of the image, without `grow`.
    PastEnd {
        path: String,
        line: u32,
        end: u64,
        length: usize,
    },
    /// The result would pass the limit, or there is no memory for it.
    Size(PatchError),
    Patch {
        path: String,
        error: PatchError,
    },
    /// `md-checksum` on a ROM that starts as another system's.
    NotMegaDrive(Family),
    /// `md-checksum` on an image that is swapped, interleaved or behind a
    /// copier header, so its header is not where the cartridge has it.
    NotBusOrder,
    /// `md-checksum` on an image of an odd length or without room for the
    /// header.
    NoChecksum {
        length: usize,
    },
    /// The result is not the one the manifest requires.
    OtherResult {
        found: [u8; 20],
        expected: [u8; 20],
    },
}

/// One `rom-sha1` of a pack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedRom {
    pub title: Option<String>,
    pub sha1: [u8; 20],
}

/// Apply one overlay to the image beneath it. `family` is the system the
/// chain's base starts as.
///
/// # Errors
/// Refuses another base, a result other than the required one, and whatever
/// cannot be applied. No partly changed image is returned.
#[allow(clippy::result_large_err)]
pub fn apply(pack: &mut Pack, beneath: &[u8], family: Family) -> Result<Vec<u8>, OverlayError> {
    link(pack, beneath, family).map_err(|problem| OverlayError {
        pack: pack.manifest().name.clone(),
        problem,
    })
}

fn link(pack: &mut Pack, beneath: &[u8], family: Family) -> Result<Vec<u8>, OverlayProblem> {
    let Body::Overlay(overlay) = pack.manifest().body.clone() else {
        return Err(OverlayProblem::NotAnOverlay);
    };
    let (image, required) = match overlay {
        Overlay::Files { .. } | Overlay::Sectors { .. } => return Err(OverlayProblem::NeedsDisc),
        Overlay::Bytes {
            ranges,
            grow,
            fix_md_checksum,
            result,
        } => {
            check_base(pack, beneath)?;
            if fix_md_checksum && family != Family::MegaDrive {
                return Err(OverlayProblem::NotMegaDrive(family));
            }
            let mut image = write_ranges(pack, beneath, &ranges, grow)?;
            if fix_md_checksum {
                image = fix_checksum(image)?;
            }
            (image, result)
        }
        Overlay::Patch { patch, result } => {
            check_base(pack, beneath)?;
            (apply_patch(pack, beneath, &patch)?, result)
        }
    };
    if let Some(expected) = required {
        let found = sha1(&image);
        if found != expected {
            return Err(OverlayProblem::OtherResult { found, expected });
        }
    }
    Ok(image)
}

fn sha1(bytes: &[u8]) -> [u8; 20] {
    Sha1::digest(bytes).into()
}

fn check_base(pack: &Pack, beneath: &[u8]) -> Result<(), OverlayProblem> {
    let listed: Vec<_> = pack
        .manifest()
        .games
        .iter()
        .filter_map(|game| match game.identity {
            GameIdentity::RomSha1(sha1) => Some(ListedRom {
                title: game.title.clone(),
                sha1,
            }),
            GameIdentity::Disc(_) => None,
        })
        .collect();
    let found = sha1(beneath);
    if listed.iter().any(|rom| rom.sha1 == found) {
        Ok(())
    } else {
        Err(OverlayProblem::OtherRom { found, listed })
    }
}

fn read(pack: &mut Pack, asset: &Asset) -> Result<Vec<u8>, OverlayProblem> {
    pack.read(asset, patch::MAX_OUTPUT_BYTES as u64)
        .map_err(OverlayProblem::Pack)
}

fn apply_patch(pack: &mut Pack, beneath: &[u8], asset: &Asset) -> Result<Vec<u8>, OverlayProblem> {
    let bytes = read(pack, asset)?;
    // Format 1 of the envelope names three patch formats (ADR-0043 §4.4).
    patch::detect(&bytes)
        .filter(|format| *format != PatchFormat::Vcdiff)
        .ok_or(PatchError::UnknownFormat)
        .and_then(|format| patch::apply(format, beneath, &bytes))
        .map_err(|error| OverlayProblem::Patch {
            path: asset.path.clone(),
            error,
        })
}

fn write_ranges(
    pack: &mut Pack,
    beneath: &[u8],
    ranges: &[ByteRange],
    may_grow: bool,
) -> Result<Vec<u8>, OverlayProblem> {
    let mut image = Vec::new();
    extend(&mut image, beneath.len())?;
    image.copy_from_slice(beneath);
    for range in ranges {
        let bytes = read(pack, &range.file)?;
        let end = range.at.checked_add(bytes.len() as u64).ok_or(TOO_LARGE)?;
        if end > image.len() as u64 && !may_grow {
            return Err(OverlayProblem::PastEnd {
                path: range.file.path.clone(),
                line: range.line,
                end,
                length: image.len(),
            });
        }
        let end = usize::try_from(end).map_err(|_| TOO_LARGE)?;
        extend(&mut image, end)?;
        image[end - bytes.len()..end].copy_from_slice(&bytes);
    }
    Ok(image)
}

fn extend(image: &mut Vec<u8>, length: usize) -> Result<(), OverlayProblem> {
    patch::grow(image, length).map_err(OverlayProblem::Size)
}

fn fix_checksum(bytes: Vec<u8>) -> Result<Vec<u8>, OverlayProblem> {
    let length = bytes.len();
    if length < MD_HEADER || !length.is_multiple_of(2) {
        return Err(OverlayProblem::NoChecksum { length });
    }
    // An image that Automatic decodes first is not in bus order, and neither
    // is one whose container it refuses.
    let decoded = Image::load(&bytes, Format::Auto).map(|image| image.format());
    if decoded != Ok(Format::Raw) {
        return Err(OverlayProblem::NotBusOrder);
    }
    let image = Image::from_raw(bytes.into_boxed_slice());
    let checksum = image.checksum();
    let mut bytes = image.into_bytes();
    bytes[MD_CHECKSUM..MD_CHECKSUM + 2].copy_from_slice(&checksum.to_be_bytes());
    Ok(bytes)
}

struct Hex<'a>(&'a [u8; 20]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Display for ListedRom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`", Hex(&self.sha1))?;
        match &self.title {
            Some(title) => write!(f, " ({title})"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // This one names its pack itself.
        if let OverlayProblem::Pack(error) = &self.problem {
            return error.fmt(f);
        }
        write!(f, "{}: {}", self.pack, self.problem)
    }
}

impl fmt::Display for OverlayProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pack(error) => error.fmt(f),
            Self::NotAnOverlay => {
                f.write_str("this is a graphics pack. It does not change the ROM.")
            }
            Self::NeedsDisc => f.write_str("this overlay is for a disc, not for a ROM."),
            Self::OtherRom { found, listed } => {
                write!(
                    f,
                    "this overlay is for another ROM. Yours is `{}`. It lists: ",
                    Hex(found)
                )?;
                for (index, rom) in listed.iter().enumerate() {
                    write!(f, "{}{rom}", if index == 0 { "" } else { ", " })?;
                }
                f.write_str(".")
            }
            Self::PastEnd {
                path,
                line,
                end,
                length,
            } => write!(
                f,
                "`{path}` (line {line}) ends at {end:#x}, past the end of the ROM ({length:#x}). \
                 Set `grow = true` in `[overlay]` to make the ROM longer."
            ),
            Self::Size(error) => error.fmt(f),
            Self::Patch { path, error } => write!(f, "`{path}` cannot be applied. {error}"),
            Self::NotMegaDrive(family) => write!(
                f,
                "`md-checksum` is for Mega Drive cartridges. This ROM starts as {}.",
                family.label()
            ),
            Self::NotBusOrder => f.write_str(
                "`md-checksum` needs a plain ROM image. This one is interleaved, byte-swapped or \
                 has a copier header.",
            ),
            Self::NoChecksum { length } => write!(
                f,
                "`md-checksum` needs an even length of at least {MD_HEADER} bytes. The result has \
                 {length}."
            ),
            Self::OtherResult { found, expected } => write!(
                f,
                "the result is not the one this overlay expects. The ROM or the pack's files have \
                 changed. Expected `{}`, got `{}`.",
                Hex(expected),
                Hex(found)
            ),
        }
    }
}

impl std::error::Error for OverlayError {}

#[cfg(test)]
mod tests;
