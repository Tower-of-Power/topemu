// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 facts follow the cartridge in console byte order, as in
//! `top_n64::save_table`. The start still keys saves by the original file.
//! See `crates/top-cart/src/n64.rs` for header evidence and
//! `crates/top-n64/src/cic.rs:20-22,140` for the boot code range and detector.

use serde::{Deserialize, Deserializer, de};
use sha1::{Digest, Sha1};
use top_core::n64::{Cic, FlashModel, Launch, SaveKind, save_table};

use super::{Catalogue, Fact, Origin, Rows};
use crate::n64::{DeclaredSave, declared_save};

/// What the game can do with the memory expansion.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Expansion {
    Required,
    Optional,
    Unused,
    Incompatible,
}

/// Support is a hint to the player. It never connects a device to a port.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Accessory {
    ControllerPak,
    RumblePak,
    TransferPak,
    Mouse,
    Voice,
}

#[derive(Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    #[serde(default, deserialize_with = "save")]
    save: Option<SaveKind>,
    #[serde(default, deserialize_with = "cic")]
    cic: Option<Cic>,
    clock: Option<bool>,
    expansion: Option<Expansion>,
    accessories: Option<Vec<Accessory>>,
}

impl Fields {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self == &Self::default() {
            return Err("no cartridge facts");
        }
        if let Some(list) = &self.accessories {
            for (i, item) in list.iter().enumerate() {
                if list[..i].contains(item) {
                    return Err("duplicate accessory");
                }
            }
        }
        Ok(())
    }
}

fn save<'de, D: Deserializer<'de>>(input: D) -> Result<Option<SaveKind>, D::Error> {
    Ok(Some(match String::deserialize(input)?.as_str() {
        "none" => SaveKind::None,
        "eeprom-4k" => SaveKind::Eeprom4k,
        "eeprom-16k" => SaveKind::Eeprom16k,
        "sram" => SaveKind::Sram,
        "sram-banked" => SaveKind::SramBanked,
        "flash" => SaveKind::Flash(FlashModel::default()),
        "mx29l0000" => SaveKind::Flash(FlashModel::Mx29L0000),
        "mx29l0001" => SaveKind::Flash(FlashModel::Mx29L0001),
        "mx29l1100" => SaveKind::Flash(FlashModel::Mx29L1100),
        "mx29l1101a" => SaveKind::Flash(FlashModel::Mx29L1101A),
        "mx29l1101b" => SaveKind::Flash(FlashModel::Mx29L1101B),
        "mx29l1101c" => SaveKind::Flash(FlashModel::Mx29L1101C),
        "mn63f8mpn" => SaveKind::Flash(FlashModel::Mn63F8Mpn),
        _ => return Err(de::Error::custom("unknown cartridge save memory")),
    }))
}

fn cic<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Cic>, D::Error> {
    Ok(Some(match u16::deserialize(input)? {
        6101 => Cic::Nus6101,
        6102 | 7101 => Cic::Nus6102,
        7102 => Cic::Nus7102,
        6103 | 7103 => Cic::Nus6103,
        6105 | 7105 => Cic::Nus6105,
        6106 | 7106 => Cic::Nus6106,
        _ => return Err(de::Error::custom("unknown cartridge lockout chip")),
    }))
}

/// Per-field answers before applying the player's launch options.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct N64Facts<'a> {
    pub save: Option<Fact<'a, SaveKind>>,
    pub cic: Option<Fact<'a, Cic>>,
    pub clock: Option<Fact<'a, bool>>,
    pub expansion: Option<Fact<'a, Expansion>>,
    pub accessories: Option<Fact<'a, &'a [Accessory]>>,
}

impl Catalogue {
    /// Resolve a cartridge after [`crate::n64::in_console_order`]. The
    /// homebrew header and recognised boot code outrank the PCB table.
    #[must_use]
    pub fn n64(&self, image: &[u8]) -> N64Facts<'_> {
        let header = declared_save(image).map(|save| match save {
            DeclaredSave::None => SaveKind::None,
            DeclaredSave::Eeprom4k => SaveKind::Eeprom4k,
            DeclaredSave::Eeprom16k => SaveKind::Eeprom16k,
            DeclaredSave::Sram => SaveKind::Sram,
            DeclaredSave::SramBanked => SaveKind::SramBanked,
            DeclaredSave::Flash => SaveKind::Flash(FlashModel::default()),
        });
        let chip = image
            .get(0x40..0x1000)
            .and_then(|code| code.try_into().ok())
            .and_then(Cic::recognise);
        self.n64_by_sha1(&Sha1::digest(image).into(), header, chip)
    }

    /// Use a cached console-order SHA-1 and any evidence read from the
    /// cartridge itself. Pass `None` for unavailable evidence.
    #[must_use]
    pub fn n64_by_sha1(
        &self,
        hash: &[u8; 20],
        header: Option<SaveKind>,
        boot_chip: Option<Cic>,
    ) -> N64Facts<'_> {
        let rows = Rows {
            user: self.user.n64.get(hash),
            reviewed: self.reviewed.n64.get(hash),
        };
        let pcb = save_table::lookup(hash);
        let board = Origin::Pcb(save_table::SOURCE_COMMIT);
        let save = header
            .map(|value| Origin::HomebrewHeader.fact(value))
            .or_else(|| Some(board.fact(pcb?.save)));
        let chip = boot_chip
            .map(|value| Origin::BootCode.fact(value))
            .or_else(|| Some(board.fact(pcb?.cic?)));
        N64Facts {
            save: rows.field(|f| f.save, save),
            cic: rows.field(|f| f.cic, chip),
            clock: rows.field(|f| f.clock, None),
            expansion: rows.field(|f| f.expansion, None),
            accessories: rows.field(|f| f.accessories.as_deref(), None),
        }
    }
}

