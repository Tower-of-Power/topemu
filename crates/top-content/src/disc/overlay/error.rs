// SPDX-License-Identifier: MPL-2.0
//! Why an overlay is refused, as data. The `Display` text is the English
//! message of the command line; the desktop localises the same values.

use std::fmt;

use super::{DiscError, PAYLOAD, SECTOR};
use crate::pack::PackError;

/// One refused overlay. The disc it was meant for is not started either.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayError {
    /// The pack's `name`.
    pub pack: String,
    /// The line of `pack.toml` that caused it, counted from 1.
    pub line: Option<u32>,
    pub problem: OverlayProblem,
}

/// Sectors are counted from the start of the program area, as in a manifest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OverlayProblem {
    /// A file of the pack cannot be read.
    Pack(Box<PackError>),
    /// The disc beneath cannot be read, or the work was cancelled.
    Disc(DiscError),
    /// A graphics pack.
    NotAnOverlay,
    /// An overlay of a ROM.
    RomOverlay,
    /// The disc beneath is not one the overlay lists.
    OtherDisc {
        found: [u8; 32],
        listed: Vec<[u8; 32]>,
    },
    /// A file without a single byte.
    EmptyFile { path: String },
    /// A file that ends inside a sector.
    PartialSector {
        path: String,
        length: u64,
        /// Bytes a sector takes in this mode.
        size: u64,
    },
    /// `end` is the first sector the disc does not have.
    PastEnd { sector: u64, end: u32 },
    /// A sector between two sessions, which belongs to no track.
    BetweenSessions { sector: u32 },
    /// `mode = "mode1"` on an audio sector.
    AudioSector { sector: u32 },
    /// `mode = "mode1"` on a Mode 2 sector.
    Mode2Sector { sector: u32 },
    /// Two tables of one pack replace the same sector.
    Overlap { sector: u32 },
    /// The overlays of one disc replace more than this version holds.
    TooLarge { limit: u64 },
    /// The first track is not a Mode 1 data track (`files` form, as all of the
    /// following).
    NotMode1Track,
    /// No ISO 9660 volume in the first track.
    NoVolume,
    /// A volume whose tables contradict themselves.
    BadVolume,
    /// `folder` is the last folder of the path that exists, empty for the
    /// root, and `holds` the names in it.
    NoSuchFile {
        path: String,
        folder: String,
        holds: Vec<String>,
    },
    /// The path names a folder.
    IsFolder { path: String },
    /// Several files have this name, for instance versions of one file.
    SameName { path: String },
    /// A record of several extents, interleaved, associated or with an
    /// extended attribute record.
    NotPlainFile { path: String },
    /// The file's extent does not lie in the first track.
    OutsideTrack { path: String },
    /// Part of the extent belongs to `other` too, or to the volume's own
    /// tables.
    SharedExtent { path: String, other: Option<String> },
    /// An earlier table of this pack replaces the same file, perhaps under
    /// another name.
    ReplacedTwice { path: String },
    /// `sector` would be rewritten and is not a clean Mode 1 sector (U-3802).
    MarkedSector { path: String, sector: u32 },
    NoRoom {
        path: String,
        /// Blocks needed beyond those of the original.
        more: u64,
        /// The longest run of free blocks. Absent if the file may not move.
        longest: Option<u32>,
        /// Bytes to remove so that the file fits.
        excess: u64,
    },
    /// The file must move and the volume has a second directory tree.
    SecondTree { path: String },
    /// The pack changed while it was being read.
    Changed,
    /// The result is not the one `result` names.
    Result { found: [u8; 32], expected: [u8; 32] },
}

impl std::error::Error for OverlayError {}

impl fmt::Display for OverlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let OverlayProblem::Pack(error) = &self.problem {
            return error.fmt(f);
        }
        f.write_str(&self.pack)?;
        if let Some(line) = self.line {
            write!(f, ", `pack.toml` line {line}")?;
        }
        write!(f, ": {}", self.problem)
    }
}

