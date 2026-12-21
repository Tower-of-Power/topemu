// SPDX-License-Identifier: MPL-2.0
//! `MMC2` and `MMC4` tile-latch cartridges.
//!
//! Used in Nintendo `PxROM` (mapper 9) and `FxROM` (mapper 10) boards.
//!
//! CPU reads see one switchable PRG-ROM window followed by fixed ROM.
//! The PPU sees two 4 KiB CHR-ROM windows, each with two selectable banks.
//!
//! | CPU write range | Register bits |
//! |-----------------|---------------|
//! | `$6000–$7FFF` | PRG-RAM when populated |
//! | `$A000–$AFFF` | PRG bank, bits 3..0 |
//! | `$B000–$CFFF` | Lower CHR window banks (FD, FE), bits 4..0 |
//! | `$D000–$EFFF` | Upper CHR window banks (FD, FE), bits 4..0 |
//! | `$F000–$FFFF` | CIRAM wiring (0 = vertical, 1 = horizontal) |
//!
//! 1. `MMC2` fixes the last three 8 KiB banks above its 8 KiB switchable bank.
//!    `MMC4` fixes the last 16 KiB bank above its 16 KiB switchable bank. (Consensus \[1])
//! 2. A PPU read samples the old CHR bank before updating a tile latch. The `MMC2`
//!    lower latch recognizes only `$0FD8` and `$0FE8`. The upper latch and both
//!    `MMC4` latches recognize eight bytes starting at their respective triggers.
//!    (`MMC2` hardware-measured, `MMC4` consensus \[1])
//! 3. Power-on selects FE in both windows. M2-only reset retains memory and
//!    registers. (Deterministic policy \[2])
//!
//! Known unknowns — cold latch and RAM values on physical boards (U-1147).
//!
//! 1. S-NES-BOARD §§6.7–6.8, `crates/top-cart/src/nes/mod.rs:781-816`.
//! 2. U-1147, `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_RAM_LEN: usize = 0x2000;
const CHR_BANK_LEN: usize = 0x1000;
const PRG_MASK: u8 = 0x0f;
const CHR_MASK: u8 = 0x1f;

/// Resolved PRG layout and lower tile-latch wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mmc24Variant {
    Mmc2 = 9,
    Mmc4 = 10,
}

impl Mmc24Variant {
    pub(super) const fn from_mapper(mapper: u16) -> Option<Self> {
        match mapper {
            9 => Some(Self::Mmc2),
            10 => Some(Self::Mmc4),
            _ => None,
        }
    }

    const fn prg_bank_len(self) -> usize {
        match self {
            Self::Mmc2 => 0x2000,
            Self::Mmc4 => 0x4000,
        }
    }

    pub(super) const fn valid_prg_ram_len(self, len: usize) -> bool {
        len == PRG_RAM_LEN || (matches!(self, Self::Mmc2) && len == 0)
    }
}

/// Resolved configuration for the ROM chips, PRG-RAM, and initial CIRAM wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mmc24Config {
    pub variant: Mmc24Variant,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub battery: bool,
    pub payload_sha256: [u8; 32],
}

/// Geometry or wiring incompatible with an `MMC2` or `MMC4` board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mmc24LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    Trainer,
    Mirroring,
}

/// Current PRG and CHR selectors, tile latches, and CIRAM wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mmc24State {
    #[id(1)]
    pub prg_bank: u8,
    /// Lower FD, lower FE, upper FD, upper FE.
    #[id(2)]
    pub chr_banks: [u8; 4],
    /// False selects FD and true selects FE, in lower then upper window order.
    #[id(3)]
    pub latch_fe: [bool; 2],
    #[id(4)]
    pub mirroring: u8,
}

impl Mmc24State {
    /// Deterministic power-on latch values.
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_bank: 0,
            chr_banks: [0; 4],
            latch_fe: [true; 2],
            mirroring: mirroring as u8,
        }
    }

    pub(super) fn is_structurally_valid(self) -> bool {
        self.prg_bank <= PRG_MASK
            && self.chr_banks.iter().all(|&bank| bank <= CHR_MASK)
            && matches!(
                Mirroring::from_u8(self.mirroring),
                Some(Mirroring::Horizontal | Mirroring::Vertical)
            )
    }
}

/// Mounted `MMC2` or `MMC4` cartridge with its live latches and RAM.
pub struct Mmc24Board {
    config: Mmc24Config,
    state: Mmc24State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
}

impl Mmc24Board {
    /// Mount ROM chips, initialize latches, and copy a trainer into RAM at `$7000`.
    ///
    /// # Errors
    /// Refuses incompatible ROM or RAM geometry, trainers, or CIRAM wiring.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Mmc24Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Mmc24LoadError> {
        let prg_bank_len = config.variant.prg_bank_len();
        let prg_limit = (usize::from(PRG_MASK) + 1) * prg_bank_len;
        if !(0x8000..=prg_limit).contains(&prg_rom.len())
            || !prg_rom.len().is_multiple_of(prg_bank_len)
        {
            return Err(Mmc24LoadError::PrgRom);
        }
        let chr_limit = (usize::from(CHR_MASK) + 1) * CHR_BANK_LEN;
        if chr_rom.is_empty()
            || chr_rom.len() > chr_limit
            || !chr_rom.len().is_multiple_of(CHR_BANK_LEN)
        {
            return Err(Mmc24LoadError::ChrRom);
        }
        if !config.variant.valid_prg_ram_len(config.prg_ram_len)
            || (config.battery && config.prg_ram_len == 0)
        {
            return Err(Mmc24LoadError::PrgRam);
        }
        if !matches!(
            config.mirroring,
            Mirroring::Horizontal | Mirroring::Vertical
        ) {
            return Err(Mmc24LoadError::Mirroring);
        }

