// SPDX-License-Identifier: MPL-2.0
//! Nintendo `MMC5` / `ExROM` cartridge board and audio synthesizer (mapper 5).
//!
//! # Used in
//!
//! Nintendo `ExROM` Famicom and NES cartridges (`ELROM`, `EKROM`, `ETROM`,
//! `EWROM`, iNES / NES 2.0 mapper 5, submapper 0). Both original `MMC5` and
//! `MMC5A` revisions are modeled; audio output routes through the console's
//! `ExpansionAudioRouting` path while mapper registers, `$5015` status, and
//! scanline/PCM IRQs remain active independently of console audio return \[1].
//!
//! # Overview
//!
//! `MMC5` provides four PRG banking modes (`0..=3`) mapping up to 1 MiB of
//! PRG-ROM and up to 128 KiB of banked PRG-RAM across `$6000–$DFFF` (with
//! `$E000–$FFFF` always ROM and write-protect keys at `$5102`/`$5103`), four
//! CHR banking modes (`0..=3`) with separate A (`$5120–$5127`) and B
//! (`$5128–$512B`) bank sets plus upper bits (`$5130`), per-quadrant nametable
//! mapping (`$5105`) with fill mode (`$5106`/`$5107`), 1 KiB internal `ExRAM`
//! (`$5C00–$5FFF`) with modes `0..=3` (`$5104`) including per-tile extended
//! attributes (mode 1) and vertical split screen (`$5200–$5202`), an 8×8→16-bit
//! unsigned multiplier (`$5205`/`$5206`), a PPU-bus scanline counter and IRQ
//! (`$5203`/`$5204`), optional `MMC5A` GPIO/timer registers (`$5207–$520A`), and
//! two pulse channels (`$5000–$5007`, `$5015`) plus an 8-bit write/read-mode
//! PCM channel (`$5010`/`$5011`) \[1]\[2].
//!
//! # Register map
//!
//! ```text
//! CPU address     Access  Function
//! $5000/$5004     W       Pulse 1/2 duty D7:6, halt/loop D5, const vol D4, vol/env D3:0
//! $5001/$5005     W       Unused (no sweep unit)
//! $5002/$5006     W       Pulse 1/2 timer period low byte
//! $5003/$5007     W       Pulse 1/2 length index D7:3, timer period high D2:0
//! $5010           RW      W: PCM IRQ enable D7, read mode D0; R: IRQ flag D7, rev D0
//! $5011           W       8-bit PCM DAC data in write mode
//! $5015           RW      W: pulse enables D1:0; R: nonzero length status D1:0
//! $5100/$5101     W       PRG mode D1:0 / CHR mode D1:0
//! $5102/$5103     W       PRG-RAM write-protect keys D1:0 (must be 2 and 1)
//! $5104           W       ExRAM mode D1:0
//! $5105           W       Four 2-bit nametable sources (CIRAM A, CIRAM B, ExRAM, fill)
//! $5106/$5107     W       Fill tile index / fill attribute palette D1:0
//! $5113..$5117    W       PRG-RAM (`$5113`) and PRG-ROM/RAM window selectors
//! $5120..$5127    W       CHR bank set A (sprites in 8x16 mode, all in 8x8 mode)
//! $5128..$512B    W       CHR bank set B (background in 8x16 mode)
//! $5130           W       Upper CHR bank bits D1:0 (latched on `$5120–$512B`, live in mode 1)
//! $5200           W       Split enable D7, right side D6, column threshold D4:0
//! $5201/$5202     W       Split vertical scroll / split 4 KiB CHR bank
//! $5203           W       Scanline IRQ target (0 disables new matches)
//! $5204           RW      W: scanline IRQ enable D7; R: pending D7, in-frame D6
//! $5205/$5206     RW      W: 8-bit unsigned operands; R: 16-bit product low/high
//! $5207..$520A    RW      MMC5A only: CL3/SL3 control/data and 16-bit M2 timer IRQ
//! $5C00..$5FFF    RW      1 KiB ExRAM (CPU access gated by `$5104` and in-frame)
//! ```
//!
//! # Quirks
//!
//! 1. **Commercial `ExROM` SRAM wiring** (`S-NES-EXP` §5.1, `U-1156`). Bit 2
//!    selects SRAM chip 0 vs chip 1 and bits 1:0 select in-chip 8 KiB pages.
//!    `ELROM` (0 KiB) leaves all SRAM windows open bus; `EKROM` (8 KiB) and
//!    `EWROM` (32 KiB) populate selectors `0..=3` and leave `4..=7` open bus;
//!    `ETROM` (16 KiB) populates chip 0 (`0..=3`, battery) and chip 1 (`4..=7`,
//!    volatile); extended 64/128 KiB layouts map all 8 or 16 pages. Cold boot
//!    starts in PRG mode 3 with `$5117 = $FF` so the reset vector is mapped.
//! 2. **Mode-aware CHR latches and A/B sets** (`S-NES-EXP` §5.2, `U-1156`).
//!    Writes to `$5120–$512B` form `(($5130 & 3) << 8) | data`, shift left by
//!    `3 - chr_mode`, preserve `D0` (and provisionally the remaining displaced
//!    low bits of the unshifted index) in the low bits, and store the 10-bit
//!    latch. Subsequent `$5130` or `$5101` writes do not alter stored latches.
//!    In 8×16 sprite mode (`$2000.5 = 1`), in-frame sprite fetches use set A
//!    and background fetches use set B; outside rendering, `$2007` uses the
//!    most recently written set, reset to A when `$2000.5` is cleared.
//! 3. **Scanline detection, `ExRAM` mode 1, and vertical split** (`S-NES-EXP`
//!    §§5.3–5.5, `U-1157`). Three consecutive PPU reads of the same raw `$2xxx`
//!    address arm the scanline event on the fourth read (dot 4). The first
//!    event enters the frame (`scanline = 0`) and clears stale pending; later
//!    events increment and compare against `$5203` (zero disables matches).
//!    Three `M2` rises without a PPU read, or a `$2001` write clearing bits
//!    `4:3`, exit the frame; a real CPU read of `$FFFA` or `$FFFB` exits the
//!    frame, resets the counter, and acknowledges scanline pending. Vertical
//!    split (`$5200.7` in `ExRAM` modes 0/1) overrides extended attributes in
//!    its columns, counts `split_y` through `0..=239` (initial `240..=255`
//!    address attribute bytes before wrapping at `255 -> 0`), repeats the
//!    split quadrant palette across all four attribute quadrants, and routes
//!    fine-Y per SL/CL wiring.
//! 4. **Pulse pair and 8-bit PCM audio** (`S-NES-EXP` §§6–7, `U-1158`,
//!    `U-1159`). Pulses have no sweep unit and no period-below-8 mute; timers
//!    advance every 2 `M2` cycles (`2 * (period + 1)` M2 per step) and both
//!    envelope and length tick from an independent ~240 Hz (`7458` M2) divider
//!    unaffected by `$4017`. PCM consumes `$5011` in write mode and every real
//!    `$8000–$BFFF` CPU read in read mode; nonzero updates the 8-bit DAC and
//!    clears trip, while zero holds the DAC and sets trip. MMC5 audio is
//!    inverted relative to native APU output in the signed Q15 mixer stem.
//!
//! # Known unknowns
//!
//! - `U-1156`: `MMC5` revision, upper SRAM lines, and retained low CHR latch bits.
//! - `U-1157`: `PPUMASK`/DMA/idle scanline edges and split-border prefetch.
//! - `U-1158`: pulse divider phase, PCM bus races, and startup DAC state.
//! - `U-1159`: calibrated console and cartridge expansion mixer gain matrix.
//!
//! # References
//!
//! 1. `S-NES-EXP` §§5–7, `crates/top-cart/src/nes/expansion.rs:78-100`,
//!    `crates/top-cart/src/nes/expansion.rs:301-460`,
//!    `crates/top-cart/src/nes/expansion.rs:520-531`.
//! 2. `docs/unknowns/U-1156-nes-mmc5-board-and-chr-latches.md`.
//! 3. `docs/unknowns/U-1157-nes-mmc5-ppu-and-split-edges.md`.
//! 4. `docs/unknowns/U-1158-nes-mmc5-audio-edges.md`.
//! 5. `docs/unknowns/U-1159-nes-expansion-mixer-calibration.md`.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::board::{AudioStrobe, CpuBusOp, CpuReadResult, Mirroring, NesBoardTrait};

