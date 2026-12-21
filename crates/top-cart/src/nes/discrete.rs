// SPDX-License-Identifier: MPL-2.0
//! Tier-1 discrete NES cartridge boards (S-NES-BOARD §§3, 4, 6.3, 6.4, 6.6, 6.9–6.12).
//!
//! # Register map
//!
//! - UxROM, CNROM, AxROM, Color Dreams, BNROM, and GxROM latch on ROM writes.
//! - NINA-001 writes PRG and separate 4 KiB CHR selectors at $7FFD–$7FFF.
//! - BF9093 latches PRG on ROM writes. BF9097 splits the ROM write aperture
//!   at $C000 between mirroring and PRG selection.
//!
//! # Quirks
//!
//! 1. ROM write conflicts sample the old PRG mapping before committing the latch.
//! 2. NINA-001 register writes also store the original CPU byte in PRG-RAM.
//! 3. Cold latches and RAM start deterministically. M2-only reset retains both.
//!
//! # Known unknowns and references
//!
//! See [S-NES-BOARD](super) and U-1143 (contention), U-1145 (BF9097 decode
//! and polarity), and U-1147 (cold latches and reset retention).

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_16K: usize = 0x4000;
const PRG_32K: usize = 0x8000;
const CHR_4K: usize = 0x1000;
const CHR_8K: usize = 0x2000;
const PRG_RAM_8K: usize = 0x2000;

/// Resolved wiring variant, including variants that share a mapper number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DiscreteVariant {
    Uxrom = 0,
    Cnrom = 1,
    Axrom = 2,
    ColorDreams = 3,
    Bnrom = 4,
    Nina001 = 5,
    Gxrom = 6,
    Bf9093 = 7,
    Bf9097 = 8,
}

impl DiscreteVariant {
    pub(super) const fn mapper(self) -> u8 {
        match self {
            Self::Uxrom => 2,
            Self::Cnrom => 3,
            Self::Axrom => 7,
            Self::ColorDreams => 11,
            Self::Bnrom | Self::Nina001 => 34,
            Self::Gxrom => 66,
            Self::Bf9093 | Self::Bf9097 => 71,
        }
    }

    pub(super) const fn controls_mirroring(self) -> bool {
        matches!(self, Self::Axrom | Self::Bf9097)
    }

    const fn prg_geometry(self) -> (usize, usize) {
        match self {
            Self::Uxrom => (PRG_16K, 256),
            Self::Cnrom => (PRG_16K, 2),
            Self::Axrom | Self::ColorDreams => (PRG_32K, 16),
            Self::Bnrom => (PRG_32K, 256),
            Self::Nina001 => (PRG_32K, 2),
            Self::Gxrom => (PRG_32K, 4),
            Self::Bf9093 | Self::Bf9097 => (PRG_16K, 32),
        }
    }

    const fn chr_geometry(self) -> (usize, usize) {
        match self {
            Self::Uxrom => (CHR_8K, 1),
            Self::Cnrom => (CHR_8K, 256),
            Self::Axrom | Self::Bnrom | Self::Bf9093 | Self::Bf9097 => (CHR_8K, 0),
            Self::ColorDreams => (CHR_8K, 16),
            Self::Nina001 => (CHR_4K, 32),
            Self::Gxrom => (CHR_8K, 4),
        }
    }

    const fn max_chr_ram_banks(self) -> usize {
        match self {
            Self::Cnrom | Self::Nina001 | Self::Gxrom => 0,
            Self::ColorDreams => 16,
            _ => 1,
        }
    }

    const fn has_conflict_latch(self) -> bool {
        !matches!(self, Self::Nina001 | Self::Bf9093 | Self::Bf9097)
    }
}

/// Resolved configuration for raw discrete PRG and CHR chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscreteConfig {
    pub variant: DiscreteVariant,
    pub submapper: u8,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub battery: bool,
    pub bus_conflicts: bool,
    pub payload_sha256: [u8; 32],
}

