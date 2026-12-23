// SPDX-License-Identifier: MPL-2.0
//! `SpartaDOS` X downstream slot and the related Atrax SDX decode (quirks 5–6).

use alloc::boxed::Box;
use top_state::StateError;
use top_time::Time;

use super::{CartEdge, Claims, Driven, Select, Slot, cartridge::OFF};

const DOWNSTREAM: u8 = 0x81;

#[derive(Clone, Debug)]
pub(super) struct Sparta {
    large: bool,
    mapping: Mapping,
    // Atrax SDX uses the same bank decode without a physical downstream slot.
    downstream: Option<Box<Slot>>,
}

#[derive(Clone, Copy, Debug)]
enum Mapping {
    Local(usize),
    Downstream,
    Off,
}

impl Sparta {
    pub(super) fn new(large: bool, downstream: Option<Slot>) -> Self {
        Self {
            large,
            mapping: Mapping::Local(0),
            downstream: downstream.map(Box::new),
        }
    }

    pub(super) fn downstream(&self) -> Option<&Slot> {
        self.downstream.as_deref()
    }

    pub(super) fn downstream_mut(&mut self) -> Option<&mut Slot> {
        self.downstream.as_deref_mut()
    }

    pub(super) fn advance(&mut self, time: Time) {
        if let Some(slot) = &mut self.downstream {
            slot.advance(time);
        }
    }

    pub(super) fn reset(&mut self) {
        self.mapping = Mapping::Local(0);
    }

    /// The bank of its own ROM the cartridge maps now.
    pub(super) const fn local_bank(&self) -> Option<usize> {
        match self.mapping {
            Mapping::Local(bank) => Some(bank),
            Mapping::Downstream | Mapping::Off => None,
        }
    }

    pub(super) const fn latch(&self) -> u8 {
        match self.mapping {
            Mapping::Local(bank) => bank.to_le_bytes()[0],
            Mapping::Downstream => DOWNSTREAM,
            Mapping::Off => OFF,
        }
    }

    pub(super) fn restore_latch(&mut self, latch: u8) -> Result<(), StateError> {
        let banks = if self.large { 16 } else { 8 };
        self.mapping = match latch {
            bank if bank < banks => Mapping::Local(usize::from(bank)),
            DOWNSTREAM if self.downstream.is_some() => Mapping::Downstream,
            OFF => Mapping::Off,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }

    pub(super) fn claims(&self) -> Claims {
        match self.mapping {
            Mapping::Local(_) => Claims::new(false, true),
            Mapping::Downstream => self
                .downstream
                .as_deref()
                .map_or(Claims::NONE, Slot::claims),
            Mapping::Off => Claims::NONE,
        }
    }

    pub(super) fn peek(&self, rom: &[u8], address: u16, select: Select, offset: usize) -> Driven {
        match (select, self.mapping) {
            (Select::Control, _) | (_, Mapping::Downstream) => self
                .downstream
                .as_deref()
                .map_or(Driven::OPEN, |slot| slot.peek(address)),
            (Select::Upper, Mapping::Local(bank)) => {
                Driven::byte(rom[bank * super::cartridge::WINDOW + offset])
            }
            _ => Driven::OPEN,
        }
    }

    pub(super) fn read(
        &mut self,
        rom: &[u8],
        edge: CartEdge,
        select: Select,
        offset: usize,
    ) -> Driven {
        if self.routes(select)
            && let Some(slot) = &mut self.downstream
        {
            return slot.read(edge);
        }
        self.peek(rom, edge.address, select, offset)
    }

    pub(super) fn write(&mut self, edge: CartEdge, select: Select, offset: u16, value: u8) {
        if self.routes(select)
            && let Some(slot) = &mut self.downstream
        {
            slot.write(edge, value);
        }
        if select != Select::Control || offset < 0xe0 || (!self.large && offset >= 0xf0) {
            return;
        }
        self.mapping = if offset & 8 == 0 {
            let half = usize::from(self.large && offset & 0x10 == 0) * 8;
            Mapping::Local(half + 7 - usize::from(offset & 7))
        } else if offset & 4 == 0 && self.downstream.is_some() {
            Mapping::Downstream
        } else {
            Mapping::Off
        };
    }

    fn routes(&self, select: Select) -> bool {
        select == Select::Control || matches!(self.mapping, Mapping::Downstream)
    }
}