const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const PRG_BANK_BYTES: usize = 0x2000;
const CHR_1K_BYTES: usize = 0x0400;
const CHR_4K_BYTES: usize = 0x1000;
const EXRAM_BYTES: usize = 0x0400;
const TRAINER_OFFSET: usize = 0x1000;

const FLAG_CHR_LAST_SET_B: u8 = 1 << 0;
const FLAG_SPRITE_8X16: u8 = 1 << 1;
const FLAG_IN_FRAME: u8 = 1 << 2;
const FLAG_IRQ_ENABLED: u8 = 1 << 3;
const FLAG_SCANLINE_IRQ_PENDING: u8 = 1 << 4;
const FLAG_SCANLINE_ARMED: u8 = 1 << 5;
const FLAG_TIMER_IRQ_PENDING: u8 = 1 << 6;
const ALL_FLAGS_MASK: u8 = 0x7f;

const PCM_FLAG_READ_MODE: u8 = 1 << 0;
const PCM_FLAG_IRQ_ENABLED: u8 = 1 << 1;
const PCM_FLAG_IRQ_PENDING: u8 = 1 << 2;
const ALL_PCM_FLAGS_MASK: u8 = 0x07;

const MAX_PPU_FETCH_INDEX: u8 = 170;
const AUDIO_FRAME_CYCLES: u16 = 7_458;

/// Hardware 32-entry Ricoh pulse length counter lookup table (`S-NES-EXP` §6.1).
const LENGTH_TABLE: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];

/// Four 8-step 2A03 pulse duty waveforms (`S-NES-EXP` §6.1).
const DUTY: [u8; 4] = [0x80, 0xc0, 0xf0, 0x3f];

/// Rounded Q15 Ricoh pulse pair DAC curve matching native `PULSE_LUT` (`S-NES-EXP` §7).
const MMC5_PULSE_LUT: [u16; 31] = [
    0, 382, 754, 1118, 1474, 1821, 2160, 2491, 2815, 3132, 3442, 3745, 4042, 4332, 4616, 4895,
    5167, 5434, 5696, 5953, 6204, 6450, 6692, 6929, 7162, 7390, 7614, 7834, 8050, 8262, 8470,
];

/// Linear Q15 step gain per 8-bit `MMC5` PCM DAC unit (`S-NES-EXP` §7, `U-1159`).
///
/// At code `127`, `127 * 95 = 12_065` is comparable to native DMC (`18_817` at
/// nominal `2/3` cartridge return = `12_545`). Full scale (`255 * 95 + 8_470 =
/// 32_695`) fits inside signed `i16` with inverted polarity and zero overflow.
const PCM_STEP_GAIN: i32 = 95;

/// Silicon revision of the `MMC5` ASIC (`S-NES-EXP` §§5.5, 6.2, `U-1156`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mmc5Revision {
    /// Original `MMC5` (`$5010.0` reads 0; `$5207–$520A` unmapped).
    Mmc5 = 0,
    /// Later `MMC5A` (`$5010.0` reads 1; `$5207–$520A` GPIO and M2 timer active).
    Mmc5A = 1,
}

/// Resolved wiring, memory geometry, and audio capability for an `MMC5` board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mmc5Config {
    pub revision: Mmc5Revision,
    pub mirroring: Mirroring,
    pub prg_ram_len: usize,
    pub prg_nvram_len: usize,
    pub chr_ram_len: usize,
    /// `true` for SL wiring (MMC5 drives split fine-Y `A0..A2`), `false` for CL wiring.
    pub split_sl_wiring: bool,
    pub expansion_audio: bool,
    pub payload_sha256: [u8; 32],
}

/// Incompatible cartridge geometry or wiring for mapper 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mmc5LoadError {
    PrgRom,
    ChrRom,
    PrgRam,
    ChrRam,
    Mirroring,
    Trainer,
}

/// Serializable state of one `MMC5` pulse channel (`$5000–$5003` or `$5004–$5007`).
///
/// Deliberately omits `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mmc5PulseState {
    #[id(1)]
    pub control: u8,
    #[id(2)]
    pub period: u16,
    #[id(3)]
    pub timer: u16,
    #[id(4)]
    pub duty_pos: u8,
    #[id(5)]
    pub length: u8,
    #[id(6)]
    pub env_start: bool,
    #[id(7)]
    pub env_divider: u8,
    #[id(8)]
    pub env_decay: u8,
}

impl Mmc5PulseState {
    /// Deterministic cold power-on pulse state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            control: 0,
            period: 0,
            timer: 0,
            duty_pos: 0,
            length: 0,
            env_start: false,
            env_divider: 0,
            env_decay: 0,
        }
    }

    const fn valid_shape(self) -> bool {
        self.period <= 0x07ff
            && self.timer <= 0x07ff
            && self.duty_pos < 8
            && self.length != u8::MAX
            && self.env_divider <= 15
            && self.env_decay <= 15
    }

    /// Current 4-bit pulse volume (`0..=15`), constant or envelope decay.
    #[must_use]
    pub const fn volume(self) -> u8 {
        if (self.control & 0x10) != 0 {
            self.control & 0x0f
        } else {
            self.env_decay
        }
    }

    /// Current 4-bit digital pulse output (`0..=15`).
    #[must_use]
    pub fn output(self) -> u8 {
        if self.length == 0 {
            return 0;
        }
        let duty = usize::from(self.control >> 6);
        let bit = (DUTY[duty] >> self.duty_pos) & 1;
        if bit != 0 { self.volume() } else { 0 }
    }

    fn tick_timer(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            self.duty_pos = self.duty_pos.wrapping_sub(1) & 7;
        } else {
            self.timer -= 1;
        }
    }

    fn tick_envelope_and_length(&mut self) {
        let vol_period = self.control & 0x0f;
        if self.env_start {
            self.env_start = false;
            self.env_divider = vol_period;
            self.env_decay = 15;
        } else if self.env_divider != 0 {
            self.env_divider -= 1;
        } else {
            self.env_divider = vol_period;
            if self.env_decay != 0 {
                self.env_decay -= 1;
            } else if (self.control & 0x20) != 0 {
                self.env_decay = 15;
            }
        }
        if (self.control & 0x20) == 0 && self.length > 0 {
            self.length -= 1;
        }
    }
}

/// Serializable state of the `MMC5` pulse pair, independent 240 Hz divider, and PCM unit.
///
/// Deliberately omits `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mmc5AudioState {
    #[id(1)]
    pub pulses: [Mmc5PulseState; 2],
    #[id(2)]
    pub pulse_enable: u8,
    #[id(3)]
    pub apu_phase: bool,
    #[id(4)]
    pub frame_counter: u16,
    #[id(5)]
    pub pcm_flags: u8,
    #[id(6)]
    pub pcm_dac: u8,
}

