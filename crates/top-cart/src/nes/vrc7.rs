// SPDX-License-Identifier: MPL-2.0
//! Konami `VRC7` cartridge board (mapper 85, submappers 0, 1, and 2).
//!
//! # Used in
//!
//! Konami VRC7a (*Lagrange Point*, submapper 2, A4 wiring, audio populated)
//! and VRC7b (*Tiny Toon Adventures 2*, submapper 1, A3 wiring, audio
//! unpopulated) Famicom cartridges, plus unresolved legacy mapper 85.0 images.
//!
//! # Overview
//!
//! Mapper 85 maps three switchable 8 KiB PRG-ROM windows at `$8000–$DFFF` with
//! the final 8 KiB bank fixed at `$E000–$FFFF`, eight 1 KiB CHR banks across
//! `$0000–$1FFF`, optional 8 KiB WRAM at `$6000–$7FFF` gated by `$E000.7`,
//! four-way CIRAM mirroring (`$E000.1:0`), a VRC4-compatible scanline/cycle
//! IRQ counter, and write-only OPLL expansion-audio strobes forwarded to the
//! sibling `top-ym2413` VRC7 synthesizer owned by `top-core` \[1]\[2].
//!
//! # Register map
//!
//! Let `x` be `$008` (VRC7b, A3), `$010` (VRC7a, A4), or `$008 | $010`
//! (legacy 85.0 fallback). On page `$9000`, CPU `A5` (`$0020`) separates
//! OPLL register select (`A5 = 0`) from register data (`A5 = 1`).
//!
//! ```text
//! CPU address         Access  Function
//! $6000–$7FFF         RW      Optional 8 KiB WRAM (gated by $E000.7)
//! $8000 / $8000+x     W       D5:0 8 KiB PRG banks at $8000 / $A000
//! $9000               W       D5:0 8 KiB PRG bank at $C000
//! $9000+x             W       OPLL audio register select (A5 = 0; $9010 on VRC7a)
//! $9020+x             W       OPLL audio register data (A5 = 1; $9030 on VRC7a)
//! $A000–$D000 (+0,+x) W       Eight 1 KiB CHR selectors (two per page)
//! $E000               W       D1:0 mirroring (V/H/1A/1B), D6 sound reset, D7 WRAM enable
//! $E000+x             W       8-bit IRQ reload latch
//! $F000               W       IRQ control: D0 enable-after-ack, D1 enable, D2 cycle mode
//! $F000+x             W       IRQ acknowledge (copies D0 -> D1 without reloading)
//! ```
//!
//! # Quirks
//!
//! 1. **A3/A4 board decode and audio gating** (`S-NES-EXP` §2.1, `S-NES-BOARD`
//!    §5.2, `U-1153`). Submapper 1 (`Vrc7b`) decodes `A3` (`$008`) and defaults
//!    to `expansion_audio = false` because the known *Tiny Toon Adventures 2*
//!    PCB omits the 3.579545 MHz resonator and mixing circuit. Submapper 2
//!    (`Vrc7a`) decodes `A4` (`$010`) and defaults to `expansion_audio = true`
//!    (*Lagrange Point*). Submapper 0 (`Legacy85`) ORs `A3 | A4` (`$018`) and
//!    keeps audio disabled unless resolved as audible by board evidence or
//!    explicit metadata.
//! 2. **Sound silence/reset (`$E000.6`)** (`S-NES-EXP` §2.2). Asserting bit 6
//!    gates off OPLL port strobes (`$9010`/`$9030`) and notifies the sibling
//!    OPLL unit to silence output, clear audio registers, and reset tremolo
//!    while preserving vibrato phase.
//! 3. **VRC IRQ** (`S-NES-EXP` §1.3 & §2.1). Shared 8-bit up-counter with
//!    341-dot scanline prescaler (`-3` per M2, `+341` on crossing -> 114, 114,
//!    113 M2 intervals) and cycle mode (`D2 = 1`). Control writes acknowledge
//!    and, when `D1` is set, reload counter and prescaler (341). Acknowledge
//!    clears pending IRQ and copies `D0` to `D1` without reloading.
//!
//! # Known unknowns
//!
//! - `U-1147`: cold power-on RAM/latch state and `M2`-only reset retention.
//! - `U-1153`: premature writes inside 12/84 master-clock OPLL waits and
//!   oscillator/mixer population on unverified boards.
//! - `U-1159`: calibrated console and cartridge expansion mixer gain matrix.
//!
//! # References
//!
//! 1. `S-NES-EXP` §1.3, §2, and §7, `crates/top-cart/src/nes/expansion.rs:42-56`,
//!    `crates/top-cart/src/nes/expansion.rs:138-149`,
//!    `crates/top-cart/src/nes/expansion.rs:168-224`,
//!    `crates/top-cart/src/nes/expansion.rs:498-503`.
//! 2. `S-NES-BOARD` §5.2, `crates/top-cart/src/nes/mod.rs:556-564`.
//! 3. `docs/adr/0029-nes-family.md:173-201` (VRC7 independent resonator clock).
//! 4. `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`.
//! 5. `docs/unknowns/U-1153-nes-vrc7-clock-and-board-gate.md`.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x0400;
const TRAINER_OFFSET: usize = 0x1000;
const PRG_BANK_MASK: u8 = 0x3f;
const SOUND_DISABLE: u8 = 0x40;
const WRAM_ENABLE: u8 = 0x80;
const IRQ_PERIOD: u16 = 341;
const IRQ_AFTER_ACK: u8 = 1;
const IRQ_ENABLE: u8 = 2;
const IRQ_CYCLE_MODE: u8 = 4;

