// SPDX-License-Identifier: MPL-2.0
//! `MMC1` serial mapper on NES and Famicom `SxROM` cartridges (mappers 1 and 155).
//!
//! The mapper switches PRG and CHR windows and drives the CIRAM select line.
//! Register writes are timed by CPU M2.
//!
//! # Register map
//!
//! - $6000–$7FFF — PRG-RAM when enabled.
//! - $8000–$9FFF — serial Control target: CHR mode [4], PRG mode [3:2],
//!   mirroring [1:0].
//! - $A000–$BFFF / $C000–$DFFF — serial CHR bank 0 / 1 targets [4:0].
//! - $E000–$FFFF — serial PRG target: PRG bank [3:0]. Bit 4 disables PRG-RAM
//!   on `MMC1B` and changes the fixed bank on `MMC1A` (quirk 5).
//!
//! # Behaviour and quirks
//!
//! 1. Five writes shift in bit 0, least significant bit first. The fifth
//!    address selects the register. A write adjacent to the previous strobe
//!    is suppressed unless bit 7 resets the shifter and sets PRG mode 3.
//! 2. `SEROM`, `SHROM` and `SH1ROM` wire PRG A14 directly to the CPU.
//!    `SUROM` and `SXROM` use CHR bit 4 for the outer PRG half. `SXROM`
//!    uses CHR bits 3:2 for RAM banking. `SOROM` uses CHR bit 3, with
//!    the battery chip at bank 0. In 4 KiB mode the most recently written
//!    CHR register drives these extra pins per the Stage 1 choice.
//! 3. `SNROM` uses CHR bit 4 as an additional RAM disable. Disabled
//!    RAM leaves the CPU bus open.
//! 4. Cold RAM is zero-filled, PRG starts in mode 3 and RAM starts
//!    disabled. A console reset retains mapper registers and RAM.
//! 5. Mapper 155 is the `MMC1A` revision of the chip. It differs from `MMC1B`
//!    only in bit 4 of the PRG register, called `R` here:
//!    - PRG-RAM is always enabled, whatever the value of `R` (`consensus`,
//!      reference 1).
//!    - With `R` = 0 the fixed bank forces PRG A17–A14, as on `MMC1B`: bank 0
//!      in PRG mode 2 and bank 15 in mode 3. With `R` = 1 it forces only
//!      A16–A14, and bit 3 of the register drives A17 over the whole of
//!      $8000–$FFFF. The fixed bank is then 0 or 8 in mode 2, and 7 or 15 in
//!      mode 3 (`hw-measured`, reference 2: a test of all 128 combinations of
//!      PRG mode and PRG register on an `MMC1A` cartridge).
//!    - The switched 16 KiB window and both 32 KiB modes ignore `R`
//!      (`hw-measured`, reference 2). `R` has no effect on a PRG-ROM of 128 KiB
//!      or less, where A17 is not connected.
//! 6. Mapper 155 mounts the standard wiring: up to 256 KiB of PRG-ROM and
//!    8 KiB of PRG-RAM, submapper 0. Other wirings with an `MMC1A` are refused
//!    (`TopEmu policy`). Reference 1 also defines 155.5, but on that wiring PRG
//!    A14 comes from the CPU and there is no PRG-RAM, so 1.5 describes it.
//! 7. An `MMC1A` starts with `R` = 0, so the last bank is at $C000
//!    (`TopEmu policy`, U-3460).
//!
//! # Known unknowns and references
//!
//! [S-NES-BOARD](super) §6.2 (crates/top-cart/src/nes/mod.rs:585–649).
//! See U-1140 for consecutive writes, the CHR pin mux and `SNROM`
//! hardware confirmation, U-1147 for cold and warm reset evidence, and U-3460
//! for the PRG register of an `MMC1A` at power-on.
//!
//! For mapper 155:
//!
//! 1. `NESdev` wiki, `MMC1`, sections "PRG bank" and "ASIC Revisions", revision
//!    24550, <https://www.nesdev.org/wiki/MMC1>.
//! 2. `NESdev` forum, "MMC1A fixed bank behavior difference", January 2022,
//!    <https://forums.nesdev.org/viewtopic.php?t=23619>.
//!
//! Provenance of the mapper 155 text and code: written by Claude Opus 5.6 from
//! these two public documents. No emulator source was opened.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK: usize = 0x4000;
const CHR_BANK: usize = 0x1000;
const RAM_BANK: usize = 0x2000;
const SERIAL_EMPTY: u8 = 0x10;