impl Mmc5AudioState {
    /// Deterministic cold power-on `MMC5` audio state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            pulses: [Mmc5PulseState::cold(); 2],
            pulse_enable: 0,
            apu_phase: false,
            frame_counter: 0,
            pcm_flags: 0,
            pcm_dac: 0,
        }
    }

    const fn valid_shape(&self) -> bool {
        self.pulses[0].valid_shape()
            && self.pulses[1].valid_shape()
            && self.pulse_enable <= 0x03
            && ((self.pulse_enable & 1) != 0 || self.pulses[0].length == 0)
            && ((self.pulse_enable & 2) != 0 || self.pulses[1].length == 0)
            && self.frame_counter < AUDIO_FRAME_CYCLES
            && (self.pcm_flags & !ALL_PCM_FLAGS_MASK) == 0
    }

    #[must_use]
    pub const fn pcm_read_mode(&self) -> bool {
        (self.pcm_flags & PCM_FLAG_READ_MODE) != 0
    }

    #[must_use]
    pub const fn pcm_irq_enabled(&self) -> bool {
        (self.pcm_flags & PCM_FLAG_IRQ_ENABLED) != 0
    }

    #[must_use]
    pub const fn pcm_irq_pending(&self) -> bool {
        (self.pcm_flags & PCM_FLAG_IRQ_PENDING) != 0
    }

    fn set_pcm_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.pcm_flags |= bit;
        } else {
            self.pcm_flags &= !bit;
        }
    }

    /// Feed a PCM sample byte in write mode (`$5011`) or read mode (`$8000–$BFFF`).
    pub fn feed_pcm_byte(&mut self, byte: u8) {
        if byte == 0 {
            self.set_pcm_flag(PCM_FLAG_IRQ_PENDING, true);
        } else {
            self.pcm_dac = byte;
            self.set_pcm_flag(PCM_FLAG_IRQ_PENDING, false);
        }
    }

    /// Apply an `MMC5` audio register write (`$5000–$5007`, `$5010`, `$5011`, `$5015`).
    pub fn write_reg(&mut self, addr: u16, value: u8) -> bool {
        match addr {
            0x5000..=0x5007 => {
                let channel = usize::from((addr - 0x5000) >> 2);
                let enabled = (self.pulse_enable & (1u8 << channel)) != 0;
                let pulse = &mut self.pulses[channel];
                match addr & 3 {
                    0 => pulse.control = value,
                    1 => {}
                    2 => pulse.period = (pulse.period & 0x0700) | u16::from(value),
                    _ => {
                        pulse.period = (pulse.period & 0x00ff) | (u16::from(value & 7) << 8);
                        pulse.duty_pos = 0;
                        pulse.env_start = true;
                        if enabled {
                            pulse.length = LENGTH_TABLE[usize::from(value >> 3)];
                        }
                    }
                }
                true
            }
            0x5010 => {
                self.set_pcm_flag(PCM_FLAG_IRQ_ENABLED, (value & 0x80) != 0);
                self.set_pcm_flag(PCM_FLAG_READ_MODE, (value & 0x01) != 0);
                true
            }
            0x5011 => {
                if !self.pcm_read_mode() {
                    self.feed_pcm_byte(value);
                }
                true
            }
            0x5015 => {
                self.pulse_enable = value & 0x03;
                if (value & 1) == 0 {
                    self.pulses[0].length = 0;
                }
                if (value & 2) == 0 {
                    self.pulses[1].length = 0;
                }
                true
            }
            _ => false,
        }
    }

    /// Side-effect-free read of `$5010` or `$5015`.
    #[must_use]
    pub fn peek_reg(&self, addr: u16, is_mmc5a: bool) -> CpuReadResult {
        match addr {
            0x5010 => {
                let irq = u8::from(self.pcm_irq_pending() && self.pcm_irq_enabled());
                let rev = u8::from(is_mmc5a);
                CpuReadResult::Partial {
                    value: (irq << 7) | rev,
                    mask: 0x81,
                }
            }
            0x5015 => {
                let p0 = u8::from(self.pulses[0].length > 0);
                let p1 = u8::from(self.pulses[1].length > 0);
                CpuReadResult::Driven(p0 | (p1 << 1))
            }
            _ => CpuReadResult::OpenBus,
        }
    }

    /// Read `$5010` (clearing pending PCM IRQ) or `$5015`.
    pub fn read_reg(&mut self, addr: u16, is_mmc5a: bool) -> CpuReadResult {
        let result = self.peek_reg(addr, is_mmc5a);
        if addr == 0x5010 {
            self.set_pcm_flag(PCM_FLAG_IRQ_PENDING, false);
        }
        result
    }

    /// Advance the `MMC5` pulse timers and independent ~240 Hz frame divider by one CPU `M2` cycle.
    pub fn tick_m2(&mut self) {
        self.apu_phase = !self.apu_phase;
        if self.apu_phase {
            self.pulses[0].tick_timer();
            self.pulses[1].tick_timer();
        }
        self.frame_counter += 1;
        if self.frame_counter >= AUDIO_FRAME_CYCLES {
            self.frame_counter = 0;
            self.pulses[0].tick_envelope_and_length();
            self.pulses[1].tick_envelope_and_length();
        }
    }

    /// Signed Q15 expansion-audio sample (inverted relative to native Ricoh APU).
    #[must_use]
    pub fn audio_sample_q15(&self) -> i16 {
        mix_mmc5_audio(
            self.pulses[0].output(),
            self.pulses[1].output(),
            self.pcm_dac,
        )
    }
}

/// Combine `MMC5` pulse 1/2 DAC codes (`0..=15`) and 8-bit PCM DAC (`0..=255`)
/// into the inverted signed Q15 cartridge expansion stem.
#[must_use]
pub fn mix_mmc5_audio(pulse1: u8, pulse2: u8, pcm_dac: u8) -> i16 {
    let pulse_sum = usize::from(pulse1.min(15) + pulse2.min(15));
    let pulse_q15 = i32::from(MMC5_PULSE_LUT[pulse_sum]);
    let pcm_q15 = i32::from(pcm_dac) * PCM_STEP_GAIN;
    let inverted = -(pulse_q15 + pcm_q15);
    i16::try_from(inverted).unwrap_or(i16::MIN)
}

/// Complete scalar continuation for an `MMC5` board (`ExRAM` lives in its `MemBlock`).
///
/// Deliberately omits `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Mmc5State {
    #[id(1)]
    pub prg_mode: u8,
    #[id(2)]
    pub prg_banks: [u8; 5],
    #[id(3)]
    pub prg_ram_protect: [u8; 2],
    #[id(4)]
    pub chr_mode: u8,
    #[id(5)]
    pub chr_upper: u8,
    #[id(6)]
    pub chr_banks: [u16; 12],
    #[id(7)]
    pub exram_mode: u8,
    #[id(8)]
    pub nt_mapping: u8,
    #[id(9)]
    pub fill_tile: u8,
    #[id(10)]
    pub fill_color: u8,
    #[id(11)]
    pub ext_attr_byte: u8,
    #[id(12)]
    pub split_mode: u8,
    #[id(13)]
    pub split_scroll: u8,
    #[id(14)]
    pub split_bank: u8,
    #[id(15)]
    pub split_y: u8,
    #[id(16)]
    pub irq_scanline: u8,
    #[id(17)]
    pub scanline_counter: u8,
    #[id(18)]
    pub last_ppu_read_addr: u16,
    #[id(19)]
    pub nt_match_count: u8,
    #[id(20)]
    pub ppu_idle_m2: u8,
    #[id(21)]
    pub ppu_fetch_index: u8,
    #[id(22)]
    pub flags: u8,
    #[id(23)]
    pub mul_a: u8,
    #[id(24)]
    pub mul_b: u8,
    #[id(25)]
    pub cl3_sl3_ctrl: u8,
    #[id(26)]
    pub cl3_sl3_data: u8,
    #[id(27)]
    pub timer_counter: u16,
    #[id(28)]
    pub audio: Mmc5AudioState,
}

