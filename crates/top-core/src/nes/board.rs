// SPDX-License-Identifier: MPL-2.0
//! Closed cartridge dispatch for the NES console (ADR-0029 §6.1).

use super::{AudioStrobe, CpuBusOp, CpuReadResult, Mirroring, NesBoardTrait, NromCart};

#[cfg(test)]
use super::seam_tests::{StandInFds, StandInMmc3, StandInMmc5};

/// Concrete board wired to the CPU and PPU pins.
pub enum NesBoard {
    Nrom(NromCart),
    #[cfg(test)]
    StandInMmc3(StandInMmc3),
    #[cfg(test)]
    StandInMmc5(StandInMmc5),
    #[cfg(test)]
    StandInFds(StandInFds),
}

impl NesBoard {
    /// NROM image backing Core1 snapshots and configuration identity.
    #[must_use]
    #[allow(
        clippy::single_match_else,
        reason = "the wildcard exists only when test stand-ins are compiled"
    )]
    pub(crate) const fn nrom(&self) -> Option<&NromCart> {
        match self {
            Self::Nrom(board) => Some(board),
            #[cfg(test)]
            _ => None,
        }
    }

    #[allow(
        clippy::single_match_else,
        reason = "the wildcard exists only when test stand-ins are compiled"
    )]
    pub(crate) const fn nrom_mut(&mut self) -> Option<&mut NromCart> {
        match self {
            Self::Nrom(board) => Some(board),
            #[cfg(test)]
            _ => None,
        }
    }
}

macro_rules! dispatch_board {
    ($self:ident, $method:ident($($arg:ident),*)) => {
        match $self {
            Self::Nrom(board) => NesBoardTrait::$method(board, $($arg),*),
            #[cfg(test)]
            Self::StandInMmc3(board) => NesBoardTrait::$method(board, $($arg),*),
            #[cfg(test)]
            Self::StandInMmc5(board) => NesBoardTrait::$method(board, $($arg),*),
            #[cfg(test)]
            Self::StandInFds(board) => NesBoardTrait::$method(board, $($arg),*),
        }
    };
}

impl NesBoardTrait for NesBoard {
    fn observe_cpu(&mut self, addr: u16, op: CpuBusOp, data: u8, m2_cycle: u64) {
        dispatch_board!(self, observe_cpu(addr, op, data, m2_cycle));
    }

    fn read_cpu(&mut self, addr: u16, open_bus: u8, m2_cycle: u64) -> CpuReadResult {
        dispatch_board!(self, read_cpu(addr, open_bus, m2_cycle))
    }

    fn write_cpu(&mut self, addr: u16, value: u8, m2_cycle: u64) -> Option<AudioStrobe> {
        dispatch_board!(self, write_cpu(addr, value, m2_cycle))
    }

    fn observe_ppu_addr(&mut self, addr14: u16, m2_cycle: u64) {
        dispatch_board!(self, observe_ppu_addr(addr14, m2_cycle));
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], m2_cycle: u64) -> u8 {
        dispatch_board!(self, read_ppu(addr14, ciram, m2_cycle))
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], m2_cycle: u64) {
        dispatch_board!(self, write_ppu(addr14, value, ciram, m2_cycle));
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        dispatch_board!(self, tick_m2(m2_cycle));
    }

    fn irq_asserted(&self) -> bool {
        dispatch_board!(self, irq_asserted())
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        dispatch_board!(self, audio_strobe())
    }

    fn peek_cpu(&self, addr: u16, open_bus: u8) -> CpuReadResult {
        dispatch_board!(self, peek_cpu(addr, open_bus))
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        dispatch_board!(self, peek_ppu(addr14, ciram))
    }

    fn nvram_dirty(&self) -> bool {
        dispatch_board!(self, nvram_dirty())
    }

    fn clear_nvram_dirty(&mut self) {
        dispatch_board!(self, clear_nvram_dirty());
    }

    fn mirroring(&self) -> Mirroring {
        dispatch_board!(self, mirroring())
    }

    fn reset_m2_only(&mut self) {
        dispatch_board!(self, reset_m2_only());
    }
}