        let mut prg_ram = (config.prg_ram_len != 0).then(|| {
            let class = if config.battery {
                MemClass::Durable
            } else {
                MemClass::Volatile
            };
            MemBlock::new(
                MemId {
                    path: CART_MEM_PATH,
                    key: 1,
                },
                class,
                config.prg_ram_len,
            )
        });
        if let Some(trainer) = trainer
            && !prg_ram
                .as_mut()
                .is_some_and(|ram| ram.write(0x1000, trainer))
        {
            return Err(Mmc24LoadError::Trainer);
        }
        let confirmed_prg_ram = prg_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));
        Ok(Self {
            config,
            state: Mmc24State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram,
            confirmed_prg_ram,
        })
    }

    #[must_use]
    pub const fn config(&self) -> Mmc24Config {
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

    /// Mapper, submapper, and the revision and CIRAM seed of the boot policy.
    #[must_use]
    pub const fn board_identity_bytes(&self) -> [u8; 5] {
        [
            b'L',
            1,
            self.config.variant as u8,
            0,
            self.config.mirroring as u8,
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Mmc24State {
        self.state
    }

    /// Check latch encodings and bank selectors against the mounted ROM.
    ///
    /// # Errors
    /// Returns an invalid-scalar error for unrepresentable state.
    pub fn validate_state(&self, state: Mmc24State) -> Result<(), StateError> {
        if state.is_structurally_valid()
            && usize::from(state.prg_bank) < self.prg_bank_count()
            && state
                .chr_banks
                .iter()
                .all(|&bank| usize::from(bank) < self.chr_bank_count())
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Restore the cartridge latches.
    ///
    /// # Errors
    /// Refuses invalid latches and bank selectors.
    pub fn load_state(&mut self, state: Mmc24State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = state;
        Ok(())
    }

    fn prg_bank_count(&self) -> usize {
        self.prg_rom.len() / self.config.variant.prg_bank_len()
    }

    fn chr_bank_count(&self) -> usize {
        self.chr_rom.len() / CHR_BANK_LEN
    }

    fn prg_offset(&self, addr: u16) -> usize {
        let offset = usize::from(addr - 0x8000);
        let unit = self.config.variant.prg_bank_len();
        if offset < unit {
            usize::from(self.state.prg_bank) * unit + offset
        } else {
            self.prg_rom.len() - 0x8000 + offset
        }
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let window = usize::from(addr >> 12);
        let selector = 2 * window + usize::from(self.state.latch_fe[window]);
        usize::from(self.state.chr_banks[selector]) * CHR_BANK_LEN + usize::from(addr & 0x0fff)
    }

    fn update_latch(&mut self, addr: u16) {
        let trigger = if addr < 0x1000 && self.config.variant == Mmc24Variant::Mmc2 {
            addr
        } else {
            addr & !7
        };
        match trigger {
            0x0fd8 => self.state.latch_fe[0] = false,
            0x0fe8 => self.state.latch_fe[0] = true,
            0x1fd8 => self.state.latch_fe[1] = false,
            0x1fe8 => self.state.latch_fe[1] = true,
            _ => {}
        }
    }
}

impl NesBoardTrait for Mmc24Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x6000..=0x7fff => {
                if let Some(ram) = &mut self.prg_ram {
                    let written = ram.set(usize::from(addr - 0x6000), value);
                    debug_assert!(written);
                }
            }
            0xa000..=0xafff => {
                let count = u8::try_from(self.prg_bank_count()).unwrap_or(PRG_MASK + 1);
                self.state.prg_bank = (value & PRG_MASK) % count;
            }
            0xb000..=0xefff => {
                let selector = usize::from((addr >> 12) - 0x0b);
                let count = u8::try_from(self.chr_bank_count()).unwrap_or(CHR_MASK + 1);
                self.state.chr_banks[selector] = (value & CHR_MASK) % count;
            }
            0xf000..=0xffff => {
                self.state.mirroring = if value & 1 == 0 {
                    Mirroring::Vertical
                } else {
                    Mirroring::Horizontal
                } as u8;
            }
            _ => {}
        }
        None
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        let byte = self.peek_ppu(addr14, ciram);
        self.update_latch(addr14);
        byte
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 >= 0x2000 {
            ciram[ciram_index(addr14, self.mirroring())] = value;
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
                .and_then(|ram| ram.get(usize::from(addr - 0x6000))),
            0x8000..=0xffff => self.prg_rom.get(self.prg_offset(addr)).copied(),
            _ => None,
        };
        byte.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            self.chr_rom
                .get(self.chr_offset(addr14))
                .copied()
                .unwrap_or(0)
        } else {
            ciram[ciram_index(addr14, self.mirroring())]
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
