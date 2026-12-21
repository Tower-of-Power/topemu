// SPDX-License-Identifier: MPL-2.0
//! Sunsoft `FME-7`, `5A`, and `5B` mapper control on NES and Famicom boards.
//!
//! # Overview
//!
//! Mapper 69 banks PRG in 8 KiB windows and CHR in 1 KiB windows. It drives
//! CIRAM mirroring and generates a level-sensitive IRQ from CPU M2 cycles.
//!
//! # Register map
//!
//! ```text
//! CPU write     Command   Function
//! $8000–$9FFF             Select command (low four bits)
//! $A000–$BFFF   $0–$7     CHR banks for $0000–$1FFF
//!               $8       PRG bank at $6000, bit 6 RAM select, bit 7 RAM enable
//!               $9–$B    PRG-ROM banks at $8000, $A000, $C000
//!               $C       Mirroring: 0 vertical, 1 horizontal, 2/3 single-screen
//!               $D       IRQ enable (bit 0), count enable (bit 7), acknowledge
//!               $E–$F    IRQ counter low/high bytes
//! $C000–$DFFF             5B PSG register select (audible 5B boards only)
//! $E000–$FFFF             5B PSG register data (audible 5B boards only)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The last ROM bank always drives $E000–$FFFF. The $6000 window drives ROM
//!    whenever RAM is deselected, regardless of the RAM-enable bit. \[1] (consensus)
//! 2. A write to command $D always clears IRQ. The enabled counter counts even
//!    with IRQ disabled and only raises IRQ on the $0000 to $FFFF transition.
//!    The console advances M2 before the coincident CPU write. \[1]\[2] (consensus)
//! 3. Silent `FME-7` and `5A` boards (`69.0` fallback, `69.2`, UNIF `SUNSOFT-FME-7`)
//!    ignore `$C000–$FFFF` writes and emit no audio strobes. Audible `5B` boards
//!    (`69.1`, UNIF `SUNSOFT-5B`, or verified board evidence) forward `$C000–$FFFF`
//!    register writes and per-cycle `M2` ticks via [`AudioStrobe`] to the sibling
//!    `top-ay` PSG unit in `top-core`. CPU reads at `$C000–$FFFF` always return
//!    PRG-ROM. \[1]\[4] (hw-measured wiring)
//!
//! # Known unknowns
//!
//! `U-1147` tracks silicon power-on and reset behavior. The deterministic
//! policy starts with zero bank and IRQ latches. The board has no /RST input,
//! so its latches and RAM retain state when M2 pauses. `U-1151` tracks 5B
//! board detection and reset retention.
//!
//! # References
//!
//! 1. [S-NES-BOARD](super), `crates/top-cart/src/nes/mod.rs:538` (§5) and
//!    `crates/top-cart/src/nes/mod.rs:899` (§6.14).
//! 2. `docs/adr/0029-nes-family.md:230` (witness row 10).
//! 3. `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md` (`U-1147`).
//! 4. [S-NES-EXP](super::expansion), `crates/top-cart/src/nes/expansion.rs:278` (§4) and
//!    `docs/unknowns/U-1151-nes-5b-decode-and-reset.md` (`U-1151`).

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x0400;
const BANK_MASK: u8 = 0x3f;
const RAM_SELECT: u8 = 0x40;
const RAM_ENABLE: u8 = 0x80;
const IRQ_ENABLE: u8 = 0x01;
const COUNT_ENABLE: u8 = 0x80;
const TRAINER_OFFSET: usize = 0x1000;
const SUNSOFT_5B_VARIANT_TAG: u8 = 3;
const SUNSOFT_5B_LFSR_SEED: u32 = 1;

/// Canonical Sunsoft `5B` PSG scalar snapshot persisted in `NESC` (v8+).
///
/// Mirrors `top_ay::AySnapshot` field-for-field so `top-cart` stays independent
/// of `top-ay` under crate-layering rules (`tools/arch_lint.py`). Deliberately
/// omits `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Sunsoft5bState {
    #[id(1)]
    pub variant: u8,
    #[id(2)]
    pub selector: u8,
    #[id(3)]
    pub regs: [u8; 16],
    #[id(4)]
    pub clock_div_phase: u8,
    #[id(5)]
    pub prescaler: u8,
    #[id(6)]
    pub tone_elapsed: [u16; 3],
    #[id(7)]
    pub tone_bits: u8,
    #[id(8)]
    pub noise_elapsed: u8,
    #[id(9)]
    pub lfsr: u32,
    #[id(10)]
    pub env_elapsed: u32,
    #[id(11)]
    pub env_level: u8,
    #[id(12)]
    pub env_rising: bool,
    #[id(13)]
    pub env_holding: bool,
    #[id(14)]
    pub held: [u16; 3],
}

