// SPDX-License-Identifier: MPL-2.0
//! Standalone deterministic Nintendo Sound Format (`NSF` / `NSF2` / `NSFe`)
//! player board for `top-core::nes` (`M-NES` C13, `#860`).
//!
//! # Overview
//!
//! Executes NSF 6502 music programs directly on [`RicohCpu`] (`RP2A03` /
//! `RP2A07`) and [`NesApu`] with optional simultaneous expansion audio across
//! all six supported chips (`VRC6`, `VRC7`/`YM2413`, `FDS`, `MMC5`, `N163`,
//! and `Sunsoft 5B`), completely orthogonal to `top_core::nes::NesBoard`
//! and savestate schemas (`NESC` / `NVRC`).
//!
//! # References
//!
//! - `crates/top-music/src/nsf.rs` (`S-NES-NSF`, Stage 1 clean-room spec).
//! - `crates/top-apu/src/resampler.rs` (canonical 48 kHz box integrator + 90 Hz HPF).
//! - `crates/top-nes/src/vrc7_audio.rs` (exact rational 3.579545 MHz resonator step ratio).
//! - `crates/top-core/src/nes/sunsoft5b.rs` (sibling `Sunsoft 5B` PSG unit).

#![deny(clippy::float_arithmetic)]

use alloc::{boxed::Box, vec};
use core::fmt;

use top_6502::{AccessKind, Direction, Lines, Proposal, Timing};
use top_apu::{ApuStems, DmcDmaAction, NesApu, NesApuRevision, PULSE_LUT, Resampler, mix};
use top_bus::av::{AudioSink, PcmBatch};
use top_cart::nes::{
    fds::FdsAudio,
    mmc5::Mmc5AudioState,
    n163::{N163AudioLevel, N163State},
    vrc6::Vrc6State,
};
use top_time::{NesTimebase, NesTimingProfile};
use top_ym2413::{Vrc7Opll, Ym2413};

use top_cart::nes::board::Mirroring;

use super::{cpu::RicohCpu, profile::NesConsoleProfile, sunsoft5b::Sunsoft5bAudio, vrc7_audio};

const CPU_RAM_LEN: usize = 0x0800;
const WORK_RAM_LEN: usize = 0x2000;
const LINEAR_ROM_LEN: usize = 0x8000;
const MMC5_EXRAM_LEN: usize = 0x03f6; // $5C00..=$5FF5 (1,014 bytes; $5FF6..=$5FFF are banks)
const BANK_SIZE: usize = 0x1000;
const MAX_BANKED_BYTES: usize = 256 * BANK_SIZE;
const TRAMPOLINE_BASE: u16 = 0x4100;
const TRAMPOLINE_LEN: usize = 0x40;
const RESET_TRAMPOLINE_ADDR: u16 = 0x4100;
const NMI_TRAMPOLINE_ADDR: u16 = 0x4120;
const NMI_TRAMPOLINE_END: u16 = 0x4130;
const STROBE_INIT_ARM: u16 = 0x4118;
const STROBE_PLAY_DONE: u16 = 0x4119;
const PENDING_CAP: usize = 16;

const VRC7_MAX_PARTIAL: i16 = 6 * 256;
const VRC7_GAIN: i16 = 16;

/// Reference millibel levels per `NSFe` `mixe` device ID `0..=7` (`S-NES-NSF` §9).
const MIXE_REF_MB: [i32; 8] = [0, -20, 0, 1_100, 700, 0, 1_100, -130];

/// Exact Q12 (`4096 = 1.0`) lookup table for `2^(k/64)`, `k in 0..64`.
const POW2_FRAC_Q12: [u32; 64] = [
    4096, 4141, 4186, 4231, 4277, 4324, 4371, 4419, 4467, 4515, 4565, 4614, 4664, 4715, 4767, 4819,
    4871, 4924, 4978, 5032, 5087, 5142, 5198, 5255, 5312, 5370, 5428, 5487, 5547, 5607, 5668, 5730,
    5793, 5856, 5919, 5984, 6049, 6115, 6182, 6249, 6317, 6386, 6455, 6526, 6597, 6668, 6741, 6814,
    6889, 6964, 7039, 7116, 7194, 7272, 7351, 7431, 7512, 7594, 7677, 7760, 7845, 7930, 8016, 8104,
];

/// Expansion audio chip enable bitmask (matches NSF header `$07B` bits `0..=5`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct NsfExpansionMask(u8);

impl NsfExpansionMask {
    pub const VRC6: u8 = 1 << 0;
    pub const VRC7: u8 = 1 << 1;
    pub const FDS: u8 = 1 << 2;
    pub const MMC5: u8 = 1 << 3;
    pub const N163: u8 = 1 << 4;
    pub const SUNSOFT_5B: u8 = 1 << 5;
    pub const SUPPORTED: u8 =
        Self::VRC6 | Self::VRC7 | Self::FDS | Self::MMC5 | Self::N163 | Self::SUNSOFT_5B;

    /// Construct from a raw `$07B` bitmask.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Raw bitmask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether unsupported expansion bits (VT02+ bit 6 or reserved bit 7) are set.
    #[must_use]
    pub const fn has_unsupported(self) -> bool {
        (self.0 & !Self::SUPPORTED) != 0
    }

    #[must_use]
    pub const fn vrc6(self) -> bool {
        (self.0 & Self::VRC6) != 0
    }

    #[must_use]
    pub const fn vrc7(self) -> bool {
        (self.0 & Self::VRC7) != 0
    }

    #[must_use]
    pub const fn fds(self) -> bool {
        (self.0 & Self::FDS) != 0
    }

    #[must_use]
    pub const fn mmc5(self) -> bool {
        (self.0 & Self::MMC5) != 0
    }

    #[must_use]
    pub const fn n163(self) -> bool {
        (self.0 & Self::N163) != 0
    }

    #[must_use]
    pub const fn sunsoft_5b(self) -> bool {
        (self.0 & Self::SUNSOFT_5B) != 0
    }
}

/// NSF2 runtime feature bitmask (matches header `$07C` / `NSFe` `NSF2` bits `4..=6`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Nsf2FeatureMask(u8);

impl Nsf2FeatureMask {
    pub const IRQ: u8 = 1 << 4;
    pub const NON_RETURNING_INIT: u8 = 1 << 5;
    pub const SUPPRESS_PLAY: u8 = 1 << 6;

    /// Construct from raw `$07C` feature bits (ignoring metadata-suffix bit 7).
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & (Self::IRQ | Self::NON_RETURNING_INIT | Self::SUPPRESS_PLAY))
    }

    #[must_use]
    pub const fn irq(self) -> bool {
        (self.0 & Self::IRQ) != 0
    }

    #[must_use]
    pub const fn non_returning_init(self) -> bool {
        (self.0 & Self::NON_RETURNING_INIT) != 0
    }

    #[must_use]
    pub const fn suppress_play(self) -> bool {
        (self.0 & Self::SUPPRESS_PLAY) != 0
    }
}

/// OPLL chip variant selected for VRC7 expansion audio.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NsfVrc7Chip {
    /// Konami VRC7 (`DS1001`, 6 melody channels).
    #[default]
    Vrc7,
    /// Yamaha YM2413 (9 melody channels or 6 melody + 5 rhythm).
    Ym2413,
}

/// Optional VRC7 / YM2413 chip selection and custom patch table.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfVrc7Config {
    pub chip: NsfVrc7Chip,
    pub custom_patches: Option<[[u8; 8]; 18]>,
}

/// `PLAY` invocation cadence for the player board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NsfBoardCadence {
    /// Exact video frame cadence (`714,736` NTSC or `1,063,920` PAL/Dendy ticks).
    NominalFrame,
    /// Explicit microsecond period (`p > 0`).
    Microseconds(u16),
}

/// Optional per-device millibel (`0.01 dB`) mix overrides (`S-NES-NSF` §9).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfMixLevels {
    pub levels_mb: [Option<i16>; 8],
}

/// Complete resolved hardware configuration for [`NsfPlayerBoard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NsfBoardConfig {
    pub timing: NesTimingProfile,
    pub load_addr: u16,
    pub init_addr: u16,
    pub play_addr: u16,
    pub banked: bool,
    pub init_banks: [u8; 8],
    pub expansion: NsfExpansionMask,
    pub features: Nsf2FeatureMask,
    pub cadence: NsfBoardCadence,
    pub vrc7: NsfVrc7Config,
    pub mix: NsfMixLevels,
}

/// Errors returned when constructing [`NsfPlayerBoard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NsfBoardError {
    /// Expansion bitmask requested unsupported hardware (VT02+ bit 6 or reserved bit 7).
    UnsupportedExpansion(u8),
    /// Load, `INIT`, or callable `PLAY` address fell outside the permitted window.
    InvalidAddress,
    /// Explicit microsecond `PLAY` cadence was zero.
    ZeroCadence,
}

impl fmt::Display for NsfBoardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::UnsupportedExpansion(bits) => {
                write!(f, "unsupported NSF expansion flags ${bits:02X}")
            }
            Self::InvalidAddress => f.write_str("invalid NSF load, INIT, or PLAY address"),
            Self::ZeroCadence => f.write_str("NSF PLAY cadence must be non-zero"),
        }
    }
}

impl core::error::Error for NsfBoardError {}

/// Live signed Q15 sample stems per expansion chip for verification and inspection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NsfExpansionSamples {
    pub vrc6: i16,
    pub vrc7: i16,
    pub fds: i16,
    pub mmc5: i16,
    pub n163: i16,
    pub sunsoft_5b: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NsfDmcDma {
    Idle,
    Pending,
    Dummy,
    Align,
    Get,
}

