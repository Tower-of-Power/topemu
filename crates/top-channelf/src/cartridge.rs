// SPDX-License-Identifier: MPL-2.0
//! The boards behind one type, built from a cartridge image (plan ticket
//! CHF-CART1). `top_cart::channelf` reads the file and names the board.

use top_cart::channelf::{Board, Image};
use top_f8::Romc;
use top_state::{MemBlock, MemId};

use crate::{
    ram_board::{RamBoard, RamPorts},
    slot::{Cartridge, Empty, PsuSet},
    smi_board::{LatchKind, SmiBoard},
};

/// Whatever is in the slot.
pub enum Inserted {
    Empty(Empty),
    Standard(PsuSet),
    OneBitRam(RamBoard),
    Smi(SmiBoard),
}

impl Inserted {
    /// The board an image asks for. `ram` names the board's RAM block, if it
    /// has one.
    #[must_use]
    pub fn new(image: Image, ram: MemId) -> Self {
        let rom = image.rom;
        match image.board {
            Board::Standard => Self::Standard(PsuSet::from_image(&rom)),
            Board::RamAt20 => Self::OneBitRam(RamBoard::from_image(&rom, RamPorts::At20, ram)),
            Board::RamAt24 => Self::OneBitRam(RamBoard::from_image(&rom, RamPorts::At24, ram)),
            Board::RomRam {
                ram_base, ram_len, ..
            } => Self::Smi(SmiBoard::with_ram(
                rom.into_boxed_slice(),
                ram_base,
                usize::from(ram_len),
                ram,
            )),
            Board::Multi => Self::Smi(SmiBoard::multi(rom.into_boxed_slice(), ram)),
        }
    }

    /// The 3851 chips on the board, in address order.
    #[must_use]
    pub const fn chips(&self) -> Option<&PsuSet> {
        match self {
            Self::Standard(chips) => Some(chips),
            Self::OneBitRam(board) => Some(board.chips()),
            Self::Empty(_) | Self::Smi(_) => None,
        }
    }

    /// Savestate and debugger access.
    pub fn chips_mut(&mut self) -> Option<&mut PsuSet> {
        match self {
            Self::Standard(chips) => Some(chips),
            Self::OneBitRam(board) => Some(board.chips_mut()),
            Self::Empty(_) | Self::Smi(_) => None,
        }
    }

    /// The board with a 3853, if it is one.
    #[must_use]
    pub const fn smi(&self) -> Option<&SmiBoard> {
        match self {
            Self::Smi(board) => Some(board),
            _ => None,
        }
    }

    /// Savestate and debugger access.
    pub fn smi_mut(&mut self) -> Option<&mut SmiBoard> {
        match self {
            Self::Smi(board) => Some(board),
            _ => None,
        }
    }

    /// The board's RAM.
    #[must_use]
    pub const fn ram(&self) -> Option<&MemBlock> {
        match self {
            Self::OneBitRam(board) => Some(board.ram()),
            Self::Smi(board) => board.ram(),
            Self::Empty(_) | Self::Standard(_) => None,
        }
    }

    /// Savestate and debugger access.
    pub fn ram_mut(&mut self) -> Option<&mut MemBlock> {
        match self {
            Self::OneBitRam(board) => Some(board.ram_mut()),
            Self::Smi(board) => board.ram_mut(),
            Self::Empty(_) | Self::Standard(_) => None,
        }
    }

    /// Which latch the board has.
    #[must_use]
    pub fn latch_kind(&self) -> LatchKind {
        self.smi().map_or(LatchKind::None, SmiBoard::latch_kind)
    }
}

impl Cartridge for Inserted {
    fn drive(&self, romc: Romc) -> Option<u8> {
        match self {
            Self::Empty(board) => board.drive(romc),
            Self::Standard(board) => board.drive(romc),
            Self::OneBitRam(board) => board.drive(romc),
            Self::Smi(board) => board.drive(romc),
        }
    }

    fn commit(&mut self, romc: Romc, phi: u8, data: u8) {
        match self {
            Self::Empty(board) => board.commit(romc, phi, data),
            Self::Standard(board) => board.commit(romc, phi, data),
            Self::OneBitRam(board) => board.commit(romc, phi, data),
            Self::Smi(board) => board.commit(romc, phi, data),
        }
    }

    fn int_req(&self) -> bool {
        match self {
            Self::Empty(board) => board.int_req(),
            Self::Standard(board) => board.int_req(),
            Self::OneBitRam(board) => board.int_req(),
            Self::Smi(board) => board.int_req(),
        }
    }
}