impl Sunsoft5bState {
    /// Deterministic cold-boot Sunsoft `5B` PSG scalar state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            variant: SUNSOFT_5B_VARIANT_TAG,
            selector: 0,
            regs: [0; 16],
            clock_div_phase: 0,
            prescaler: 0,
            tone_elapsed: [0; 3],
            tone_bits: 0,
            noise_elapsed: 0,
            lfsr: SUNSOFT_5B_LFSR_SEED,
            env_elapsed: 0,
            env_level: 0,
            env_rising: false,
            env_holding: true,
            held: [0; 3],
        }
    }

    pub(super) const fn has_sunsoft_5b_tag(&self) -> bool {
        self.variant == SUNSOFT_5B_VARIANT_TAG
    }
}

/// Resolved wiring and media identity for a mapper 69 board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fme7Config {
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub battery: bool,
    pub bus_conflicts: bool,
    pub expansion_audio: bool,
    pub payload_sha256: [u8; 32],
}

/// Incompatible cartridge geometry or wiring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fme7LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Trainer,
    Mirroring,
}

/// Raw register latches, including IRQ counter and line state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Fme7State {
    #[id(1)]
    pub command: u8,
    #[id(2)]
    pub chr_banks: [u8; 8],
    #[id(3)]
    pub prg_banks: [u8; 3],
    #[id(4)]
    pub prg_window: u8,
    #[id(5)]
    pub mirroring: u8,
    #[id(6)]
    pub irq_control: u8,
    #[id(7)]
    pub irq_counter: u16,
    #[id(8)]
    pub irq_pending: bool,
}

impl Fme7State {
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        Self {
            command: 0,
            chr_banks: [0; 8],
            prg_banks: [0; 3],
            prg_window: 0,
            mirroring: mirroring as u8,
            irq_control: 0,
            irq_counter: 0,
            irq_pending: false,
        }
    }

    pub(super) fn is_valid(&self) -> bool {
        self.command <= 0x0f
            && self.prg_banks.iter().all(|&bank| bank <= BANK_MASK)
            && matches!(
                Mirroring::from_u8(self.mirroring),
                Some(
                    Mirroring::Horizontal
                        | Mirroring::Vertical
                        | Mirroring::OneScreenLow
                        | Mirroring::OneScreenHigh
                )
            )
            && self.irq_control & !(IRQ_ENABLE | COUNT_ENABLE) == 0
            && (!self.irq_pending || self.irq_control == (IRQ_ENABLE | COUNT_ENABLE))
    }
}

/// Mapper 69 control, ROM chips, and writable cartridge memory.
pub struct Fme7Board {
    config: Fme7Config,
    state: Fme7State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
    pending_audio: Option<AudioStrobe>,
}