enum OpllCore {
    Vrc7(Vrc7Opll),
    Ym2413(Ym2413),
}

struct NsfVrc7Unit {
    core: OpllCore,
    custom_patches: Option<[[u8; 8]; 18]>,
    floor_tick: u64,
    phase_rem: u32,
    partial_sum: i32,
    held_stem: i16,
}

impl NsfVrc7Unit {
    fn cold(cfg: NsfVrc7Config) -> Self {
        let core = match cfg.chip {
            NsfVrc7Chip::Vrc7 => OpllCore::Vrc7(Vrc7Opll::cold()),
            NsfVrc7Chip::Ym2413 => OpllCore::Ym2413(Ym2413::default()),
        };
        Self {
            core,
            custom_patches: cfg.custom_patches,
            floor_tick: 0,
            phase_rem: 0,
            partial_sum: 0,
            held_stem: 0,
        }
    }

    const fn due_tick(&self) -> u64 {
        self.floor_tick
            .saturating_add(if self.phase_rem == 0 { 0 } else { 1 })
    }

    const fn held_sample(&self) -> i16 {
        self.held_stem
    }

    fn write_address(&mut self, value: u8) {
        match &mut self.core {
            OpllCore::Vrc7(chip) => chip.write_address(value),
            OpllCore::Ym2413(chip) => chip.write_address(value),
        }
    }

    fn write_data(&mut self, value: u8) {
        match &mut self.core {
            OpllCore::Vrc7(chip) => chip.write_data(value),
            OpllCore::Ym2413(chip) => chip.write_data(value),
        }
    }

    fn step(&mut self, timing: NesTimingProfile) {
        let (p_step, q_step) = vrc7_audio::step_ratio(timing);
        let sum = u64::from(self.phase_rem) + p_step;
        self.floor_tick = self.floor_tick.saturating_add(sum / q_step);
        self.phase_rem = u32::try_from(sum % q_step).unwrap_or(0);

        match &mut self.core {
            OpllCore::Vrc7(chip) => {
                let mo = chip.clock_with_patches(self.custom_patches.as_ref());
                let centered = if mo > 0 { mo - 1 } else { mo };
                self.partial_sum = self.partial_sum.saturating_add(i32::from(centered));
                if chip.step() == 0 {
                    let limit = i32::from(VRC7_MAX_PARTIAL);
                    let clamped = self.partial_sum.clamp(-limit, limit);
                    self.partial_sum = 0;
                    self.held_stem = i16::try_from(clamped)
                        .unwrap_or(0)
                        .saturating_mul(VRC7_GAIN);
                }
            }
            OpllCore::Ym2413(chip) => {
                let [mo, ro] = chip.clock_with_patches(self.custom_patches.as_ref());
                let c_mo = if mo > 0 { mo - 1 } else { mo };
                let prev_ro = if ro > 0 { ro - 1 } else { ro };
                self.partial_sum = self
                    .partial_sum
                    .saturating_add(i32::from(c_mo))
                    .saturating_add(i32::from(prev_ro));
                if chip.step() == 0 {
                    let scaled = self.partial_sum.saturating_mul(i32::from(VRC7_GAIN));
                    self.partial_sum = 0;
                    self.held_stem =
                        i16::try_from(scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
                            .unwrap_or(0);
                }
            }
        }
    }
}

struct FrameRing {
    buf: [[i16; 2]; PENDING_CAP],
    head: usize,
    len: usize,
}

impl FrameRing {
    const fn new() -> Self {
        Self {
            buf: [[0; 2]; PENDING_CAP],
            head: 0,
            len: 0,
        }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn push_frame(&mut self, frame: [i16; 2]) {
        if self.len < PENDING_CAP {
            let tail = (self.head + self.len) % PENDING_CAP;
            self.buf[tail] = frame;
            self.len += 1;
        }
    }

    fn pop_frame(&mut self) -> Option<[i16; 2]> {
        if self.len == 0 {
            return None;
        }
        let frame = self.buf[self.head];
        self.head = (self.head + 1) % PENDING_CAP;
        self.len -= 1;
        Some(frame)
    }
}

impl AudioSink for FrameRing {
    fn push(&mut self, batch: PcmBatch<'_>) {
        for &frame in batch.frames {
            self.push_frame(frame);
        }
    }
}

struct NsfBus {
    config: NsfBoardConfig,
    cpu_ram: Box<[u8; CPU_RAM_LEN]>,
    work_ram: Box<[u8; WORK_RAM_LEN]>,
    linear_rom: Box<[u8; LINEAR_ROM_LEN]>,
    banked_mem: Box<[u8]>,
    banks: [u8; 8],
    fds_banks: [u8; 2],
    trampoline: [u8; TRAMPOLINE_LEN],
    apu: NesApu,
    vrc6: Option<Vrc6State>,
    vrc7: Option<NsfVrc7Unit>,
    fds: Option<FdsAudio>,
    mmc5_audio: Option<Mmc5AudioState>,
    mmc5_exram: Box<[u8; MMC5_EXRAM_LEN]>,
    mmc5_mul_a: u8,
    mmc5_mul_b: u8,
    n163: Option<N163State>,
    sunsoft_5b: Option<Sunsoft5bAudio>,
    irq_reload: u16,
    irq_counter: u16,
    irq_vector: [u8; 2],
    irq_flags: u8,
    exec_flags: u8,
    is_put: bool,
    open_bus: u8,
}

const IRQ_FLAG_ACTIVE: u8 = 1 << 0;
const IRQ_FLAG_PENDING: u8 = 1 << 1;

const EXEC_FLAG_INIT_ARMED: u8 = 1 << 0;
const EXEC_FLAG_IN_PLAY: u8 = 1 << 1;
const EXEC_FLAG_PLAY_EPILOGUE: u8 = 1 << 2;
const EXEC_FLAG_NMI_PULSE: u8 = 1 << 3;
const EXEC_FLAG_INIT_JUST_ARMED: u8 = 1 << 4;

impl NsfBus {
    const fn irq_active(&self) -> bool {
        (self.irq_flags & IRQ_FLAG_ACTIVE) != 0
    }

    const fn irq_pending(&self) -> bool {
        (self.irq_flags & IRQ_FLAG_PENDING) != 0
    }

    const fn init_armed(&self) -> bool {
        (self.exec_flags & EXEC_FLAG_INIT_ARMED) != 0
    }

    const fn in_play(&self) -> bool {
        (self.exec_flags & EXEC_FLAG_IN_PLAY) != 0
    }

    const fn play_epilogue(&self) -> bool {
        (self.exec_flags & EXEC_FLAG_PLAY_EPILOGUE) != 0
    }

    fn set_irq_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.irq_flags |= bit;
        } else {
            self.irq_flags &= !bit;
        }
    }