impl DiscreteConfig {
    const fn cold_mirroring(self) -> Mirroring {
        match self.variant {
            DiscreteVariant::Axrom => Mirroring::OneScreenLow,
            DiscreteVariant::Bf9097 => Mirroring::OneScreenHigh,
            DiscreteVariant::Nina001 => Mirroring::Horizontal,
            _ => self.mirroring,
        }
    }
}

/// Geometry or wiring that the discrete board cannot represent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscreteLoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Trainer,
    BusConflicts,
}

/// Normalized bank indices and current nametable wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct DiscreteState {
    #[id(1)]
    pub prg_bank: u8,
    #[id(2)]
    pub chr_bank_0: u8,
    #[id(3)]
    pub chr_bank_1: u8,
    #[id(4)]
    pub mirroring: u8,
}

impl DiscreteState {
    pub(super) const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_bank: 0,
            chr_bank_0: 0,
            chr_bank_1: 0,
            mirroring: mirroring as u8,
        }
    }
}

/// A discrete cartridge and its current latch and RAM contents.
pub struct DiscreteBoard {
    config: DiscreteConfig,
    state: DiscreteState,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
}

impl DiscreteBoard {
    /// Mount raw ROM chips and initialize the cartridge's latches and RAM.
    ///
    /// # Errors
    /// Refuses incompatible ROM or RAM geometry, trainers and conflict wiring.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: DiscreteConfig,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, DiscreteLoadError> {
        let variant = config.variant;
        let (unit, limit) = variant.prg_geometry();
        if prg_rom.is_empty() || prg_rom.len() > unit * limit || !prg_rom.len().is_multiple_of(unit)
        {
            return Err(DiscreteLoadError::PrgRom);
        }
        let (unit, limit) = variant.chr_geometry();
        if chr_rom.len() > unit * limit || !chr_rom.len().is_multiple_of(unit) {
            return Err(DiscreteLoadError::ChrRom);
        }
        if chr_rom.is_empty() && variant.max_chr_ram_banks() == 0 {
            return Err(DiscreteLoadError::ChrRom);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (1..=variant.max_chr_ram_banks()).contains(&(config.chr_ram_len / CHR_8K))
                && config.chr_ram_len.is_multiple_of(CHR_8K)
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(DiscreteLoadError::ChrRam);
        }
        if config.prg_ram_len > PRG_RAM_8K
            || (variant == DiscreteVariant::Nina001 && config.prg_ram_len != PRG_RAM_8K)
        {
            return Err(DiscreteLoadError::PrgRam);
        }
        if config.bus_conflicts && !variant.has_conflict_latch() {
            return Err(DiscreteLoadError::BusConflicts);
        }

