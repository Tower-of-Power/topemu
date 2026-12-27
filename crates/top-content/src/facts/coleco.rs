// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` catalogue (plan D6, ADR-0077). The header tells the
//! firmware how to start, but declares no hardware. Size and header
//! position are a fallback only (`crates/top-coleco/src/cart.rs:73-80`).
//! A controller entry means required equipment, never optional support.
//! Per-release evidence and revisions live in `data/coleco.toml`.
//! No retail EEPROM part is inferred from a bank layout (U-4006).

use serde::{Deserialize, Deserializer, de};
use sha1::{Digest, Sha1};
use top_core::coleco::{BoardChoice, BoardKind, EepromPart};

use super::{Catalogue, Fact, Rows};

/// Version 1 reviewed rows for hosts to load once with [`super::Table::load`].
pub const COLECO_REVIEWED: &str = include_str!("../../data/coleco.toml");

/// One requirement for the entire controller bay. The steering wheel
/// uses port one and a hand controller in port two for the gear shift.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum ColecoController {
    #[default]
    Hands,
    Roller,
    SuperAction,
    Steering,
}

#[derive(Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    #[serde(default, deserialize_with = "board")]
    board: Option<BoardKind>,
    eeprom: Option<Memory>,
    sgm: Option<bool>,
    controller: Option<ColecoController>,
}

impl Fields {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self == &Self::default() {
            return Err("no cartridge facts");
        }
        if matches!(self.board, Some(BoardKind::Standard | BoardKind::MegaCart))
            && matches!(self.eeprom, Some(Memory(Some(_))))
        {
            return Err("only an Activision board can carry an EEPROM");
        }
        Ok(())
    }
}

fn board<'de, D: Deserializer<'de>>(input: D) -> Result<Option<BoardKind>, D::Error> {
    Ok(Some(match String::deserialize(input)?.as_str() {
        "standard" => BoardKind::Standard,
        "megacart" => BoardKind::MegaCart,
        "activision" => BoardKind::Activision,
        _ => return Err(de::Error::custom("unknown cartridge board")),
    }))
}

// An explicit "none" clears an inherited part. Absence inherits it.
#[derive(Debug, Eq, PartialEq)]
struct Memory(Option<EepromPart>);

impl<'de> Deserialize<'de> for Memory {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Ok(Self(match String::deserialize(input)?.as_str() {
            "none" => None,
            "24c02" => Some(EepromPart::C24c02),
            "24c08" => Some(EepromPart::C24c08),
            "24c16" => Some(EepromPart::C24c16),
            "24c256" => Some(EepromPart::C24c256),
            _ => return Err(de::Error::custom("unknown cartridge EEPROM")),
        }))
    }
}

/// Independent evidence before explicit launch options and fallback.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ColecoFacts<'a> {
    pub board: Option<Fact<'a, BoardKind>>,
    pub eeprom: Option<Fact<'a, Option<EepromPart>>>,
    pub sgm: Option<Fact<'a, bool>>,
    pub controller: Option<Fact<'a, ColecoController>>,
}

impl Catalogue {
    /// Hash every byte of the raw cartridge in file order, before banking.
    #[must_use]
    pub fn coleco(&self, image: &[u8]) -> ColecoFacts<'_> {
        self.coleco_by_sha1(&Sha1::digest(image).into())
    }

    /// Look up a cached whole-image digest.
    #[must_use]
    pub fn coleco_by_sha1(&self, hash: &[u8; 20]) -> ColecoFacts<'_> {
        let rows = Rows {
            user: self.user.coleco.get(hash),
            reviewed: self.reviewed.coleco.get(hash),
        };
        ColecoFacts {
            board: rows.field(|f| f.board, None),
            eeprom: rows.field(|f| f.eeprom.as_ref().map(|memory| memory.0), None),
            sgm: rows.field(|f| f.sgm, None),
            controller: rows.field(|f| f.controller, None),
        }
    }
}

impl ColecoFacts<'_> {
    /// Only the Activision board has a socket. Naming a part alone selects
    /// that board. A board correction can leave an inherited part unused.
    /// Without board evidence the cartridge loader applies its usual rule.
    #[must_use]
    pub fn board_choice(self) -> Option<BoardChoice> {
        let part = self.eeprom.and_then(|fact| fact.value);
        let kind = self
            .board
            .map(|f| f.value)
            .or(part.map(|_| BoardKind::Activision))?;
        let eeprom = if kind == BoardKind::Activision {
            part
        } else {
            None
        };
        Some(BoardChoice { kind, eeprom })
    }
}