/// Wiring variants of mapper 1, and mapper 155 (`Mmc1a`).
/// `Serom` also covers `SHROM` and `SH1ROM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mmc1Variant {
    Standard = 0,
    Serom = 1,
    Snrom = 2,
    Sorom = 3,
    Surom = 4,
    Sxrom = 5,
    /// Mapper 155: the `MMC1A` chip on the standard wiring.
    Mmc1a = 6,
}

impl Mmc1Variant {
    const fn ram_banks(self) -> usize {
        match self {
            Self::Serom => 0,
            Self::Sorom => 2,
            Self::Sxrom => 4,
            _ => 1,
        }
    }

    const fn has_outer_prg(self) -> bool {
        matches!(self, Self::Surom | Self::Sxrom)
    }
}

/// Resolved mapper wiring and populated RAM sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mmc1Config {
    pub variant: Mmc1Variant,
    pub prg_ram_len: usize,
    pub prg_nvram_len: usize,
    pub chr_ram_len: usize,
    pub payload_sha256: [u8; 32],
}

/// Invalid geometry for the selected mapper wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mmc1LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Trainer,
}

/// Serial receiver, register latches, and last CPU write strobe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mmc1State {
    #[id(1)]
    pub shift: u8,
    #[id(2)]
    pub control: u8,
    #[id(3)]
    pub chr: [u8; 2],
    #[id(4)]
    pub prg: u8,
    #[id(5)]
    pub last_chr: u8,
    #[id(6)]
    pub write_seen: bool,
    #[id(7)]
    pub last_write_m2: u64,
}

impl Mmc1State {
    /// Deterministic reset of the serial receiver and board registers.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            shift: SERIAL_EMPTY,
            control: 0x0c,
            chr: [0; 2],
            prg: 0x10,
            last_chr: 0,
            write_seen: false,
            last_write_m2: 0,
        }
    }

    /// Deterministic power-on state of the chip on `variant`. An `MMC1A` starts
    /// with PRG register bit 4 clear, which keeps the last bank at $C000.
    const fn cold_for(variant: Mmc1Variant) -> Self {
        let mut state = Self::cold();
        if matches!(variant, Mmc1Variant::Mmc1a) {
            state.prg = 0;
        }
        state
    }

    /// Shape check without a mounted board: either power-on state is possible.
    pub(super) fn validate(self) -> Result<(), StateError> {
        if !(1..=0x1f).contains(&self.shift)
            || self.control > 0x1f
            || self.chr.iter().any(|&bank| bank > 0x1f)
            || self.prg > 0x1f
            || self.last_chr > 1
            || (!self.write_seen
                && self != Self::cold()
                && self != Self::cold_for(Mmc1Variant::Mmc1a))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    const fn chr_4k(self) -> bool {
        self.control & 0x10 != 0
    }

    fn chr_pins(self) -> u8 {
        self.chr
            .as_slice()
            .get(usize::from(self.last_chr) * usize::from(self.chr_4k()))
            .copied()
            .unwrap_or(0)
    }
}

/// Mounted mapper 1 cartridge.
pub struct Mmc1Board {
    config: Mmc1Config,
    state: Mmc1State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    extra_prg_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
}

impl Mmc1Board {
    /// Mount raw ROM chips and place the trainer in the initial RAM bank.
    ///
    /// # Errors
    /// Refuses unrepresentable ROM or RAM geometry, or a trainer with no RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Mmc1Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Mmc1LoadError> {
        let variant = config.variant;
        let banks = prg_rom.len() / PRG_BANK;
        if prg_rom.len() % (PRG_BANK) != 0
            || banks == 0
            || banks > if variant.has_outer_prg() { 32 } else { 16 }
            || (variant == Mmc1Variant::Serom && banks != 2)
        {
            return Err(Mmc1LoadError::PrgRom);
        }
        if chr_rom.len() > 32 * CHR_BANK || chr_rom.len() % (CHR_BANK) != 0 {
            return Err(Mmc1LoadError::ChrRom);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (2 * CHR_BANK..=256 * 1024).contains(&config.chr_ram_len)
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(Mmc1LoadError::ChrRam);
        }

