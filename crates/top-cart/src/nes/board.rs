// SPDX-License-Identifier: MPL-2.0
//! CPU and PPU pins at the NES cartridge boundary.
//!
//! See [S-NES-BOARD](super) §3 and ADR-0029 §6.1 for the pin and strobe contract.

#![deny(clippy::float_arithmetic)]

use top_state::{Pod, StateError};

use super::{
    discrete::DiscreteState,
    fds::FdsState,
    fme7::{Fme7State, Sunsoft5bState},
    mmc1::Mmc1State,
    mmc3::Mmc3State,
    mmc5::Mmc5State,
    mmc24::Mmc24State,
    n163::N163State,
    tier2::Tier2State,
    vrc6::Vrc6State,
    vrc7::Vrc7State,
    vrc24::Vrc24State,
};

/// Policy controlling optional `$6000–$7FFF` PRG-RAM on NROM carts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NromPrgRamPolicy {
    /// Allocate PRG-RAM only when declared by the iNES / NES 2.0 header.
    HeaderOnly = 0,
    /// Always provide 8 KiB PRG-RAM at `$6000–$7FFF` (for Blargg `$6000` test ROMs).
    Always8KiB = 1,
    /// Never map PRG-RAM at `$6000–$7FFF` (`$6000–$7FFF` returns open bus).
    Never = 2,
}

/// Nametable wiring. The first three discriminants are used by Core1 identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Mirroring {
    /// CIRAM A10 follows PPU A11.
    Horizontal = 0,
    /// CIRAM A10 follows PPU A10.
    Vertical = 1,
    /// Four independent 1 KiB nametables.
    FourScreen = 2,
    /// CIRAM A10 is low.
    OneScreenLow = 3,
    /// CIRAM A10 is high.
    OneScreenHigh = 4,
}

impl Mirroring {
    /// Decode a wire discriminant into a mirroring mode.
    #[must_use]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Horizontal),
            1 => Some(Self::Vertical),
            2 => Some(Self::FourScreen),
            3 => Some(Self::OneScreenLow),
            4 => Some(Self::OneScreenHigh),
            _ => None,
        }
    }
}

/// Direction of an externally visible CPU access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuBusOp {
    Read,
    Write,
}

/// Data pins driven by a board on a CPU read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuReadResult {
    Driven(u8),
    Partial { value: u8, mask: u8 },
    OpenBus,
}

impl CpuReadResult {
    /// Resolve the pins against the console's current CPU bus latch.
    #[must_use]
    pub const fn resolve(self, open_bus: u8) -> u8 {
        match self {
            Self::Driven(value) => value,
            Self::Partial { value, mask } => (value & mask) | (open_bus & !mask),
            Self::OpenBus => open_bus,
        }
    }
}

/// Value sent to a sibling expansion audio unit after a board access or tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioStrobe {
    WriteReg { addr: u16, value: u8 },
    Mmc5PcmRead { byte: u8 },
    TickM2 { m2_cycle: u64 },
}

/// Board operations dispatched over concrete boards by the console.
pub trait NesBoardTrait {
    /// Observe external CPU pins before decode. Read data is the incoming bus latch.
    fn observe_cpu(&mut self, _addr: u16, _op: CpuBusOp, _data: u8, _m2_cycle: u64) {}
    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        self.peek_cpu(addr, open_bus)
    }
    fn write_cpu(&mut self, _addr: u16, _value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        None
    }

    /// Observe an address drive independently of /RD and /WR, before mirroring.
    fn observe_ppu_addr(&mut self, _addr14: u16, _m2_cycle: u64) {}
    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        self.peek_ppu(addr14, ciram)
    }
    /// Background tile index or pattern plane. Attribute and sprite reads
    /// stay on the ordinary PPU bus.
    fn read_background(&mut self, addr14: u16, ciram: &[u8; 2048], m2_cycle: u64) -> u8 {
        self.read_ppu(addr14, ciram, m2_cycle)
    }
    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], m2_cycle: u64);

    fn tick_m2(&mut self, _m2_cycle: u64) {}
    fn irq_asserted(&self) -> bool {
        false
    }

    /// Take a pending strobe after a CPU read or M2 tick.
    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        None
    }

    /// Current board-scaled, signed Q15 expansion-audio stem, if the board
    /// synthesizes expansion audio.
    fn audio_sample(&self) -> Option<i16> {
        None
    }

    /// Inspect CPU data pins without changing board state.
    fn peek_cpu(&self, _addr: u16, _open_bus: u8) -> CpuReadResult {
        CpuReadResult::OpenBus
    }
    /// Physical PRG-ROM length in bytes, excluding container headers.
    fn prg_rom_len(&self) -> usize {
        0
    }

    /// Inspect a physical PRG-ROM byte without a CPU bus access.
    fn prg_rom_byte(&self, _offset: usize) -> Option<u8> {
        None
    }

    /// Map a CPU read address to the PRG-ROM byte currently driving it.
    fn prg_rom_offset(&self, _addr: u16) -> Option<usize> {
        None
    }

    /// Inspect a PPU byte without changing board state.
    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8;

    /// Inspect the pattern byte that a sprite fetch would return, without
    /// changing board state. Boards that bank sprites and background apart
    /// override it.
    fn peek_sprite_pattern(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        self.peek_ppu(addr14, ciram)
    }

    /// Whether current NVRAM differs from the last confirmed durable contents.
    fn nvram_dirty(&self) -> bool {
        false
    }
    /// Acknowledge persistence of the current NVRAM contents.
    fn clear_nvram_dirty(&mut self) {}
    fn mirroring(&self) -> Mirroring;
    /// Reset M2-driven board logic while retaining memory.
    fn reset_m2_only(&mut self) {}
}

