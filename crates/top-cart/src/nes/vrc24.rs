// SPDX-License-Identifier: MPL-2.0
//! Konami `VRC2` and `VRC4` cartridge boards (mappers 21, 22, 23 and 25).
//!
//! # Register map
//!
//! PCB wiring translates two CPU address lines to chip register bits 0 and 1.
//! The following addresses are canonical, after that translation.
//!
//! | Address | Latch |
//! | --- | --- |
//! | `$6000–$7FFF` | PRG-RAM, or the `VRC2` Microwire bit at `$6000–$6FFF` |
//! | `$8000–$8003`, `$A000–$A003` | Two 5-bit PRG bank selectors |
//! | `$9000–$9003` | Mirroring on `VRC2`. On `VRC4`, the upper pair controls PRG swap and WRAM |
//! | `$B000–$E003` | Low and high portions of eight CHR selectors |
//! | `$F000–$F003` | `VRC4` IRQ reload low, reload high, control and acknowledge |
//!
//! # Quirks
//!
//! 1. Submapper 0 on mappers 21, 23 and 25 ORs the two candidate pin wirings
//!    (inferred fallback). Mapper 22 drops the low bit of each CHR selector.
//! 2. `VRC2` has 8-bit CHR selectors, two-way mirroring and no IRQ. Without WRAM,
//!    its Microwire latch drives only CPU D0. `VRC4` adds a ninth CHR bit,
//!    two single-screen modes and a swap of the `$8000` and `$C000` banks.
//! 3. The IRQ clocks every M2 in cycle mode. Scanline mode subtracts three
//!    from a 341-dot prescaler per M2 and carries its remainder across clocks.
//!    Acknowledge copies the after-ack enable without reloading the divider.
//! 4. PRG and CHR latches retain the written bank bits. Reads wrap to chip size
//!    after applying the `VRC2a` shift, so snapshots keep the original latch bits.
//!
//! # Known unknowns
//!
//! `U-1144` tracks the retail WRAM gate wiring and Microwire behavior.
//! WRAM starts enabled and explicit `VRC4` PRG-control writes drive its gate.
//! `U-1147` tracks cold power and reset. Soft reset retains the board latches.
//!
//! # References
//!
//! - `crates/top-cart/src/nes/mod.rs:167-187,934-996` (`S-NES-BOARD`, consensus).
//! - `docs/adr/0029-nes-family.md:230` (IRQ timing witness).
//! - `docs/unknowns/U-1144-nes-vrc2-vrc4-wram-enable-microwire-and-poweron.md`.
//! - `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x400;
const IRQ_PERIOD: u16 = 341;
const IRQ_AFTER_ACK: u8 = 1;
const IRQ_ENABLE: u8 = 2;
const IRQ_CYCLE_MODE: u8 = 4;
const WRAM_ENABLE: u8 = 1;
const PRG_SWAP: u8 = 2;

/// Chip revision and PCB pin assignment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Vrc24Variant {
    Vrc4a,
    Vrc4b,
    Vrc4c,
    Vrc4d,
    Vrc4e,
    Vrc4f,
    Vrc2a,
    Vrc2b,
    Vrc2c,
    Legacy21,
    Legacy23,
    Legacy25,
}

impl Vrc24Variant {
    /// Resolve a supported mapper and submapper pair.
    #[must_use]
    pub const fn from_mapper(mapper: u16, submapper: u8) -> Option<Self> {
        Some(match (mapper, submapper) {
            (21, 0) => Self::Legacy21,
            (21, 1) => Self::Vrc4a,
            (21, 2) => Self::Vrc4c,
            (22, 0) => Self::Vrc2a,
            (23, 0) => Self::Legacy23,
            (23, 1) => Self::Vrc4f,
            (23, 2) => Self::Vrc4e,
            (23, 3) => Self::Vrc2b,
            (25, 0) => Self::Legacy25,
            (25, 1) => Self::Vrc4b,
            (25, 2) => Self::Vrc4d,
            (25, 3) => Self::Vrc2c,
            _ => return None,
        })
    }