        let ram = config.prg_ram_len;
        let nvram = config.prg_nvram_len;
        if ram.saturating_add(nvram) > variant.ram_banks() * RAM_BANK {
            return Err(Mmc1LoadError::PrgRam);
        }
        let (wram, extra_prg_ram) = if nvram == 0 {
            (ram_block(1, MemClass::Volatile, ram), None)
        } else {
            (
                ram_block(1, MemClass::Durable, nvram),
                ram_block(3, MemClass::Volatile, ram),
            )
        };
        let mut board = Self {
            config,
            state: Mmc1State::cold_for(variant),
            prg_rom,
            chr_rom,
            prg_ram: wram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            extra_prg_ram,
            confirmed_prg_ram: None,
        };
        if let Some(trainer) = trainer {
            board.load_trainer(trainer)?;
        }
        if board.battery() {
            board.confirmed_prg_ram = board.prg_ram.as_ref().map(|block| Box::from(block.bytes()));
        }
        Ok(board)
    }

    fn load_trainer(&mut self, trainer: &[u8; 512]) -> Result<(), Mmc1LoadError> {
        let len = self.prg_ram_len();
        if len < trainer.len() {
            return Err(Mmc1LoadError::Trainer);
        }
        for (index, &byte) in trainer.iter().enumerate() {
            self.store_prg_ram((0x1000 + index) % len, byte);
        }
        Ok(())
    }

    #[must_use]
    pub const fn config(&self) -> Mmc1Config {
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
        self.config.prg_ram_len + self.config.prg_nvram_len
    }

    #[must_use]
    pub const fn battery(&self) -> bool {
        self.config.prg_nvram_len != 0
    }

    /// The primary RAM block, which is the battery chip when present.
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

    /// Volatile PRG-RAM on a board that also has battery RAM.
    #[must_use]
    pub const fn extra_prg_ram_block(&self) -> Option<&MemBlock> {
        self.extra_prg_ram.as_ref()
    }

    pub const fn extra_prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.extra_prg_ram.as_mut()
    }

    /// Immutable mapper wiring and cold-boot policy.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 5] {
        [
            b'M',
            1,
            1,
            if self.config.variant == Mmc1Variant::Serom {
                5
            } else {
                0
            },
            self.config.variant as u8,
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        Mirroring::OneScreenLow
    }

    #[must_use]
    pub const fn save_state(&self) -> Mmc1State {
        self.state
    }

    /// Validate serial receiver and bank latch state.
    ///
    /// # Errors
    /// Refuses malformed shifter, register, or timing witness values.
    pub fn validate_state(&self, state: Mmc1State) -> Result<(), StateError> {
        state.validate()?;
        if !state.write_seen && state != Mmc1State::cold_for(self.config.variant) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Restore the serial receiver and board registers.
    ///
    /// # Errors
    /// Refuses malformed latch state before changing the board.
    pub fn load_state(&mut self, state: Mmc1State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = state;
        Ok(())
    }

    fn prg_offset(&self, addr: u16) -> usize {
        let offset = usize::from(addr - 0x8000);
        if self.config.variant == Mmc1Variant::Serom {
            return offset;
        }
        let count = self.prg_len() / PRG_BANK;
        let outer = if self.config.variant.has_outer_prg() && count > 16 {
            usize::from(self.state.chr_pins() & 0x10)
        } else {
            0
        };
        let inner_count = (count - outer).min(16);
        let selected = usize::from(self.state.prg & 0x0f);
        let upper = offset / PRG_BANK;
        // `MMC1A` with bit 4 set: bit 3 drives PRG A17 in the fixed window too.
        if self.config.variant == Mmc1Variant::Mmc1a && self.state.prg & 0x10 != 0 {
            let fixed = match (self.state.control & 0x0c, upper) {
                (0x08, 0) => Some(selected & 8),
                (0x0c, 1) => Some((selected | 7).min(count - 1)),
                _ => None,
            };
            if let Some(bank) = fixed {
                return bank % count * PRG_BANK + offset % PRG_BANK;
            }
        }
        let bank = match (self.state.control & 0x0c, upper) {
            (0x08, 0) => 0,
            (0x0c, 1) => inner_count - 1,
            (0x08 | 0x0c, _) => selected,
            _ => (selected & !1) + upper,
        };
        (outer + bank % inner_count) * PRG_BANK + offset % PRG_BANK
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let [lo, hi] = self.state.chr;
        let offset = usize::from(addr);
        let decoded = if self.state.chr_4k() {
            let bank = if offset < CHR_BANK { lo } else { hi };
            usize::from(bank) * CHR_BANK + offset % CHR_BANK
        } else {
            usize::from(lo & 0x1e) * CHR_BANK + offset
        };
        decoded % self.chr_len().max(self.config.chr_ram_len)
    }

    /// Whether the current banking and enable pins accept a CPU WRAM write.
    #[must_use]
    pub fn prg_ram_write_enabled(&self, addr: u16) -> bool {
        (0x6000..=0x7fff).contains(&addr) && self.prg_ram_offset(addr).is_some()
    }

    fn prg_ram_offset(&self, addr: u16) -> Option<usize> {
        let pins = self.state.chr_pins();
        let variant = self.config.variant;
        let len = self.prg_ram_len();
        if len == 0
            || (variant != Mmc1Variant::Mmc1a && self.state.prg & 0x10 != 0)
            || (variant == Mmc1Variant::Snrom && pins & 0x10 != 0)
        {
            return None;
        }
        let bank = match variant {
            Mmc1Variant::Sorom => (pins >> 3) & 1,
            Mmc1Variant::Sxrom => (pins >> 2) & 3,
            _ => 0,
        };
        Some((usize::from(bank) * RAM_BANK + usize::from(addr - 0x6000)) % len)
    }

    fn prg_ram_location(&self, offset: usize) -> (bool, usize) {
        let primary_len = self.prg_ram.as_ref().map_or(0, MemBlock::len);
        if offset < primary_len {
            (true, offset)
        } else {
            (false, offset - primary_len)
        }
    }

    fn store_prg_ram(&mut self, offset: usize, byte: u8) {
        let (primary, offset) = self.prg_ram_location(offset);
        let ram = if primary {
            &mut self.prg_ram
        } else {
            &mut self.extra_prg_ram
        };
        if let Some(block) = ram {
            let written = block.set(offset, byte);
            debug_assert!(written);
        }
    }

    fn write_register(&mut self, addr: u16, value: u8, m2_cycle: u64) {
        let adjacent =
            self.state.write_seen && m2_cycle == self.state.last_write_m2.wrapping_add(1);
        self.state.last_write_m2 = m2_cycle;
        self.state.write_seen = true;
        if value & 0x80 != 0 {
            self.state.shift = SERIAL_EMPTY;
            self.state.control |= 0x0c;
        } else if !adjacent {
            let complete = self.state.shift & 1 != 0;
            self.state.shift = (self.state.shift >> 1) | ((value & 1) << 4);
            if complete {
                self.commit_register(addr);
            }
        }
    }

    fn commit_register(&mut self, addr: u16) {
        let data = self.state.shift;
        self.state.shift = SERIAL_EMPTY;
        match addr {
            0x8000..=0x9fff => self.state.control = data,
            0xa000..=0xbfff => {
                self.state.chr[0] = data;
                self.state.last_chr = 0;
            }
            0xc000..=0xdfff => {
                self.state.chr[1] = data;
                self.state.last_chr = 1;
            }
            _ => self.state.prg = data,
        }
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

impl NesBoardTrait for Mmc1Board {
    fn write_cpu(&mut self, addr: u16, value: u8, m2_cycle: u64) -> Option<AudioStrobe> {
        if addr >= 0x8000 {
            self.write_register(addr, value, m2_cycle);
        } else if addr >= 0x6000
            && let Some(offset) = self.prg_ram_offset(addr)
        {
            self.store_prg_ram(offset, value);
        }
        None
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
            0x6000..=0x7fff => self.prg_ram_offset(addr).and_then(|offset| {
                let (primary, offset) = self.prg_ram_location(offset);
                let ram = if primary {
                    &self.prg_ram
                } else {
                    &self.extra_prg_ram
                };
                ram.as_ref().and_then(|block| block.get(offset))
            }),
            0x8000..=0xffff => self.prg_rom.get(self.prg_offset(addr)).copied(),
            _ => None,
        };
        byte.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 >= 0x2000 {
            ciram[ciram_index(addr14, self.mirroring())] = value;
        } else if self.chr_ram.is_some() {
            let offset = self.chr_offset(addr14);
            if let Some(ram) = &mut self.chr_ram {
                let written = ram.set(offset, value);
                debug_assert!(written);
            }
        }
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
        match self.state.control & 3 {
            0 => Mirroring::OneScreenLow,
            1 => Mirroring::OneScreenHigh,
            2 => Mirroring::Vertical,
            _ => Mirroring::Horizontal,
        }
    }
}