    fn set_exec_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.exec_flags |= bit;
        } else {
            self.exec_flags &= !bit;
        }
    }

    fn read_program_raw(&self, addr: u16) -> u8 {
        if self.config.banked {
            let (bank, offset) = if (0x6000..=0x7fff).contains(&addr) {
                (
                    self.fds_banks[usize::from((addr - 0x6000) >> 12)],
                    usize::from(addr & 0x0fff),
                )
            } else if addr >= 0x8000 {
                (
                    self.banks[usize::from((addr - 0x8000) >> 12)],
                    usize::from(addr & 0x0fff),
                )
            } else {
                return 0;
            };
            let idx = usize::from(bank) * BANK_SIZE + offset;
            self.banked_mem.get(idx).copied().unwrap_or(0)
        } else if (0x6000..=0x7fff).contains(&addr) {
            self.work_ram[usize::from(addr - 0x6000)]
        } else if addr >= 0x8000 {
            self.linear_rom[usize::from(addr - 0x8000)]
        } else {
            0
        }
    }

    fn write_fds_program(&mut self, addr: u16, value: u8) {
        if self.config.banked {
            let (bank, offset) = if (0x6000..=0x7fff).contains(&addr) {
                (
                    self.fds_banks[usize::from((addr - 0x6000) >> 12)],
                    usize::from(addr & 0x0fff),
                )
            } else if (0x8000..=0xdfff).contains(&addr) {
                (
                    self.banks[usize::from((addr - 0x8000) >> 12)],
                    usize::from(addr & 0x0fff),
                )
            } else {
                return;
            };
            let idx = usize::from(bank) * BANK_SIZE + offset;
            if let Some(slot) = self.banked_mem.get_mut(idx) {
                *slot = value;
            }
        } else if (0x6000..=0x7fff).contains(&addr) {
            self.work_ram[usize::from(addr - 0x6000)] = value;
        } else if (0x8000..=0xdfff).contains(&addr) {
            self.linear_rom[usize::from(addr - 0x8000)] = value;
        }
    }

    fn read_cpu(&mut self, addr: u16, kind: AccessKind) -> u8 {
        if kind == AccessKind::Opcode
            && self.play_epilogue()
            && !(NMI_TRAMPOLINE_ADDR..=NMI_TRAMPOLINE_END).contains(&addr)
        {
            self.set_exec_flag(EXEC_FLAG_IN_PLAY, false);
            self.set_exec_flag(EXEC_FLAG_PLAY_EPILOGUE, false);
        }
        if addr == 0x4015 {
            // Internal APU status read: retains external open bus history.
            return self.apu.read_status(self.open_bus, self.is_put);
        }
        let byte = self.read_external(addr, kind);
        self.open_bus = byte;
        byte
    }

    fn read_external(&mut self, addr: u16, kind: AccessKind) -> u8 {
        match addr {
            0x0000..=0x1fff => self.cpu_ram[usize::from(addr & 0x07ff)],
            0x2000..=0x3fff => 0,
            0x401b if self.config.features.irq() => self.irq_reload.to_le_bytes()[0],
            0x401c if self.config.features.irq() => self.irq_reload.to_le_bytes()[1],
            0x401d if self.config.features.irq() => {
                let status = (u8::from(self.irq_pending()) << 7) | u8::from(self.irq_active());
                self.set_irq_flag(IRQ_FLAG_PENDING, false);
                status
            }
            0x4040..=0x4092 => {
                let open = self.open_bus;
                self.fds
                    .as_ref()
                    .map_or(open, |fds| fds.peek(addr).resolve(open))
            }
            0x4100..=0x413f => self.trampoline[usize::from(addr - TRAMPOLINE_BASE)],
            0x4800..=0x4fff => {
                let open = self.open_bus;
                self.n163.as_mut().map_or(open, N163State::read_sound_data)
            }
            0x5010 | 0x5015 => {
                let open = self.open_bus;
                self.mmc5_audio
                    .as_mut()
                    .map_or(open, |mmc5| mmc5.read_reg(addr, false).resolve(open))
            }
            0x5205 if self.config.expansion.mmc5() => {
                (u16::from(self.mmc5_mul_a) * u16::from(self.mmc5_mul_b)).to_le_bytes()[0]
            }
            0x5206 if self.config.expansion.mmc5() => {
                (u16::from(self.mmc5_mul_a) * u16::from(self.mmc5_mul_b)).to_le_bytes()[1]
            }
            0x5c00..=0x5ff5 if self.config.expansion.mmc5() => {
                self.mmc5_exram[usize::from(addr - 0x5c00)]
            }
            0x6000..=0x7fff => {
                if self.config.expansion.fds() && self.config.banked {
                    self.read_program_raw(addr)
                } else {
                    self.work_ram[usize::from(addr - 0x6000)]
                }
            }
            0x8000..=0xffff => self.read_high_window(addr, kind),
            _ => self.open_bus,
        }
    }

    fn read_high_window(&mut self, addr: u16, kind: AccessKind) -> u8 {
        let reserve_vectors =
            self.config.features.irq() || self.config.features.non_returning_init();
        match addr {
            0xfffa if kind == AccessKind::Vector || reserve_vectors => {
                NMI_TRAMPOLINE_ADDR.to_le_bytes()[0]
            }
            0xfffb if kind == AccessKind::Vector || reserve_vectors => {
                NMI_TRAMPOLINE_ADDR.to_le_bytes()[1]
            }
            0xfffc if kind == AccessKind::Vector || reserve_vectors => {
                RESET_TRAMPOLINE_ADDR.to_le_bytes()[0]
            }
            0xfffd if kind == AccessKind::Vector || reserve_vectors => {
                RESET_TRAMPOLINE_ADDR.to_le_bytes()[1]
            }
            0xfffe if self.config.features.irq() => self.irq_vector[0],
            0xffff if self.config.features.irq() => self.irq_vector[1],
            _ => {
                let byte = self.read_program_raw(addr);
                if (0x8000..=0xbfff).contains(&addr)
                    && let Some(mmc5) = &mut self.mmc5_audio
                    && mmc5.pcm_read_mode()
                {
                    mmc5.feed_pcm_byte(byte);
                }
                byte
            }
        }
    }

    fn write_cpu(&mut self, addr: u16, value: u8) {
        self.open_bus = value;
        match addr {
            0x0000..=0x1fff => self.cpu_ram[usize::from(addr & 0x07ff)] = value,
            0x4000..=0x4013 | 0x4015 | 0x4017 => self.apu.write_reg(addr, value, self.is_put),
            0x401b if self.config.features.irq() => {
                self.irq_reload = (self.irq_reload & 0xff00) | u16::from(value);
            }
            0x401c if self.config.features.irq() => {
                self.irq_reload = (self.irq_reload & 0x00ff) | (u16::from(value) << 8);
            }
            0x401d if self.config.features.irq() => {
                // Disabling counting does not acknowledge a pending timer IRQ latch.
                self.set_irq_flag(IRQ_FLAG_ACTIVE, (value & 0x01) != 0);
            }
            0x4040..=0x4092 => {
                if let Some(fds) = &mut self.fds {
                    fds.write(addr, value);
                }
            }
            STROBE_INIT_ARM => {
                if !self.init_armed() {
                    self.set_exec_flag(EXEC_FLAG_INIT_ARMED, true);
                    self.set_exec_flag(EXEC_FLAG_INIT_JUST_ARMED, true);
                }
            }
            STROBE_PLAY_DONE => {
                self.set_exec_flag(EXEC_FLAG_PLAY_EPILOGUE, true);
            }
            0x4800..=0x4fff => {
                if let Some(n163) = &mut self.n163 {
                    n163.write_sound_data(value);
                }
            }
            0x5000..=0x5015 => {
                if let Some(mmc5) = &mut self.mmc5_audio {
                    let _ = mmc5.write_reg(addr, value);
                }
            }
            0x5205 if self.config.expansion.mmc5() => self.mmc5_mul_a = value,
            0x5206 if self.config.expansion.mmc5() => self.mmc5_mul_b = value,
            0x5c00..=0x5ff5 if self.config.expansion.mmc5() => {
                self.mmc5_exram[usize::from(addr - 0x5c00)] = value;
            }
            0x5ff6..=0x5ff7 if self.config.expansion.fds() => {
                self.fds_banks[usize::from(addr - 0x5ff6)] = value;
            }
            0x5ff8..=0x5fff => {
                self.banks[usize::from(addr - 0x5ff8)] = value;
            }
            0x6000..=0x7fff => {
                if self.config.expansion.fds() && self.config.banked {
                    self.write_fds_program(addr, value);
                } else {
                    self.work_ram[usize::from(addr - 0x6000)] = value;
                }
            }
            0x8000..=0xffff => self.write_high_window(addr, value),
            _ => {}
        }
    }

    fn write_high_window(&mut self, addr: u16, value: u8) {
        // NSF2 bit 4 guest IRQ vector overlay takes precedence over overlapping audio ports.
        if self.config.features.irq() && matches!(addr, 0xfffe | 0xffff) {
            self.irq_vector[usize::from(addr - 0xfffe)] = value;
            return;
        }
        let mut consumed = false;
        // VRC7 canonical ports ($9010/$9030) take priority ahead of VRC6 mirrors.
        if let Some(vrc7) = &mut self.vrc7 {
            match addr {
                0x9010 => {
                    vrc7.write_address(value);
                    consumed = true;
                }
                0x9030 => {
                    vrc7.write_data(value);
                    consumed = true;
                }
                _ => {}
            }
        }
        // VRC6 canonical audio registers ($9000-$9003, $A000-$A002, $B000-$B002).
        if !consumed
            && let Some(vrc6) = &mut self.vrc6
            && vrc6.write_audio_reg(addr, value)
        {
            consumed = true;
        }
        // N163 address port ($F800) takes priority ahead of Sunsoft 5B data mirrors.
        if !consumed
            && let Some(n163) = &mut self.n163
            && (addr == 0xf800 || (!self.config.expansion.fds() && addr >= 0xf800))
        {
            n163.write_sound_addr(value);
            consumed = true;
        }
        // Sunsoft 5B select ($C000) / data ($E000), leaving FDS RAM writable elsewhere.
        if !consumed && let Some(s5b) = &mut self.sunsoft_5b {
            let hit = if self.config.expansion.fds() {
                matches!(addr, 0xc000 | 0xe000)
            } else {
                addr >= 0xc000
            };
            if hit {
                s5b.write_reg(addr, value);
                consumed = true;
            }
        }
        // FDS writable program RAM ($8000-$DFFF) when not claimed by an audio port.
        if !consumed && self.config.expansion.fds() && addr <= 0xdfff {
            self.write_fds_program(addr, value);
        }
    }

    fn tick_irq_timer(&mut self) {
        if !self.config.features.irq() {
            return;
        }
        if self.irq_active() {
            if self.irq_counter == 0 {
                self.set_irq_flag(IRQ_FLAG_PENDING, true);
                self.irq_counter = self.irq_reload;
            } else {
                self.irq_counter -= 1;
            }
        } else {
            self.irq_counter = self.irq_reload;
        }
    }

    fn irq_asserted(&self) -> bool {
        if !self.config.features.irq() {
            return false;
        }
        self.irq_pending() || self.apu.irq_asserted()
    }

    fn expansion_samples(&self) -> NsfExpansionSamples {
        NsfExpansionSamples {
            vrc6: self.vrc6.as_ref().map_or(0, Vrc6State::audio_sample_q15),
            vrc7: self.vrc7.as_ref().map_or(0, NsfVrc7Unit::held_sample),
            fds: self.fds.as_ref().map_or(0, FdsAudio::sample),
            mmc5: self
                .mmc5_audio
                .as_ref()
                .map_or(0, Mmc5AudioState::audio_sample_q15),
            n163: self
                .n163
                .as_ref()
                .map_or(0, |n| n.audio_sample(N163AudioLevel::Unspecified)),
            sunsoft_5b: self
                .sunsoft_5b
                .as_ref()
                .map_or(0, Sunsoft5bAudio::audio_sample),
        }
    }

    fn mixed_audio_level(&self, gains_q12: &[u32; 8]) -> i32 {
        let stems = self.apu.stems();
        let pulse_idx = usize::from(stems.pulse1.min(15) + stems.pulse2.min(15));
        let pulse_q15 = i32::from(PULSE_LUT[pulse_idx]);
        let tnd_stems = ApuStems {
            pulse1: 0,
            pulse2: 0,
            triangle: stems.triangle,
            noise: stems.noise,
            dmc: stems.dmc,
        };
        let tnd_q15 = mix(tnd_stems, 0);
        let exp = self.expansion_samples();
        let values = [
            pulse_q15,
            tnd_q15,
            i32::from(exp.vrc6),
            i32::from(exp.vrc7),
            i32::from(exp.fds),
            i32::from(exp.mmc5),
            i32::from(exp.n163),
            i32::from(exp.sunsoft_5b),
        ];
        let mut total = 0i64;
        for (sample, &gain) in values.into_iter().zip(gains_q12.iter()) {
            if sample != 0 {
                total += (i64::from(sample) * i64::from(gain)) >> 12;
            }
        }
        i32::try_from(total.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
    }
}