        let prg_class = if config.battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut prg_ram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let ram = prg_ram.as_mut().filter(|ram| ram.len() == PRG_RAM_8K);
            if !ram.is_some_and(|ram| ram.write(0x1000, trainer)) {
                return Err(DiscreteLoadError::Trainer);
            }
        }
        let confirmed_prg_ram = prg_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));
        Ok(Self {
            config,
            state: DiscreteState::cold(config.cold_mirroring()),
            prg_rom,
            chr_rom,
            prg_ram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
        })
    }

    #[must_use]
    pub const fn config(&self) -> DiscreteConfig {
        self.config
    }

    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.config.payload_sha256
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg_rom.len()
    }

    #[must_use]
    pub fn chr_len(&self) -> usize {
        self.chr_rom.len()
    }

    #[must_use]
    pub const fn prg_ram_len(&self) -> usize {
        self.config.prg_ram_len
    }

    #[must_use]
    pub const fn chr_ram_len(&self) -> usize {
        self.config.chr_ram_len
    }

    #[must_use]
    pub const fn battery(&self) -> bool {
        self.config.battery
    }

    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        self.prg_ram.as_ref()
    }

    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.prg_ram.as_mut()
    }

    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        self.chr_ram.as_ref()
    }

    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.chr_ram.as_mut()
    }

    /// Immutable wiring and the revision of the deterministic latch boot policy.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 7] {
        [
            b'D',
            1,
            self.config.variant.mapper(),
            self.config.submapper,
            self.config.variant as u8,
            self.config.cold_mirroring() as u8,
            u8::from(self.config.bus_conflicts),
        ]
    }

    /// Mirroring at power-on, independent of the current bank and mirror latches.
    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.cold_mirroring()
    }

    #[must_use]
    pub const fn save_state(&self) -> DiscreteState {
        self.state
    }

    /// Restore the cartridge latches.
    ///
    /// # Errors
    /// Refuses selectors or mirroring that this cartridge cannot latch.
    pub fn load_state(&mut self, state: &DiscreteState) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        Ok(())
    }

    /// Check that the supplied state could be latched on this cartridge.
    ///
    /// # Errors
    /// Returns an invalid-scalar error for unrepresentable latches.
    pub fn validate_state(&self, state: &DiscreteState) -> Result<(), StateError> {
        use DiscreteVariant::{
            Axrom, Bf9093, Bf9097, Bnrom, Cnrom, ColorDreams, Gxrom, Nina001, Uxrom,
        };
        let variant = self.config.variant;
        let prg_count = self.prg_bank_count().min(match variant {
            Cnrom => 1,
            ColorDreams => 4,
            _ => 256,
        });
        let chr_count = self.chr_bank_count().min(match variant {
            Cnrom => 256,
            ColorDreams | Nina001 => 16,
            Gxrom => 4,
            Uxrom | Axrom | Bnrom | Bf9093 | Bf9097 => 1,
        });
        let chr_upper_count = if variant == Nina001 { chr_count } else { 1 };
        let mirror_valid = if variant.controls_mirroring() {
            matches!(
                Mirroring::from_u8(state.mirroring),
                Some(Mirroring::OneScreenLow | Mirroring::OneScreenHigh)
            )
        } else {
            state.mirroring == self.config.cold_mirroring() as u8
        };
        if usize::from(state.prg_bank) >= prg_count
            || usize::from(state.chr_bank_0) >= chr_count
            || usize::from(state.chr_bank_1) >= chr_upper_count
            || !mirror_valid
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn prg_bank_count(&self) -> usize {
        self.prg_len() / self.config.variant.prg_geometry().0
    }

    fn chr_bank_count(&self) -> usize {
        self.chr_len().max(self.chr_ram_len()) / self.config.variant.chr_geometry().0
    }

    fn prg_offset(&self, addr: u16) -> usize {
        let offset = usize::from(addr - 0x8000);
        let bank = usize::from(self.state.prg_bank);
        match self.config.variant {
            DiscreteVariant::Uxrom | DiscreteVariant::Bf9093 | DiscreteVariant::Bf9097 => {
                if addr < 0xc000 {
                    bank * PRG_16K + offset
                } else {
                    self.prg_len() - PRG_16K + (offset & (PRG_16K - 1))
                }
            }
            DiscreteVariant::Cnrom => offset % self.prg_len(),
            _ => bank * PRG_32K + offset,
        }
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let offset = usize::from(addr);
        if self.config.variant == DiscreteVariant::Nina001 {
            let bank = if addr < 0x1000 {
                self.state.chr_bank_0
            } else {
                self.state.chr_bank_1
            };
            usize::from(bank) * CHR_4K + (offset & (CHR_4K - 1))
        } else {
            usize::from(self.state.chr_bank_0) * CHR_8K + offset
        }
    }

    fn mirror_single_screen(&mut self, upper: bool) {
        self.state.mirroring = if upper {
            Mirroring::OneScreenHigh
        } else {
            Mirroring::OneScreenLow
        } as u8;
    }

    fn write_register(&mut self, addr: u16, value: u8) {
        let prg_count = self.prg_bank_count();
        let chr_count = self.chr_bank_count();
        match self.config.variant {
            DiscreteVariant::Uxrom | DiscreteVariant::Bnrom | DiscreteVariant::Bf9093 => {
                self.state.prg_bank = bank_index(value, prg_count);
            }
            DiscreteVariant::Cnrom => self.state.chr_bank_0 = bank_index(value, chr_count),
            DiscreteVariant::Axrom => {
                self.state.prg_bank = bank_index(value & 0x0f, prg_count);
                self.mirror_single_screen(value & 0x10 != 0);
            }
            DiscreteVariant::ColorDreams => {
                self.state.prg_bank = bank_index(value & 0x03, prg_count);
                self.state.chr_bank_0 = bank_index(value >> 4, chr_count);
            }
            DiscreteVariant::Nina001 => match addr {
                0x7ffd => self.state.prg_bank = bank_index(value & 1, prg_count),
                0x7ffe => self.state.chr_bank_0 = bank_index(value & 0x0f, chr_count),
                0x7fff => self.state.chr_bank_1 = bank_index(value & 0x0f, chr_count),
                _ => {}
            },
            DiscreteVariant::Gxrom => {
                self.state.prg_bank = bank_index((value >> 4) & 0x03, prg_count);
                self.state.chr_bank_0 = bank_index(value & 0x03, chr_count);
            }
            DiscreteVariant::Bf9097 => {
                if addr >= 0xc000 {
                    self.state.prg_bank = bank_index(value, prg_count);
                } else {
                    self.mirror_single_screen(value & 0x10 == 0);
                }
            }
        }
    }
}

