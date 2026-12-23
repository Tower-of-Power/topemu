// SPDX-License-Identifier: MPL-2.0
//! The `HuCard` slot and the cards it takes. The wiring is specified in the
//! board header, `crates/top-core/src/pce/board.rs`, notes 6–8.
//!
//! [`SlotCard`] reads the reset-time page table of [`CardPlan`], so size
//! decodes live in the parent module only. Each mapper with its own state adds
//! it in a sibling file:
//!
//! - linear (split and flat 512 KiB): the page table alone;
//! - `sf2`: the four-bit bank latch of the Street Fighter II′ card;
//! - `populous`: 32 KiB of volatile card RAM;
//! - [`arcade`]: the Arcade Card DRAM ports, installed by the CD expansion
//!   beside its boot image.
//!
//! - Tennokoe Bank: 8 KiB of battery SRAM and an access gate.
//!
//! Debug peeks and CPU reads share [`SlotCard::peek`], which has no side
//! effects on any of these cards.

pub mod arcade;
mod populous;
mod sf2;
mod tennokoe;
pub use tennokoe::RAM as TENNOKOE_RAM;

use alloc::boxed::Box;

use top_bus::pce_observe::StorageByte;
use top_state::{
    MemBlock, MemId, Pod,
    file::{Error, Prior, Schema},
};

use super::{CardPlan, Mapper, PageTarget, PlanError};

pub const PATH: [u8; 4] = *b"CARD";
pub const CHUNK: [u8; 4] = *b"PCCA";
/// Version 2 replaced the linear wiring byte by the mapper code and added the
/// SF2 latch. Codes 0 and 1 keep the meaning of version 1.
pub const VERSION: u16 = 2;

pub fn version(mapper: Mapper) -> u16 {
    if mapper == Mapper::TennokoeBank {
        3
    } else {
        VERSION
    }
}
pub const ROM: MemId = MemId { path: PATH, key: 0 };
pub const RAM: MemId = MemId { path: PATH, key: 1 };
pub const PAGE: usize = 0x2000;

/// A side-effect-free read of the card edge. The console supplies the bus
/// residue when no card device drives the data lines.
#[derive(Clone, Copy)]
pub struct CardRead {
    /// `None` when nothing on the card drives the bus.
    pub value: Option<u8>,
    pub storage: Option<StorageByte>,
}

impl CardRead {
    pub const OPEN: Self = Self {
        value: None,
        storage: None,
    };

    pub const fn driven(value: u8) -> Self {
        Self {
            value: Some(value),
            storage: None,
        }
    }

    pub const fn stored(value: u8, storage: StorageByte) -> Self {
        Self {
            value: Some(value),
            storage: Some(storage),
        }
    }
}

/// The backing byte a card write changed, if any.
#[derive(Clone, Copy)]
pub struct CardWrite {
    pub storage: Option<StorageByte>,
}

impl CardWrite {
    pub const IGNORED: Self = Self { storage: None };
}

/// Stable mapper code, used by the profile identity and the card state.
pub const fn code(mapper: Mapper) -> u8 {
    match mapper {
        Mapper::Linear => 0,
        Mapper::LinearFlat512 => 1,
        Mapper::Sf2 => 2,
        Mapper::Populous => 3,
        Mapper::TennokoeBank => 4,
    }
}

#[derive(Clone, Copy, Debug, Default, Pod)]
pub struct CardState {
    #[id(1)]
    pub mapper: u8,
    #[id(2)]
    pub latch: u8,
}

impl CardState {
    /// Whether this state can belong to a card fitted with `mapper`.
    pub fn fits(self, mapper: Mapper) -> bool {
        let latches = match mapper {
            Mapper::Sf2 => sf2::LATCHES,
            Mapper::TennokoeBank => 2,
            _ => 1,
        };
        self.mapper == code(mapper) && self.latch < latches
    }
}

#[derive(Clone, Copy, Debug, Default, Pod)]
struct CardStateV1 {
    #[id(1)]
    linear: u8,
}

fn upgrade_v1(prior: Prior<'_>, current: &mut CardState) -> Result<(), Error> {
    let mut old = CardStateV1 {
        linear: current.mapper,
    };
    prior.decode(
        &Schema {
            tag: CHUNK,
            version: 1,
            previous: None,
        },
        &mut old,
    )?;
    *current = CardState {
        mapper: old.linear,
        latch: 0,
    };
    Ok(())
}

pub fn file_schema(version: u16) -> Schema<CardState> {
    Schema {
        tag: CHUNK,
        version,
        previous: (version == VERSION).then_some(upgrade_v1),
    }
}

/// Live state beyond the ROM and its page table.
enum Fitted {
    Plain,
    Sf2(sf2::Sf2),
    Populous(populous::Populous),
    Tennokoe(tennokoe::Tennokoe),
}

pub struct SlotCard {
    rom: Box<[u8]>,
    plan: CardPlan,
    fitted: Fitted,
}

