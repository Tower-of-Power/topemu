// SPDX-License-Identifier: MPL-2.0
//! Konami `VRC6a` and `VRC6b` cartridge boards and expansion audio (mappers 24 and 26).
//!
//! # Overview
//!
//! Mappers 24 (`VRC6a`) and 26 (`VRC6b`) provide 16 KiB + 8 KiB + fixed 8 KiB
//! `PRG-ROM` banking, optional `$B003.7`-gated `WRAM` at `$6000–$7FFF`, eight
//! 8-bit `CHR` bank registers with configurable pattern and `CHR`/`CIRAM`
//! nametable modes, an `M2`-clocked scanline/cycle IRQ counter, and a linear
//! three-channel expansion synthesizer (two pulse channels plus one sawtooth
//! channel).
//!
//! # Register map
//!
//! Addresses below are canonical mapper 24 (`VRC6a`) addresses after masking
//! with `$F003`. Mapper 26 (`VRC6b`) swaps CPU `A0` and `A1` before register
//! selection, including audio and IRQ registers.
//!
//! | Canonical address | Function |
//! | --- | --- |
//! | `$6000–$7FFF` | Optional `WRAM` (up to 8 KiB), enabled by `$B003.7` |
//! | `$8000–$8003` | `D3:0` 16 KiB `PRG-ROM` bank at `$8000–$BFFF` |
//! | `$9000` / `$A000` | Pulse 1 / 2 control (`D7` ignore duty, `D6:4` duty, `D3:0` volume) |
//! | `$9001` / `$A001` | Pulse 1 / 2 12-bit divider period low byte |
//! | `$9002` / `$A002` | Pulse 1 / 2 period high (`D3:0`) and enable (`D7`) |
//! | `$9003` | Audio frequency scaling (`D0` halt, `D1` shift 4, `D2` shift 8) |
//! | `$B000` | Sawtooth 6-bit accumulator rate (`D5:0`) |
//! | `$B001` / `$B002` | Sawtooth divider period low / high (`D3:0`) and enable (`D7`) |
//! | `$B003` | `PPU` banking mode (`D7` `WRAM`, `D5` pair bit, `D4` `CHR` NT, `D3:2` NT mode, `D1:0` pattern mode) |
//! | `$C000–$C003` | `D4:0` 8 KiB `PRG-ROM` bank at `$C000–$DFFF` (`$E000–$FFFF` fixed to last 8 KiB) |
//! | `$D000–$D003` | 8-bit `CHR` selectors `R0–R3` |
//! | `$E000–$E003` | 8-bit `CHR` selectors `R4–R7` |
//! | `$F000–$F002` | IRQ 8-bit reload, control (`D2` cycle, `D1` enable, `D0` after-ack), acknowledge |
//!
//! # Quirks
//!
//! 1. **Mapper 26 pin swap:** CPU `A0` and `A1` swap before decoding `$F003`.
//!    Other low address bits mirror the decoded register.
//! 2. **Pattern and nametable modes (`$B003`):** Pattern mode 0 maps `R0–R7` to
//!    eight 1 KiB slots; mode 1 uses four pairs from `R0–R3`; modes 2 and 3 use
//!    `R0–R3` plus two pairs from `R4–R5`. Bit 5 clear duplicates each pair bank;
//!    bit 5 set forces even/odd low bits. Nametables select `CHR` when bit 4 is
//!    set and `CIRAM` (using each selected page's low bit) when bit 4 is clear.
//! 3. **IRQ prescaler:** Scanline mode (`D2 = 0`) subtracts 3 per `M2` from a
//!    341-dot prescaler and adds 341 on zero-crossing (114, 114, 113 `M2` cadence).
//!    Cycle mode (`D2 = 1`) clocks the 8-bit up-counter every `M2`. Reloading and
//!    asserting IRQ occurs on the clock following `$FF`. Acknowledge clears IRQ
//!    and copies `D0` to `D1` without reloading.
//! 4. **Expansion audio:** Each channel clocks on an `M2` divider of
//!    `(P >> s) + 1`, where `s` is 8 (`D2`), 4 (`D1`), or 0. Halt (`D0`) freezes
//!    timers and phases while keeping the DAC driven and accepting register
//!    writes. Pulses advance a rising 16-step phase (`0..16`, `D + 1` high steps
//!    or always high when `D7` is set; `U-1152`). Sawtooth advances 14 steps,
//!    adding its 6-bit rate on steps 2, 4, 6, 8, 10, and 12, clearing at step 0,
//!    and contributing its upper 5 accumulator bits. Disabling resets pulse phase
//!    or saw step/accumulator while retaining the pending divider count. The
//!    linear 0–61 sum scales by [`VRC6_STEP_Q15`] (`326`) into signed Q15
//!    (`15 * 326 = 4890` vs native `PULSE_LUT[15] = 4895`).
//!
//! # Known unknowns
//!
//! - `U-1152`: first pulse phase direction, live shift writes, and non-NTSC IRQ.
//! - `U-1159`: calibrated board/console expansion mixer gain and polarity matrix.
//! - `U-1147`: cold power-on and `M2`-pause soft-reset latch retention.
//!
//! # References
//!
//! - `crates/top-cart/src/nes/expansion.rs:28-41,115-170,393-401` (`S-NES-EXP`).
//! - `docs/adr/0029-nes-family.md:230,287-292`.
//! - `docs/unknowns/U-1152-nes-vrc6-phase-and-irq.md`.
//! - `docs/unknowns/U-1159-nes-expansion-mixer-calibration.md`.
//! - `docs/unknowns/U-1147-nes-board-poweron-ram-and-latch-undefined-state.md`.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_16K_BYTES: usize = 0x4000;
const PRG_8K_BYTES: usize = 0x2000;
const CHR_BANK_BYTES: usize = 0x0400;
const IRQ_PERIOD: u16 = 341;
const IRQ_AFTER_ACK: u8 = 1;
const IRQ_ENABLE: u8 = 2;
const IRQ_CYCLE_MODE: u8 = 4;
const PPU_MODE_MASK: u8 = 0xbf;
const PPU_WRAM_ENABLE: u8 = 0x80;
const PPU_PAIR_LOW_BIT: u8 = 0x20;
const PPU_CHR_NAMETABLES: u8 = 0x10;
const AUDIO_HALT: u8 = 0x01;
const AUDIO_SHIFT_4: u8 = 0x02;
const AUDIO_SHIFT_8: u8 = 0x04;
const AUDIO_SCALING_MASK: u8 = AUDIO_HALT | AUDIO_SHIFT_4 | AUDIO_SHIFT_8;
const MAX_PERIOD: u16 = 0x0fff;
const MAX_TIMER: u16 = 0x1000;