    const fn pin_masks(self) -> [u8; 2] {
        match self {
            Self::Vrc4a => [0x02, 0x04],
            Self::Vrc4c => [0x40, 0x80],
            Self::Vrc4b | Self::Vrc2a | Self::Vrc2c => [0x02, 0x01],
            Self::Vrc4f | Self::Vrc2b => [0x01, 0x02],
            Self::Vrc4d => [0x08, 0x04],
            Self::Vrc4e => [0x04, 0x08],
            Self::Legacy21 => [0x42, 0x84],
            Self::Legacy23 => [0x05, 0x0a],
            Self::Legacy25 => [0x0a, 0x05],
        }
    }

    /// Whether this variant includes the `VRC4` IRQ counter and extended features.
    #[must_use]
    pub const fn has_irq(self) -> bool {
        !matches!(self, Self::Vrc2a | Self::Vrc2b | Self::Vrc2c)
    }

    const fn chr_shift(self) -> u8 {
        if matches!(self, Self::Vrc2a) { 1 } else { 0 }
    }

    pub(super) const fn chr_rom_limit(self) -> usize {
        match self {
            Self::Vrc2a => 128 * CHR_BANK_BYTES,
            Self::Vrc2b | Self::Vrc2c => 256 * CHR_BANK_BYTES,
            _ => 512 * CHR_BANK_BYTES,
        }
    }

    pub(super) const fn supports_mirroring(self, mirroring: Mirroring) -> bool {
        match mirroring {
            Mirroring::Vertical | Mirroring::Horizontal => true,
            Mirroring::OneScreenLow | Mirroring::OneScreenHigh => self.has_irq(),
            Mirroring::FourScreen => false,
        }
    }

    fn register(self, addr: u16) -> u16 {
        let [a0, a1] = self.pin_masks().map(u16::from);
        (addr & 0xf000) | (u16::from(addr & a1 != 0) << 1) | u16::from(addr & a0 != 0)
    }
}

/// Resolved ROM, RAM and PCB wiring for a `VRC2` or `VRC4` cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vrc24Config {
    pub variant: Vrc24Variant,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub battery: bool,
    pub payload_sha256: [u8; 32],
}

/// Geometry refused by the cartridge constructor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vrc24LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Mapper registers, including the IRQ divider remainder at the saved cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc24State {
    #[id(1)]
    pub prg_banks: [u8; 2],
    #[id(2)]
    pub chr_banks: [u16; 8],
    #[id(3)]
    pub mirroring: u8,
    #[id(4)]
    pub prg_control: u8,
    #[id(5)]
    pub microwire: u8,
    #[id(6)]
    pub irq_reload: u8,
    #[id(7)]
    pub irq_counter: u8,
    #[id(8)]
    pub irq_control: u8,
    #[id(9)]
    pub irq_prescaler: u16,
    #[id(10)]
    pub irq_pending: bool,
}

impl Vrc24State {
    pub(super) const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_banks: [0; 2],
            chr_banks: [0; 8],
            mirroring: mirroring as u8,
            prg_control: WRAM_ENABLE,
            microwire: 0,
            irq_reload: 0,
            irq_counter: 0,
            irq_control: 0,
            irq_prescaler: 0,
            irq_pending: false,
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        matches!(
            Mirroring::from_u8(self.mirroring),
            Some(
                Mirroring::Vertical
                    | Mirroring::Horizontal
                    | Mirroring::OneScreenLow
                    | Mirroring::OneScreenHigh
            )
        ) && self.prg_banks.iter().all(|&bank| bank <= 0x1f)
            && self.chr_banks.iter().all(|&bank| bank <= 0x1ff)
            && self.prg_control <= 3
            && self.microwire <= 1
            && self.irq_control <= 7
            && self.irq_prescaler <= IRQ_PERIOD
            && (!self.irq_pending || self.irq_control & IRQ_ENABLE != 0)
    }
}

/// Mounted Konami cartridge and its current continuation.
pub struct Vrc24Board {
    config: Vrc24Config,
    state: Vrc24State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
}