/// Standalone deterministic NES/Famicom NSF player board.
pub struct NsfPlayerBoard {
    config: NsfBoardConfig,
    program: Box<[u8]>,
    cpu: RicohCpu,
    bus: NsfBus,
    resampler: Resampler,
    pending: FrameRing,
    dmc_dma: NsfDmcDma,
    gains_q12: [u32; 8],
    tick: u64,
    cpu_cycles: u64,
    play_period_num: u64,
    play_period_den: u64,
    next_play_tick: u64,
    next_play_rem: u64,
    play_calls: u64,
    active_track: u8,
}

impl NsfPlayerBoard {
    /// Build a standalone NSF player board for `config` and `program` bytes.
    ///
    /// # Errors
    /// Returns [`NsfBoardError`] if expansion flags request unsupported chips,
    /// entry/load addresses are invalid, or a microsecond `PLAY` cadence is zero.
    ///
    /// # Panics
    /// Never panics in practice; the internal linear ROM buffer allocation is fixed at
    /// `LINEAR_ROM_LEN`.
    pub fn new(config: NsfBoardConfig, program: &[u8]) -> Result<Self, NsfBoardError> {
        if config.expansion.has_unsupported() {
            return Err(NsfBoardError::UnsupportedExpansion(config.expansion.bits()));
        }
        let min_addr = if config.expansion.fds() {
            0x6000
        } else {
            0x8000
        };
        if config.load_addr < min_addr
            || config.init_addr < min_addr
            || (!config.features.suppress_play() && config.play_addr < min_addr)
        {
            return Err(NsfBoardError::InvalidAddress);
        }
        let (play_period_num, play_period_den) =
            cadence_ticks_ratio(config.timing, config.cadence)?;
        let banked_mem = build_banked_image(config.load_addr, program, config.banked);
        let profile = console_profile(config.timing);
        let apu_rev = apu_revision(config.timing);
        let gains_q12 = resolve_mix_gains(config.mix);

        let bus = NsfBus {
            config,
            cpu_ram: Box::new([0u8; CPU_RAM_LEN]),
            work_ram: Box::new([0u8; WORK_RAM_LEN]),
            linear_rom: alloc::vec![0u8; LINEAR_ROM_LEN]
                .into_boxed_slice()
                .try_into()
                .expect("exact LINEAR_ROM_LEN"),
            banked_mem,
            banks: config.init_banks,
            fds_banks: [config.init_banks[6], config.init_banks[7]],
            trampoline: [0xea; TRAMPOLINE_LEN],
            apu: NesApu::new(apu_rev),
            vrc6: None,
            vrc7: None,
            fds: None,
            mmc5_audio: None,
            mmc5_exram: Box::new([0u8; MMC5_EXRAM_LEN]),
            mmc5_mul_a: 0xff,
            mmc5_mul_b: 0xff,
            n163: None,
            sunsoft_5b: None,
            irq_reload: 0,
            irq_counter: 0,
            irq_vector: [0, 0],
            irq_flags: 0,
            exec_flags: 0,
            is_put: false,
            open_bus: 0,
        };

        let mut board = Self {
            config,
            program: Box::from(program),
            cpu: RicohCpu::cold(profile),
            bus,
            resampler: Resampler::cold(),
            pending: FrameRing::new(),
            dmc_dma: NsfDmcDma::Idle,
            gains_q12,
            tick: 0,
            cpu_cycles: 0,
            play_period_num,
            play_period_den,
            next_play_tick: 0,
            next_play_rem: 0,
            play_calls: 0,
            active_track: 0,
        };
        board.start_track(0);
        Ok(board)
    }

    /// Initialize hardware state, clear RAM, restore banks/program, and begin
    /// executing `INIT` for zero-based physical track `track_index`.
    pub fn start_track(&mut self, track_index: u8) {
        self.active_track = track_index;
        let profile = console_profile(self.config.timing);
        let apu_rev = apu_revision(self.config.timing);
        self.cpu = RicohCpu::cold(profile);

        self.bus.cpu_ram.fill(0);
        self.bus.work_ram.fill(0);
        self.bus.linear_rom.fill(0);
        if self.config.banked {
            self.bus.banked_mem = build_banked_image(self.config.load_addr, &self.program, true);
        } else {
            load_linear_image(
                self.config.load_addr,
                &self.program,
                &mut self.bus.work_ram,
                &mut self.bus.linear_rom,
            );
        }

        self.bus.banks = self.config.init_banks;
        self.bus.fds_banks = if self.config.expansion.fds() {
            [self.config.init_banks[6], self.config.init_banks[7]]
        } else {
            [0, 0]
        };

        self.bus.apu = NesApu::new(apu_rev);
        for addr in 0x4000..=0x4013 {
            self.bus.apu.write_reg(addr, 0x00, false);
        }
        self.bus.apu.write_reg(0x4015, 0x00, false);
        self.bus.apu.write_reg(0x4015, 0x0f, false);
        self.bus.apu.write_reg(0x4017, 0x40, false);

        self.bus.vrc6 = self
            .config
            .expansion
            .vrc6()
            .then_some(Vrc6State::cold(Mirroring::Horizontal));
        self.bus.vrc7 = self
            .config
            .expansion
            .vrc7()
            .then(|| NsfVrc7Unit::cold(self.config.vrc7));
        self.bus.fds = self.config.expansion.fds().then(FdsAudio::cold);
        self.bus.mmc5_audio = self.config.expansion.mmc5().then(Mmc5AudioState::cold);
        self.bus.mmc5_exram.fill(0);
        self.bus.mmc5_mul_a = 0xff;
        self.bus.mmc5_mul_b = 0xff;
        self.bus.n163 = self
            .config
            .expansion
            .n163()
            .then_some(N163State::cold(Mirroring::Horizontal));
        self.bus.sunsoft_5b = self
            .config
            .expansion
            .sunsoft_5b()
            .then(Sunsoft5bAudio::cold);

        self.bus.irq_reload = 0;
        self.bus.irq_counter = 0;
        self.bus.irq_flags = 0;
        self.bus.irq_vector = [
            self.bus.read_program_raw(0xfffe),
            self.bus.read_program_raw(0xffff),
        ];
        self.bus.exec_flags = 0;
        self.bus.is_put = false;
        self.bus.open_bus = 0;
        self.bus.trampoline = build_trampoline(
            track_index,
            region_code(self.config.timing),
            self.config.init_addr,
            self.config.play_addr,
            self.config.features.non_returning_init(),
        );

        self.resampler = Resampler::cold();
        self.pending.clear();
        self.dmc_dma = NsfDmcDma::Idle;
        self.tick = 0;
        self.cpu_cycles = 0;
        self.next_play_tick = 0;
        self.next_play_rem = 0;
        self.play_calls = 0;
        let level = self.bus.mixed_audio_level(&self.gains_q12);
        self.resampler.hold(level);
    }

    /// Render `output.len()` canonical `48,000 Hz` stereo frames deterministically.
    #[must_use]
    pub fn render(&mut self, output: &mut [[i16; 2]]) -> usize {
        for slot in output.iter_mut() {
            while self.pending.len == 0 {
                self.step_cpu_cycle();
            }
            *slot = self.pending.pop_frame().unwrap_or([0, 0]);
        }
        output.len()
    }

    /// Active regional timing profile.
    #[must_use]
    pub const fn timing(&self) -> NesTimingProfile {
        self.config.timing
    }

    /// Active zero-based physical track index.
    #[must_use]
    pub const fn active_track(&self) -> u8 {
        self.active_track
    }

    /// Number of times the player `PLAY` NMI wrapper was triggered since `start_track`.
    #[must_use]
    pub const fn play_calls(&self) -> u64 {
        self.play_calls
    }

    /// Whether `INIT` (or phase 1 `Y=$80` of NSF2 bit 5) has returned and armed `PLAY`.
    #[must_use]
    pub const fn init_armed(&self) -> bool {
        self.bus.init_armed()
    }

    /// Total CPU cycles executed since `start_track`.
    #[must_use]
    pub const fn cpu_cycles(&self) -> u64 {
        self.cpu_cycles
    }

    /// Side-effect-free view of the 2 KiB internal CPU RAM (`$0000–$07FF`).
    #[must_use]
    pub fn cpu_ram(&self) -> &[u8; CPU_RAM_LEN] {
        &self.bus.cpu_ram
    }

    /// Side-effect-free view of the 8 KiB work RAM (`$6000–$7FFF`).
    #[must_use]
    pub fn work_ram(&self) -> &[u8; WORK_RAM_LEN] {
        &self.bus.work_ram
    }

    /// Active `$5FF8–$5FFF` 4 KiB bank selectors.
    #[must_use]
    pub const fn banks(&self) -> [u8; 8] {
        self.bus.banks
    }

    /// Active `$5FF6–$5FF7` FDS work-RAM bank selectors.
    #[must_use]
    pub const fn fds_banks(&self) -> [u8; 2] {
        self.bus.fds_banks
    }