/// Canonical CPU address forwarded in [`AudioStrobe::WriteReg`] for OPLL index writes.
pub const VRC7_AUDIO_ADDR_PORT: u16 = 0x9010;
/// Canonical CPU address forwarded in [`AudioStrobe::WriteReg`] for OPLL data writes.
pub const VRC7_AUDIO_DATA_PORT: u16 = 0x9030;
/// Canonical CPU address forwarded in [`AudioStrobe::WriteReg`] for `$E000` control writes.
pub const VRC7_AUDIO_CTRL_PORT: u16 = 0xe000;

/// Konami VRC7 PCB address-line wiring variant (mapper 85 submappers 0, 1, 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Vrc7Variant {
    /// Legacy mapper 85.0 fallback combining A3 (`$008`) and A4 (`$010`).
    Legacy85 = 0,
    /// Submapper 1 (`VRC7b`): A3 (`$008`), silent PCB by default.
    Vrc7b = 1,
    /// Submapper 2 (`VRC7a`): A4 (`$010`), audible PCB by default.
    Vrc7a = 2,
}

impl Vrc7Variant {
    /// Resolve a supported mapper 85 submapper.
    #[must_use]
    pub const fn from_submapper(submapper: u8) -> Option<Self> {
        match submapper {
            0 => Some(Self::Legacy85),
            1 => Some(Self::Vrc7b),
            2 => Some(Self::Vrc7a),
            _ => None,
        }
    }

    /// Address-line mask wired to the VRC7 register-select pin.
    #[must_use]
    pub const fn select_mask(self) -> u16 {
        match self {
            Self::Legacy85 => 0x0018,
            Self::Vrc7b => 0x0008,
            Self::Vrc7a => 0x0010,
        }
    }
}

/// Resolved ROM, RAM, PCB wiring, and audio capability for a VRC7 cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vrc7Config {
    pub variant: Vrc7Variant,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub battery: bool,
    pub expansion_audio: bool,
    pub payload_sha256: [u8; 32],
}

/// Incompatible cartridge geometry or wiring for mapper 85.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vrc7LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Complete mapper-side register and IRQ continuation for a VRC7 board.
///
/// Sibling OPLL synthesizer state lives in `NVRC` v1 inside `top-core`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc7State {
    #[id(1)]
    pub prg_banks: [u8; 3],
    #[id(2)]
    pub chr_banks: [u8; 8],
    #[id(3)]
    pub mirroring: u8,
    #[id(4)]
    pub wram_enable: bool,
    #[id(5)]
    pub sound_disable: bool,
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

impl Vrc7State {
    /// Deterministic cold-boot VRC7 register state (`U-1147`).
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_banks: [0; 3],
            chr_banks: [0; 8],
            mirroring: mirroring as u8,
            wram_enable: false,
            sound_disable: false,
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
        ) && self.prg_banks.iter().all(|&bank| bank <= PRG_BANK_MASK)
            && self.irq_control <= 7
            && self.irq_prescaler <= IRQ_PERIOD
            && (!self.irq_pending || (self.irq_control & IRQ_ENABLE) != 0)
    }
}