/// Linear signed Q15 weight per digital `VRC6` DAC code (`0..=61`).
///
/// One full `VRC6` pulse (`15 * 326 = 4890`) matches one full native Ricoh
/// pulse (`PULSE_LUT[15] = 4895`), and the 61-code peak (`19_886`) fits inside
/// `i16` and the canonical resampler headroom (`S-NES-EXP` §7, `U-1159`).
pub const VRC6_STEP_Q15: i16 = 326;

/// PCB address-line wiring variant for Konami `VRC6` cartridges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Vrc6Variant {
    /// Mapper 24 (`VRC6a`): canonical CPU `A0` / `A1` order.
    Vrc6a,
    /// Mapper 26 (`VRC6b`): swapped CPU `A0` / `A1` lines.
    Vrc6b,
}

impl Vrc6Variant {
    /// Resolve a supported `VRC6` mapper number.
    #[must_use]
    pub const fn from_mapper(mapper: u16) -> Option<Self> {
        match mapper {
            24 => Some(Self::Vrc6a),
            26 => Some(Self::Vrc6b),
            _ => None,
        }
    }

    /// Canonical iNES / NES 2.0 mapper number for this variant.
    #[must_use]
    pub const fn mapper_id(self) -> u8 {
        match self {
            Self::Vrc6a => 24,
            Self::Vrc6b => 26,
        }
    }

    pub(super) const fn supports_mirroring(mirroring: Mirroring) -> bool {
        !matches!(mirroring, Mirroring::FourScreen)
    }