    /// Live signed Q15 expansion-audio stems across all six chips.
    #[must_use]
    pub fn expansion_samples(&self) -> NsfExpansionSamples {
        self.bus.expansion_samples()
    }

    /// Current native APU digital stems.
    #[must_use]
    pub fn apu_stems(&self) -> ApuStems {
        self.bus.apu.stems()
    }

    fn step_cpu_cycle(&mut self) {
        let timebase = NesTimebase::new(self.config.timing);
        let cpu_ticks = timebase.cpu_ticks();
        let phi2_edge = timebase.phi2_edge();
        let cycle_start = self.tick;
        let cycle_end = cycle_start.saturating_add(cpu_ticks);

        self.service_play_deadline(cycle_start);

        if let Some(proposal) = self.cpu.proposal() {
            if self.dmc_claims_cycle(proposal) {
                self.step_dmc_hold_cycle(proposal, cycle_end);
            } else {
                self.step_granted_cpu_cycle(proposal, cycle_start, phi2_edge, cycle_end);
            }
        } else {
            self.advance_vrc7_until(cycle_end);
        }

        self.tick_phase3(cycle_end);
        self.tick = cycle_end;
        self.cpu_cycles = self.cpu_cycles.saturating_add(1);
    }

    fn service_play_deadline(&mut self, cycle_start: u64) {
        if self.bus.init_armed() && !self.config.features.suppress_play() {
            while cycle_start >= self.next_play_tick {
                let sum = u128::from(self.next_play_rem) + u128::from(self.play_period_num);
                let den = u128::from(self.play_period_den);
                let whole = u64::try_from(sum / den).unwrap_or(u64::MAX);
                self.next_play_tick = self.next_play_tick.saturating_add(whole);
                self.next_play_rem = u64::try_from(sum % den).unwrap_or(0);
                if !self.bus.in_play() {
                    self.bus.set_exec_flag(EXEC_FLAG_IN_PLAY, true);
                    self.bus.set_exec_flag(EXEC_FLAG_NMI_PULSE, true);
                    self.play_calls = self.play_calls.saturating_add(1);
                }
            }
        }
    }

    fn sample_lines(&mut self) -> Lines {
        let nmi_low = (self.bus.exec_flags & EXEC_FLAG_NMI_PULSE) != 0;
        if nmi_low {
            self.bus.set_exec_flag(EXEC_FLAG_NMI_PULSE, false);
        }
        Lines {
            irq_low: self.bus.irq_asserted(),
            nmi_low,
            so_low: false,
        }
    }

    fn dmc_claims_cycle(&self, proposal: Proposal) -> bool {
        match self.dmc_dma {
            NsfDmcDma::Idle => false,
            NsfDmcDma::Pending => {
                proposal.would_read_now()
                    && (self.config.timing != NesTimingProfile::Pal || proposal.logical_sync)
            }
            NsfDmcDma::Dummy | NsfDmcDma::Align | NsfDmcDma::Get => proposal.would_read_now(),
        }
    }

    fn step_dmc_hold_cycle(&mut self, proposal: Proposal, cycle_end: u64) {
        let lines = self.sample_lines();
        let _ = self.cpu.hold(proposal.id, lines);
        self.advance_vrc7_until(cycle_end);
        match self.dmc_dma {
            NsfDmcDma::Pending => self.dmc_dma = NsfDmcDma::Dummy,
            NsfDmcDma::Dummy => {
                self.dmc_dma = if self.bus.is_put {
                    NsfDmcDma::Get
                } else {
                    NsfDmcDma::Align
                };
            }
            NsfDmcDma::Align => self.dmc_dma = NsfDmcDma::Get,
            NsfDmcDma::Get => {
                let addr = self.bus.apu.read_address();
                let byte = self.bus.read_program_raw(addr);
                self.bus.open_bus = byte;
                self.bus.apu.deliver_dma_byte(byte);
                self.dmc_dma = NsfDmcDma::Idle;
            }
            NsfDmcDma::Idle => {}
        }
    }

    fn step_granted_cpu_cycle(
        &mut self,
        proposal: Proposal,
        cycle_start: u64,
        phi2_edge: u64,
        cycle_end: u64,
    ) {
        let effect_at = cycle_end.saturating_sub(1);
        let sample_at = cycle_start.saturating_add(phi2_edge);
        let timing = Timing::timed(effect_at, sample_at, cycle_end);
        let _ = self.cpu.grant(proposal.id, cycle_start, timing);
        let lines = self.sample_lines();
        let _ = self.cpu.sample(proposal.id, sample_at, lines);
        self.advance_vrc7_until(effect_at);
        let bus = &mut self.bus;
        let _ = self.cpu.effect(proposal.id, effect_at, |req| {
            let addr = req.pin_address;
            match req.direction {
                Direction::Read => bus.read_cpu(addr, req.kind),
                Direction::Write(value) => {
                    bus.write_cpu(addr, value);
                    value
                }
            }
        });
        let _ = self.cpu.complete(proposal.id, cycle_end);
        if (self.bus.exec_flags & EXEC_FLAG_INIT_JUST_ARMED) != 0 {
            self.bus.set_exec_flag(EXEC_FLAG_INIT_JUST_ARMED, false);
            let sum = u128::from(self.play_period_num);
            let den = u128::from(self.play_period_den);
            let whole = u64::try_from(sum / den).unwrap_or(u64::MAX);
            self.next_play_tick = cycle_end.saturating_add(whole);
            self.next_play_rem = u64::try_from(sum % den).unwrap_or(0);
        }
        self.advance_vrc7_until(cycle_end);
    }

    fn advance_vrc7_until(&mut self, limit_tick: u64) {
        while let Some(due) = self.bus.vrc7.as_ref().map(NsfVrc7Unit::due_tick)
            && due <= limit_tick
        {
            self.resampler
                .advance(due, self.config.timing, &mut self.pending);
            if let Some(vrc7) = &mut self.bus.vrc7 {
                vrc7.step(self.config.timing);
            }
            let level = self.bus.mixed_audio_level(&self.gains_q12);
            self.resampler.hold(level);
        }
    }

    fn tick_phase3(&mut self, cycle_end: u64) {
        match self.bus.apu.clock(self.bus.is_put) {
            Some(DmcDmaAction::Start(_)) => {
                if self.dmc_dma == NsfDmcDma::Idle {
                    self.dmc_dma = NsfDmcDma::Pending;
                }
            }
            Some(DmcDmaAction::Abort) if self.dmc_dma == NsfDmcDma::Pending => {
                self.dmc_dma = NsfDmcDma::Idle;
            }
            Some(DmcDmaAction::Abort) | None => {}
        }
        self.bus.tick_irq_timer();
        if let Some(vrc6) = &mut self.bus.vrc6 {
            vrc6.tick_audio();
        }
        if let Some(fds) = &mut self.bus.fds {
            fds.tick();
        }
        if let Some(mmc5) = &mut self.bus.mmc5_audio {
            mmc5.tick_m2();
        }
        if let Some(n163) = &mut self.bus.n163 {
            n163.tick_audio();
        }
        if let Some(s5b) = &mut self.bus.sunsoft_5b {
            s5b.tick_m2();
        }
        self.bus.is_put = !self.bus.is_put;

        self.resampler
            .advance(cycle_end, self.config.timing, &mut self.pending);
        let level = self.bus.mixed_audio_level(&self.gains_q12);
        self.resampler.hold(level);
    }
}

const fn console_profile(timing: NesTimingProfile) -> NesConsoleProfile {
    match timing {
        NesTimingProfile::Ntsc => NesConsoleProfile::FamicomRf,
        NesTimingProfile::Pal => NesConsoleProfile::PalNes,
        NesTimingProfile::Dendy => NesConsoleProfile::Dendy,
    }
}

const fn apu_revision(timing: NesTimingProfile) -> NesApuRevision {
    match timing {
        NesTimingProfile::Ntsc => NesApuRevision::Rp2a03G,
        NesTimingProfile::Pal => NesApuRevision::Rp2a07,
        NesTimingProfile::Dendy => NesApuRevision::Ua6527p,
    }
}

const fn region_code(timing: NesTimingProfile) -> u8 {
    match timing {
        NesTimingProfile::Ntsc => 0,
        NesTimingProfile::Pal => 1,
        NesTimingProfile::Dendy => 2,
    }
}

/// Convert a [`NsfBoardCadence`] into exact rational half-master ticks `(num, den)`
/// on `DomainId::Nes` (`S-NES-NSF` §5).
///
/// # Errors
/// Returns [`NsfBoardError::ZeroCadence`] if an explicit microsecond period is zero.
pub fn cadence_ticks_ratio(
    timing: NesTimingProfile,
    cadence: NsfBoardCadence,
) -> Result<(u64, u64), NsfBoardError> {
    match cadence {
        NsfBoardCadence::NominalFrame => Ok((NesTimebase::new(timing).full_frame_ticks(), 1)),
        NsfBoardCadence::Microseconds(0) => Err(NsfBoardError::ZeroCadence),
        NsfBoardCadence::Microseconds(us) => {
            let p = u64::from(us);
            match timing {
                // (472_500_000 / 11) / 1_000_000 = 945 / 22 ticks per microsecond.
                NesTimingProfile::Ntsc => Ok((p * 945, 22)),
                // 53_203_425 / 1_000_000 = 2_128_137 / 40_000 ticks per microsecond.
                NesTimingProfile::Pal | NesTimingProfile::Dendy => Ok((p * 2_128_137, 40_000)),
            }
        }
    }
}

