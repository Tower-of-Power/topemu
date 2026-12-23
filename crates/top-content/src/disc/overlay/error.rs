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
    /// The `files` form, which this version cannot place on a disc.
    FilesForm,
    /// The overlay replaces nothing.
    NoSectors,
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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pack(error) => error.fmt(f),
            Self::Disc(error) => error.fmt(f),
            Self::NotAnOverlay => f.write_str(
                "This is a graphics pack. It changes no disc and is not started with one.",
            ),
            Self::RomOverlay => f.write_str("This overlay is for a cartridge, not for a disc."),
            Self::FilesForm => f.write_str(
                "This version cannot replace files on a disc yet. Use the `sectors` form.",
            ),
            Self::NoSectors => f.write_str("The overlay changes nothing."),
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

struct Hex<'a>(&'a [u8; 32]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}