/// Resolve a raw nametable address to an offset in the selected nametable RAM.
///
/// Four-screen wiring returns a flat 4 KiB offset. A Core1 four-screen board
/// receives the selected 2 KiB window of its legacy 4 KiB snapshot block.
#[must_use]
#[allow(
    clippy::cast_lossless,
    reason = "From<u16> for usize is not const on stable Rust"
)]
pub const fn ciram_index(addr14: u16, mirroring: Mirroring) -> usize {
    let offset = addr14 & 0x0fff;
    let index = match mirroring {
        Mirroring::Horizontal => ((offset & 0x0800) >> 1) | (offset & 0x03ff),
        Mirroring::Vertical => offset & 0x07ff,
        Mirroring::FourScreen => offset,
        Mirroring::OneScreenLow => offset & 0x03ff,
        Mirroring::OneScreenHigh => 0x0400 | (offset & 0x03ff),
    };
    index as usize
}

/// File chunk holding board-specific latch state.
pub const NESC_CHUNK: [u8; 4] = *b"NESC";
/// Cartridge layout including the tier-2 board continuation.
pub const NESC_VERSION: u16 = 13;

/// Cartridge continuation, tagged independently of the console's bus state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesCartState {
    /// 0 = NROM, 1 = discrete, 2 = mapper 4 or 206, 3 = mapper 1, 4 = mapper 69,
    /// 5 = mapper 9 or 10, 6 = `VRC2` or `VRC4`, 7 = Namco 163, 8 = `VRC6`, 9 = FDS,
    /// 10 = Konami `VRC7`, 11 = `MMC5`, 12 = tier-2.
    #[id(1)]
    pub kind: u8,
    #[id(2)]
    pub discrete: DiscreteState,
    #[id(3)]
    pub mmc3: Mmc3State,
    #[id(4)]
    pub mmc1: Mmc1State,
    #[id(5)]
    pub fme7: Fme7State,
    #[id(6)]
    pub mmc24: Mmc24State,
    #[id(7)]
    pub vrc24: Vrc24State,
    #[id(8)]
    pub n163: N163State,
    #[id(9)]
    pub sunsoft5b: Sunsoft5bState,
    #[id(10)]
    pub vrc6: Vrc6State,
    #[id(11)]
    pub fds: FdsState,
    #[id(12)]
    pub vrc7: Vrc7State,
    #[id(13)]
    pub mmc5: Mmc5State,
    #[id(14)]
    pub tier2: Tier2State,
}

impl NesCartState {
    /// Canonical continuation for a cartridge without latches.
    #[must_use]
    pub const fn cold_nrom() -> Self {
        Self {
            kind: 0,
            discrete: DiscreteState::cold(Mirroring::Horizontal),
            mmc3: Mmc3State::cold(Mirroring::Horizontal),
            mmc1: Mmc1State::cold(),
            fme7: Fme7State::cold(Mirroring::Vertical),
            mmc24: Mmc24State::cold(Mirroring::Horizontal),
            vrc24: Vrc24State::cold(Mirroring::Horizontal),
            n163: N163State::cold(Mirroring::Vertical),
            sunsoft5b: Sunsoft5bState::cold(),
            vrc6: Vrc6State::cold(Mirroring::Horizontal),
            fds: FdsState::cold(),
            vrc7: Vrc7State::cold(Mirroring::Vertical),
            mmc5: Mmc5State::cold(Mirroring::Vertical),
            tier2: Tier2State::cold(),
        }
    }

    /// Validate the tag and board-independent shape.
    ///
    /// # Errors
    /// Refuses unknown kinds, invalid latches and noncanonical inactive boards.
    pub fn validate_structural(&self) -> Result<(), StateError> {
        let cold = Self::cold_nrom();
        let mut inactive = *self;
        inactive.kind = 0;
        let valid = match self.kind {
            0 => true,
            1 => {
                inactive.discrete = cold.discrete;
                Mirroring::from_u8(self.discrete.mirroring).is_some()
            }
            2 => {
                inactive.mmc3 = cold.mmc3;
                self.mmc3.valid_shape()
            }
            3 => {
                inactive.mmc1 = cold.mmc1;
                self.mmc1.validate().is_ok()
            }
            4 => {
                inactive.fme7 = cold.fme7;
                inactive.sunsoft5b = cold.sunsoft5b;
                self.fme7.is_valid() && self.sunsoft5b.has_sunsoft_5b_tag()
            }
            5 => {
                inactive.mmc24 = cold.mmc24;
                self.mmc24.is_structurally_valid()
            }
            6 => {
                inactive.vrc24 = cold.vrc24;
                self.vrc24.valid_shape()
            }
            7 => {
                inactive.n163 = cold.n163;
                self.n163.valid_shape()
            }
            8 => {
                inactive.vrc6 = cold.vrc6;
                self.vrc6.valid_shape()
            }
            9 => {
                inactive.fds = cold.fds;
                self.fds.valid_shape()
            }
            10 => {
                inactive.vrc7 = cold.vrc7;
                self.vrc7.valid_shape()
            }
            11 => {
                inactive.mmc5 = cold.mmc5;
                self.mmc5.valid_shape()
            }
            12 => {
                inactive.tier2 = cold.tier2;
                self.tier2.valid_shape()
            }
            _ => false,
        };
        if valid && inactive == cold {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