fn build_banked_image(load_addr: u16, program: &[u8], banked: bool) -> Box<[u8]> {
    if !banked {
        return Box::from([]);
    }
    let padding = usize::from(load_addr & 0x0fff);
    let copy_len = program.len().min(MAX_BANKED_BYTES.saturating_sub(padding));
    let total = padding.saturating_add(copy_len);
    let banks = total.div_ceil(BANK_SIZE).max(1);
    let mut mem = vec![0u8; banks * BANK_SIZE];
    mem[padding..padding + copy_len].copy_from_slice(&program[..copy_len]);
    mem.into_boxed_slice()
}

fn load_linear_image(
    load_addr: u16,
    program: &[u8],
    work_ram: &mut [u8; WORK_RAM_LEN],
    linear_rom: &mut [u8; LINEAR_ROM_LEN],
) {
    let start = usize::from(load_addr);
    for (idx, &byte) in program.iter().enumerate() {
        let addr = start.saturating_add(idx);
        if addr >= 0x1_0000 {
            break;
        }
        if (0x6000..0x8000).contains(&addr) {
            work_ram[addr - 0x6000] = byte;
        } else if (0x8000..0x1_0000).contains(&addr) {
            linear_rom[addr - 0x8000] = byte;
        }
    }
}

fn build_trampoline(
    song: u8,
    region: u8,
    init_addr: u16,
    play_addr: u16,
    non_returning_init: bool,
) -> [u8; TRAMPOLINE_LEN] {
    let mut rom = [0xea; TRAMPOLINE_LEN];
    let [init_lo, init_hi] = init_addr.to_le_bytes();
    let [play_lo, play_hi] = play_addr.to_le_bytes();
    let [arm_lo, arm_hi] = STROBE_INIT_ARM.to_le_bytes();
    let [done_lo, done_hi] = STROBE_PLAY_DONE.to_le_bytes();

    if non_returning_init {
        // $4100: INIT phase 1 (Y = $80), arm PLAY NMI, INIT phase 2 (Y = $81), idle.
        let reset_code = [
            0xa9, song, // LDA #song
            0xa2, region, // LDX #region
            0xa0, 0x80, // LDY #$80
            0x20, init_lo, init_hi, // JSR init_addr
            0x8d, arm_lo, arm_hi, // STA $4118 (arm PLAY NMI)
            0xa9, song, // LDA #song
            0xa2, region, // LDX #region
            0xa0, 0x81, // LDY #$81
            0x20, init_lo, init_hi, // JSR init_addr
            0x4c, 0x15, 0x41, // JMP $4115 (idle loop)
        ];
        rom[..reset_code.len()].copy_from_slice(&reset_code);
    } else {
        // $4100: ordinary INIT (Y = $00), arm PLAY NMI, idle loop at $410C.
        let reset_code = [
            0xa9, song, // LDA #song
            0xa2, region, // LDX #region
            0xa0, 0x00, // LDY #$00
            0x20, init_lo, init_hi, // JSR init_addr
            0x8d, arm_lo, arm_hi, // STA $4118 (arm PLAY NMI)
            0x4c, 0x0c, 0x41, // JMP $410C (idle loop)
        ];
        rom[..reset_code.len()].copy_from_slice(&reset_code);
    }

    // $4120: PLAY NMI wrapper saving/restoring A/X/Y and returning via RTI.
    let nmi_code = [
        0x48, // PHA
        0x8a, // TXA
        0x48, // PHA
        0x98, // TYA
        0x48, // PHA
        0x20, play_lo, play_hi, // JSR play_addr
        0x8d, done_lo, done_hi, // STA $4119 (mark PLAY epilogue)
        0x68,    // PLA
        0xa8,    // TAY
        0x68,    // PLA
        0xaa,    // TAX
        0x68,    // PLA
        0x40,    // RTI
    ];
    let nmi_off = usize::from(NMI_TRAMPOLINE_ADDR - TRAMPOLINE_BASE);
    rom[nmi_off..nmi_off + nmi_code.len()].copy_from_slice(&nmi_code);
    rom
}

fn resolve_mix_gains(mix: NsfMixLevels) -> [u32; 8] {
    let mut gains = [4096u32; 8];
    for (idx, level) in mix.levels_mb.into_iter().enumerate() {
        if let Some(mb) = level {
            let delta = i32::from(mb) - MIXE_REF_MB[idx];
            gains[idx] = millibel_delta_to_q12(delta);
        }
    }
    gains
}