impl Mmc5State {
    /// Deterministic cold power-on registers (`PRG` mode 3, `$5117 = $FF`, multiplier `$FF × $FF`).
    #[must_use]
    pub const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg_mode: 3,
            prg_banks: [0, 0, 0, 0, 0xff],
            prg_ram_protect: [0, 0],
            chr_mode: 0,
            chr_upper: 0,
            chr_banks: [0; 12],
            exram_mode: 0,
            nt_mapping: cold_nt_mapping(mirroring),
            fill_tile: 0,
            fill_color: 0,
            ext_attr_byte: 0,
            split_mode: 0,
            split_scroll: 0,
            split_bank: 0,
            split_y: 0,
            irq_scanline: 0,
            scanline_counter: 0,
            last_ppu_read_addr: 0,
            nt_match_count: 0,
            ppu_idle_m2: 0,
            ppu_fetch_index: 0,
            flags: 0,
            mul_a: 0xff,
            mul_b: 0xff,
            cl3_sl3_ctrl: 0,
            cl3_sl3_data: 0,
            timer_counter: 0,
            audio: Mmc5AudioState::cold(),
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        self.prg_mode <= 3
            && (self.prg_banks[4] & 0x80) != 0
            && self.prg_ram_protect[0] <= 3
            && self.prg_ram_protect[1] <= 3
            && self.chr_mode <= 3
            && self.chr_upper <= 3
            && self.chr_banks.iter().all(|&bank| bank <= 0x03ff)
            && self.exram_mode <= 3
            && self.fill_color <= 3
            && (self.split_mode & 0x20) == 0
            && self.last_ppu_read_addr <= 0x3fff
            && self.nt_match_count <= 3
            && self.ppu_idle_m2 <= 3
            && self.ppu_fetch_index <= MAX_PPU_FETCH_INDEX
            && (self.flags & !ALL_FLAGS_MASK) == 0
            && self.scanline_armed() == (self.nt_match_count == 3)
            && self.audio.valid_shape()
    }

    #[must_use]
    pub const fn chr_last_set_b(&self) -> bool {
        (self.flags & FLAG_CHR_LAST_SET_B) != 0
    }

    #[must_use]
    pub const fn sprite_8x16(&self) -> bool {
        (self.flags & FLAG_SPRITE_8X16) != 0
    }

    #[must_use]
    pub const fn in_frame(&self) -> bool {
        (self.flags & FLAG_IN_FRAME) != 0
    }

    #[must_use]
    pub const fn irq_enabled(&self) -> bool {
        (self.flags & FLAG_IRQ_ENABLED) != 0
    }

    #[must_use]
    pub const fn scanline_irq_pending(&self) -> bool {
        (self.flags & FLAG_SCANLINE_IRQ_PENDING) != 0
    }

    #[must_use]
    pub const fn scanline_armed(&self) -> bool {
        (self.flags & FLAG_SCANLINE_ARMED) != 0
    }

    #[must_use]
    pub const fn timer_irq_pending(&self) -> bool {
        (self.flags & FLAG_TIMER_IRQ_PENDING) != 0
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        if on {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }
}

const fn cold_nt_mapping(mirroring: Mirroring) -> u8 {
    match mirroring {
        Mirroring::Horizontal => 0x50,
        Mirroring::OneScreenLow => 0x00,
        Mirroring::OneScreenHigh => 0x55,
        Mirroring::Vertical | Mirroring::FourScreen => 0x44,
    }
}

/// Valid PRG-RAM chip size in bytes (`0`, `8`, `16`, `32`, `64`, or `128` KiB).
#[must_use]
pub const fn valid_mmc5_ram_geometry(prg_ram_len: usize, prg_nvram_len: usize) -> bool {
    const fn valid_chip(len: usize) -> bool {
        matches!(len, 0 | 0x2000 | 0x4000 | 0x8000 | 0x1_0000 | 0x2_0000)
    }
    if !valid_chip(prg_ram_len) || !valid_chip(prg_nvram_len) {
        return false;
    }
    let Some(total) = prg_ram_len.checked_add(prg_nvram_len) else {
        return false;
    };
    if total > 0x2_0000 {
        return false;
    }
    if prg_ram_len != 0
        && prg_nvram_len != 0
        && (prg_ram_len > 0x1_0000 || prg_nvram_len > 0x1_0000)
    {
        return false;
    }
    true
}

#[derive(Clone, Copy)]
enum PrgWindow {
    Rom(usize),
    Ram { bank: u8, offset: usize },
}

#[derive(Clone, Copy)]
enum PpuFetchSlot {
    Bg { col: u8, sub: u8 },
    Sprite,
    Other,
}

/// Mounted `MMC5` / `ExROM` cartridge board with banking, `ExRAM`, split screen,
/// scanline IRQ, multiplier, and pulse + PCM expansion audio.
pub struct Mmc5Board {
    config: Mmc5Config,
    state: Mmc5State,
    prg_rom: Box<[u8]>,
    chr_rom: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    extra_prg_ram: Option<MemBlock>,
    exram: MemBlock,
    confirmed_prg_ram: Option<Box<[u8]>>,
    pending_strobe: Option<AudioStrobe>,
}

impl Mmc5Board {
    /// Mount raw ROM chips and initialize registers, SRAM blocks, and `ExRAM`.
    ///
    /// # Errors
    /// Refuses incompatible ROM/RAM sizes, four-screen mirroring, or a trainer
    /// without populated PRG-RAM.
    pub fn new(
        prg_rom: Box<[u8]>,
        chr_rom: Box<[u8]>,
        config: Mmc5Config,
        trainer: Option<&[u8; 512]>,
    ) -> Result<Self, Mmc5LoadError> {
        if !(4 * PRG_BANK_BYTES..=128 * PRG_BANK_BYTES).contains(&prg_rom.len())
            || prg_rom.len() % (PRG_BANK_BYTES) != 0
        {
            return Err(Mmc5LoadError::PrgRom);
        }
        if chr_rom.len() > 1024 * CHR_1K_BYTES || chr_rom.len() % (CHR_1K_BYTES) != 0 {
            return Err(Mmc5LoadError::ChrRom);
        }
        let valid_chr_ram = if chr_rom.is_empty() {
            (8 * CHR_1K_BYTES..=256 * CHR_1K_BYTES).contains(&config.chr_ram_len)
                && config.chr_ram_len % (CHR_1K_BYTES) == 0
        } else {
            config.chr_ram_len == 0
        };
        if !valid_chr_ram {
            return Err(Mmc5LoadError::ChrRam);
        }
        if !valid_mmc5_ram_geometry(config.prg_ram_len, config.prg_nvram_len) {
            return Err(Mmc5LoadError::PrgRam);
        }
        if config.mirroring == Mirroring::FourScreen {
            return Err(Mmc5LoadError::Mirroring);
        }

        let (mut wram, extra_prg_ram) = if config.prg_nvram_len == 0 {
            (ram_block(1, MemClass::Volatile, config.prg_ram_len), None)
        } else {
            (
                ram_block(1, MemClass::Durable, config.prg_nvram_len),
                ram_block(3, MemClass::Volatile, config.prg_ram_len),
            )
        };
        if let Some(trainer) = trainer {
            let Some(ram) = wram.as_mut().filter(|ram| ram.len() >= trainer.len()) else {
                return Err(Mmc5LoadError::Trainer);
            };
            for (index, &byte) in trainer.iter().enumerate() {
                let written = ram.set((TRAINER_OFFSET + index) % ram.len(), byte);
                debug_assert!(written);
            }
        }
        let confirmed_prg_ram = wram
            .as_ref()
            .filter(|_| config.prg_nvram_len != 0)
            .map(|ram| Box::from(ram.bytes()));

        Ok(Self {
            config,
            state: Mmc5State::cold(config.mirroring),
            prg_rom,
            chr_rom,
            prg_ram: wram,
            chr_ram: ram_block(2, MemClass::Volatile, config.chr_ram_len),
            extra_prg_ram,
            exram: MemBlock::new(
                MemId {
                    path: CART_MEM_PATH,
                    key: 4,
                },
                MemClass::Volatile,
                EXRAM_BYTES,
            ),
            confirmed_prg_ram,
            pending_strobe: None,
        })
    }