impl Vrc24Board {
    /// Mount the chip contents and initialize the cartridge registers.
    ///
    /// # Errors
    /// Refuses incompatible ROM or RAM sizes, mirroring or a trainer without backing RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Vrc24Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Vrc24LoadError> {
        if !(4 * PRG_BANK_BYTES..=32 * PRG_BANK_BYTES).contains(&prg_rom.len())
            || !prg_rom.len().is_multiple_of(PRG_BANK_BYTES)
        {
            return Err(Vrc24LoadError::PrgRom);
        }
        if chr_rom.len() > config.variant.chr_rom_limit()
            || !chr_rom.len().is_multiple_of(CHR_BANK_BYTES)
        {
            return Err(Vrc24LoadError::ChrRom);
        }
        if config.prg_ram_len > PRG_BANK_BYTES {
            return Err(Vrc24LoadError::PrgRam);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (8 * CHR_BANK_BYTES..=256 * CHR_BANK_BYTES).contains(&config.chr_ram_len)
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(Vrc24LoadError::ChrRam);
        }
        if !config.variant.supports_mirroring(config.mirroring) {
            return Err(Vrc24LoadError::Mirroring);
        }
        let prg_class = if config.battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut prg_ram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let ram = prg_ram
                .as_mut()
                .filter(|ram| ram.len() >= trainer.len())
                .ok_or(Vrc24LoadError::Trainer)?;
            for (index, &value) in trainer.iter().enumerate() {
                let offset = (0x1000 + index) % ram.len();
                let _ = ram.set(offset, value);
            }
        }
        let confirmed_prg_ram = prg_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));
        Ok(Self {
            config,
            state: Vrc24State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
        })
    }

    #[must_use]
    pub const fn config(&self) -> Vrc24Config {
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

    /// Stable boot identity for the effective pinout, chip and cold defaults.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 9] {
        let variant = self.config.variant;
        let [a0, a1] = variant.pin_masks();
        [
            b'V',
            b'R',
            b'C',
            1, // Board policy revision.
            a0,
            a1,
            u8::from(variant.has_irq()),
            variant.chr_shift(),
            self.config.mirroring as u8,
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Vrc24State {
        self.state
    }

    /// Restore the register continuation.
    ///
    /// # Errors
    /// Refuses values outside the mounted chip's register set.
    pub fn load_state(&mut self, state: &Vrc24State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        Ok(())
    }

    /// Validate the register continuation for this cartridge.
    ///
    /// # Errors
    /// Refuses malformed registers and state for absent chip features.
    pub fn validate_state(&self, state: &Vrc24State) -> Result<(), StateError> {
        let variant = self.config.variant;
        let valid_variant = if variant.has_irq() {
            state.microwire == 0
        } else {
            state.chr_banks.iter().all(|&bank| bank <= 0xff)
                && state.prg_control == WRAM_ENABLE
                && (self.prg_ram.is_none() || state.microwire == 0)
                && state.irq_reload == 0
                && state.irq_counter == 0
                && state.irq_control == 0
                && state.irq_prescaler == 0
                && !state.irq_pending
        };
        if valid_variant
            && state.valid_shape()
            && Mirroring::from_u8(state.mirroring)
                .is_some_and(|mirroring| variant.supports_mirroring(mirroring))
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn prg_offset(&self, addr: u16) -> usize {
        let banks = self.prg_rom.len() / PRG_BANK_BYTES;
        let swap = self.state.prg_control & PRG_SWAP != 0;
        let bank = match (addr >> 13, swap) {
            (4, false) | (6, true) => usize::from(self.state.prg_banks[0]) % banks,
            (5, _) => usize::from(self.state.prg_banks[1]) % banks,
            (4 | 6, _) => banks - 2,
            _ => banks - 1,
        };
        bank * PRG_BANK_BYTES + (usize::from(addr) & (PRG_BANK_BYTES - 1))
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let bank = self.state.chr_banks[usize::from(addr) / CHR_BANK_BYTES];
        let index = usize::from(bank >> self.config.variant.chr_shift());
        let len = self.chr_rom.len().max(self.config.chr_ram_len);
        (index * CHR_BANK_BYTES + (usize::from(addr) & (CHR_BANK_BYTES - 1))) % len
    }

    fn write_register(&mut self, reg: u16, value: u8) {
        let has_irq = self.config.variant.has_irq();
        match reg {
            0x8000..=0x8003 => self.state.prg_banks[0] = value & 0x1f,
            0x9000..=0x9003 => {
                if has_irq && reg & 2 != 0 {
                    self.state.prg_control = value & (PRG_SWAP | WRAM_ENABLE);
                } else {
                    let mask = if has_irq { 3 } else { 1 };
                    let mode = match value & mask {
                        0 => Mirroring::Vertical,
                        1 => Mirroring::Horizontal,
                        2 => Mirroring::OneScreenLow,
                        _ => Mirroring::OneScreenHigh,
                    };
                    self.state.mirroring = mode as u8;
                }
            }
            0xa000..=0xa003 => self.state.prg_banks[1] = value & 0x1f,
            0xb000..=0xe003 => {
                let index = usize::from(((reg >> 12) - 0x0b) * 2 + ((reg >> 1) & 1));
                let bank = &mut self.state.chr_banks[index];
                let high_mask = if has_irq { 0x1f } else { 0x0f };
                *bank = if reg & 1 == 0 {
                    (*bank & 0x1f0) | u16::from(value & 0x0f)
                } else {
                    (*bank & 0x0f) | (u16::from(value & high_mask) << 4)
                };
            }
            0xf000..=0xf003 if has_irq => self.write_irq(reg & 3, value),
            _ => {}
        }
    }

    fn write_irq(&mut self, select: u16, value: u8) {
        let state = &mut self.state;
        match select {
            0 => state.irq_reload = (state.irq_reload & 0xf0) | (value & 0x0f),
            1 => state.irq_reload = (state.irq_reload & 0x0f) | (value << 4),
            2 => {
                state.irq_control = value & (IRQ_AFTER_ACK | IRQ_ENABLE | IRQ_CYCLE_MODE);
                state.irq_pending = false;
                if value & IRQ_ENABLE != 0 {
                    state.irq_counter = state.irq_reload;
                    state.irq_prescaler = IRQ_PERIOD;
                }
            }
            _ => {
                state.irq_pending = false;
                state.irq_control =
                    (state.irq_control & !IRQ_ENABLE) | ((state.irq_control & IRQ_AFTER_ACK) << 1);
            }
        }
    }

    /// Whether the cartridge WRAM gate is open.
    #[must_use]
    pub const fn wram_enabled(&self) -> bool {
        self.state.prg_control & WRAM_ENABLE != 0
    }

    fn has_microwire(&self, addr: u16) -> bool {
        !self.config.variant.has_irq() && self.prg_ram.is_none() && addr <= 0x6fff
    }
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

impl NesBoardTrait for Vrc24Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x6000..=0x7fff => {
                if self.has_microwire(addr) {
                    self.state.microwire = value & 1;
                } else if self.wram_enabled()
                    && let Some(ram) = &mut self.prg_ram
                {
                    let offset = usize::from(addr - 0x6000) % ram.len();
                    let _ = ram.set(offset, value);
                }
            }
            0x8000..=0xffff => self.write_register(self.config.variant.register(addr), value),
            _ => {}
        }
        None
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 >= 0x2000 {
            ciram[ciram_index(addr14, self.mirroring())] = value;
        } else {
            let offset = self.chr_offset(addr14);
            if let Some(ram) = &mut self.chr_ram {
                let _ = ram.set(offset, value);
            }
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
            0x6000..=0x7fff if self.has_microwire(addr) => {
                return CpuReadResult::Partial {
                    value: self.state.microwire,
                    mask: 1,
                };
            }
            0x6000..=0x7fff if self.wram_enabled() => self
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
            return ciram[ciram_index(addr14, self.mirroring())];
        }
        let offset = self.chr_offset(addr14);
        if let Some(ram) = &self.chr_ram {
            ram.get(offset).unwrap_or(0)
        } else {
            self.chr_rom.get(offset).copied().unwrap_or(0)
        }
    }

    fn tick_m2(&mut self, _m2_cycle: u64) {
        let state = &mut self.state;
        if state.irq_control & IRQ_ENABLE == 0 {
            return;
        }
        if state.irq_control & IRQ_CYCLE_MODE == 0 {
            if state.irq_prescaler > 3 {
                state.irq_prescaler -= 3;
                return;
            }
            // The subtraction crosses zero. Carry the exact remainder.
            state.irq_prescaler += IRQ_PERIOD - 3;
        }
        if state.irq_counter == 0xff {
            state.irq_counter = state.irq_reload;
            state.irq_pending = true;
        } else {
            state.irq_counter += 1;
        }
    }

    fn irq_asserted(&self) -> bool {
        self.state.irq_pending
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

    fn reset_m2_only(&mut self) {
        // The cartridge sees an M2 pause and retains its state (U-1147).
    }
}