impl fmt::Display for OverlayProblem {
    #[allow(clippy::too_many_lines)] // One message for each problem.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pack(error) => error.fmt(f),
            Self::Disc(error) => error.fmt(f),
            Self::NotAnOverlay => f.write_str(
                "This is a graphics pack. It changes no disc and is not started with one.",
            ),
            Self::RomOverlay => f.write_str("This overlay is for a cartridge, not for a disc."),
            Self::OtherDisc { found, listed } => {
                write!(
                    f,
                    "This overlay is for another disc. Yours is `{}`. It lists: ",
                    Hex(found)
                )?;
                for (index, disc) in listed.iter().enumerate() {
                    let separator = if index == 0 { "" } else { ", " };
                    write!(f, "{separator}`{}`", Hex(disc))?;
                }
                f.write_str(".")
            }
            Self::EmptyFile { path } => write!(f, "`{path}` is empty."),
            Self::PartialSector { path, length, size } => {
                let whole = length / size;
                let plural = if whole == 1 { "" } else { "s" };
                write!(
                    f,
                    "`{path}` is {length} bytes: {} more than {whole} sector{plural} of {size}.",
                    length % size
                )
            }
            Self::PastEnd { sector, end } => write!(
                f,
                "Sector {sector} is past the end of this disc ({end}). An overlay cannot make a \
                 disc longer."
            ),
            Self::BetweenSessions { sector } => write!(
                f,
                "Sector {sector} is between two sessions of this disc and belongs to no track."
            ),
            Self::AudioSector { sector } => write!(
                f,
                "Sector {sector} is audio, and an overlay cannot turn it into data. Use `mode = \
                 \"raw\"` with {SECTOR} bytes of samples."
            ),
            Self::Mode2Sector { sector } => write!(
                f,
                "Sector {sector} is a Mode 2 sector, which `mode1` cannot build. Use `mode = \
                 \"raw\"` with all {SECTOR} bytes instead of {PAYLOAD}."
            ),
            Self::Overlap { sector } => {
                write!(f, "Sector {sector} is replaced twice in this pack.")
            }
            Self::TooLarge { limit } => write!(
                f,
                "The overlays of this disc replace more than {} MiB, the most this version holds.",
                limit >> 20
            ),
            Self::NotMode1Track => f.write_str(
                "This disc does not keep its files in a Mode 1 first track. Use the `sectors` \
                 form.",
            ),
            Self::NoVolume => f.write_str(
                "This disc has no ISO 9660 file system in its first track. Use the `sectors` form.",
            ),
            Self::BadVolume => f.write_str(
                "The file tables of this disc contradict themselves. Use the `sectors` form.",
            ),
            Self::NoSuchFile {
                path,
                folder,
                holds,
            } => no_such_file(f, path, folder, holds),
            Self::IsFolder { path } => write!(f, "`{path}` is a folder, not a file."),
            Self::SameName { path } => write!(
                f,
                "This disc has several files named `{path}`. Add the version, as in `{path};1`."
            ),
            Self::NotPlainFile { path } => write!(
                f,
                "`{path}` is stored in several pieces or with extra attributes. This version \
                 cannot replace it; use the `sectors` form."
            ),
            Self::OutsideTrack { path } => write!(
                f,
                "`{path}` is not stored in the first track of this disc. Use the `sectors` form."
            ),
            Self::SharedExtent { path, other } => {
                write!(f, "`{path}` shares part of its space with ")?;
                match other {
                    Some(other) => write!(f, "`{other}`")?,
                    None => f.write_str("the disc's file tables")?,
                }
                f.write_str(". This version cannot replace it; use the `sectors` form.")
            }
            Self::ReplacedTwice { path } => write!(
                f,
                "`{path}` is replaced twice in this pack, perhaps under another name of the same \
                 file."
            ),
            Self::MarkedSector { path, sector } => write!(
                f,
                "`{path}` cannot be replaced: sector {sector} would be rewritten, and its error \
                 codes or address are not those of a clean Mode 1 sector, perhaps on purpose. Use \
                 the `sectors` form with `mode = \"raw\"`."
            ),
            Self::NoRoom {
                path,
                more,
                longest,
                excess,
            } => {
                let plural = if *more == 1 { "" } else { "s" };
                write!(
                    f,
                    "`{path}` needs {more} more block{plural} than the original"
                )?;
                match longest {
                    Some(longest) => write!(
                        f,
                        ", and the longest run of free blocks on the disc is {longest}"
                    )?,
                    None => f.write_str(", and `place = \"in-place\"` keeps it where it is")?,
                }
                write!(f, ". Shorten the file by {excess} bytes.")
            }
            Self::SecondTree { path } => write!(
                f,
                "`{path}` no longer fits, and this disc has a second file table that would still \
                 point at the old place. Make the file no longer than the original."
            ),
            Self::Changed => f.write_str("The pack's files changed while they were being read."),
            Self::Result { found, expected } => write!(
                f,
                "The result is not the one this overlay expects. The disc or the pack's files \
                 have changed. Expected `{}`, found `{}`.",
                Hex(expected),
                Hex(found)
            ),
        }
    }
}

fn no_such_file(
    f: &mut fmt::Formatter<'_>,
    path: &str,
    folder: &str,
    holds: &[String],
) -> fmt::Result {
    /// Enough to find a typing error; a folder can hold thousands.
    const NAMES: usize = 40;

    write!(f, "`{path}` is not on this disc. ")?;
    if folder.is_empty() {
        f.write_str("The root folder holds: ")?;
    } else {
        write!(f, "The folder `{folder}` holds: ")?;
    }
    for (index, name) in holds.iter().take(NAMES).enumerate() {
        let separator = if index == 0 { "" } else { ", " };
        write!(f, "{separator}`{name}`")?;
    }
    match holds.len() {
        0 => f.write_str("nothing."),
        count if count > NAMES => write!(f, " and {} more.", count - NAMES),
        _ => f.write_str("."),
    }
}

struct Hex<'a>(&'a [u8; 32]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}