impl Fme7Board {
    /// Mount the raw chips and initialize RAM and registers.
    ///
    /// # Errors
    /// Refuses unrepresentable ROM, RAM, mirroring, or trainer geometry.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Fme7Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Fme7LoadError> {
        if !(4 * PRG_BANK_BYTES..=64 * PRG_BANK_BYTES).contains(&prg_rom.len())
            || prg_rom.len() % (PRG_BANK_BYTES) != 0
        {
            return Err(Fme7LoadError::PrgRom);
        }
        if chr_rom.len() > 256 * CHR_BANK_BYTES || chr_rom.len() % (CHR_BANK_BYTES) != 0 {
            return Err(Fme7LoadError::ChrRom);
        }
        if (chr_rom.is_empty()
            && !(8 * CHR_BANK_BYTES..=256 * CHR_BANK_BYTES).contains(&config.chr_ram_len))
            || (!chr_rom.is_empty() && config.chr_ram_len != 0)
        {
            return Err(Fme7LoadError::ChrRam);
        }
        if config.prg_ram_len > 64 * PRG_BANK_BYTES {
            return Err(Fme7LoadError::PrgRam);
        }
        if config.mirroring == Mirroring::FourScreen {
            return Err(Fme7LoadError::Mirroring);
        }
        let prg_class = if config.battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut work_ram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let Some(ram) = work_ram.as_mut().filter(|ram| ram.len() >= trainer.len()) else {
                return Err(Fme7LoadError::Trainer);
            };
            for (offset, &byte) in trainer.iter().enumerate() {
                let written = ram.set((TRAINER_OFFSET + offset) % ram.len(), byte);
                debug_assert!(written);
            }
        }
        let confirmed_prg_ram = work_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));
        Ok(Self {
            config,
            state: Fme7State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram: work_ram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
            pending_audio: None,
        })
    }

    #[must_use]
    pub const fn config(&self) -> Fme7Config {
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

    /// Whether this mapper 69 board populates the Sunsoft `5B` PSG and audio return path.
    #[must_use]
    pub const fn has_expansion_audio(&self) -> bool {
        self.config.expansion_audio
    }

    /// Immutable wiring and the revision of the deterministic boot policy.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 7] {
        [
            b'F',
            1,
            69,
            0,
            self.config.mirroring as u8,
            u8::from(self.config.bus_conflicts),
            u8::from(self.config.expansion_audio),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Fme7State {
        self.state
    }

    /// Validate raw register values independently of installed chip sizes.
    ///
    /// # Errors
    /// Refuses states with invalid latches or IRQ levels.
    #[allow(clippy::unused_self)] // Latches validate independently of installed chip sizes.
    pub fn validate_state(&self, state: &Fme7State) -> Result<(), StateError> {
        if state.is_valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Restore the register latches.
    ///
    /// # Errors
    /// Refuses states with invalid latches or IRQ levels.
    pub fn load_state(&mut self, state: &Fme7State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        Ok(())
    }

    /// Whether the $6000 window selects RAM and enables it.
    #[must_use]
    pub const fn ram_window_enabled(&self) -> bool {
        self.state.prg_window & (RAM_SELECT | RAM_ENABLE) == (RAM_SELECT | RAM_ENABLE)
    }

    fn window_offset(&self, addr: u16) -> usize {
        prg_offset(self.state.prg_window & BANK_MASK, addr)
    }

    fn chr_offset(&self, addr: u16) -> usize {
        let offset = usize::from(addr);
        usize::from(self.state.chr_banks[offset / CHR_BANK_BYTES]) * CHR_BANK_BYTES
            + (offset & (CHR_BANK_BYTES - 1))
    }

    fn write_parameter(&mut self, value: u8) {
        match self.state.command {
            cmd @ 0..=7 => self.state.chr_banks[usize::from(cmd)] = value,
            8 => self.state.prg_window = value,
            cmd @ 9..=11 => self.state.prg_banks[usize::from(cmd - 9)] = value & BANK_MASK,
            12 => {
                self.state.mirroring = match value & 3 {
                    0 => Mirroring::Vertical,
                    1 => Mirroring::Horizontal,
                    2 => Mirroring::OneScreenLow,
                    _ => Mirroring::OneScreenHigh,
                } as u8;
            }
            13 => {
                self.state.irq_control = value & (IRQ_ENABLE | COUNT_ENABLE);
                self.state.irq_pending = false;
            }
            14 => self.state.irq_counter = (self.state.irq_counter & 0xff00) | u16::from(value),
            15 => {
                self.state.irq_counter =
                    (self.state.irq_counter & 0x00ff) | (u16::from(value) << 8);
            }
            _ => unreachable!("command latch has four bits"),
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

fn prg_offset(bank: u8, addr: u16) -> usize {
    usize::from(bank) * PRG_BANK_BYTES + (usize::from(addr) & (PRG_BANK_BYTES - 1))
}

impl NesBoardTrait for Fme7Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x6000..=0x7fff if self.ram_window_enabled() => {
                let offset = self.window_offset(addr);
                if let Some(ram) = &mut self.prg_ram {
                    let written = ram.set(offset % ram.len(), value);
                    debug_assert!(written);
                }
            }
            0x8000..=0xbfff => {
                let data = if self.config.bus_conflicts {
                    value & self.peek_cpu(addr, 0).resolve(0)
                } else {
                    value
                };
                if addr < 0xa000 {
                    self.state.command = data & 0x0f;
                } else {
                    self.write_parameter(data);
                }
            }
            0xc000..=0xffff if self.config.expansion_audio => {
                return Some(AudioStrobe::WriteReg { addr, value });
            }
            _ => {}
        }
        None
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let offset = self.chr_offset(addr14);
            if let Some(ram) = &mut self.chr_ram {
                let written = ram.set(offset % ram.len(), value);
                debug_assert!(written);
            }
        } else {
            ciram[ciram_index(addr14, self.mirroring())] = value;
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        if self.state.irq_control & COUNT_ENABLE != 0 {
            let (counter, wrapped) = self.state.irq_counter.overflowing_sub(1);
            self.state.irq_counter = counter;
            self.state.irq_pending |= wrapped && self.state.irq_control & IRQ_ENABLE != 0;
        }
        if self.config.expansion_audio {
            self.pending_audio = Some(AudioStrobe::TickM2 { m2_cycle });
        }
    }

    fn irq_asserted(&self) -> bool {
        self.state.irq_pending
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        self.pending_audio.take()
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        let offset = match addr {
            0x6000..=0x7fff if self.state.prg_window & RAM_SELECT == 0 => self.window_offset(addr),
            0x8000..=0xdfff => {
                let slot = usize::from(addr - 0x8000) / PRG_BANK_BYTES;
                prg_offset(self.state.prg_banks[slot], addr)
            }
            0xe000..=0xffff => {
                self.prg_rom_len() - PRG_BANK_BYTES + (usize::from(addr) & (PRG_BANK_BYTES - 1))
            }
            _ => return None,
        };
        Some(offset % self.prg_rom_len())
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        let byte = if (0x6000..=0x7fff).contains(&addr) && self.state.prg_window & RAM_SELECT != 0 {
            self.prg_ram
                .as_ref()
                .filter(|_| self.state.prg_window & RAM_ENABLE != 0)
                .and_then(|ram| ram.get(self.window_offset(addr) % ram.len()))
        } else {
            self.prg_rom_offset(addr)
                .and_then(|offset| self.prg_rom_byte(offset))
        };
        byte.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 >= 0x2000 {
            return ciram[ciram_index(addr14, self.mirroring())];
        }
        let offset = self.chr_offset(addr14);
        if let Some(ram) = &self.chr_ram {
            ram.get(offset % ram.len()).unwrap_or(0)
        } else {
            self.chr_rom[offset % self.chr_rom.len()]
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