/// The part of a launch selected from these facts. Only the fitted hardware
/// binds a state or movie, including the precise flash model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct N64Hardware {
    pub save: SaveKind,
    pub cic: Cic,
    pub clock: bool,
    pub expansion_pak: bool,
}

impl N64Facts<'_> {
    /// Apply explicit launch options last. In automatic mode keep the host
    /// defaults (no save or clock, expansion fitted) unless evidence says
    /// otherwise. An unknown lockout chip has no default.
    #[must_use]
    pub fn hardware(
        &self,
        save: Option<SaveKind>,
        expansion_pak: Option<bool>,
    ) -> Option<N64Hardware> {
        Some(N64Hardware {
            save: save.or(self.save.map(|f| f.value)).unwrap_or_default(),
            cic: self.cic?.value,
            clock: self.clock.is_some_and(|f| f.value),
            expansion_pak: expansion_pak.unwrap_or_else(|| {
                self.expansion
                    .is_none_or(|f| f.value != Expansion::Incompatible)
            }),
        })
    }
}

impl N64Hardware {
    /// The machine already binds these fields in its state identity.
    pub fn apply(self, launch: &mut Launch) {
        launch.save = self.save;
        launch.chip = Some(self.cic);
        launch.clock = self.clock;
        launch.expansion_pak = self.expansion_pak;
    }

    /// ADR-0042 boot pair for the same wiring. Tags follow the existing
    /// state model in `crates/top-machine-n64/src/state.rs:89-117`.
    #[must_use]
    pub fn movie_boot(self) -> (String, Vec<u8>) {
        let (kind, chip) = match self.save {
            SaveKind::None => (0, 0),
            SaveKind::Eeprom4k => (1, 0),
            SaveKind::Eeprom16k => (2, 0),
            SaveKind::Sram => (3, 0),
            SaveKind::SramBanked => (4, 0),
            SaveKind::Flash(model) => (5, flash_tag(model)),
        };
        (
            "n64.hardware".into(),
            vec![
                kind,
                chip,
                self.cic as u8,
                self.clock.into(),
                self.expansion_pak.into(),
            ],
        )
    }
}

// Unlike the CIC, FlashModel has no explicit discriminants.
fn flash_tag(model: FlashModel) -> u8 {
    match model {
        FlashModel::Mx29L0000 => 0,
        FlashModel::Mx29L0001 => 1,
        FlashModel::Mx29L1100 => 2,
        FlashModel::Mx29L1101A => 3,
        FlashModel::Mx29L1101B => 4,
        FlashModel::Mx29L1101C => 5,
        FlashModel::Mn63F8Mpn => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cartridge_boot_tags_are_stable_across_model_names() {
        let mut hardware = N64Hardware {
            save: SaveKind::None,
            cic: Cic::Nus6101,
            clock: false,
            expansion_pak: true,
        };
        for (name, kind, chip) in [
            ("none", 0, 0),
            ("eeprom-4k", 1, 0),
            ("eeprom-16k", 2, 0),
            ("sram", 3, 0),
            ("sram-banked", 4, 0),
            ("mx29l0000", 5, 0),
            ("mx29l0001", 5, 1),
            ("mx29l1100", 5, 2),
            ("mx29l1101a", 5, 3),
            ("mx29l1101b", 5, 4),
            ("mx29l1101c", 5, 5),
            ("mn63f8mpn", 5, 6),
            ("flash", 5, 3),
        ] {
            let fields: Fields = toml::from_str(&format!("save = '{name}'")).unwrap();
            hardware.save = fields.save.unwrap();
            assert_eq!(hardware.movie_boot().1, [kind, chip, 0, 0, 1], "{name}");
        }
        for (number, tag) in [
            (6101, 0),
            (6102, 1),
            (7101, 1),
            (7102, 2),
            (6103, 3),
            (7103, 3),
            (6105, 4),
            (7105, 4),
            (6106, 5),
            (7106, 5),
        ] {
            let fields: Fields = toml::from_str(&format!("cic = {number}")).unwrap();
            hardware.cic = fields.cic.unwrap();
            assert_eq!(hardware.movie_boot().1[2], tag, "{number}");
        }
    }
}
