// SPDX-License-Identifier: MPL-2.0
//! Odyssey², Videopac and Jopac cartridge facts (ADR-0077, plan D8).
//!
//! 1. One digest covers the complete console program in file order. Other
//!    chips have their own identities. The six known exceptions to length
//!    detection are inventory evidence, ahead of the reviewed file. Board
//!    geometry follows `crates/top-odyssey2/src/cartridge.rs:21-79` (U-4194).
//! 2. A program can have several regional releases. Each carries its own
//!    market and, when documented, product number. These describe the
//!    release, never a region lock or a choice of firmware. Display names
//!    remain in the games database (ADR-0066 §2.14).
//! 3. Voice support does not fit the module. A cartridge's separate speech
//!    ROM still needs its own match. Likewise, Videopac+ support and the
//!    physical B contact are independent (even some base games wire B high).
//!    See `crates/top-odyssey2/src/plus.rs:47-52` and
//!    `crates/top-machine-odyssey2/src/machine.rs:82-98,112-116`.
//!
//! Single-source unless marked otherwise. See `data/odyssey2.toml` for the
//! pinned software list, regional catalogues and individual line references.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, de};
use sha1::{Digest, Sha1};
use top_core::odyssey2::{Board, CHESS_CONSOLE_ROM_LEN, Model, VideoStandard};

use super::{Catalogue, Fact, Origin, Rows};
use crate::odyssey2::{self, Cartridge, Module, SpeechRom};

/// Reviewed version 1 rows for [`super::Table::load`].
pub const ODYSSEY2_REVIEWED: &str = include_str!("../../data/odyssey2.toml");

/// Market printed on a release or listed for the exact program digest.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Odyssey2Region {
    Usa,
    Europe,
    France,
    Germany,
    Brazil,
}

impl Odyssey2Region {
    /// Local console standard (`crates/top-odyssey2/src/profile.rs:61-67`).
    /// Brazil retains its PAL-M tag despite sharing US timings (U-4180).
    #[must_use]
    pub const fn video_standard(self) -> VideoStandard {
        match self {
            Self::Usa => Model::Odyssey2.video_standard(),
            Self::Brazil => Model::OdysseyBrazil.video_standard(),
            Self::France => Model::PhilipsC52.video_standard(),
            Self::Europe | Self::Germany => Model::VideopacG7000.video_standard(),
        }
    }
}

/// A regional issue of this program. Different revisions can share a serial.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Odyssey2Release {
    pub region: Odyssey2Region,
    pub serial: Option<String>,
}

/// Use of the additional graphics hardware in the G7400 and Jopac.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum VideopacPlus {
    /// Explicit correction. Omission leaves support unknown or inherited.
    None,
    /// Also playable on a base console.
    Enhanced,
    /// Needs the additional hardware.
    Required,
}

#[derive(Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    #[serde(default, deserialize_with = "board")]
    board: Option<Cartridge>,
    size: Option<usize>,
    releases: Option<Vec<Odyssey2Release>>,
    voice: Option<bool>,
    plus: Option<VideopacPlus>,
    pin_b: Option<bool>,
}

fn board<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Cartridge>, D::Error> {
    Ok(Some(match String::deserialize(input)?.as_str() {
        "standard" => Cartridge::Board(Board::Standard),
        "a10" => Cartridge::Board(Board::DecodesA10),
        "a10-padded" => Cartridge::Board(Board::DecodesA10Padded),
        "data-readable" => Cartridge::Board(Board::DataReadable),
        "latched" => Cartridge::Board(Board::Latched),
        "c7010" => Cartridge::Module(Module::Chess),
        "c7420" => Cartridge::Module(Module::HomeComputer),
        _ => return Err(de::Error::custom("unknown Odyssey² cartridge board")),
    }))
}

impl Fields {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self == &Self::default() {
            return Err("no cartridge facts");
        }
        if let Some(size) = self.size {
            let valid = match self.board {
                Some(Cartridge::Board(board)) => board.accepts(size),
                Some(Cartridge::Module(Module::Chess)) => size == CHESS_CONSOLE_ROM_LEN,
                Some(Cartridge::Module(Module::HomeComputer)) => size == 2048,
                None => size > 0,
            };
            if !valid {
                return Err("invalid console program size");
            }
        }
        if let Some(releases) = &self.releases {
            let mut seen = BTreeSet::new();
            for release in releases {
                if release.serial.as_ref().is_some_and(|s| s.trim().is_empty()) {
                    return Err("blank release serial");
                }
                if !seen.insert((release.region, release.serial.as_deref())) {
                    return Err("duplicate regional release");
                }
            }
        }
        Ok(())
    }
}

/// Resolved evidence before launch settings or the unknown-dump size rule.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Odyssey2Facts<'a> {
    pub board: Option<Fact<'a, Cartridge>>,
    /// Console program bytes, excluding any speech or module ROM.
    pub size: Option<Fact<'a, usize>>,
    pub releases: Option<Fact<'a, &'a [Odyssey2Release]>>,
    pub voice: Option<Fact<'a, bool>>,
    pub plus: Option<Fact<'a, VideopacPlus>>,
    pub pin_b: Option<Fact<'a, bool>>,
    /// Identity of a separate medium from the verified inventory.
    pub speech_rom: Option<Fact<'a, SpeechRom>>,
}

impl Catalogue {
    /// Hash the raw program before any banking, padding or patches.
    #[must_use]
    pub fn odyssey2(&self, image: &[u8]) -> Odyssey2Facts<'_> {
        self.odyssey2_by_sha1(&Sha1::digest(image).into())
    }

    /// Look up the console program alone, including for the C7010.
    #[must_use]
    pub fn odyssey2_by_sha1(&self, hash: &[u8; 20]) -> Odyssey2Facts<'_> {
        let rows = Rows {
            user: self.user.odyssey2.get(hash),
            reviewed: self.reviewed.odyssey2.get(hash),
        };
        let key = crate::neogeo::qualify::hex_lower(hash);
        let inventory = Origin::Pcb(odyssey2::SOURCE);
        let board = odyssey2::find(&key).map(|cart| inventory.fact(cart));
        Odyssey2Facts {
            board: rows.field(|f| f.board, board),
            size: rows.field(|f| f.size, None),
            releases: rows.field(|f| f.releases.as_deref(), None),
            voice: rows.field(|f| f.voice, None),
            plus: rows.field(|f| f.plus, None),
            pin_b: rows.field(|f| f.pin_b, None),
            speech_rom: odyssey2::find_speech(&key).map(|rom| inventory.fact(rom)),
        }
    }
}

#[cfg(test)]
mod tests;
