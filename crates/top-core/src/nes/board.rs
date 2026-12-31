// SPDX-License-Identifier: MPL-2.0
//! Closed cartridge dispatch for the NES console (ADR-0029 §6.1).

use alloc::boxed::Box;
use top_cart::nes::{
    loader::{LoadError, ResolvedCartridge},
    tier2::Tier2Board,
};
use top_state::{MemBlock, StateError};

use super::{
    AudioStrobe, CpuBusOp, CpuReadResult, DiscreteBoard, FdsBoard, Fme7Board, Mirroring, Mmc1Board,
    Mmc3Board, Mmc5Board, Mmc24Board, N163Board, NesBoardTrait, NesCartState, NromCart,
    Sunsoft5bState, Vrc6Board, Vrc7Board, Vrc24Board,
};

#[cfg(test)]
use super::seam_tests::{StandInFds, StandInMmc3, StandInMmc5};

/// Concrete board wired to the CPU and PPU pins.
pub enum NesBoard {
    Nrom(NromCart),
    Discrete(DiscreteBoard),
    Mmc3(Mmc3Board),
    Mmc1(Mmc1Board),
    Fme7(Fme7Board),
    Mmc24(Mmc24Board),
    Vrc24(Vrc24Board),
    N163(N163Board),
    Vrc6(Vrc6Board),
    Fds(FdsBoard),
    Vrc7(Vrc7Board),
    Mmc5(Mmc5Board),
    Tier2(Tier2Board),
    #[cfg(test)]
    StandInMmc3(StandInMmc3),
    #[cfg(test)]
    StandInMmc5(StandInMmc5),
    #[cfg(test)]
    StandInFds(StandInFds),
}

macro_rules! board_value {
    ($board:ident, $getter:ident, $fallback:expr, $fds:pat => $mapped:expr) => {
        match $board {
            Self::Nrom(board) => board.$getter(),
            Self::Discrete(board) => board.$getter(),
            Self::Mmc3(board) => board.$getter(),
            Self::Mmc1(board) => board.$getter(),
            Self::Fme7(board) => board.$getter(),
            Self::Mmc24(board) => board.$getter(),
            Self::Vrc24(board) => board.$getter(),
            Self::N163(board) => board.$getter(),
            Self::Vrc6(board) => board.$getter(),
            Self::Fds($fds) => $mapped,
            Self::Vrc7(board) => board.$getter(),
            Self::Mmc5(board) => board.$getter(),
            Self::Tier2(board) => board.$getter(),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => $fallback,
        }
    };
}

const NROM_IDENTITY: &[u8] = b"NROM/mapper-0/submapper-0/no-bus-conflicts/no-board-audio/pads-1-2";

impl NesBoard {
    /// Mount the cartridge implementation selected by the staged loader.
    ///
    /// # Errors
    /// Refuses unimplemented boards and incompatible cartridge geometry.
    pub fn from_resolved(resolved: &ResolvedCartridge<'_>) -> Result<Self, LoadError> {
        match (resolved.board.mapper.value, resolved.board.submapper.value) {
            (0, _) => resolved.to_nrom().map(Self::Nrom),
            (1 | 155, _) => resolved.to_mmc1().map(Self::Mmc1),
            (4, 5) => resolved.to_tier2().map(Self::Tier2),
            (4 | 206, _) => resolved.to_mmc3().map(Self::Mmc3),
            (5, _) => resolved.to_mmc5().map(Self::Mmc5),
            (2 | 3 | 7 | 11 | 34 | 66 | 71, _) => resolved.to_discrete().map(Self::Discrete),
            (69, _) => resolved.to_fme7().map(Self::Fme7),
            (9 | 10, _) => resolved.to_mmc24().map(Self::Mmc24),
            (19, _) => resolved.to_n163().map(Self::N163),
            (21 | 22 | 23 | 25, _) => resolved.to_vrc24().map(Self::Vrc24),
            (24 | 26, _) => resolved.to_vrc6().map(Self::Vrc6),
            (85, _) => resolved.to_vrc7().map(Self::Vrc7),
            // The tier-2 profile table lists the remaining boards and refuses
            // every other number.
            _ => resolved.to_tier2().map(Self::Tier2),
        }
    }