    #[must_use]
    pub const fn config(&self) -> Mmc5Config {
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

    #[must_use]
    pub const fn revision(&self) -> Mmc5Revision {
        self.config.revision
    }

    #[must_use]
    pub const fn has_expansion_audio(&self) -> bool {
        self.config.expansion_audio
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

    /// Second volatile SRAM chip when both battery-backed and volatile chips are populated (`ETROM`).
    #[must_use]
    pub const fn extra_prg_ram_block(&self) -> Option<&MemBlock> {
        self.extra_prg_ram.as_ref()
    }

    pub const fn extra_prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.extra_prg_ram.as_mut()
    }

    /// Internal 1 KiB `ExRAM` block (`$5C00–$5FFF`).
    #[must_use]
    pub const fn exram_block(&self) -> &MemBlock {
        &self.exram
    }

    pub const fn exram_block_mut(&mut self) -> &mut MemBlock {
        &mut self.exram
    }

    /// Whether both `$5102` (`2`) and `$5103` (`1`) PRG-RAM write-protect keys are unlocked.
    #[must_use]
    pub const fn prg_ram_write_enabled(&self) -> bool {
        self.state.prg_ram_protect[0] == 2 && self.state.prg_ram_protect[1] == 1
    }

    /// Stable boot identity bytes covering silicon revision, SRAM split, SL/CL wiring, and audio.
    #[must_use]
    pub fn board_identity_bytes(&self) -> [u8; 10] {
        [
            b'M',
            b'M',
            b'C',
            b'5',
            1, // Board policy revision.
            self.config.revision as u8,
            self.config.mirroring as u8,
            u8::from(self.config.split_sl_wiring),
            u8::from(self.config.expansion_audio),
            u8::try_from(self.config.prg_nvram_len / PRG_BANK_BYTES).unwrap_or(u8::MAX),
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Mmc5State {
        self.state
    }

    /// Expected board-scaled Q15 expansion audio sample for `state`.
    #[must_use]
    pub fn audio_sample_for_state(&self, state: &Mmc5State) -> i16 {
        if self.config.expansion_audio {
            state.audio.audio_sample_q15()
        } else {
            0
        }
    }

    /// Validate an `MMC5` scalar continuation against this mounted board.
    ///
    /// # Errors
    /// Refuses malformed register ranges, inconsistent IRQ/detector flags, or
    /// `MMC5A`-only state on an original `MMC5` board.
    pub fn validate_state(&self, state: &Mmc5State) -> Result<(), StateError> {
        let mmc5a_ok = self.config.revision == Mmc5Revision::Mmc5A
            || (state.cl3_sl3_ctrl == 0
                && state.cl3_sl3_data == 0
                && state.timer_counter == 0
                && !state.timer_irq_pending());
        if state.valid_shape() && mmc5a_ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Validate and atomically install an `MMC5` continuation.
    ///
    /// # Errors
    /// Refuses invalid state without mutating the board.
    pub fn load_state(&mut self, state: &Mmc5State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        self.pending_strobe = None;
        Ok(())
    }

    /// Side-effect-free physical 1 KiB CHR bank index for PPU pattern slot `0..=7`.
    #[must_use]
    pub fn peek_chr_1k_bank(&self, slot: usize) -> usize {
        let use_set_b = self.state.sprite_8x16() && self.state.chr_last_set_b();
        self.resolve_chr_1k_page(slot & 7, use_set_b)
    }

    /// Side-effect-free 8 KiB CPU window resolution for `$6000..=$E000`.
    ///
    /// Returns `Some((false, bank_8k, offset))` for PRG-ROM,
    /// `Some((true, bank_8k, offset))` for populated PRG-RAM, or `None` for open bus.
    #[must_use]
    pub fn peek_prg_slot(&self, cpu_start: u16) -> Option<(bool, u16, usize)> {
        match self.resolve_prg_window(cpu_start)? {
            PrgWindow::Rom(offset) => Some((
                false,
                u16::try_from(offset / PRG_BANK_BYTES).unwrap_or(u16::MAX),
                offset,
            )),
            PrgWindow::Ram { bank, offset } => {
                let (chip1, resolved) = self.resolve_ram_target(bank, offset)?;
                let chip_base = if chip1 {
                    self.prg_ram.as_ref().map_or(0, MemBlock::len)
                } else {
                    0
                };
                let full_offset = chip_base + resolved;
                Some((
                    true,
                    u16::try_from(full_offset / PRG_BANK_BYTES).unwrap_or(u16::MAX),
                    full_offset,
                ))
            }
        }
    }

    fn resolve_prg_window(&self, addr: u16) -> Option<PrgWindow> {
        let banks_8k = self.prg_rom.len() / PRG_BANK_BYTES;
        if (0x6000..=0x7fff).contains(&addr) {
            return Some(PrgWindow::Ram {
                bank: self.state.prg_banks[0],
                offset: usize::from(addr & 0x1fff),
            });
        }
        if addr < 0x8000 {
            return None;
        }
        let offset = usize::from(addr & 0x1fff);
        let sub_8k = u8::try_from((addr - 0x8000) >> 13).unwrap_or(0);
        match self.state.prg_mode & 3 {
            0 => {
                let base = self.state.prg_banks[4] & 0x7c;
                let bank = usize::from(base | sub_8k) % banks_8k;
                Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
            }
            1 => {
                if addr < 0xc000 {
                    let reg = self.state.prg_banks[2];
                    if (reg & 0x80) != 0 {
                        let bank = usize::from((reg & 0x7e) | (sub_8k & 1)) % banks_8k;
                        Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                    } else {
                        Some(PrgWindow::Ram {
                            bank: (reg & 0x0e) | (sub_8k & 1),
                            offset,
                        })
                    }
                } else {
                    let reg = self.state.prg_banks[4];
                    let bank = usize::from((reg & 0x7e) | (sub_8k & 1)) % banks_8k;
                    Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                }
            }
            2 => match addr {
                0x8000..=0xbfff => {
                    let reg = self.state.prg_banks[2];
                    if (reg & 0x80) != 0 {
                        let bank = usize::from((reg & 0x7e) | (sub_8k & 1)) % banks_8k;
                        Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                    } else {
                        Some(PrgWindow::Ram {
                            bank: (reg & 0x0e) | (sub_8k & 1),
                            offset,
                        })
                    }
                }
                0xc000..=0xdfff => {
                    let reg = self.state.prg_banks[3];
                    if (reg & 0x80) != 0 {
                        let bank = usize::from(reg & 0x7f) % banks_8k;
                        Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                    } else {
                        Some(PrgWindow::Ram {
                            bank: reg & 0x0f,
                            offset,
                        })
                    }
                }
                _ => {
                    let bank = usize::from(self.state.prg_banks[4] & 0x7f) % banks_8k;
                    Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                }
            },
            _ => {
                let reg = self.state.prg_banks[1 + usize::from(sub_8k)];
                if addr >= 0xe000 || (reg & 0x80) != 0 {
                    let bank = usize::from(reg & 0x7f) % banks_8k;
                    Some(PrgWindow::Rom(bank * PRG_BANK_BYTES + offset))
                } else {
                    Some(PrgWindow::Ram {
                        bank: reg & 0x0f,
                        offset,
                    })
                }
            }
        }
    }

    fn resolve_ram_target(&self, bank_reg: u8, offset_8k: usize) -> Option<(bool, usize)> {
        let total = self.prg_ram_len();
        if total == 0 {
            return None;
        }
        if let Some(extra) = &self.extra_prg_ram {
            let primary = self.prg_ram.as_ref()?;
            let (chip1, page) = if total > 0x1_0000 {
                ((bank_reg & 0x08) != 0, usize::from(bank_reg & 0x07))
            } else {
                ((bank_reg & 0x04) != 0, usize::from(bank_reg & 0x03))
            };
            let chip_len = if chip1 { extra.len() } else { primary.len() };
            let banks = chip_len / PRG_BANK_BYTES;
            return Some((chip1, (page % banks) * PRG_BANK_BYTES + offset_8k));
        }
        match total {
            0x2000 => {
                if (bank_reg & 0x04) != 0 {
                    None
                } else {
                    Some((false, offset_8k))
                }
            }
            0x4000 => {
                let chip = usize::from((bank_reg & 0x04) >> 2);
                Some((false, chip * PRG_BANK_BYTES + offset_8k))
            }
            0x8000 => {
                if (bank_reg & 0x04) != 0 {
                    None
                } else {
                    let page = usize::from(bank_reg & 0x03);
                    Some((false, page * PRG_BANK_BYTES + offset_8k))
                }
            }
            0x1_0000 => {
                let page = usize::from(bank_reg & 0x07);
                Some((false, page * PRG_BANK_BYTES + offset_8k))
            }
            0x2_0000 => {
                let page = usize::from(bank_reg & 0x0f);
                Some((false, page * PRG_BANK_BYTES + offset_8k))
            }
            _ => None,
        }
    }

    fn read_prg_ram(&self, bank_reg: u8, offset_8k: usize) -> CpuReadResult {
        let Some((chip1, offset)) = self.resolve_ram_target(bank_reg, offset_8k) else {
            return CpuReadResult::OpenBus;
        };
        let block = if chip1 {
            self.extra_prg_ram.as_ref()
        } else {
            self.prg_ram.as_ref()
        };
        block
            .and_then(|ram| ram.get(offset))
            .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn write_prg_ram(&mut self, bank_reg: u8, offset_8k: usize, value: u8) {
        if !self.prg_ram_write_enabled() {
            return;
        }
        let Some((chip1, offset)) = self.resolve_ram_target(bank_reg, offset_8k) else {
            return;
        };
        let block = if chip1 {
            self.extra_prg_ram.as_mut()
        } else {
            self.prg_ram.as_mut()
        };
        if let Some(ram) = block {
            let written = ram.set(offset, value);
            debug_assert!(written);
        }
    }

    fn resolve_chr_1k_page(&self, slot: usize, use_set_b: bool) -> usize {
        let shift = 3 - (self.state.chr_mode & 3);
        let low_mask = (1u16 << shift) - 1;
        let low_mask_usize = usize::from(low_mask);
        let reg = if use_set_b {
            8 + ((slot | low_mask_usize) & 3)
        } else {
            (slot | low_mask_usize) & 7
        };
        let slot_u16 = u16::try_from(slot & 7).unwrap_or(0);
        let page = (self.state.chr_banks[reg] & !low_mask) | (slot_u16 & low_mask);
        usize::from(page)
    }

    fn chr_len_total(&self) -> usize {
        self.chr_rom.len().max(self.config.chr_ram_len)
    }

    fn read_chr_raw(&self, offset: usize) -> u8 {
        let len = self.chr_len_total();
        let idx = offset % len;
        if let Some(ram) = &self.chr_ram {
            ram.get(idx).unwrap_or(0)
        } else {
            self.chr_rom.get(idx).copied().unwrap_or(0)
        }
    }

    fn write_chr_raw(&mut self, offset: usize, value: u8) {
        if let Some(ram) = &mut self.chr_ram {
            let idx = offset % ram.len();
            let written = ram.set(idx, value);
            debug_assert!(written);
        }
    }

    fn read_chr_1k_slot(&self, addr14: u16, use_set_b: bool) -> u8 {
        let slot = usize::from((addr14 >> 10) & 7);
        let page = self.resolve_chr_1k_page(slot, use_set_b);
        self.read_chr_raw(page * CHR_1K_BYTES + usize::from(addr14 & 0x03ff))
    }

    fn read_nametable_source(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        let quadrant = ((addr14 & 0x0fff) >> 10) & 3;
        let source = (self.state.nt_mapping >> (quadrant * 2)) & 3;
        let local = usize::from(addr14 & 0x03ff);
        match source {
            0 => ciram[local],
            1 => ciram[0x0400 | local],
            2 => {
                if self.state.exram_mode <= 1 {
                    self.exram.get(local).unwrap_or(0)
                } else {
                    0
                }
            }
            _ => {
                if local < 0x03c0 {
                    self.state.fill_tile
                } else {
                    (self.state.fill_color & 3) * 0x55
                }
            }
        }
    }

    const fn classify_fetch_index(index: u8) -> PpuFetchSlot {
        match index {
            0..=2 => PpuFetchSlot::Bg {
                col: 2,
                sub: index + 1,
            },
            3..=126 => {
                let rel = index - 3;
                PpuFetchSlot::Bg {
                    col: 3 + (rel >> 2),
                    sub: rel & 3,
                }
            }
            127..=158 => PpuFetchSlot::Sprite,
            159..=162 => PpuFetchSlot::Bg {
                col: 0,
                sub: index - 159,
            },
            163..=166 => PpuFetchSlot::Bg {
                col: 1,
                sub: index - 163,
            },
            169 => PpuFetchSlot::Bg { col: 2, sub: 0 },
            _ => PpuFetchSlot::Other,
        }
    }

    const fn is_split_column(&self, col: u8) -> bool {
        if self.state.exram_mode > 1 || (self.state.split_mode & 0x80) == 0 {
            return false;
        }
        let threshold = self.state.split_mode & 0x1f;
        let right_side = (self.state.split_mode & 0x40) != 0;
        if right_side {
            col >= threshold
        } else {
            col < threshold
        }
    }

    fn read_split_tile(&self, col: u8) -> u8 {
        let tile_y = usize::from(self.state.split_y >> 3);
        let tile_x = usize::from(col & 31);
        let idx = (tile_y * 32 + tile_x) & 0x03ff;
        self.exram.get(idx).unwrap_or(0)
    }

    fn read_split_attr(&self, col: u8) -> u8 {
        let tile_y = usize::from(self.state.split_y >> 3);
        let tile_x = usize::from(col & 31);
        let attr_idx = 0x03c0 + ((tile_y >> 2) * 8 + (tile_x >> 2));
        let raw = self.exram.get(attr_idx & 0x03ff).unwrap_or(0);
        let shift = ((tile_y & 2) << 1) | (tile_x & 2);
        let palette = (raw >> shift) & 0x03;
        palette * 0x55
    }

    fn read_split_chr(&self, addr14: u16) -> u8 {
        let fine_y = if self.config.split_sl_wiring {
            u16::from(self.state.split_y & 7)
        } else {
            addr14 & 7
        };
        let page = usize::from(self.state.split_bank);
        let offset = usize::from((addr14 & 0x0ff8) | fine_y);
        self.read_chr_raw(page * CHR_4K_BYTES + offset)
    }

    fn read_ext_attr_chr(&self, addr14: u16) -> u8 {
        let page =
            usize::from(self.state.ext_attr_byte & 0x3f) | (usize::from(self.state.chr_upper) << 6);
        self.read_chr_raw(page * CHR_4K_BYTES + usize::from(addr14 & 0x0fff))
    }

    fn exit_frame_preserve_irq(&mut self) {
        self.state.set_flag(FLAG_IN_FRAME, false);
        self.state.set_flag(FLAG_SCANLINE_ARMED, false);
        self.state.nt_match_count = 0;
        self.state.scanline_counter = 0;
        self.state.ppu_fetch_index = 0;
        self.state.ppu_idle_m2 = 0;
    }

    fn exit_frame_nmi_vector(&mut self) {
        self.exit_frame_preserve_irq();
        self.state.set_flag(FLAG_SCANLINE_IRQ_PENDING, false);
    }

    fn write_chr_bank(&mut self, reg: usize, data: u8) {
        let index = (u16::from(self.state.chr_upper & 3) << 8) | u16::from(data);
        let shift = 3 - (self.state.chr_mode & 3);
        let low_mask = (1u16 << shift) - 1;
        let latched = ((index << shift) | (index & low_mask)) & 0x03ff;
        self.state.chr_banks[reg] = latched;
        self.state.set_flag(FLAG_CHR_LAST_SET_B, reg >= 8);
    }

    fn feed_pcm_byte(&mut self, byte: u8) {
        self.state.audio.feed_pcm_byte(byte);
    }

    fn write_audio_reg(&mut self, addr: u16, value: u8) -> bool {
        self.state.audio.write_reg(addr, value)
    }

    fn tick_audio_m2(&mut self) {
        self.state.audio.tick_m2();
    }

    fn write_mapper_reg(&mut self, addr: u16, value: u8) {
        match addr {
            0x5100 => self.state.prg_mode = value & 3,
            0x5101 => self.state.chr_mode = value & 3,
            0x5102 => self.state.prg_ram_protect[0] = value & 3,
            0x5103 => self.state.prg_ram_protect[1] = value & 3,
            0x5104 => self.state.exram_mode = value & 3,
            0x5105 => self.state.nt_mapping = value,
            0x5106 => self.state.fill_tile = value,
            0x5107 => self.state.fill_color = value & 3,
            0x5113..=0x5116 => self.state.prg_banks[usize::from(addr - 0x5113)] = value,
            0x5117 => self.state.prg_banks[4] = value | 0x80,
            0x5120..=0x512b => self.write_chr_bank(usize::from(addr - 0x5120), value),
            0x5130 => self.state.chr_upper = value & 3,
            0x5200 => self.state.split_mode = value & !0x20,
            0x5201 => self.state.split_scroll = value,
            0x5202 => self.state.split_bank = value,
            0x5203 => self.state.irq_scanline = value,
            0x5204 => self.state.set_flag(FLAG_IRQ_ENABLED, (value & 0x80) != 0),
            0x5205 => self.state.mul_a = value,
            0x5206 => self.state.mul_b = value,
            0x5207 if self.config.revision == Mmc5Revision::Mmc5A => {
                self.state.cl3_sl3_ctrl = value;
            }
            0x5208 if self.config.revision == Mmc5Revision::Mmc5A => {
                self.state.cl3_sl3_data = value;
            }
            0x5209 if self.config.revision == Mmc5Revision::Mmc5A => {
                self.state.timer_counter = (self.state.timer_counter & 0xff00) | u16::from(value);
            }
            0x520a if self.config.revision == Mmc5Revision::Mmc5A => {
                self.state.timer_counter =
                    (self.state.timer_counter & 0x00ff) | (u16::from(value) << 8);
            }
            _ => {}
        }
    }

    fn step_scanline_detector(&mut self, addr14: u16) -> bool {
        self.state.ppu_idle_m2 = 0;
        if self.state.scanline_armed() {
            self.state.set_flag(FLAG_SCANLINE_ARMED, false);
            self.state.nt_match_count = 0;
            if self.state.in_frame() {
                self.state.scanline_counter = self.state.scanline_counter.wrapping_add(1);
                if self.state.irq_scanline != 0
                    && self.state.scanline_counter == self.state.irq_scanline
                {
                    self.state.set_flag(FLAG_SCANLINE_IRQ_PENDING, true);
                }
            } else {
                self.state.set_flag(FLAG_IN_FRAME, true);
                self.state.scanline_counter = 0;
                self.state.set_flag(FLAG_SCANLINE_IRQ_PENDING, false);
                self.state.split_y = self.state.split_scroll;
            }
            self.state.ppu_fetch_index = 0;
            return true;
        }
        if (0x2000..=0x2fff).contains(&addr14) {
            if self.state.nt_match_count > 0 && addr14 == self.state.last_ppu_read_addr {
                self.state.nt_match_count = self.state.nt_match_count.saturating_add(1);
                if self.state.nt_match_count == 3 {
                    self.state.set_flag(FLAG_SCANLINE_ARMED, true);
                }
            } else {
                self.state.last_ppu_read_addr = addr14;
                self.state.nt_match_count = 1;
            }
        } else {
            self.state.nt_match_count = 0;
        }
        false
    }

    fn read_ppu_in_frame(&mut self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        let fetch_idx = self.state.ppu_fetch_index;
        if fetch_idx == 159 {
            self.state.split_y = if self.state.split_y == 239 {
                0
            } else {
                self.state.split_y.wrapping_add(1)
            };
        }
        let slot = Self::classify_fetch_index(fetch_idx);
        if self.state.ppu_fetch_index < MAX_PPU_FETCH_INDEX {
            self.state.ppu_fetch_index += 1;
        }
        match slot {
            PpuFetchSlot::Bg { col, sub } => {
                if self.is_split_column(col) {
                    return match sub {
                        0 => self.read_split_tile(col),
                        1 => self.read_split_attr(col),
                        _ => self.read_split_chr(addr14),
                    };
                }
                if self.state.exram_mode == 1 {
                    return match sub {
                        0 => {
                            self.state.ext_attr_byte =
                                self.exram.get(usize::from(addr14 & 0x03ff)).unwrap_or(0);
                            self.read_nametable_source(addr14, ciram)
                        }
                        1 => ((self.state.ext_attr_byte >> 6) & 0x03) * 0x55,
                        _ => self.read_ext_attr_chr(addr14),
                    };
                }
                if addr14 < 0x2000 {
                    self.read_chr_1k_slot(addr14, self.state.sprite_8x16())
                } else {
                    self.read_nametable_source(addr14, ciram)
                }
            }
            PpuFetchSlot::Sprite => {
                if addr14 < 0x2000 {
                    self.read_chr_1k_slot(addr14, false)
                } else {
                    self.read_nametable_source(addr14, ciram)
                }
            }
            PpuFetchSlot::Other => self.peek_ppu(addr14, ciram),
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

impl NesBoardTrait for Mmc5Board {
    fn observe_cpu(&mut self, addr: u16, op: CpuBusOp, data: u8, _m2_cycle: u64) {
        if op == CpuBusOp::Write && (0x2000..=0x3fff).contains(&addr) {
            match addr & 7 {
                0 => {
                    let sprite_8x16 = (data & 0x20) != 0;
                    self.state.set_flag(FLAG_SPRITE_8X16, sprite_8x16);
                    if !sprite_8x16 {
                        self.state.set_flag(FLAG_CHR_LAST_SET_B, false);
                    }
                }
                1 if (data & 0x18) == 0 => self.exit_frame_preserve_irq(),
                _ => {}
            }
        }
    }

    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        match addr {
            0x5010 => {
                let result = self.peek_cpu(addr, open_bus);
                self.state.audio.set_pcm_flag(PCM_FLAG_IRQ_PENDING, false);
                result
            }
            0x5204 => {
                let result = self.peek_cpu(addr, open_bus);
                self.state.set_flag(FLAG_SCANLINE_IRQ_PENDING, false);
                result
            }
            0x5209 if self.config.revision == Mmc5Revision::Mmc5A => {
                let result = self.peek_cpu(addr, open_bus);
                self.state.set_flag(FLAG_TIMER_IRQ_PENDING, false);
                result
            }
            0x8000..=0xbfff => {
                let result = self.peek_cpu(addr, open_bus);
                if self.state.audio.pcm_read_mode() {
                    let byte = result.resolve(open_bus);
                    self.feed_pcm_byte(byte);
                    if self.config.expansion_audio {
                        self.pending_strobe = Some(AudioStrobe::Mmc5PcmRead { byte });
                    }
                }
                result
            }
            0xfffa | 0xfffb => {
                self.exit_frame_nmi_vector();
                self.peek_cpu(addr, open_bus)
            }
            _ => self.peek_cpu(addr, open_bus),
        }
    }

    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        match addr {
            0x5000..=0x5015 => {
                let audio_reg = self.write_audio_reg(addr, value);
                (audio_reg && self.config.expansion_audio)
                    .then_some(AudioStrobe::WriteReg { addr, value })
            }
            0x5100..=0x520a => {
                self.write_mapper_reg(addr, value);
                None
            }
            0x5c00..=0x5fff => {
                let idx = usize::from(addr - 0x5c00);
                match self.state.exram_mode {
                    0 | 1 => {
                        let byte = if self.state.in_frame() { value } else { 0 };
                        let written = self.exram.set(idx, byte);
                        debug_assert!(written);
                    }
                    2 => {
                        let written = self.exram.set(idx, value);
                        debug_assert!(written);
                    }
                    _ => {}
                }
                None
            }
            0x6000..=0xdfff => {
                if let Some(PrgWindow::Ram { bank, offset }) = self.resolve_prg_window(addr) {
                    self.write_prg_ram(bank, offset, value);
                }
                None
            }
            _ => None,
        }
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        let _ = self.step_scanline_detector(addr14);
        if self.state.in_frame() {
            self.read_ppu_in_frame(addr14, ciram)
        } else {
            if self.state.exram_mode == 1 && (0x2000..=0x2fff).contains(&addr14) {
                self.state.ext_attr_byte =
                    self.exram.get(usize::from(addr14 & 0x03ff)).unwrap_or(0);
            }
            self.peek_ppu(addr14, ciram)
        }
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            let slot = usize::from((addr14 >> 10) & 7);
            let use_set_b = self.state.sprite_8x16() && self.state.chr_last_set_b();
            let page = self.resolve_chr_1k_page(slot, use_set_b);
            self.write_chr_raw(page * CHR_1K_BYTES + usize::from(addr14 & 0x03ff), value);
        } else {
            let quadrant = ((addr14 & 0x0fff) >> 10) & 3;
            let source = (self.state.nt_mapping >> (quadrant * 2)) & 3;
            let local = usize::from(addr14 & 0x03ff);
            match source {
                0 => ciram[local] = value,
                1 => ciram[0x0400 | local] = value,
                2 if self.state.exram_mode <= 1 => {
                    let written = self.exram.set(local, value);
                    debug_assert!(written);
                }
                _ => {}
            }
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        if self.state.ppu_idle_m2 < 3 {
            self.state.ppu_idle_m2 += 1;
            if self.state.ppu_idle_m2 == 3 {
                self.exit_frame_preserve_irq();
            }
        }
        if self.config.revision == Mmc5Revision::Mmc5A && self.state.timer_counter > 0 {
            self.state.timer_counter -= 1;
            if self.state.timer_counter == 0 {
                self.state.set_flag(FLAG_TIMER_IRQ_PENDING, true);
            }
        }
        self.tick_audio_m2();
        if self.config.expansion_audio {
            self.pending_strobe = Some(AudioStrobe::TickM2 { m2_cycle });
        }
    }

    fn irq_asserted(&self) -> bool {
        (self.state.scanline_irq_pending() && self.state.irq_enabled())
            || (self.state.audio.pcm_irq_pending() && self.state.audio.pcm_irq_enabled())
            || self.state.timer_irq_pending()
    }

    fn audio_strobe(&mut self) -> Option<AudioStrobe> {
        self.pending_strobe.take()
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
        if let Some(PrgWindow::Rom(offset)) = self.resolve_prg_window(addr) {
            Some(offset)
        } else {
            None
        }
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        match addr {
            0x5010 => {
                let irq = u8::from(
                    self.state.audio.pcm_irq_pending() && self.state.audio.pcm_irq_enabled(),
                );
                let rev = u8::from(self.config.revision == Mmc5Revision::Mmc5A);
                CpuReadResult::Partial {
                    value: (irq << 7) | rev,
                    mask: 0x81,
                }
            }
            0x5015 => {
                let p0 = u8::from(self.state.audio.pulses[0].length > 0);
                let p1 = u8::from(self.state.audio.pulses[1].length > 0);
                CpuReadResult::Driven(p0 | (p1 << 1))
            }
            0x5204 => {
                let pending = u8::from(self.state.scanline_irq_pending());
                let in_frame = u8::from(self.state.in_frame());
                CpuReadResult::Partial {
                    value: (pending << 7) | (in_frame << 6),
                    mask: 0xc0,
                }
            }
            0x5205 => {
                let product = u16::from(self.state.mul_a) * u16::from(self.state.mul_b);
                CpuReadResult::Driven(product.to_le_bytes()[0])
            }
            0x5206 => {
                let product = u16::from(self.state.mul_a) * u16::from(self.state.mul_b);
                CpuReadResult::Driven(product.to_le_bytes()[1])
            }
            0x5208 if self.config.revision == Mmc5Revision::Mmc5A => {
                CpuReadResult::Driven(self.state.cl3_sl3_data)
            }
            0x5209 if self.config.revision == Mmc5Revision::Mmc5A => CpuReadResult::Partial {
                value: u8::from(self.state.timer_irq_pending()) << 7,
                mask: 0x80,
            },
            0x5c00..=0x5fff => {
                if self.state.exram_mode >= 2 {
                    let byte = self.exram.get(usize::from(addr - 0x5c00)).unwrap_or(0);
                    CpuReadResult::Driven(byte)
                } else {
                    CpuReadResult::OpenBus
                }
            }
            0x6000..=0xffff => match self.resolve_prg_window(addr) {
                Some(PrgWindow::Rom(offset)) => self
                    .prg_rom_byte(offset)
                    .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
                Some(PrgWindow::Ram { bank, offset }) => self.read_prg_ram(bank, offset),
                None => CpuReadResult::OpenBus,
            },
            _ => CpuReadResult::OpenBus,
        }
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            let use_set_b = self.state.sprite_8x16() && self.state.chr_last_set_b();
            self.read_chr_1k_slot(addr14, use_set_b)
        } else {
            self.read_nametable_source(addr14, ciram)
        }
    }

    fn peek_sprite_pattern(&self, addr14: u16, _ciram: &[u8; 2048]) -> u8 {
        self.read_chr_1k_slot(addr14, false)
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
        let sources = [
            self.state.nt_mapping & 3,
            (self.state.nt_mapping >> 2) & 3,
            (self.state.nt_mapping >> 4) & 3,
            (self.state.nt_mapping >> 6) & 3,
        ];
        match sources {
            [0, 0, 1, 1] => Mirroring::Horizontal,
            [0, 1, 0, 1] => Mirroring::Vertical,
            [0, 0, 0, 0] => Mirroring::OneScreenLow,
            [1, 1, 1, 1] => Mirroring::OneScreenHigh,
            _ => self.config.mirroring,
        }
    }

    fn reset_m2_only(&mut self) {
        // Restore PRG reset-vector visibility, clear scanline/timer IRQs, and return
        // PCM control to write mode with IRQ disabled while retaining held PCM DAC
        // and RAM contents (S-NES-EXP §§5.1, 6.3).
        self.state.prg_mode = 3;
        self.state.prg_banks[4] = 0xff;
        self.state.prg_ram_protect = [0, 0];
        self.exit_frame_nmi_vector();
        self.state.set_flag(FLAG_IRQ_ENABLED, false);
        self.state.set_flag(FLAG_TIMER_IRQ_PENDING, false);
        self.state.timer_counter = 0;
        self.state.audio.pulse_enable = 0;
        self.state.audio.pulses[0].length = 0;
        self.state.audio.pulses[1].length = 0;
        self.state.audio.pcm_flags = 0;
        self.pending_strobe = None;
    }
}