    /// Translate a CPU write address in `$8000–$FFFF` to canonical mapper 24 order.
    #[must_use]
    pub const fn register(self, addr: u16) -> u16 {
        match self {
            Self::Vrc6a => addr & 0xf003,
            Self::Vrc6b => (addr & 0xf000) | ((addr & 0x0001) << 1) | ((addr & 0x0002) >> 1),
        }
    }
}

/// Resolved ROM, RAM, and PCB wiring for a `VRC6` cartridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vrc6Config {
    pub variant: Vrc6Variant,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub chr_ram_len: usize,
    pub battery: bool,
    pub expansion_audio: bool,
    pub payload_sha256: [u8; 32],
}

/// Geometry refused by the `VRC6` cartridge constructor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vrc6LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Persisted state of one `VRC6` pulse channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc6PulseState {
    #[id(1)]
    pub control: u8,
    #[id(2)]
    pub period: u16,
    #[id(3)]
    pub timer: u16,
    #[id(4)]
    pub phase: u8,
    #[id(5)]
    pub enabled: bool,
}

impl Vrc6PulseState {
    /// Deterministic power-on state for a silenced `VRC6` pulse channel.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            control: 0,
            period: 0,
            timer: 1,
            phase: 0,
            enabled: false,
        }
    }

    pub(super) const fn valid_shape(self) -> bool {
        self.period <= MAX_PERIOD
            && self.timer >= 1
            && self.timer <= MAX_TIMER
            && self.phase < 16
            && (self.enabled || self.phase == 0)
    }

    /// Current 4-bit digital pulse output (`0..=15`).
    #[must_use]
    pub const fn output(self) -> u8 {
        if !self.enabled {
            return 0;
        }
        let volume = self.control & 0x0f;
        if self.control & 0x80 != 0 {
            return volume;
        }
        let duty = (self.control >> 4) & 0x07;
        if self.phase <= duty { volume } else { 0 }
    }

    fn write_control(&mut self, value: u8) {
        self.control = value;
    }

    fn write_period_low(&mut self, value: u8) {
        self.period = (self.period & 0x0f00) | u16::from(value);
    }

    fn write_period_high(&mut self, value: u8) {
        self.period = (self.period & 0x00ff) | (u16::from(value & 0x0f) << 8);
        self.enabled = value & 0x80 != 0;
        if !self.enabled {
            self.phase = 0;
        }
    }

    fn tick(&mut self, shift: u8) {
        if !self.enabled {
            return;
        }
        if self.timer <= 1 {
            self.timer = (self.period >> shift) + 1;
            self.phase = (self.phase + 1) & 0x0f;
        } else {
            self.timer -= 1;
        }
    }
}

/// Persisted state of the `VRC6` sawtooth channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc6SawState {
    #[id(1)]
    pub rate: u8,
    #[id(2)]
    pub period: u16,
    #[id(3)]
    pub timer: u16,
    #[id(4)]
    pub step: u8,
    #[id(5)]
    pub accumulator: u8,
    #[id(6)]
    pub enabled: bool,
}

impl Vrc6SawState {
    /// Deterministic power-on state for a silenced `VRC6` sawtooth channel.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            rate: 0,
            period: 0,
            timer: 1,
            step: 0,
            accumulator: 0,
            enabled: false,
        }
    }

    pub(super) const fn valid_shape(self) -> bool {
        self.rate <= 0x3f
            && self.period <= MAX_PERIOD
            && self.timer >= 1
            && self.timer <= MAX_TIMER
            && self.step < 14
            && (self.enabled || (self.step == 0 && self.accumulator == 0))
    }

    /// Current 5-bit digital sawtooth output (`0..=31`).
    #[must_use]
    pub const fn output(self) -> u8 {
        if self.enabled {
            self.accumulator >> 3
        } else {
            0
        }
    }

    fn write_rate(&mut self, value: u8) {
        self.rate = value & 0x3f;
    }

    fn write_period_low(&mut self, value: u8) {
        self.period = (self.period & 0x0f00) | u16::from(value);
    }

    fn write_period_high(&mut self, value: u8) {
        self.period = (self.period & 0x00ff) | (u16::from(value & 0x0f) << 8);
        self.enabled = value & 0x80 != 0;
        if !self.enabled {
            self.step = 0;
            self.accumulator = 0;
        }
    }

    fn tick(&mut self, shift: u8) {
        if !self.enabled {
            return;
        }
        if self.timer <= 1 {
            self.timer = (self.period >> shift) + 1;
            self.step += 1;
            if self.step == 14 {
                self.step = 0;
                self.accumulator = 0;
            } else if self.step & 1 == 0 {
                self.accumulator = self.accumulator.wrapping_add(self.rate);
            }
        } else {
            self.timer -= 1;
        }
    }
}