/// Mounted Konami VRC7 board (mapper banking, WRAM, IRQ, and audio strobes).
pub struct Vrc7Board {
    config: Vrc7Config,
    state: Vrc7State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
}

impl Vrc7Board {
    /// Mount raw ROM chips and initialize registers and cartridge RAM.
    ///
    /// # Errors
    /// Refuses incompatible ROM/RAM sizes, four-screen mirroring, or a trainer
    /// without backing PRG-RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Vrc7Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Vrc7LoadError> {
        if !(4 * PRG_BANK_BYTES..=64 * PRG_BANK_BYTES).contains(&prg_rom.len())
            || !prg_rom.len().is_multiple_of(PRG_BANK_BYTES)
        {
            return Err(Vrc7LoadError::PrgRom);
        }
        if chr_rom.len() > 256 * CHR_BANK_BYTES || !chr_rom.len().is_multiple_of(CHR_BANK_BYTES) {
            return Err(Vrc7LoadError::ChrRom);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (8 * CHR_BANK_BYTES..=256 * CHR_BANK_BYTES).contains(&config.chr_ram_len)
                && config.chr_ram_len.is_multiple_of(CHR_BANK_BYTES)
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(Vrc7LoadError::ChrRam);
        }
        if config.prg_ram_len > PRG_BANK_BYTES || (config.battery && config.prg_ram_len == 0) {
            return Err(Vrc7LoadError::PrgRam);
        }
        if config.mirroring == Mirroring::FourScreen {
            return Err(Vrc7LoadError::Mirroring);
        }

