// SPDX-License-Identifier: MPL-2.0
//! The options of the console: what is in each port, which applies at once,
//! and what the console and the cartridge are, which a start reads.

use alloc::vec::Vec;

use top_core::n64::{FlashModel, SaveKind, Standard};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionSet, OptionValue};

use super::{N64Session, input::PortChoice};

/// What is in each controller port.
pub const N64_PORT_KEYS: [&str; 4] = ["n64.port1", "n64.port2", "n64.port3", "n64.port4"];
/// The television standard of the console.
pub const N64_STANDARD_KEY: &str = "n64.standard";
/// 8 MiB of main memory instead of 4.
pub const N64_EXPANSION_PAK_KEY: &str = "n64.expansion_pak";
/// The save memory of the cartridge.
pub const N64_SAVE_KEY: &str = "n64.save";

/// All of them, for a host that reads their values from its settings.
pub const OPTION_KEYS: [&str; 7] = [
    N64_PORT_KEYS[0],
    N64_PORT_KEYS[1],
    N64_PORT_KEYS[2],
    N64_PORT_KEYS[3],
    N64_STANDARD_KEY,
    N64_EXPANSION_PAK_KEY,
    N64_SAVE_KEY,
];

/// A value of an option, its label and what it means.
type Choice<T> = (&'static str, &'static str, T);

const PORT_CHOICES: [Choice<PortChoice>; 4] = [
    ("nothing", "Disconnected", PortChoice::Nothing),
    ("controller", "Controller", PortChoice::Controller),
    (
        "controller-pak",
        "Controller with Controller Pak",
        PortChoice::ControllerPak,
    ),
    (
        "rumble-pak",
        "Controller with Rumble Pak",
        PortChoice::RumblePak,
    ),
];
/// `None` takes what the cartridge says.
const STANDARDS: [Choice<Option<Standard>>; 4] = [
    ("auto", "Automatic", None),
    ("ntsc", "NTSC (60 Hz)", Some(Standard::Ntsc)),
    ("pal", "PAL (50 Hz)", Some(Standard::Pal)),
    ("mpal", "PAL-M (60 Hz)", Some(Standard::Mpal)),
];
const EXPANSION_PAK: [Choice<bool>; 2] = [("on", "On", true), ("off", "Off", false)];
/// `None` takes what the cartridge says.
const SAVE_KINDS: [Choice<Option<SaveKind>>; 7] = [
    ("auto", "Automatic", None),
    ("none", "None", Some(SaveKind::None)),
    ("eeprom-4k", "EEPROM, 4 Kbit", Some(SaveKind::Eeprom4k)),
    ("eeprom-16k", "EEPROM, 16 Kbit", Some(SaveKind::Eeprom16k)),
    ("sram", "SRAM, 256 Kbit", Some(SaveKind::Sram)),
    ("sram-banked", "SRAM, 768 Kbit", Some(SaveKind::SramBanked)),
    (
        "flash",
        "Flash memory, 1 Mbit",
        Some(SaveKind::Flash(FlashModel::Mx29L1101A)),
    ),
];

fn find<T: Copy>(choices: &[Choice<T>], value: &str) -> Option<T> {
    choices
        .iter()
        .find_map(|&(key, _, choice)| (key == value).then_some(choice))
}

/// What a start reads from the options. A value that does not exist leaves the
/// default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fitting {
    /// `None` takes what the cartridge says.
    pub standard: Option<Standard>,
    pub expansion_pak: bool,
    /// `None` takes what the cartridge says.
    pub save: Option<SaveKind>,
}

impl Default for Fitting {
    fn default() -> Self {
        Self {
            standard: None,
            expansion_pak: true,
            save: None,
        }
    }
}

impl Fitting {
    /// Takes the value of one option. The other keys do nothing.
    pub fn set(&mut self, key: &str, value: &str) {
        match key {
            N64_STANDARD_KEY => self.standard = find(&STANDARDS, value).unwrap_or(self.standard),
            N64_EXPANSION_PAK_KEY => {
                self.expansion_pak = find(&EXPANSION_PAK, value).unwrap_or(self.expansion_pak);
            }
            N64_SAVE_KEY => self.save = find(&SAVE_KINDS, value).unwrap_or(self.save),
            _ => {}
        }
    }
}

fn option<T>(
    key: &str,
    label: &str,
    description: &str,
    values: &[Choice<T>],
    default: &str,
) -> OptionDef {
    debug_assert!(values.iter().any(|value| value.0 == default));
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: None,
        values: values
            .iter()
            .map(|(key, label, _)| OptionValue {
                key: (*key).into(),
                label: (*label).into(),
            })
            .collect(),
        default: default.into(),
        takes_effect_on_load: !N64_PORT_KEYS.contains(&key),
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// The options of this console, with labels in English.
#[must_use]
pub fn n64_option_schema() -> Vec<OptionDef> {
    const PORT: &str = "What is plugged into this port. A Controller Pak holds saves; each port has a Controller Pak of its own, the same for all games. A Rumble Pak makes the controller shake.";
    let ports = [
        "Controller port 1",
        "Controller port 2",
        "Controller port 3",
        "Controller port 4",
    ];
    let mut rows = Vec::with_capacity(OPTION_KEYS.len());
    for (key, label) in N64_PORT_KEYS.into_iter().zip(ports) {
        let first = key == N64_PORT_KEYS[0];
        let default = if first { "controller-pak" } else { "nothing" };
        rows.push(option(key, label, PORT, &PORT_CHOICES, default));
    }
    rows.extend([
        option(
            N64_STANDARD_KEY,
            "Video standard",
            "The television standard the console is built for. Automatic uses the region of the cartridge.",
            &STANDARDS,
            "auto",
        ),
        option(
            N64_EXPANSION_PAK_KEY,
            "Expansion Pak",
            "Gives the console 8 MB of memory instead of 4 MB. Some games need it.",
            &EXPANSION_PAK,
            "on",
        ),
        option(
            N64_SAVE_KEY,
            "Cartridge save memory",
            "Automatic uses the homebrew header or the verified cartridge table, and uses none for an unknown cartridge. If a game does not save, choose its memory here, for this game only.",
            &SAVE_KINDS,
            "auto",
        ),
    ]);
    rows
}

impl N64Session {
    /// Applies an option that needs no new start. `false` for any other.
    pub(super) fn set_option(&mut self, key: &str, value: &str) -> bool {
        let port = (0..).zip(N64_PORT_KEYS).find(|&(_, own)| own == key);
        let Some(((port, _), choice)) = port.zip(find(&PORT_CHOICES, value)) else {
            return false;
        };
        self.choose(port, choice).is_ok()
    }
}

impl OptionSet for N64Session {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &self.options
    }

    /// The ports answer from the console, so a loaded state shows here too.
    fn value(&self, key: &str) -> Option<&str> {
        let port = (0..).zip(N64_PORT_KEYS).find(|&(_, own)| own == key);
        if let Some((port, _)) = port {
            let now = self.choice(port);
            return name(&PORT_CHOICES, now);
        }
        let Fitting {
            standard,
            expansion_pak,
            save,
        } = self.fitting;
        match key {
            N64_STANDARD_KEY => name(&STANDARDS, standard),
            N64_EXPANSION_PAK_KEY => name(&EXPANSION_PAK, expansion_pak),
            N64_SAVE_KEY => name(&SAVE_KINDS, save),
            _ => None,
        }
    }
}

fn name<T: PartialEq + Copy>(choices: &[Choice<T>], value: T) -> Option<&'static str> {
    choices
        .iter()
        .find_map(|&(key, _, choice)| (choice == value).then_some(key))
}