/// Complete `VRC6` mapper, IRQ, and expansion audio continuation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc6State {
    #[id(1)]
    pub prg_bank_16k: u8,
    #[id(2)]
    pub prg_bank_8k: u8,
    #[id(3)]
    pub chr_banks: [u8; 8],
    #[id(4)]
    pub ppu_mode: u8,
    #[id(5)]
    pub irq_reload: u8,
    #[id(6)]
    pub irq_counter: u8,
    #[id(7)]
    pub irq_control: u8,
    #[id(8)]
    pub irq_prescaler: u16,
    #[id(9)]
    pub irq_pending: bool,
    #[id(10)]
    pub audio_scaling: u8,
    #[id(11)]
    pub pulses: [Vrc6PulseState; 2],
    #[id(12)]
    pub saw: Vrc6SawState,
}

impl Vrc6State {
    /// Deterministic cold-boot registers matching `mirroring` in `$B003`.
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        let ppu_mode = match mirroring {
            Mirroring::Vertical => 0x20,
            Mirroring::Horizontal | Mirroring::FourScreen => 0x24,
            Mirroring::OneScreenLow => 0x28,
            Mirroring::OneScreenHigh => 0x2c,
        };
        Self {
            prg_bank_16k: 0,
            prg_bank_8k: 0,
            chr_banks: [0; 8],
            ppu_mode,
            irq_reload: 0,
            irq_counter: 0,
            irq_control: 0,
            irq_prescaler: 0,
            irq_pending: false,
            audio_scaling: 0,
            pulses: [Vrc6PulseState::cold(); 2],
            saw: Vrc6SawState::cold(),
        }
    }

    pub(super) const fn period_shift(&self) -> u8 {
        if self.audio_scaling & AUDIO_SHIFT_8 != 0 {
            8
        } else if self.audio_scaling & AUDIO_SHIFT_4 != 0 {
            4
        } else {
            0
        }
    }

    /// Combined 6-bit linear digital DAC code (`0..=61`).
    #[must_use]
    pub const fn audio_code(&self) -> u8 {
        self.pulses[0].output() + self.pulses[1].output() + self.saw.output()
    }

    /// Board-scaled signed Q15 expansion sample (`0..=19_886`).
    #[must_use]
    pub fn audio_sample_q15(&self) -> i16 {
        i16::from(self.audio_code()) * VRC6_STEP_Q15
    }

    pub(super) const fn valid_shape(&self) -> bool {
        self.prg_bank_16k <= 0x0f
            && self.prg_bank_8k <= 0x1f
            && self.ppu_mode & !PPU_MODE_MASK == 0
            && self.irq_control <= 7
            && self.irq_prescaler <= IRQ_PERIOD
            && (!self.irq_pending || self.irq_control & IRQ_ENABLE != 0)
            && self.audio_scaling <= AUDIO_SCALING_MASK
            && self.pulses[0].valid_shape()
            && self.pulses[1].valid_shape()
            && self.saw.valid_shape()
    }
}

/// Mounted Konami `VRC6` cartridge with its banking, IRQ, and audio state.
pub struct Vrc6Board {
    config: Vrc6Config,
    state: Vrc6State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg_ram: Option<Box<[u8]>>,
    pending_audio: Option<AudioStrobe>,
}