/// Convert a relative millibel delta (`0.01 dB`, `0 -> 4096`) to a clamped Q12 linear gain.
#[must_use]
pub fn millibel_delta_to_q12(delta_mb: i32) -> u32 {
    if delta_mb == 0 {
        return 4096;
    }
    if delta_mb <= -6_000 {
        return 0;
    }
    // 64 * log2(10) / 2000 = 0.106301699... ≈ 108_853 / 1_024_000 steps per millibel.
    let clamped = delta_mb.clamp(-6_000, 1_800);
    let scaled = i64::from(clamped) * 108_853;
    let steps = scaled.div_euclid(1_024_000);
    let octaves = steps.div_euclid(64);
    let frac = usize::try_from(steps.rem_euclid(64)).unwrap_or(0);
    let base = POW2_FRAC_Q12[frac];
    if octaves >= 0 {
        let shift = u32::try_from(octaves.min(4)).unwrap_or(4);
        base.saturating_mul(1_u32 << shift).min(32_768)
    } else {
        let shift = u32::try_from((-octaves).min(15)).unwrap_or(15);
        base >> shift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak_abs(frames: &[[i16; 2]]) -> i32 {
        frames.iter().fold(0, |acc, &[l, r]| {
            acc.max(i32::from(l).abs()).max(i32::from(r).abs())
        })
    }

    fn base_config(timing: NesTimingProfile, load: u16, init: u16, play: u16) -> NsfBoardConfig {
        NsfBoardConfig {
            timing,
            load_addr: load,
            init_addr: init,
            play_addr: play,
            banked: false,
            init_banks: [0; 8],
            expansion: NsfExpansionMask::default(),
            features: Nsf2FeatureMask::default(),
            cadence: NsfBoardCadence::NominalFrame,
            vrc7: NsfVrc7Config::default(),
            mix: NsfMixLevels::default(),
        }
    }

    #[test]
    fn apu_pulse_and_ntsc_pal_dendy_cadences_run_deterministically() {
        // INIT ($8000): enable pulse 1 ($4015 = $01), duty 50% vol 15 ($4000 = $BF),
        // period $0080 ($4002 = $80, $4003 = $08), store song/region in $00/$01, RTS.
        // PLAY ($8020): increment $02, RTS.
        let mut prg = vec![0xea; 0x30];
        let init = [
            0x85, 0x00, // STA $00 (song)
            0x86, 0x01, // STX $01 (region)
            0xa9, 0x01, 0x8d, 0x15, 0x40, // LDA #$01; STA $4015
            0xa9, 0xbf, 0x8d, 0x00, 0x40, // LDA #$BF; STA $4000
            0xa9, 0x80, 0x8d, 0x02, 0x40, // LDA #$80; STA $4002
            0xa9, 0x08, 0x8d, 0x03, 0x40, // LDA #$08; STA $4003
            0x60, // RTS
        ];
        prg[..init.len()].copy_from_slice(&init);
        prg[0x20..0x23].copy_from_slice(&[0xe6, 0x02, 0x60]); // INC $02; RTS

        for (timing, expected_region, min_calls, max_calls) in [
            (NesTimingProfile::Ntsc, 0u8, 5, 7),
            (NesTimingProfile::Pal, 1u8, 4, 6),
            (NesTimingProfile::Dendy, 2u8, 4, 6),
        ] {
            let cfg = base_config(timing, 0x8000, 0x8000, 0x8020);
            let mut board = NsfPlayerBoard::new(cfg, &prg).unwrap();
            board.start_track(3);
            // Render 100 ms (4,800 frames): ~6 NTSC PLAYs or ~5 PAL/Dendy PLAYs.
            let mut pcm = vec![[0i16; 2]; 4_800];
            assert_eq!(board.render(&mut pcm), 4_800);
            assert!(board.init_armed());
            assert_eq!(board.cpu_ram()[0], 3);
            assert_eq!(board.cpu_ram()[1], expected_region);
            assert_eq!(u64::from(board.cpu_ram()[2]), board.play_calls());
            assert!(
                (min_calls..=max_calls).contains(&board.play_calls()),
                "{timing:?} play_calls={}",
                board.play_calls()
            );
            let peak = peak_abs(&pcm[512..]);
            assert!(
                peak > 1_500,
                "{timing:?} APU pulse should be audible: {peak}"
            );
        }
    }

    #[test]
    fn bankswitching_4k_and_fds_bank_seeding_work_across_track_changes() {
        // Two 4 KiB banks: bank 0 holds INIT at $8000 which switches $5FF9 to bank 1
        // and reads marker byte $A5 from $9000 into $00, then RTS.
        let mut prg = vec![0u8; 2 * BANK_SIZE];
        let init = [
            0xa9, 0x01, 0x8d, 0xf9, 0x5f, // LDA #$01; STA $5FF9
            0xad, 0x00, 0x90, // LDA $9000
            0x85, 0x00, // STA $00
            0x60, // RTS
        ];
        prg[..init.len()].copy_from_slice(&init);
        prg[BANK_SIZE] = 0xa5;
        prg[0x20] = 0x60; // PLAY: RTS

        let mut cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8020);
        cfg.banked = true;
        cfg.init_banks = [0, 0, 0, 0, 0, 0, 1, 0];
        cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::FDS);
        let mut board = NsfPlayerBoard::new(cfg, &prg).unwrap();
        // FDS seeds $5FF6/$5FF7 from init_banks[6..8].
        assert_eq!(board.fds_banks(), [1, 0]);
        let mut pcm = vec![[0i16; 2]; 256];
        let _ = board.render(&mut pcm);
        assert_eq!(board.cpu_ram()[0], 0xa5);
        assert_eq!(board.banks()[1], 1);
        // Switching tracks restores initial banks.
        board.start_track(1);
        assert_eq!(board.banks(), cfg.init_banks);
        assert_eq!(board.fds_banks(), [1, 0]);
    }

    #[test]
    fn nsf2_irq_timer_and_non_returning_init_deliver_irq_and_nmi_play() {
        // NSF2 bits 4 (IRQ) + 5 (non-returning INIT):
        // Phase 1 (Y == $80): install IRQ handler at $8040 into $FFFE/$FFFF,
        // arm IRQ timer reload=64 ($401B=$40, $401C=$00, $401D=$01), RTS.
        // Phase 2 (Y == $81): CLI and spin forever while incrementing $05.
        // PLAY ($8030): INC $03, RTS.
        // IRQ ($8040): LDA $401D (ack), INC $04, RTI.
        let mut prg = vec![0xea; 0x60];
        let init = [
            0xc0, 0x81, // CPY #$81
            0xf0, 0x17, // BEQ phase2 ($801B)
            0xa9, 0x40, 0x8d, 0xfe, 0xff, // LDA #$40; STA $FFFE
            0xa9, 0x80, 0x8d, 0xff, 0xff, // LDA #$80; STA $FFFF
            0xa9, 0x40, 0x8d, 0x1b, 0x40, // LDA #$40; STA $401B
            0xa9, 0x00, 0x8d, 0x1c, 0x40, // LDA #$00; STA $401C
            0xa9, 0x01, 0x8d, 0x1d, 0x40, // LDA #$01; STA $401D
            0x60, // RTS (29 bytes -> ends at $801D)
        ];
        prg[..init.len()].copy_from_slice(&init);
        // Fix BEQ target: CPY #$81 (0..2), BEQ rel (2..4 -> PC=4), target $8020 => rel = 0x1C.
        prg[3] = 0x1c;
        // Phase 2 at $8020: CLI; loop: INC $05; JMP $8021.
        prg[0x20..0x26].copy_from_slice(&[0x58, 0xe6, 0x05, 0x4c, 0x21, 0x80]);
        // PLAY at $8030: INC $03; RTS.
        prg[0x30..0x33].copy_from_slice(&[0xe6, 0x03, 0x60]);
        // IRQ at $8040: PHA; LDA $401D; INC $04; PLA; RTI.
        prg[0x40..0x48].copy_from_slice(&[0x48, 0xad, 0x1d, 0x40, 0xe6, 0x04, 0x68, 0x40]);

        let mut cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8030);
        cfg.features =
            Nsf2FeatureMask::from_bits(Nsf2FeatureMask::IRQ | Nsf2FeatureMask::NON_RETURNING_INIT);
        let mut board = NsfPlayerBoard::new(cfg, &prg).unwrap();
        let mut pcm = vec![[0i16; 2]; 2_400]; // 50 ms (~3 PLAY NMIs, many timer IRQs)
        let _ = board.render(&mut pcm);
        assert!(board.init_armed());
        assert!(board.play_calls() >= 2, "NMI PLAY must interrupt INIT2");
        assert_eq!(u64::from(board.cpu_ram()[3]), board.play_calls());
        assert!(board.cpu_ram()[4] > 0, "NSF2 IRQ handler must fire");
        assert!(board.cpu_ram()[5] > 0, "INIT2 loop must keep running");
    }

    #[test]
    fn expansion_vrc6_and_vrc7_produce_audible_audio() {
        // VRC6: pulse 1 constant volume 15, period 120.
        let vrc6_prg = [
            0xa9, 0x8f, 0x8d, 0x00, 0x90, // LDA #$8F (ignore duty, vol 15); STA $9000
            0xa9, 0x78, 0x8d, 0x01, 0x90, // LDA #$78; STA $9001
            0xa9, 0x80, 0x8d, 0x02, 0x90, // LDA #$80 (enable); STA $9002
            0x60,
        ];
        let mut vrc6_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x800f);
        vrc6_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::VRC6);
        let mut vrc6_board = NsfPlayerBoard::new(vrc6_cfg, &vrc6_prg).unwrap();
        let mut buf = vec![[0i16; 2]; 512];
        let _ = vrc6_board.render(&mut buf);
        assert!(vrc6_board.expansion_samples().vrc6 > 4_000);

        // VRC7: write reg $30 = $10 (inst 1, vol 0), $10 = $80, $20 = $14 (key on) with wait loops.
        let mut vrc7_prg = vec![0xea; 0x50];
        let vrc7_init = [
            0xa2, 0x30, 0xa9, 0x10, 0x20, 0x30, 0x80, // write($30, $10)
            0xa2, 0x10, 0xa9, 0x80, 0x20, 0x30, 0x80, // write($10, $80)
            0xa2, 0x20, 0xa9, 0x14, 0x20, 0x30, 0x80, // write($20, $14)
            0x60, // RTS
        ];
        vrc7_prg[..vrc7_init.len()].copy_from_slice(&vrc7_init);
        vrc7_prg[0x28] = 0x60; // PLAY: RTS
        let vrc7_write = [
            0x8e, 0x10, 0x90, // STX $9010
            0xea, 0xea, 0xea, 0xea, // wait >= 6 CPU cycles
            0x8d, 0x30, 0x90, // STA $9030
            0xa0, 0x10, // LDY #$10 (>= 42 CPU cycles)
            0x88, 0xd0, 0xfd, // DEY; BNE -3
            0x60, // RTS
        ];
        vrc7_prg[0x30..0x30 + vrc7_write.len()].copy_from_slice(&vrc7_write);
        let mut vrc7_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8028);
        vrc7_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::VRC7);
        let mut vrc7_board = NsfPlayerBoard::new(vrc7_cfg, &vrc7_prg).unwrap();
        let mut vrc7_pcm = vec![[0i16; 2]; 2_048];
        let _ = vrc7_board.render(&mut vrc7_pcm);
        assert!(
            peak_abs(&vrc7_pcm[256..]) > 500,
            "VRC7 melody channel must produce audible PCM"
        );
    }

    #[test]
    fn expansion_fds_and_mmc5_produce_audible_audio() {
        // FDS: write square wave to $4040-$405F, set vol gain 32, unhalt wave.
        let mut fds_prg = vec![0xea; 0x40];
        let fds_init = [
            0xa9, 0x80, 0x8d, 0x89, 0x40, // $4089 = $80 (wave write enable)
            0xa2, 0x00, // LDX #$00
            0xa9, 0x3f, // LDA #$3F
            0x9d, 0x40, 0x40, // STA $4040,X
            0xe8, 0xe0, 0x20, 0xd0, 0xf8, // INX; CPX #$20; BNE -8
            0xa9, 0x00, 0x8d, 0x89, 0x40, // $4089 = $00 (playback, full volume)
            0xa9, 0xa0, 0x8d, 0x80, 0x40, // $4080 = $A0 (direct vol 32)
            0xa9, 0x80, 0x8d, 0x82, 0x40, // $4082 = $80
            0xa9, 0x02, 0x8d, 0x83, 0x40, // $4083 = $02 (unhalt)
            0x60,
        ];
        fds_prg[..fds_init.len()].copy_from_slice(&fds_init);
        fds_prg[0x38] = 0x60;
        let mut fds_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8038);
        fds_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::FDS);
        let mut fds_board = NsfPlayerBoard::new(fds_cfg, &fds_prg).unwrap();
        let mut fds_pcm = vec![[0i16; 2]; 2_048];
        let _ = fds_board.render(&mut fds_pcm);
        assert!(
            peak_abs(&fds_pcm[256..]) > 1_000,
            "FDS wave must be audible"
        );

        // MMC5: pulse 1 + multiplier check ($5205*$5206) + ExRAM check ($5C00).
        let mmc5_prg = [
            0xa9, 0x01, 0x8d, 0x15, 0x50, // $5015 = $01
            0xa9, 0xbf, 0x8d, 0x00, 0x50, // $5000 = $BF
            0xa9, 0x80, 0x8d, 0x02, 0x50, // $5002 = $80
            0xa9, 0x08, 0x8d, 0x03, 0x50, // $5003 = $08
            0xa9, 0x07, 0x8d, 0x05, 0x52, // $5205 = 7
            0xa9, 0x09, 0x8d, 0x06, 0x52, // $5206 = 9
            0xad, 0x05, 0x52, 0x85, 0x10, // LDA $5205 -> $10 (63)
            0xa9, 0x5a, 0x8d, 0x00, 0x5c, // STA $5C00
            0xad, 0x00, 0x5c, 0x85, 0x11, // LDA $5C00 -> $11 ($5A)
            0x60,
        ];
        let mut mmc5_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x802d);
        mmc5_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::MMC5);
        let mut mmc5_board = NsfPlayerBoard::new(mmc5_cfg, &mmc5_prg).unwrap();
        let mut mmc5_pcm = vec![[0i16; 2]; 2_048];
        let _ = mmc5_board.render(&mut mmc5_pcm);
        assert_eq!(mmc5_board.cpu_ram()[0x10], 63);
        assert_eq!(mmc5_board.cpu_ram()[0x11], 0x5a);
        assert!(
            peak_abs(&mmc5_pcm[256..]) > 1_000,
            "MMC5 pulse must be audible"
        );
    }

    #[test]
    fn expansion_n163_and_sunsoft5b_produce_audible_audio() {
        // Namco 163: 1-channel wavetable square wave at sound RAM $00..$04, ch7 at $78..$7F.
        let mut n163_prg = vec![0xea; 0x50];
        let n163_init = [
            0xa9, 0x80, 0x8d, 0x00, 0xf8, // $F800 = $80 (addr 0, auto-inc)
            0xa9, 0xff, 0x8d, 0x00, 0x48, // wave bytes 0..1 = $FF (nibbles 15)
            0x8d, 0x00, 0x48, 0xa9, 0x00, 0x8d, 0x00,
            0x48, // wave bytes 2..3 = $00 (nibbles 0)
            0x8d, 0x00, 0x48, 0xa9, 0xf8, 0x8d, 0x00,
            0xf8, // $F800 = $F8 (addr $78, auto-inc)
            0xa9, 0x00, 0x8d, 0x00, 0x48, // $78 freq lo = 0
            0xa9, 0x00, 0x8d, 0x00, 0x48, // $79 phase lo = 0
            0xa9, 0x08, 0x8d, 0x00, 0x48, // $7A freq mid = $08
            0xa9, 0x00, 0x8d, 0x00, 0x48, // $7B phase mid = 0
            0xa9, 0xf8, 0x8d, 0x00, 0x48, // $7C length = 8 nibbles, freq hi = 0
            0xa9, 0x00, 0x8d, 0x00, 0x48, // $7D phase hi = 0
            0xa9, 0x00, 0x8d, 0x00, 0x48, // $7E start = 0
            0xa9, 0x0f, 0x8d, 0x00, 0x48, // $7F 1 channel, volume = 15
            0x60,
        ];
        n163_prg[..n163_init.len()].copy_from_slice(&n163_init);
        n163_prg[0x48] = 0x60;
        let mut n163_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8048);
        n163_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::N163);
        let mut n163_board = NsfPlayerBoard::new(n163_cfg, &n163_prg).unwrap();
        let mut n163_pcm = vec![[0i16; 2]; 2_048];
        let _ = n163_board.render(&mut n163_pcm);
        assert!(
            peak_abs(&n163_pcm[256..]) > 1_000,
            "N163 wave must be audible"
        );

        // Sunsoft 5B: channel A period $0080, mixer enable tone A ($07 = $3E), volume 15 ($08 = $0F).
        let s5b_prg = [
            0xa9, 0x00, 0x8d, 0x00, 0xc0, 0xa9, 0x80, 0x8d, 0x00, 0xe0, // R0 = $80
            0xa9, 0x01, 0x8d, 0x00, 0xc0, 0xa9, 0x00, 0x8d, 0x00, 0xe0, // R1 = $00
            0xa9, 0x07, 0x8d, 0x00, 0xc0, 0xa9, 0x3e, 0x8d, 0x00, 0xe0, // R7 = $3E
            0xa9, 0x08, 0x8d, 0x00, 0xc0, 0xa9, 0x0f, 0x8d, 0x00, 0xe0, // R8 = $0F
            0x60,
        ];
        let mut s5b_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8028);
        s5b_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::SUNSOFT_5B);
        let mut s5b_board = NsfPlayerBoard::new(s5b_cfg, &s5b_prg).unwrap();
        let mut s5b_pcm = vec![[0i16; 2]; 2_048];
        let _ = s5b_board.render(&mut s5b_pcm);
        assert!(
            peak_abs(&s5b_pcm[256..]) > 1_000,
            "Sunsoft 5B must be audible"
        );
    }

    #[test]
    fn simultaneous_expansion_priority_and_mixe_gain_scale_correctly() {
        // Combine N163 + Sunsoft 5B + FDS: $F800 routes to N163, $C000/$E000 to 5B,
        // and $C001 remains writable FDS program RAM.
        let prg = [
            0xa9, 0x00, 0x8d, 0x00, 0xc0, 0xa9, 0x80, 0x8d, 0x00, 0xe0, // 5B R0 = $80
            0xa9, 0x07, 0x8d, 0x00, 0xc0, 0xa9, 0x3e, 0x8d, 0x00, 0xe0, // 5B R7 = $3E
            0xa9, 0x08, 0x8d, 0x00, 0xc0, 0xa9, 0x0f, 0x8d, 0x00, 0xe0, // 5B R8 = $0F
            0xa9, 0x10, 0x8d, 0x00, 0xf8, // N163 addr = $10
            0xa9, 0xab, 0x8d, 0x00, 0x48, // N163 ram[$10] = $AB
            0xa9, 0x10, 0x8d, 0x00, 0xf8, // N163 addr = $10
            0xad, 0x00, 0x48, 0x85, 0x00, // read N163 ram[$10] -> $00
            0xa9, 0x77, 0x8d, 0x01, 0xc0, // write FDS RAM $C001 = $77
            0xad, 0x01, 0xc0, 0x85, 0x01, // read FDS RAM $C001 -> $01
            0x60,
        ];
        let mut cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x803c);
        cfg.expansion = NsfExpansionMask::from_bits(
            NsfExpansionMask::FDS | NsfExpansionMask::N163 | NsfExpansionMask::SUNSOFT_5B,
        );
        let mut board = NsfPlayerBoard::new(cfg, &prg).unwrap();
        let mut pcm = vec![[0i16; 2]; 1_024];
        let _ = board.render(&mut pcm);
        assert_eq!(board.cpu_ram()[0], 0xab);
        assert_eq!(board.cpu_ram()[1], 0x77);
        assert!(board.expansion_samples().sunsoft_5b > 0);

        // Verify integer Q12 millibel conversion: 0 mB -> 4096, -602 mB -> ~2048, +602 mB -> ~8192.
        assert_eq!(millibel_delta_to_q12(0), 4096);
        assert!((2_000..=2_100).contains(&millibel_delta_to_q12(-602)));
        assert!((8_100..=8_300).contains(&millibel_delta_to_q12(602)));
        assert_eq!(millibel_delta_to_q12(-6_000), 0);
    }

    #[test]
    fn suppressed_play_ym2413_custom_patches_and_dmc_dma_work() {
        // NSF2 bit 6 (suppress PLAY) with play_addr = 0 must never invoke PLAY,
        // while DMC DMA reads sample bytes from $C000 and drives the DMC DAC.
        let mut prg = vec![0xaa; 0x4100]; // alternating bits at $C000 -> ramps DMC up/down
        // $8000 INIT: start DMC at $C000 ($4012=$00), length 17B ($4013=$01),
        // fastest rate + loop ($4010=$4F), initial level 64 ($4011=$40), enable DMC ($4015=$10).
        let init = [
            0xa9, 0x4f, 0x8d, 0x10, 0x40, // $4010 = loop, rate 15 (54 cyc)
            0xa9, 0x40, 0x8d, 0x11, 0x40, // $4011 = level 64
            0xa9, 0x00, 0x8d, 0x12, 0x40, // $4012 = $C000
            0xa9, 0x01, 0x8d, 0x13, 0x40, // $4013 = 17 bytes
            0xa9, 0x10, 0x8d, 0x15, 0x40, // $4015 = enable DMC
            0x60,
        ];
        prg[..init.len()].copy_from_slice(&init);
        // Fill $C000..$C020 with $FF so DMC ramps steeply upward from 64.
        prg[0x4000..0x4020].fill(0xff);

        let mut cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x0000);
        cfg.features = Nsf2FeatureMask::from_bits(Nsf2FeatureMask::SUPPRESS_PLAY);
        let mut board = NsfPlayerBoard::new(cfg, &prg).unwrap();
        let mut pcm = vec![[0i16; 2]; 2_048];
        let _ = board.render(&mut pcm);
        assert!(board.init_armed());
        assert_eq!(board.play_calls(), 0);
        assert!(
            board.apu_stems().dmc > 64,
            "DMC DMA must fetch $FF sample bytes from $C000 and ramp DAC upward: {}",
            board.apu_stems().dmc
        );

        // YM2413 variant with custom patch table executes cleanly and produces audio.
        let mut ym_prg = vec![0xea; 0x50];
        let ym_init = [
            0xa2, 0x30, 0xa9, 0x10, 0x20, 0x30, 0x80, // inst 1, vol 0
            0xa2, 0x10, 0xa9, 0x90, 0x20, 0x30, 0x80, // fnum lo
            0xa2, 0x20, 0xa9, 0x14, 0x20, 0x30, 0x80, // key on, oct 2
            0x60,
        ];
        ym_prg[..ym_init.len()].copy_from_slice(&ym_init);
        ym_prg[0x28] = 0x60;
        let ym_write = [
            0x8e, 0x10, 0x90, 0xea, 0xea, 0xea, 0xea, 0x8d, 0x30, 0x90, 0xa0, 0x10, 0x88, 0xd0,
            0xfd, 0x60,
        ];
        ym_prg[0x30..0x30 + ym_write.len()].copy_from_slice(&ym_write);
        let mut custom = [[0u8; 8]; 18];
        custom[0] = [0x71, 0x61, 0x1e, 0x17, 0xd0, 0x78, 0x00, 0x17];
        let mut ym_cfg = base_config(NesTimingProfile::Ntsc, 0x8000, 0x8000, 0x8028);
        ym_cfg.expansion = NsfExpansionMask::from_bits(NsfExpansionMask::VRC7);
        ym_cfg.vrc7 = NsfVrc7Config {
            chip: NsfVrc7Chip::Ym2413,
            custom_patches: Some(custom),
        };
        let mut ym_board = NsfPlayerBoard::new(ym_cfg, &ym_prg).unwrap();
        let mut ym_pcm = vec![[0i16; 2]; 2_048];
        let _ = ym_board.render(&mut ym_pcm);
        assert!(
            peak_abs(&ym_pcm[256..]) > 500,
            "YM2413 with custom patch must produce audible PCM"
        );
    }
}
