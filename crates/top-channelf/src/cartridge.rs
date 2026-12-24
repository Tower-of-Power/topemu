// SPDX-License-Identifier: MPL-2.0
//! The boards behind one type, built from a cartridge image (plan ticket
//! CHF-CART1). `top_cart::channelf` reads the file and names the board.

use top_cart::channelf::{Board, Image};
use top_f8::Romc;

use crate::{
    ram_board::{RamBoard, RamPorts},
    slot::{Cartridge, Empty, PsuSet},
    smi_board::SmiBoard,
};

/// Whatever is in the slot.
pub enum Inserted {
    Empty(Empty),
    Standard(PsuSet),
    OneBitRam(RamBoard),
    Smi(SmiBoard),
}

impl From<Image> for Inserted {
    fn from(image: Image) -> Self {
        let rom = image.rom;
        match image.board {
            Board::Standard => Self::Standard(PsuSet::from_image(&rom)),
            Board::RamAt20 => Self::OneBitRam(RamBoard::from_image(&rom, RamPorts::At20)),
            Board::RamAt24 => Self::OneBitRam(RamBoard::from_image(&rom, RamPorts::At24)),
            Board::RomRam {
                ram_base, ram_len, ..
            } => Self::Smi(SmiBoard::with_ram(
                rom.into_boxed_slice(),
                ram_base,
                usize::from(ram_len),
            )),
            Board::Multi => Self::Smi(SmiBoard::multi(rom.into_boxed_slice())),
        }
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