impl Vrc6Board {
    /// Mount the chip contents and initialize `VRC6` registers and audio state.
    ///
    /// # Errors
    /// Refuses incompatible ROM or RAM sizes, mirroring, or a trainer without backing RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Vrc6Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Vrc6LoadError> {
        if !(2 * PRG_16K_BYTES..=16 * PRG_16K_BYTES).contains(&prg_rom.len())
            || !prg_rom.len().is_multiple_of(PRG_16K_BYTES)
        {
            return Err(Vrc6LoadError::PrgRom);
        }
        if chr_rom.len() > 256 * CHR_BANK_BYTES || !chr_rom.len().is_multiple_of(CHR_BANK_BYTES) {
            return Err(Vrc6LoadError::ChrRom);
        }
        if config.prg_ram_len > PRG_8K_BYTES {
            return Err(Vrc6LoadError::PrgRam);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (8 * CHR_BANK_BYTES..=256 * CHR_BANK_BYTES).contains(&config.chr_ram_len)
                && config.chr_ram_len.is_multiple_of(CHR_BANK_BYTES)
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(Vrc6LoadError::ChrRam);
        }
        if !Vrc6Variant::supports_mirroring(config.mirroring) {
            return Err(Vrc6LoadError::Mirroring);
        }
        let prg_class = if config.battery {
            MemClass::Durable
        } else {
            MemClass::Volatile
        };
        let mut work_ram = ram_block(1, prg_class, config.prg_ram_len);
        if let Some(trainer) = trainer {
            let ram = work_ram
                .as_mut()
                .filter(|ram| ram.len() >= trainer.len())
                .ok_or(Vrc6LoadError::Trainer)?;
            for (index, &value) in trainer.iter().enumerate() {
                let offset = (0x1000 + index) % ram.len();
                let _ = ram.set(offset, value);
            }
        }
        let confirmed_prg_ram = work_ram
            .as_ref()
            .filter(|_| config.battery)
            .map(|ram| Box::from(ram.bytes()));
        Ok(Self {
            config,
            state: Vrc6State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram: work_ram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            confirmed_prg_ram,
            pending_audio: None,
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

    #[must_use]
    pub const fn has_expansion_audio(&self) -> bool {
        self.config.expansion_audio
    }

    #[must_use]
    pub const fn wram_enabled(&self) -> bool {
        self.state.ppu_mode & PPU_WRAM_ENABLE != 0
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

    /// Stable boot identity for the `VRC6` variant, mirroring, and audio wiring.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 7] {
        [
            b'V',
            b'R',
            b'6',
            1,
            self.config.variant.mapper_id(),
            self.config.mirroring as u8,
            u8::from(self.config.expansion_audio),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Vrc6State {
        self.state
    }

    /// Expected board-scaled Q15 expansion audio sample for `state`.
    #[must_use]
    pub fn audio_sample_for_state(&self, state: &Vrc6State) -> i16 {
        if self.config.expansion_audio {
            state.audio_sample_q15()
        } else {
            0
        }
    }

    /// Validate a `VRC6` register, IRQ, and audio continuation.
    ///
    /// # Errors
    /// Refuses malformed register, timer, phase, or IRQ fields.
    #[allow(clippy::unused_self)]
    pub fn validate_state(&self, state: &Vrc6State) -> Result<(), StateError> {
        if state.valid_shape() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Restore a validated `VRC6` continuation.
    ///
    /// # Errors
    /// Refuses malformed register, timer, phase, or IRQ fields.
    pub fn load_state(&mut self, state: &Vrc6State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        self.pending_audio = None;
        Ok(())
    }

    fn prg_offset(&self, addr: u16) -> usize {
        match addr {
            0x8000..=0xbfff => {
                let banks16 = self.prg_rom.len() / PRG_16K_BYTES;
                let bank = usize::from(self.state.prg_bank_16k) % banks16;
                bank * PRG_16K_BYTES + (usize::from(addr) & (PRG_16K_BYTES - 1))
            }
            0xc000..=0xdfff => {
                let banks8 = self.prg_rom.len() / PRG_8K_BYTES;
                let bank = usize::from(self.state.prg_bank_8k) % banks8;
                bank * PRG_8K_BYTES + (usize::from(addr) & (PRG_8K_BYTES - 1))
            }
            _ => {
                let last8 = self.prg_rom.len() / PRG_8K_BYTES - 1;
                last8 * PRG_8K_BYTES + (usize::from(addr) & (PRG_8K_BYTES - 1))
            }
        }
    }

    fn pattern_bank(&self, addr14: u16) -> u8 {
        let regs = &self.state.chr_banks;
        let slot = usize::from((addr14 >> 10) & 7);
        let pair_bit = self.state.ppu_mode & PPU_PAIR_LOW_BIT != 0;
        let pair = |reg: u8, upper: bool| {
            if pair_bit {
                if upper { reg | 1 } else { reg & !1 }
            } else {
                reg
            }
        };
        match self.state.ppu_mode & 0x03 {
            0 => regs[slot],
            1 => pair(regs[slot >> 1], slot & 1 != 0),
            _ => {
                if slot < 4 {
                    regs[slot]
                } else {
                    pair(regs[4 + ((slot - 4) >> 1)], slot & 1 != 0)
                }
            }
        }
    }

    fn nametable_pages(&self) -> [u8; 4] {
        let regs = &self.state.chr_banks;
        let mode = self.state.ppu_mode;
        match mode & 0x2f {
            0x20 | 0x27 => [regs[6] & !1, regs[6] | 1, regs[7] & !1, regs[7] | 1],
            0x23 | 0x24 => [regs[6] & !1, regs[7] & !1, regs[6] | 1, regs[7] | 1],
            0x28 | 0x2f => [regs[6] & !1, regs[6] & !1, regs[7] & !1, regs[7] & !1],
            0x2b | 0x2c => [regs[6] | 1, regs[7] | 1, regs[6] | 1, regs[7] | 1],
            _ => match mode & 0x07 {
                0 | 6 | 7 => [regs[6], regs[6], regs[7], regs[7]],
                1 | 5 => [regs[4], regs[5], regs[6], regs[7]],
                _ => [regs[6], regs[7], regs[6], regs[7]],
            },
        }
    }

    fn chr_offset(&self, bank: u8, addr14: u16) -> usize {
        let len = self.chr_rom.len().max(self.config.chr_ram_len);
        (usize::from(bank) * CHR_BANK_BYTES + usize::from(addr14 & 0x03ff)) % len
    }

    fn read_chr(&self, bank: u8, addr14: u16) -> u8 {
        let offset = self.chr_offset(bank, addr14);
        if let Some(ram) = &self.chr_ram {
            ram.get(offset).unwrap_or(0)
        } else {
            self.chr_rom.get(offset).copied().unwrap_or(0)
        }
    }

    fn write_chr(&mut self, bank: u8, addr14: u16, value: u8) {
        let offset = self.chr_offset(bank, addr14);
        if let Some(ram) = &mut self.chr_ram {
            let _ = ram.set(offset, value);
        }
    }

    const fn audio_write_strobe(&self, addr: u16, value: u8) -> Option<AudioStrobe> {
        if self.config.expansion_audio {
            Some(AudioStrobe::WriteReg { addr, value })
        } else {
            None
        }
    }

    fn write_register(&mut self, reg: u16, value: u8) -> Option<AudioStrobe> {
        match reg {
            0x8000..=0x8003 => self.state.prg_bank_16k = value & 0x0f,
            0x9000 => {
                self.state.pulses[0].write_control(value);
                return self.audio_write_strobe(reg, value);
            }
            0x9001 => {
                self.state.pulses[0].write_period_low(value);
                return self.audio_write_strobe(reg, value);
            }
            0x9002 => {
                self.state.pulses[0].write_period_high(value);
                return self.audio_write_strobe(reg, value);
            }
            0x9003 => {
                self.state.audio_scaling = value & AUDIO_SCALING_MASK;
                return self.audio_write_strobe(reg, value);
            }
            0xa000 => {
                self.state.pulses[1].write_control(value);
                return self.audio_write_strobe(reg, value);
            }
            0xa001 => {
                self.state.pulses[1].write_period_low(value);
                return self.audio_write_strobe(reg, value);
            }
            0xa002 => {
                self.state.pulses[1].write_period_high(value);
                return self.audio_write_strobe(reg, value);
            }
            0xb000 => {
                self.state.saw.write_rate(value);
                return self.audio_write_strobe(reg, value);
            }
            0xb001 => {
                self.state.saw.write_period_low(value);
                return self.audio_write_strobe(reg, value);
            }
            0xb002 => {
                self.state.saw.write_period_high(value);
                return self.audio_write_strobe(reg, value);
            }
            0xb003 => self.state.ppu_mode = value & PPU_MODE_MASK,
            0xc000..=0xc003 => self.state.prg_bank_8k = value & 0x1f,
            0xd000..=0xd003 => self.state.chr_banks[usize::from(reg & 3)] = value,
            0xe000..=0xe003 => self.state.chr_banks[4 + usize::from(reg & 3)] = value,
            0xf000..=0xf002 => self.write_irq(reg & 3, value),
            _ => {}
        }
        None
    }

    fn write_irq(&mut self, select: u16, value: u8) {
        let state = &mut self.state;
        match select {
            0 => state.irq_reload = value,
            1 => {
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

    fn tick_irq(&mut self) {
        let state = &mut self.state;
        if state.irq_control & IRQ_ENABLE == 0 {
            return;
        }
        if state.irq_control & IRQ_CYCLE_MODE == 0 {
            if state.irq_prescaler > 3 {
                state.irq_prescaler -= 3;
                return;
            }
            state.irq_prescaler += IRQ_PERIOD - 3;
        }
        if state.irq_counter == 0xff {
            state.irq_counter = state.irq_reload;
            state.irq_pending = true;
        } else {
            state.irq_counter += 1;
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

impl NesBoardTrait for Vrc6Board {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x6000..=0x7fff => {
                if self.state.ppu_mode & PPU_WRAM_ENABLE != 0
                    && let Some(ram) = &mut self.prg_ram
                {
                    let offset = usize::from(addr - 0x6000) % ram.len();
                    let _ = ram.set(offset, value);
                }
                None
            }
            0x8000..=0xffff => self.write_register(self.config.variant.register(addr), value),
            _ => None,
        }
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let bank = self.pattern_bank(addr14);
            self.write_chr(bank, addr14, value);
        } else {
            let quad = usize::from((addr14 >> 10) & 3);
            let page = self.nametable_pages()[quad];
            if self.state.ppu_mode & PPU_CHR_NAMETABLES != 0 {
                self.write_chr(page, addr14, value);
            } else {
                let idx = (usize::from(page & 1) << 10) | usize::from(addr14 & 0x03ff);
                ciram[idx] = value;
            }
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        self.tick_irq();
        if self.state.audio_scaling & AUDIO_HALT == 0 {
            let shift = self.state.period_shift();
            self.state.pulses[0].tick(shift);
            self.state.pulses[1].tick(shift);
            self.state.saw.tick(shift);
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

    fn audio_sample(&self) -> Option<i16> {
        Some(self.audio_sample_for_state(&self.state))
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
            0x6000..=0x7fff if self.state.ppu_mode & PPU_WRAM_ENABLE != 0 => self
                .prg_ram
                .as_ref()
                .and_then(|ram| ram.get(usize::from(addr - 0x6000) % ram.len())),
            0x8000..=0xffff => self.prg_rom.get(self.prg_offset(addr)).copied(),
            _ => None,
        };
        byte.map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            return self.read_chr(self.pattern_bank(addr14), addr14);
        }
        let quad = usize::from((addr14 >> 10) & 3);
        let page = self.nametable_pages()[quad];
        if self.state.ppu_mode & PPU_CHR_NAMETABLES != 0 {
            self.read_chr(page, addr14)
        } else {
            let idx = (usize::from(page & 1) << 10) | usize::from(addr14 & 0x03ff);
            ciram[idx]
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
        let pages = self.nametable_pages().map(|page| page & 1);
        match pages {
            [0, 1, 0, 1] => Mirroring::Vertical,
            [0, 0, 1, 1] => Mirroring::Horizontal,
            [0, 0, 0, 0] => Mirroring::OneScreenLow,
            [1, 1, 1, 1] => Mirroring::OneScreenHigh,
            _ => self.config.mirroring,
        }
    }

    fn reset_m2_only(&mut self) {
        // The cartridge sees an M2 pause and retains its state (U-1147).
    }
}
