// SPDX-License-Identifier: MPL-2.0
//! VRAM access slots: which banks serve a normal plane, what the manual asks
//! of a cycle pattern, and what is left for the CPU. The rules and their
//! sources are in the crate header, quirk 1.

use super::{Access, BANKS, Registers, SLOTS, reg};

/// The banks that serve a plane.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlaneAccess {
    /// The pattern name table can be read from the bank.
    pub name: [bool; BANKS],
    /// Characters or the bitmap can be read from the bank.
    pub character: [bool; BANKS],
}

/// How a cycle pattern breaks the rules of \[1] for a plane.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleFault {
    /// Too few pattern name slots.
    NameCount { needed: usize, found: usize },
    /// Pattern name slots in both A0 and B0, or in both A1 and B1.
    NameBanks,
    /// Too few character slots in a bank that has some, or none at all.
    CharacterCount { needed: usize, found: usize },
    /// A character slot outside the slots that the pattern name slot allows.
    CharacterSlot { slot: usize },
}

/// Character slots allowed for each slot of the first pattern name read, bit
/// 0 for T0. Official \[1] p. 34, table 3.4.
const WINDOW: [u8; SLOTS] = [0xF7, 0xEF, 0xCF, 0x8F, 0x0F, 0x0E, 0x0C, 0x08];
/// The same in the modes with four slots.
const WINDOW_HIGH: [u8; 4] = [0x07, 0x0E, 0x0D, 0x0B];

impl Registers {
    /// Access slots per bank: eight, or four in the high-resolution and 31 kHz
    /// modes. Official \[1] p. 32.
    #[must_use]
    pub const fn access_slots(&self) -> usize {
        if self.get(reg::TVMD) & 6 == 0 {
            SLOTS
        } else {
            SLOTS / 2
        }
    }

    /// The bank whose settings apply to `bank`: an undivided VRAM half uses
    /// the ones of its first bank.
    pub(crate) const fn setting_bank(&self, bank: usize) -> usize {
        let (a, b) = self.bank_split();
        match bank {
            1 if !a => 0,
            3 if !b => 2,
            _ => bank,
        }
    }

    /// The slots of a bank as they act, with undivided halves resolved.
    fn slots(&self, bank: usize) -> [Access; SLOTS] {
        self.cycle_pattern()[self.setting_bank(bank)]
    }

    /// A rotation plane owns the bank, so the normal planes and the CPU have
    /// no slot in it.
    #[must_use]
    pub const fn rotation_bank(&self, bank: usize) -> bool {
        let bgon = self.get(reg::BGON);
        let select = self.get(reg::RAMCTL) >> (2 * self.setting_bank(bank)) & 3;
        (bgon & 0x20 != 0 && bank >= 2) || (bgon & 0x10 != 0 && select != 0)
    }

    /// The banks that serve normal plane `plane`.
    #[must_use]
    pub fn plane_access(&self, plane: u8) -> PlaneAccess {
        let mut access = PlaneAccess::default();
        for bank in 0..BANKS {
            if self.rotation_bank(bank) {
                continue;
            }
            for slot in &self.slots(bank)[..self.access_slots()] {
                access.name[bank] |= *slot == Access::PatternName(plane);
                access.character[bank] |= *slot == Access::Character(plane);
            }
        }
        access
    }

    /// Horizontal reduction a plane may use: 1, 2 or 4. Official \[1] p. 129.
    #[must_use]
    pub const fn reduction(&self, plane: u8) -> usize {
        if plane > 1 {
            return 1;
        }
        match self.get(reg::ZMCTL) >> (8 * plane) & 3 {
            0 => 1,
            1 => 2,
            _ => 4,
        }
    }

    /// Character slots a plane needs in each bank that holds its data.
    /// Official \[1] p. 34, table 3.3.
    #[must_use]
    pub const fn character_slots(&self, plane: u8) -> usize {
        self.format(plane).slots() * self.reduction(plane)
    }

    /// Check the cycle pattern of a plane against the rules of \[1]. The chip
    /// does not check anything: this is for a debugger and for tests.
    ///
    /// # Errors
    ///
    /// The first rule the pattern breaks.
    pub fn check_cycle_pattern(&self, plane: u8) -> Result<(), CycleFault> {
        let high = self.access_slots() < SLOTS;
        let (split_a, split_b) = self.bank_split();
        let mut allowed = 0xFF;
        if self.bitmap(plane).is_none() {
            let needed = self.reduction(plane);
            let mut names = [0; BANKS];
            let mut first = SLOTS;
            for (bank, count) in names.iter_mut().enumerate() {
                if self.setting_bank(bank) != bank {
                    continue;
                }
                for (slot, access) in self.slots(bank)[..self.access_slots()].iter().enumerate() {
                    if *access == Access::PatternName(plane) {
                        *count += 1;
                        first = first.min(slot);
                    }
                }
            }
            let found = names.iter().sum();
            if found < needed {
                return Err(CycleFault::NameCount { needed, found });
            }
            // A bank of an undivided half has no count, so it never clashes.
            if (names[0] > 0 && names[2] > 0) || (names[1] > 0 && names[3] > 0) {
                return Err(CycleFault::NameBanks);
            }
            allowed = if high {
                WINDOW_HIGH[first]
            } else {
                WINDOW[first]
            };
        }
        let needed = self.character_slots(plane);
        let mut any = false;
        for bank in 0..BANKS {
            if (bank == 1 && !split_a) || (bank == 3 && !split_b) {
                continue;
            }
            let mut found = 0;
            for (slot, access) in self.slots(bank)[..self.access_slots()].iter().enumerate() {
                if *access != Access::Character(plane) {
                    continue;
                }
                found += 1;
                if allowed >> slot & 1 == 0 {
                    return Err(CycleFault::CharacterSlot { slot });
                }
            }
            any |= found > 0;
            if found > 0 && found < needed {
                return Err(CycleFault::CharacterCount { needed, found });
            }
        }
        if any {
            Ok(())
        } else {
            Err(CycleFault::CharacterCount { needed, found: 0 })
        }
    }

    /// Dots a CPU access to the bank waits on average while a line is drawn,
    /// by the number of slots that the display uses. A slot of a plane that is
    /// switched off is free. Reading of \[3], measured there on a console.
    #[must_use]
    pub fn cpu_wait(&self, bank: usize) -> u32 {
        if self.rotation_bank(bank) {
            return 4;
        }
        let used = self.slots(bank)[..self.access_slots()]
            .iter()
            .filter(|access| match access {
                Access::PatternName(plane)
                | Access::Character(plane)
                | Access::VerticalCellScroll(plane) => self.get(reg::BGON) >> plane & 1 != 0,
                Access::Cpu | Access::None | Access::Undefined(_) => false,
            })
            .count();
        match used * (SLOTS / self.access_slots()) {
            0..=3 => 0,
            4 | 5 => 1,
            6 => 2,
            7 => 3,
            _ => 4,
        }
    }
}