    pub(super) fn datach_state(&self) -> Option<super::DatachState> {
        if let Self::Tier2(board) = self {
            board.datach_state()
        } else {
            None
        }
    }

    pub(super) fn jy_state(&self) -> Option<super::JyCompanyState> {
        if let Self::Tier2(board) = self {
            board.jy_state()
        } else {
            None
        }
    }

    pub(super) fn tick_ppu_dot(&mut self) {
        if let Self::Tier2(board) = self {
            board.tick_ppu_dot();
        }
    }

    pub(super) fn configure_m2(&mut self, timebase: top_time::NesTimebase) {
        if let Self::Tier2(board) = self {
            let (num, den) = timebase.ticks_per_second_ratio();
            let scale = den * timebase.cpu_ticks() * 1000;
            let rounded = (num + scale / 2) / scale;
            board.configure_m2(u32::try_from(rounded).unwrap_or(1790));
        }
    }

    /// NROM image backing Core1 fixture snapshots.
    #[must_use]
    pub(crate) const fn nrom(&self) -> Option<&NromCart> {
        if let Self::Nrom(board) = self {
            Some(board)
        } else {
            None
        }
    }

    pub(crate) const fn nrom_mut(&mut self) -> Option<&mut NromCart> {
        if let Self::Nrom(board) = self {
            Some(board)
        } else {
            None
        }
    }

    #[must_use]
    pub fn payload_sha256(&self) -> [u8; 32] {
        board_value!(self, payload_sha256, [0; 32], board => board.payload_sha256())
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        board_value!(self, prg_len, 0, board => board.prg_len())
    }

    #[must_use]
    pub fn chr_len(&self) -> usize {
        match self {
            Self::Nrom(board) => 8192 - board.chr_ram_block().map_or(0, MemBlock::len),
            Self::Discrete(board) => board.chr_len(),
            Self::Mmc3(board) => board.chr_len(),
            Self::Mmc1(board) => board.chr_len(),
            Self::Fme7(board) => board.chr_len(),
            Self::Mmc24(board) => board.chr_len(),
            Self::Vrc24(board) => board.chr_len(),
            Self::N163(board) => board.chr_len(),
            Self::Vrc6(board) => board.chr_len(),
            Self::Fds(_) => FdsBoard::CHR_ROM_LEN,
            Self::Vrc7(board) => board.chr_len(),
            Self::Mmc5(board) => board.chr_len(),
            Self::Tier2(board) => board.chr_len(),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => 0,
        }
    }

    #[must_use]
    pub fn prg_ram_len(&self) -> usize {
        board_value!(self, prg_ram_len, 0, board => board.prg_ram_len())
    }

    #[must_use]
    pub fn chr_ram_len(&self) -> usize {
        self.chr_ram_block().map_or(0, MemBlock::len)
    }

    #[must_use]
    pub fn battery(&self) -> bool {
        board_value!(self, battery, false, _ => false)
    }

    #[must_use]
    pub fn prg_ram_block(&self) -> Option<&MemBlock> {
        board_value!(self, prg_ram_block, None, board => board.prg_ram_block())
    }

