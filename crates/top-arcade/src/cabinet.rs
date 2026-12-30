// SPDX-License-Identifier: MPL-2.0
//! Logical, active-high cabinet inputs. Drivers apply polarity and wiring.

use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct PlayerInput {
    /// Up, down, left, right, buttons 1 through 6, start (least significant first).
    #[id(1)]
    pub bits: u16,
}

impl PlayerInput {
    pub const UP: u16 = 1;
    pub const DOWN: u16 = 2;
    pub const LEFT: u16 = 4;
    pub const RIGHT: u16 = 8;
    pub const BUTTONS: u16 = 0x3f0;
    pub const START: u16 = 0x400;
    pub const MASK: u16 = 0x7ff;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CabinetSwitches {
    #[id(1)]
    pub bits: u8,
}

impl CabinetSwitches {
    pub const COIN1: u8 = 1;
    pub const COIN2: u8 = 2;
    pub const COIN3: u8 = 4;
    pub const COIN4: u8 = 8;
    pub const SERVICE1: u8 = 16;
    pub const SERVICE2: u8 = 32;
    pub const TEST: u8 = 64;
    pub const TILT: u8 = 128;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CabinetInput {
    #[id(1)]
    pub players: [PlayerInput; 4],
    #[id(2)]
    pub switches: CabinetSwitches,
}

impl CabinetInput {
    pub const IDLE: Self = Self {
        players: [PlayerInput { bits: 0 }; 4],
        switches: CabinetSwitches { bits: 0 },
    };
    #[must_use]
    pub fn valid(self) -> bool {
        self.players
            .iter()
            .all(|p| p.bits & !PlayerInput::MASK == 0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DipSetting {
    pub key: &'static str,
    /// Already positioned within the bank.
    pub bits: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct DipSwitch {
    pub key: &'static str,
    pub mask: u8,
    pub default: u8,
    pub settings: &'static [DipSetting],
}

#[derive(Clone, Copy, Debug)]
pub struct DipBank {
    pub switches: &'static [DipSwitch],
}

impl DipBank {
    /// Validate the declaration and encode one setting per switch. Omitted
    /// settings use the declared defaults. Reject unknown or duplicate keys.
    #[must_use]
    pub fn pack(&self, choices: &[(&str, &str)]) -> Option<u8> {
        let mut used = 0;
        let mut bits = 0;
        let mut selected = 0;
        for (i, switch) in self.switches.iter().enumerate() {
            if switch.mask == 0
                || used & switch.mask != 0
                || self.switches[..i].iter().any(|s| s.key == switch.key)
            {
                return None;
            }
            used |= switch.mask;
            for (j, setting) in switch.settings.iter().enumerate() {
                if setting.bits & !switch.mask != 0
                    || switch.settings[..j]
                        .iter()
                        .any(|s| s.key == setting.key || s.bits == setting.bits)
                {
                    return None;
                }
            }
            if !switch.settings.iter().any(|s| s.bits == switch.default) {
                return None;
            }
            bits |= if let Some((_, key)) = choices.iter().find(|(k, _)| *k == switch.key) {
                selected += 1;
                switch.settings.iter().find(|s| s.key == *key)?.bits
            } else {
                switch.default
            };
        }
        (selected == choices.len()).then_some(bits)
    }

    #[must_use]
    pub fn accepts(&self, bits: u8) -> bool {
        self.pack(&[]).is_some()
            && self
                .switches
                .iter()
                .all(|s| s.settings.iter().any(|v| v.bits == bits & s.mask))
            && bits & !self.switches.iter().fold(0, |mask, s| mask | s.mask) == 0
    }
}

/// Eight raw switch contacts, numbered from the least significant bit.
/// A closed switch pulls its input low.
#[must_use]
pub const fn active_low_switches(levels: u8) -> [DipSwitch; 8] {
    macro_rules! switch {
        ($level:expr,$key:literal,$bit:literal) => {
            DipSwitch {
                key: $key,
                mask: 1 << $bit,
                default: $level & (1 << $bit),
                settings: &[
                    DipSetting {
                        key: "off",
                        bits: 1 << $bit,
                    },
                    DipSetting { key: "on", bits: 0 },
                ],
            }
        };
    }
    [
        switch!(levels, "sw1", 0),
        switch!(levels, "sw2", 1),
        switch!(levels, "sw3", 2),
        switch!(levels, "sw4", 3),
        switch!(levels, "sw5", 4),
        switch!(levels, "sw6", 5),
        switch!(levels, "sw7", 6),
        switch!(levels, "sw8", 7),
    ]
}
