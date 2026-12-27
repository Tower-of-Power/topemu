// SPDX-License-Identifier: MPL-2.0
//! Videopac+ assembly. The wiring and numbered references are in
//! [`top_odyssey2::plus`]. The immutable generator ROM and cartridge pin B
//! belong to the launch identity. The board and the EF chip save separately.

use top_mcs48::ExpanderOp;
use top_odyssey2::plus::{PlusBoard, ef934x};
use top_state::{Pod, StateError, Stateful};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct PlusScalars {
    #[id(1)]
    pub(crate) board: PlusBoard,
    #[id(2)]
    pub(crate) chip: ef934x::Registers,
}

impl Default for PlusScalars {
    fn default() -> Self {
        Self {
            board: PlusBoard::default(),
            chip: ef934x::Registers::POWER_ON,
        }
    }
}

impl PlusScalars {
    pub(crate) fn validate(&self) -> Result<(), StateError> {
        if !self.board.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        ef934x::Ef934x::validate(&self.chip, &())
    }
}

pub(crate) struct Plus {
    pub(crate) board: PlusBoard,
    pub(crate) chip: ef934x::Ef934x,
    pub(crate) rom: ef934x::CharacterRom,
    pub(crate) pin_b: bool,
}

impl Plus {
    pub(crate) fn new(rom: &ef934x::CharacterRom, pin_b: bool) -> Self {
        Self {
            board: PlusBoard::default(),
            chip: ef934x::Ef934x::new(),
            rom: *rom,
            pin_b,
        }
    }

    pub(crate) fn transfer(&mut self, port1: u8, address: u8, data: u8) -> u8 {
        self.board
            .transfer(&mut self.chip, &self.rom, port1, address, data)
    }

    pub(crate) fn expander(&mut self, op: ExpanderOp, port: u8, data: u8) {
        let value = match op {
            ExpanderOp::Read => return,
            ExpanderOp::Write => data,
            ExpanderOp::And => self.board.latch(port) & data,
            ExpanderOp::Or => self.board.latch(port) | data,
        };
        self.board.drive(port, value);
    }

    pub(crate) fn scalars(&self) -> PlusScalars {
        PlusScalars {
            board: self.board,
            chip: *self.chip.registers(),
        }
    }

    pub(crate) fn load_scalars(&mut self, scalars: &PlusScalars) {
        self.board = scalars.board;
        self.chip.load_scalars(&scalars.chip);
    }
}