    pub fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        board_value!(self, prg_ram_block_mut, None, board => board.prg_ram_block_mut())
    }

    #[must_use]
    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn chr_ram_block(&self) -> Option<&MemBlock> {
        match self {
            Self::Nrom(board) => board.chr_ram_block(),
            Self::Discrete(board) => board.chr_ram_block(),
            Self::Mmc3(board) => board.chr_ram_block(),
            Self::Mmc1(board) => board.chr_ram_block(),
            Self::Fme7(board) => board.chr_ram_block(),
            Self::Vrc24(board) => board.chr_ram_block(),
            Self::N163(board) => board.chr_ram_block(),
            Self::Vrc6(board) => board.chr_ram_block(),
            Self::Fds(board) => board.chr_ram_block(),
            Self::Vrc7(board) => board.chr_ram_block(),
            Self::Mmc5(board) => board.chr_ram_block(),
            Self::Tier2(board) => board.chr_ram_block(),
            Self::Mmc24(_) => None,
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => None,
        }
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        match self {
            Self::Nrom(board) => board.chr_ram_block_mut(),
            Self::Discrete(board) => board.chr_ram_block_mut(),
            Self::Mmc3(board) => board.chr_ram_block_mut(),
            Self::Mmc1(board) => board.chr_ram_block_mut(),
            Self::Fme7(board) => board.chr_ram_block_mut(),
            Self::Vrc24(board) => board.chr_ram_block_mut(),
            Self::N163(board) => board.chr_ram_block_mut(),
            Self::Vrc6(board) => board.chr_ram_block_mut(),
            Self::Fds(board) => board.chr_ram_block_mut(),
            Self::Vrc7(board) => board.chr_ram_block_mut(),
            Self::Mmc5(board) => board.chr_ram_block_mut(),
            Self::Tier2(board) => board.chr_ram_block_mut(),
            Self::Mmc24(_) => None,
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => None,
        }
    }

    /// Battery-backed internal chip RAM (such as Namco 163 128-byte sound RAM).
    #[must_use]
    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn internal_battery_ram(&self) -> Option<&[u8]> {
        match self {
            Self::N163(board) if board.sound_ram_battery() => Some(board.sound_ram().as_slice()),
            Self::Nrom(_)
            | Self::Discrete(_)
            | Self::Mmc3(_)
            | Self::Mmc1(_)
            | Self::Fme7(_)
            | Self::Mmc24(_)
            | Self::Vrc24(_)
            | Self::N163(_)
            | Self::Vrc6(_)
            | Self::Fds(_)
            | Self::Vrc7(_)
            | Self::Mmc5(_) => None,
            Self::Tier2(board) => board.datach_memory().map(MemBlock::bytes),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => None,
        }
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) fn load_internal_battery_ram(&mut self, bytes: &[u8]) -> bool {
        match self {
            Self::N163(board) if board.sound_ram_battery() => {
                if let Ok(array) = bytes.try_into() {
                    board.load_sound_ram(array);
                    true
                } else {
                    false
                }
            }
            Self::Nrom(_)
            | Self::Discrete(_)
            | Self::Mmc3(_)
            | Self::Mmc1(_)
            | Self::Fme7(_)
            | Self::Mmc24(_)
            | Self::Vrc24(_)
            | Self::N163(_)
            | Self::Vrc6(_)
            | Self::Fds(_)
            | Self::Vrc7(_)
            | Self::Mmc5(_) => false,
            Self::Tier2(board) => board
                .datach_memory_mut()
                .is_some_and(|ram| ram.len() == bytes.len() && ram.write(0, bytes)),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => false,
        }
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) const fn has_vrc7_audio(&self) -> bool {
        match self {
            Self::Vrc7(board) => board.has_expansion_audio(),
            Self::Nrom(_)
            | Self::Discrete(_)
            | Self::Mmc3(_)
            | Self::Mmc1(_)
            | Self::Fme7(_)
            | Self::Mmc24(_)
            | Self::Vrc24(_)
            | Self::N163(_)
            | Self::Vrc6(_)
            | Self::Fds(_)
            | Self::Mmc5(_)
            | Self::Tier2(_) => false,
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => false,
        }
    }

    /// Program of the cartridge microcontroller (mapper 355).
    pub(super) fn mcu_rom(&self) -> Option<&[u8; top_cart::nes::tier2::MCU_ROM_BYTES]> {
        match self {
            Self::Tier2(board) => board.mcu_rom(),
            _ => None,
        }
    }

    pub(super) const fn has_ym2413_audio(&self) -> bool {
        matches!(self, Self::Tier2(board) if board.has_ym2413_audio())
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) fn extra_prg_ram_block(&self) -> Option<&MemBlock> {
        match self {
            Self::Mmc1(board) => board.extra_prg_ram_block(),
            Self::Mmc5(board) => board.extra_prg_ram_block(),
            Self::Nrom(_)
            | Self::Discrete(_)
            | Self::Mmc3(_)
            | Self::Fme7(_)
            | Self::Mmc24(_)
            | Self::Vrc24(_)
            | Self::N163(_)
            | Self::Vrc6(_)
            | Self::Fds(_)
            | Self::Vrc7(_) => None,
            Self::Tier2(board) => board.extra_prg_ram_block(),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => None,
        }
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) fn extra_prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        match self {
            Self::Mmc1(board) => board.extra_prg_ram_block_mut(),
            Self::Mmc5(board) => board.extra_prg_ram_block_mut(),
            Self::Nrom(_)
            | Self::Discrete(_)
            | Self::Mmc3(_)
            | Self::Fme7(_)
            | Self::Mmc24(_)
            | Self::Vrc24(_)
            | Self::N163(_)
            | Self::Vrc6(_)
            | Self::Fds(_)
            | Self::Vrc7(_) => None,
            Self::Tier2(board) => board.extra_prg_ram_block_mut(),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => None,
        }
    }

    pub(super) fn exram_block(&self) -> Option<&MemBlock> {
        if let Self::Mmc5(board) = self {
            Some(board.exram_block())
        } else if let Self::Tier2(board) = self {
            board.qtram().or_else(|| board.nametable_ram())
        } else {
            None
        }
    }

    pub(super) fn exram_block_mut(&mut self) -> Option<&mut MemBlock> {
        if let Self::Mmc5(board) = self {
            Some(board.exram_block_mut())
        } else if let Self::Tier2(board) = self {
            if board.qtram().is_some() {
                board.qtram_mut()
            } else {
                board.nametable_ram_mut()
            }
        } else {
            None
        }
    }

    pub(super) const fn fds(&self) -> Option<&FdsBoard> {
        if let Self::Fds(board) = self {
            Some(board)
        } else {
            None
        }
    }

    pub(super) const fn fds_mut(&mut self) -> Option<&mut FdsBoard> {
        if let Self::Fds(board) = self {
            Some(board)
        } else {
            None
        }
    }

    /// Immutable board wiring for the boot identity.
    #[must_use]
    pub fn board_identity_bytes(&self) -> Box<[u8]> {
        match self {
            Self::Nrom(_) => Box::from(NROM_IDENTITY),
            Self::Discrete(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Mmc3(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Mmc1(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Fme7(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Mmc24(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Vrc24(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::N163(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Vrc6(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Fds(board) => board.board_identity_bytes(),
            Self::Vrc7(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Mmc5(board) => Box::from(board.board_identity_bytes().as_slice()),
            Self::Tier2(board) => Box::from(board.board_identity_bytes().as_slice()),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => {
                Box::from(&b"test board"[..])
            }
        }
    }

    #[cfg(test)]
    pub(super) const fn nrom_identity_bytes() -> &'static [u8] {
        NROM_IDENTITY
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) fn cold_mirroring(&self) -> Mirroring {
        match self {
            Self::Discrete(board) => board.cold_mirroring(),
            Self::Mmc3(board) => board.cold_mirroring(),
            Self::Mmc1(board) => board.cold_mirroring(),
            Self::Nrom(board) => board.mirroring(),
            Self::Fme7(board) => board.cold_mirroring(),
            Self::Mmc24(board) => board.cold_mirroring(),
            Self::Vrc24(board) => board.cold_mirroring(),
            Self::N163(board) => board.cold_mirroring(),
            Self::Vrc6(board) => board.cold_mirroring(),
            Self::Fds(_) => FdsBoard::COLD_MIRRORING,
            Self::Vrc7(board) => board.cold_mirroring(),
            Self::Mmc5(board) => board.cold_mirroring(),
            Self::Tier2(board) => board.cold_mirroring(),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => self.mirroring(),
        }
    }

    #[must_use]
    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn save_state(&self) -> NesCartState {
        let mut state = NesCartState::cold_nrom();
        match self {
            Self::Discrete(board) => {
                state.kind = 1;
                state.discrete = board.save_state();
            }
            Self::Mmc3(board) => {
                state.kind = 2;
                state.mmc3 = board.save_state();
            }
            Self::Mmc1(board) => {
                state.kind = 3;
                state.mmc1 = board.save_state();
            }
            Self::Fme7(board) => {
                state.kind = 4;
                state.fme7 = board.save_state();
            }
            Self::Mmc24(board) => {
                state.kind = 5;
                state.mmc24 = board.save_state();
            }
            Self::Vrc24(board) => {
                state.kind = 6;
                state.vrc24 = board.save_state();
            }
            Self::N163(board) => {
                state.kind = 7;
                state.n163 = board.save_state();
            }
            Self::Vrc6(board) => {
                state.kind = 8;
                state.vrc6 = board.save_state();
            }
            Self::Fds(board) => {
                state.kind = 9;
                state.fds = board.save_state();
            }
            Self::Vrc7(board) => {
                state.kind = 10;
                state.vrc7 = board.save_state();
            }
            Self::Mmc5(board) => {
                state.kind = 11;
                state.mmc5 = board.save_state();
            }
            Self::Tier2(board) => {
                state.kind = 12;
                state.tier2 = board.save_state();
            }
            Self::Nrom(_) => {}
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => {}
        }
        state
    }

    /// Validate cartridge latches against the mounted variant and its chips.
    ///
    /// # Errors
    /// Refuses malformed state and incompatible cartridge tags or latches.
    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn validate_state(&self, state: &NesCartState) -> Result<(), StateError> {
        state.validate_structural()?;
        match (self, state.kind) {
            (Self::Discrete(board), 1) => board.validate_state(&state.discrete),
            (Self::Mmc3(board), 2) => board.validate_state(state.mmc3),
            (Self::Mmc1(board), 3) => board.validate_state(state.mmc1),
            (Self::Fme7(board), 4) => {
                board.validate_state(&state.fme7)?;
                if !board.has_expansion_audio() && state.sunsoft5b != Sunsoft5bState::cold() {
                    return Err(StateError::InvalidScalar);
                }
                Ok(())
            }
            (Self::Mmc24(board), 5) => board.validate_state(state.mmc24),
            (Self::Vrc24(board), 6) => board.validate_state(&state.vrc24),
            (Self::N163(board), 7) => board.validate_state(&state.n163),
            (Self::Vrc6(board), 8) => board.validate_state(&state.vrc6),
            (Self::Fds(board), 9) => board.validate_state(&state.fds),
            (Self::Vrc7(board), 10) => board.validate_state(&state.vrc7),
            (Self::Mmc5(board), 11) => board.validate_state(&state.mmc5),
            (Self::Tier2(board), 12) => board.validate_state(&state.tier2),
            (Self::Nrom(_), 0) => Ok(()),
            #[cfg(test)]
            (Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_), 0) => Ok(()),
            (
                Self::Nrom(_)
                | Self::Discrete(_)
                | Self::Mmc3(_)
                | Self::Mmc1(_)
                | Self::Fme7(_)
                | Self::Mmc24(_)
                | Self::Vrc24(_)
                | Self::N163(_)
                | Self::Vrc6(_)
                | Self::Fds(_)
                | Self::Vrc7(_)
                | Self::Mmc5(_)
                | Self::Tier2(_),
                _,
            ) => Err(StateError::InvalidScalar),
            #[cfg(test)]
            (Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_), _) => {
                Err(StateError::InvalidScalar)
            }
        }
    }

    /// Restore the cartridge latches.
    ///
    /// # Errors
    /// Refuses malformed state and incompatible cartridge tags or latches.
    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub fn load_state(&mut self, state: &NesCartState) -> Result<(), StateError> {
        self.validate_state(state)?;
        match self {
            Self::Discrete(board) => board.load_state(&state.discrete),
            Self::Mmc3(board) => board.load_state(state.mmc3),
            Self::Mmc1(board) => board.load_state(state.mmc1),
            Self::Fme7(board) => board.load_state(&state.fme7),
            Self::Mmc24(board) => board.load_state(state.mmc24),
            Self::Vrc24(board) => board.load_state(&state.vrc24),
            Self::N163(board) => board.load_state(&state.n163),
            Self::Vrc6(board) => board.load_state(&state.vrc6),
            Self::Fds(board) => board.load_state(&state.fds),
            Self::Vrc7(board) => board.load_state(&state.vrc7),
            Self::Mmc5(board) => board.load_state(&state.mmc5),
            Self::Tier2(board) => board.load_state(&state.tier2),
            Self::Nrom(_) => Ok(()),
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => Ok(()),
        }
    }

    #[cfg_attr(test, allow(clippy::match_same_arms))]
    pub(super) fn validate_expansion_sample(
        &self,
        sample: i16,
        state: &NesCartState,
    ) -> Result<(), StateError> {
        let valid = match self {
            Self::Vrc6(board) => sample == board.audio_sample_for_state(&state.vrc6),
            Self::Fds(_) => sample == state.fds.expansion_sample(),
            Self::Mmc5(board) => sample == board.audio_sample_for_state(&state.mmc5),
            Self::Fme7(board) => board.has_expansion_audio() || sample == 0,
            Self::Vrc7(board) => board.has_expansion_audio() || sample == 0,
            Self::Nrom(_) | Self::N163(_) => true,
            Self::Discrete(_) | Self::Mmc3(_) | Self::Mmc1(_) | Self::Mmc24(_) | Self::Vrc24(_) => {
                sample == 0
            }
            Self::Tier2(board) => board.has_ym2413_audio() || sample == 0,
            #[cfg(test)]
            Self::StandInMmc3(_) | Self::StandInMmc5(_) | Self::StandInFds(_) => true,
        };
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

macro_rules! dispatch_board {
    ($self:ident, $method:ident($($arg:ident),*)) => {
        match $self {
            Self::Nrom(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Discrete(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Mmc3(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Mmc1(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Fme7(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Mmc24(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Vrc24(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::N163(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Vrc6(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Fds(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Vrc7(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Mmc5(board) => NesBoardTrait::$method(board, $($arg),*),
            Self::Tier2(board) => NesBoardTrait::$method(board, $($arg),*),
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

    fn read_background(&mut self, addr14: u16, ciram: &[u8; 2048], m2_cycle: u64) -> u8 {
        dispatch_board!(self, read_background(addr14, ciram, m2_cycle))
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

    fn audio_sample(&self) -> Option<i16> {
        dispatch_board!(self, audio_sample())
    }

    fn peek_cpu(&self, addr: u16, open_bus: u8) -> CpuReadResult {
        dispatch_board!(self, peek_cpu(addr, open_bus))
    }

    fn prg_rom_len(&self) -> usize {
        dispatch_board!(self, prg_rom_len())
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        dispatch_board!(self, prg_rom_byte(offset))
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        dispatch_board!(self, prg_rom_offset(addr))
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        dispatch_board!(self, peek_ppu(addr14, ciram))
    }

    fn peek_sprite_pattern(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        dispatch_board!(self, peek_sprite_pattern(addr14, ciram))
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
