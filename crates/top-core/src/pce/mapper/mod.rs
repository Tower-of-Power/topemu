// SPDX-License-Identifier: MPL-2.0
//! The `HuCard` slot. The wiring is specified in the board header, notes 6–8.
//!
//! [`SlotCard`] reads the reset-time page table of [`CardPlan`], so size
//! decodes live in `top_cart::pce` only. Each mapper with its own state adds
//! it in a sibling file:
//!
//! - linear (split and flat 512 KiB): the page table alone;
//! - [`sf2`]: the four-bit bank latch of the Street Fighter II′ card;
//! - [`populous`]: 32 KiB of volatile card RAM;
//! - [`arcade`]: the Arcade Card DRAM ports, installed by the CD expansion
//!   beside its boot image.
//!
//! - Tennokoe Bank: 8 KiB of battery SRAM and an access gate.
//!
//! Debug peeks and CPU reads share [`SlotCard::peek`], which has no side
//! effects on any of these cards.

pub(super) mod arcade;
mod populous;
mod sf2;
mod tennokoe;
pub(super) use tennokoe::RAM as TENNOKOE_RAM;

use alloc::boxed::Box;

use top_bus::pce_observe::StorageByte;
use top_cart::pce::{CardPlan, Mapper, PageTarget};
use top_state::{
    MemBlock, MemId, Pod,
    file::{Error, Prior, Schema},
};

use super::{
    board::PceError,
    decode::{PortRead, PortWrite},
};

pub(super) const PATH: [u8; 4] = *b"CARD";
pub(super) const CHUNK: [u8; 4] = *b"PCCA";
/// Version 2 replaced the linear wiring byte by the mapper code and added the
/// SF2 latch. Codes 0 and 1 keep the meaning of version 1.
pub(super) const VERSION: u16 = 2;

pub(super) fn version(mapper: Mapper) -> u16 {
    if mapper == Mapper::TennokoeBank {
        3
    } else {
        VERSION
    }
}
pub(super) const ROM: MemId = MemId { path: PATH, key: 0 };
pub(super) const RAM: MemId = MemId { path: PATH, key: 1 };
pub(super) const PAGE: usize = 0x2000;

/// Stable mapper code, used by the profile identity and the card state.
pub(super) const fn code(mapper: Mapper) -> u8 {
    match mapper {
        Mapper::Linear => 0,
        Mapper::LinearFlat512 => 1,
        Mapper::Sf2 => 2,
        Mapper::Populous => 3,
        Mapper::TennokoeBank => 4,
    }
}