        let prg_class = if config.battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut prg_ram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let Some(ram) = prg_ram.as_mut().filter(|ram| ram.len() >= trainer.len()) else {
                return Err(Vrc7LoadError::Trainer);
            };
            for (index, &byte) in trainer.iter().enumerate() {
                let written = ram.set((TRAINER_OFFSET + index) % ram.len(), byte);
                debug_assert!(written);
            }
        }
        let confirmed_prg_ram = prg_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));

        Ok(Self {
            config,
            state: Vrc7State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
        })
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

    /// Whether this resolved PCB populates the 3.579545 MHz resonator and OPLL mixer.
    #[must_use]
    pub const fn has_expansion_audio(&self) -> bool {
        self.config.expansion_audio
    }

    /// Resolved PCB address-line variant (`Legacy85`, `Vrc7b`, or `Vrc7a`).
    #[must_use]
    pub const fn variant(&self) -> Vrc7Variant {
        self.config.variant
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

    /// Stable boot identity covering PCB variant, mirroring, and audio population.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 8] {
        [
            b'V',
            b'R',
            b'C',
            b'7',
            1, // Board policy revision.
            self.config.variant as u8,
            self.config.mirroring as u8,
            u8::from(self.config.expansion_audio),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    /// Whether `$E000.7` currently enables the `$6000–$7FFF` WRAM window.
    #[must_use]
    pub const fn wram_enabled(&self) -> bool {
        self.state.wram_enable
    }

    #[must_use]
    pub const fn save_state(&self) -> Vrc7State {
        self.state
    }

    /// Validate a VRC7 register continuation.
    ///
    /// # Errors
    /// Refuses out-of-range registers, mirroring, or inconsistent IRQ state.
    #[allow(clippy::unused_self)] // Latches validate independently of installed chip sizes.
    pub fn validate_state(&self, state: &Vrc7State) -> Result<(), StateError> {
        if state.valid_shape() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Validate and restore the VRC7 register continuation.
    ///
    /// # Errors
    /// Refuses malformed register values without mutating board state.
    pub fn load_state(&mut self, state: &Vrc7State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        Ok(())
    }

    fn chr_offset(&self, addr14: u16) -> usize {
        let slot = usize::from(addr14 >> 10);
        let bank = usize::from(self.state.chr_banks[slot]);
        let len = self.chr_rom.len().max(self.config.chr_ram_len);
        (bank * CHR_BANK_BYTES + usize::from(addr14 & 0x03ff)) % len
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

impl NesBoardTrait for Vrc7Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        if (0x6000..=0x7fff).contains(&addr) {
            if self.state.wram_enable
                && let Some(ram) = &mut self.prg_ram
            {
                let offset = usize::from(addr - 0x6000) % ram.len();
                let written = ram.set(offset, value);
                debug_assert!(written);
            }
            return None;
        }
        if addr < 0x8000 {
            return None;
        }
        let selected = (addr & self.config.variant.select_mask()) != 0;
        match (addr & 0xf000, selected) {
            (0x8000, false) => self.state.prg_banks[0] = value & PRG_BANK_MASK,
            (0x8000, true) => self.state.prg_banks[1] = value & PRG_BANK_MASK,
            (0x9000, false) => self.state.prg_banks[2] = value & PRG_BANK_MASK,
            (0x9000, true) => {
                if self.config.expansion_audio && !self.state.sound_disable {
                    let canonical = if (addr & 0x0020) != 0 {
                        VRC7_AUDIO_DATA_PORT
                    } else {
                        VRC7_AUDIO_ADDR_PORT
                    };
                    return Some(AudioStrobe::WriteReg {
                        addr: canonical,
                        value,
                    });
                }
            }
            (0xa000, false) => self.state.chr_banks[0] = value,
            (0xa000, true) => self.state.chr_banks[1] = value,
            (0xb000, false) => self.state.chr_banks[2] = value,
            (0xb000, true) => self.state.chr_banks[3] = value,
            (0xc000, false) => self.state.chr_banks[4] = value,
            (0xc000, true) => self.state.chr_banks[5] = value,
            (0xd000, false) => self.state.chr_banks[6] = value,
            (0xd000, true) => self.state.chr_banks[7] = value,
            (0xe000, false) => {
                let mode = match value & 3 {
                    0 => Mirroring::Vertical,
                    1 => Mirroring::Horizontal,
                    2 => Mirroring::OneScreenLow,
                    _ => Mirroring::OneScreenHigh,
                };
                self.state.mirroring = mode as u8;
                self.state.sound_disable = (value & SOUND_DISABLE) != 0;
                self.state.wram_enable = (value & WRAM_ENABLE) != 0;
                if self.config.expansion_audio {
                    return Some(AudioStrobe::WriteReg {
                        addr: VRC7_AUDIO_CTRL_PORT,
                        value,
                    });
                }
            }
            (0xe000, true) => self.state.irq_reload = value,
            (0xf000, false) => {
                self.state.irq_control = value & (IRQ_AFTER_ACK | IRQ_ENABLE | IRQ_CYCLE_MODE);
                self.state.irq_pending = false;
                if (value & IRQ_ENABLE) != 0 {
                    self.state.irq_counter = self.state.irq_reload;
                    self.state.irq_prescaler = IRQ_PERIOD;
                }
            }
            (0xf000, true) => {
                self.state.irq_pending = false;
                self.state.irq_control = (self.state.irq_control & !IRQ_ENABLE)
                    | ((self.state.irq_control & IRQ_AFTER_ACK) << 1);
            }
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
                let written = ram.set(offset, value);
                debug_assert!(written);
            }
        }
    }

    fn tick_m2(&mut self, _m2_cycle: u64) {
        let state = &mut self.state;
        if (state.irq_control & IRQ_ENABLE) == 0 {
            return;
        }
        if (state.irq_control & IRQ_CYCLE_MODE) == 0 {
            if state.irq_prescaler > 3 {
                state.irq_prescaler -= 3;
                return;
            }
            // The subtraction crosses zero; carry the exact remainder.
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

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        if addr < 0x8000 {
            return None;
        }
        let banks = self.prg_rom.len() / PRG_BANK_BYTES;
        let bank = match addr {
            0x8000..=0x9fff => usize::from(self.state.prg_banks[0]) % banks,
            0xa000..=0xbfff => usize::from(self.state.prg_banks[1]) % banks,
            0xc000..=0xdfff => usize::from(self.state.prg_banks[2]) % banks,
            _ => banks - 1,
        };
        Some(bank * PRG_BANK_BYTES + usize::from(addr & 0x1fff))
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x6000..=0x7fff if self.state.wram_enable => self
                .prg_ram
                .as_ref()
                .and_then(|ram| ram.get(usize::from(addr - 0x6000) % ram.len()))
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            0x8000..=0xffff => self
                .prg_rom_offset(addr)
                .and_then(|offset| self.prg_rom_byte(offset))
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            _ => CpuReadResult::OpenBus,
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
        Mirroring::from_u8(self.state.mirroring).unwrap_or(self.config.mirroring)
    }

    fn reset_m2_only(&mut self) {
        // The cartridge sees an M2 pause and retains its latches (U-1147).
    }
}