fn bank_index(value: u8, count: usize) -> u8 {
    // When the chip has all 256 banks, every latch value is already in range.
    u8::try_from(count).map_or(value, |count| value % count)
}

fn ram_block(key: u8, class: MemClass, len: usize) -> Option<MemBlock> {
    (len != 0).then(|| {
        MemBlock::new(
            MemId {
                path: CART_MEM_PATH,
                key,
            },
            class,
            len,
        )
    })
}

impl NesBoardTrait for DiscreteBoard {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        if (0x6000..=0x7fff).contains(&addr) {
            if let Some(ram) = &mut self.prg_ram {
                let offset = usize::from(addr - 0x6000) % ram.len();
                let written = ram.set(offset, value);
                debug_assert!(written);
            }
            if self.config.variant == DiscreteVariant::Nina001 {
                self.write_register(addr, value);
            }
        } else if addr >= 0x8000 && self.config.variant != DiscreteVariant::Nina001 {
            let effective = if self.config.bus_conflicts {
                value & self.prg_rom[self.prg_offset(addr)]
            } else {
                value
            };
            self.write_register(addr, effective);
        }
        None
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let offset = self.chr_offset(addr14);
            if let Some(ram) = &mut self.chr_ram {
                let written = ram.set(offset, value);
                debug_assert!(written);
            }
        } else {
            ciram[ciram_index(addr14, self.mirroring()) & 0x07ff] = value;
        }
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        (addr >= 0x8000)
            .then(|| self.prg_offset(addr))
            .filter(|&offset| offset < self.prg_rom_len())
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        let byte = match addr {
            0x6000..=0x7fff => self
                .prg_ram
                .as_ref()
                .and_then(|ram| ram.get(usize::from(addr - 0x6000) % ram.len())),
            0x8000..=0xffff => self.prg_rom.get(self.prg_offset(addr)).copied(),
            _ => None,
        };
        byte.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 >= 0x2000 {
            return ciram[ciram_index(addr14, self.mirroring()) & 0x07ff];
        }
        let offset = self.chr_offset(addr14);
        if let Some(ram) = &self.chr_ram {
            ram.get(offset).unwrap_or(0)
        } else {
            self.chr_rom.get(offset).copied().unwrap_or(0)
        }
    }

    fn nvram_dirty(&self) -> bool {
        self.confirmed_prg_ram
            .as_deref()
            .zip(self.prg_ram.as_ref())
            .is_some_and(|(confirmed, current)| confirmed != current.bytes())
    }

    fn clear_nvram_dirty(&mut self) {
        if let Some((confirmed, current)) = self
            .confirmed_prg_ram
            .as_deref_mut()
            .zip(self.prg_ram.as_ref())
        {
            confirmed.copy_from_slice(current.bytes());
        }
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::from_u8(self.state.mirroring).unwrap_or(self.config.mirroring)
    }
}