#[derive(Clone, Copy, Debug, Default, Pod)]
pub(super) struct CardState {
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

pub(super) fn file_schema(version: u16) -> Schema<CardState> {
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

pub(super) struct SlotCard {
    rom: Box<[u8]>,
    plan: CardPlan,
    fitted: Fitted,
}

impl SlotCard {
    /// Fit a normalized image to the board in its reset state.
    pub fn new(rom: &[u8], mapper: Mapper) -> Result<Self, PceError> {
        let fitted = match mapper {
            Mapper::Linear | Mapper::LinearFlat512 => Fitted::Plain,
            Mapper::Sf2 => Fitted::Sf2(sf2::Sf2::default()),
            Mapper::Populous => Fitted::Populous(populous::Populous::new()),
            Mapper::TennokoeBank => Fitted::Tennokoe(tennokoe::Tennokoe::new(rom)),
        };
        let plan = CardPlan::new(rom.len(), mapper.into()).map_err(|_| PceError::RomSize)?;
        Ok(Self {
            rom: Box::from(rom),
            plan,
            fitted,
        })
    }

    /// Read a card address, `000000`–`0FFFFF`, without side effects.
    pub fn peek(&self, address: usize) -> PortRead {
        let page = address / PAGE;
        let offset = address % PAGE;
        let target = match &self.fitted {
            Fitted::Sf2(card) => card.target(&self.plan, page),
            _ => self.plan.pages[page],
        };
        match (target, &self.fitted) {
            (PageTarget::Rom(source), _) => {
                let index = usize::from(source) * PAGE + offset;
                PortRead::stored(self.rom[index], storage(ROM, index))
            }
            (PageTarget::Ram(bank), Fitted::Populous(card)) => card.peek(bank, offset),
            (PageTarget::Ram(_), Fitted::Tennokoe(card)) => {
                card.peek(u32::try_from(offset).expect("8 KiB page offset"))
            }
            (PageTarget::Ram(_) | PageTarget::Open, _) => PortRead::OPEN,
        }
    }

    pub fn write(&mut self, address: usize, data: u8) -> PortWrite {
        match &mut self.fitted {
            Fitted::Plain => PortWrite::IGNORED,
            Fitted::Sf2(card) => {
                card.write(address);
                PortWrite::IGNORED
            }
            Fitted::Tennokoe(card) => card.write(address, data),
            Fitted::Populous(card) => match self.plan.pages[address / PAGE] {
                PageTarget::Ram(bank) => card.write(bank, address % PAGE, data),
                PageTarget::Rom(_) | PageTarget::Open => PortWrite::IGNORED,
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

/// Bus-level harness shared by the per-mapper tests: a `System<Pce>` whose
/// program runs from the card and leaves what it saw in work RAM.
#[cfg(test)]
mod harness {
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;

    use top_huc6280::Read;
    use top_time::{PceTimebase as Grid, Time};

    use super::PAGE;
    use crate::{
        Play, RunOutcome, System,
        pce::{Pce, PceMapper, PceProfile},
    };

    pub const END: Time = Time::pce(8192 * Grid::MASTER);

    /// Map work RAM at `$2000`.
    pub const MAP_RAM: [u8; 4] = [0xa9, 0xf8, 0x53, 0x02];

    /// `LDA #page`, `TAM` into the window at `$4000`.
    pub const fn map_window(page: u8) -> [u8; 4] {
        [0xa9, page, 0x53, 0x04]
    }

    /// `LDA from`, `STA to`, both absolute.
    pub const fn copy(from: u16, to: u16) -> [u8; 6] {
        let ([a, b], [c, d]) = (from.to_le_bytes(), to.to_le_bytes());
        [0xad, a, b, 0x8d, c, d]
    }

    /// `LDA #value`, `STA to`.
    pub const fn store(value: u8, to: u16) -> [u8; 5] {
        let [a, b] = to.to_le_bytes();
        [0xa9, value, 0x8d, a, b]
    }

    /// An image of `pages` pages filled by `fill`, with `program` at the reset
    /// vector `$E000` and a self-loop after it.
    pub fn image(pages: usize, fill: impl Fn(usize) -> u8, program: &[u8]) -> Vec<u8> {
        let mut rom = vec![0; pages * PAGE];
        for (page, bytes) in rom.chunks_exact_mut(PAGE).enumerate() {
            bytes.fill(fill(page));
        }
        rom[..program.len()].copy_from_slice(program);
        rom[program.len()..program.len() + 2].copy_from_slice(&[0x80, 0xfe]);
        rom[PAGE - 2..PAGE].copy_from_slice(&0xe000u16.to_le_bytes());
        rom
    }

    pub fn machine(mapper: PceMapper, rom: &[u8]) -> System<Pce> {
        let profile = PceProfile {
            mapper,
            ..PceProfile::default()
        };
        System::new_pce(profile, rom, NonZeroU64::MIN).unwrap()
    }

    pub fn run(sys: &mut System<Pce>) {
        assert_eq!(
            sys.run_pce(&mut Play, END, &mut ()),
            RunOutcome::Reached(END)
        );
    }

    pub fn byte(sys: &System<Pce>, physical: u32) -> u8 {
        match sys.pce_peek_physical(physical).value {
            Read::Driven(value) => value,
            Read::OpenBus(value) => panic!("{physical:#x} is open, {value:#x}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{harness::*, *};
    use crate::pce::PceMapper;

    #[test]
    fn linear_bus_reads_follow_the_plan_and_ignore_writes() {
        // 384 KiB: page 40 reaches source page 32, page 7F source page 47.
        let mut program = MAP_RAM.to_vec();
        program.extend(map_window(0x40));
        program.extend(store(0x77, 0x4000));
        program.extend(copy(0x4000, 0x2000));
        program.extend(map_window(0x7f));
        program.extend(copy(0x4000, 0x2001));
        program.extend(map_window(0x20));
        program.extend(copy(0x4000, 0x2002));
        let rom = image(48, |page| 0x80 | u8::try_from(page).unwrap(), &program);
        let mut sys = machine(PceMapper::Linear, &rom);
        run(&mut sys);
        assert_eq!(byte(&sys, 0x1f_0000), 0x80 | 32);
        assert_eq!(byte(&sys, 0x1f_0001), 0x80 | 0x2f);
        assert_eq!(byte(&sys, 0x1f_0002), rom[0]);
        assert_eq!(byte(&sys, 0x08_0000), 0x80 | 32);
    }

    #[test]
    fn flat_512_bus_mirrors_the_whole_rom() {
        let rom = image(64, |page| u8::try_from(page).unwrap(), &[]);
        let flat = machine(PceMapper::LinearFlat512, &rom);
        let split = machine(PceMapper::Linear, &rom);
        // Physical page 42: flat reaches source page 2, split source page 34.
        assert_eq!(byte(&flat, 0x08_4000), 2);
        assert_eq!(byte(&split, 0x08_4000), 34);
    }

    #[test]
    fn misfit_cards_are_refused() {
        let rom = [0; PAGE];
        for mapper in [Mapper::Sf2, Mapper::LinearFlat512] {
            assert_eq!(
                SlotCard::new(&rom, mapper).err(),
                Some(PceError::RomSize),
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