impl SlotCard {
    /// Fit a normalized image to the board in its reset state.
    ///
    /// # Errors
    /// Rejects an image the mapper cannot hold.
    pub fn new(rom: &[u8], mapper: Mapper) -> Result<Self, PlanError> {
        let fitted = match mapper {
            Mapper::Linear | Mapper::LinearFlat512 => Fitted::Plain,
            Mapper::Sf2 => Fitted::Sf2(sf2::Sf2::default()),
            Mapper::Populous => Fitted::Populous(populous::Populous::new()),
            Mapper::TennokoeBank => Fitted::Tennokoe(tennokoe::Tennokoe::new(rom)),
        };
        let plan = CardPlan::new(rom.len(), mapper.into())?;
        Ok(Self {
            rom: Box::from(rom),
            plan,
            fitted,
        })
    }

    /// Read a card address, `000000`–`0FFFFF`, without side effects.
    pub fn peek(&self, address: usize) -> CardRead {
        let page = address / PAGE;
        let offset = address % PAGE;
        let target = match &self.fitted {
            Fitted::Sf2(card) => card.target(&self.plan, page),
            _ => self.plan.pages[page],
        };
        match (target, &self.fitted) {
            (PageTarget::Rom(source), _) => {
                let index = usize::from(source) * PAGE + offset;
                CardRead::stored(self.rom[index], storage(ROM, index))
            }
            (PageTarget::Ram(bank), Fitted::Populous(card)) => card.peek(bank, offset),
            (PageTarget::Ram(_), Fitted::Tennokoe(card)) => card.peek(offset),
            (PageTarget::Ram(_) | PageTarget::Open, _) => CardRead::OPEN,
        }
    }

    pub fn write(&mut self, address: usize, data: u8) -> CardWrite {
        match &mut self.fitted {
            Fitted::Plain => CardWrite::IGNORED,
            Fitted::Sf2(card) => {
                card.write(address);
                CardWrite::IGNORED
            }
            Fitted::Tennokoe(card) => card.write(address, data),
            Fitted::Populous(card) => match self.plan.pages[address / PAGE] {
                PageTarget::Ram(bank) => card.write(bank, address % PAGE, data),
                PageTarget::Rom(_) | PageTarget::Open => CardWrite::IGNORED,
            },
        }
    }

    /// Board reset: bank latches return to 0 and volatile RAM clears.
    pub fn reset(&mut self) {
        match &mut self.fitted {
            Fitted::Plain => {}
            Fitted::Sf2(card) => card.reset(),
            Fitted::Populous(card) => card.reset(),
            Fitted::Tennokoe(card) => card.open = false,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.rom
    }

    pub const fn ram(&self) -> Option<&MemBlock> {
        match &self.fitted {
            Fitted::Populous(card) => Some(card.ram()),
            Fitted::Tennokoe(card) => Some(&card.ram),
            Fitted::Plain | Fitted::Sf2(_) => None,
        }
    }

    pub const fn ram_mut(&mut self) -> Option<&mut MemBlock> {
        match &mut self.fitted {
            Fitted::Populous(card) => Some(card.ram_mut()),
            Fitted::Tennokoe(card) => Some(&mut card.ram),
            Fitted::Plain | Fitted::Sf2(_) => None,
        }
    }

    pub fn save(&self) -> CardState {
        CardState {
            mapper: code(self.plan.mapper),
            latch: match &self.fitted {
                Fitted::Sf2(card) => card.latch(),
                Fitted::Tennokoe(card) => u8::from(card.open),
                Fitted::Plain | Fitted::Populous(_) => 0,
            },
        }
    }

    /// Restore the latches of a validated state. RAM arrives as a block.
    pub fn load(&mut self, state: CardState) {
        match &mut self.fitted {
            Fitted::Sf2(card) => card.load(state.latch),
            Fitted::Tennokoe(card) => card.open = state.latch != 0,
            _ => {}
        }
    }
}

fn storage(id: MemId, offset: usize) -> StorageByte {
    StorageByte {
        id,
        offset: u32::try_from(offset).unwrap_or_default(),
        lane: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn misfit_cards_are_refused() {
        let rom = [0; PAGE];
        for mapper in [Mapper::Sf2, Mapper::LinearFlat512] {
            assert_eq!(
                SlotCard::new(&rom, mapper).err(),
                Some(PlanError::Size(mapper)),
                "{mapper:?}"
            );
        }
    }

    #[test]
    fn card_state_fits_only_its_own_mapper() {
        let state = |mapper, latch| CardState { mapper, latch };
        assert!(state(0, 0).fits(Mapper::Linear));
        assert!(state(2, 15).fits(Mapper::Sf2));
        assert!(!state(2, 16).fits(Mapper::Sf2));
        assert!(!state(3, 1).fits(Mapper::Populous));
        assert!(!state(0, 0).fits(Mapper::Sf2));
    }
}
