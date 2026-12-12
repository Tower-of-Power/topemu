// SPDX-License-Identifier: MPL-2.0
//! Sega PSG: an SN76489-family programmable sound generator (spec:
//! `docs/specs/md/psg.md`).
//!
//! The chip is a passive device (ADR-0002): it is clocked from the MD
//! master clock through the ÷15 divider (45 MD ticks per PSG input
//! clock), visits every tone channel once per 16 input clocks, and
//! produces one integer (milli-level) mono sample per input clock.
//! Analog board filtering and the canonical 48 kHz mix of ADR-0005
//! live outside this crate (`top-audio`); this crate exposes the gated
//! per-channel attenuation indices and the integer stem sample.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod span;

use top_bus::{CycleReq, CycleStatus, Device, LineSink, Response, Target};
use top_state::{StateError, Stateful, pod_enum, pod_struct};
use top_time::{DomainId, Time, Z80_TICKS};

/// MD ticks per PSG input clock: master ÷15, one tick is 1/(3×MCLK).
pub const MASTER_TICKS_PER_INPUT: u64 = Z80_TICKS as u64;
/// Input clocks between two visits of the same channel.
pub const INPUTS_PER_VISIT: u8 = 16;
/// The fixed noise counter keeps running at period one when its output is bypassed.
const NOISE_FLIP_VISITS: [u16; 4] = [16, 32, 64, 1];
/// Baseline subtracted in the YM7101 volume-override test mode: the
/// gated-off sections' combined DAC baseline, in milli-levels.
const TEST_BASELINE_MILLI: i32 = 3177;

/// Chip identity: which member of the family is modelled. This is
/// machine identity (configuration), never machine state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Variant {
    /// Sega VDP-integrated PSG (YM7101 class), the MD reference profile.
    SegaVdp = 0,
    /// Discrete TI SN76489.
    Sn76489 = 1,
    /// Discrete TI SN76489A.
    Sn76489A = 2,
    /// Sega VDP profile with the 315-5313A initial register latch (U-0130).
    SegaVdp3155313A = 3,
}

pod_enum!(Variant: u8 { SegaVdp = 0, Sn76489 = 1, Sn76489A = 2, SegaVdp3155313A = 3 });

impl Variant {
    /// Whether this is a discrete TI part rather than the Sega VDP PSG.
    #[must_use]
    pub const fn is_discrete(self) -> bool {
        match self {
            Self::SegaVdp | Self::SegaVdp3155313A => false,
            Self::Sn76489 | Self::Sn76489A => true,
        }
    }

    const fn reset_latch(self) -> u8 {
        match self {
            Self::SegaVdp3155313A => 3,
            Self::SegaVdp | Self::Sn76489 | Self::Sn76489A => 0,
        }
    }

    /// Effective tone period for a register value (spec: Sega models
    /// treat 0 and 1 alike; the discrete profile counts 0 as 1024).
    #[must_use]
    pub const fn effective_period(self, period: u16) -> u16 {
        if self.is_discrete() && period == 0 {
            1024
        } else if period == 0 {
            1
        } else {
            period
        }
    }

    /// Integer attenuation levels in thousandths of full scale,
    /// index 0 (loudest) to 15 (silent).
    #[must_use]
    pub const fn levels_milli(self) -> [i32; 16] {
        *self.level_table()
    }

    const fn level_table(self) -> &'static [i32; 16] {
        if self.is_discrete() {
            &TI_LEVELS_MILLI
        } else {
            &SEGA_LEVELS_MILLI
        }
    }
}

/// YM7101 attenuation table (oracle-measured steps, milli-levels).
pub const SEGA_LEVELS_MILLI: [i32; 16] = [
    1000, 772, 622, 485, 382, 290, 229, 174, 132, 96, 72, 51, 34, 19, 9, 0,
];
/// TI nominal 2 dB-step attenuation table (milli-levels).
pub const TI_LEVELS_MILLI: [i32; 16] = [
    1000, 794, 631, 501, 398, 316, 251, 200, 158, 126, 100, 79, 63, 50, 40, 0,
];

/// Identity and wiring supplied by the composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgConfig {
    /// Which family member is modelled.
    pub variant: Variant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Registers {
    periods: [u16; 3],
    atten: [u8; 4],
    noise_ctrl: u8,
    latched: u8,
}

pod_struct!(Registers {
    1 => periods: [u16; 3], 2 => atten: [u8; 4], 3 => noise_ctrl: u8 => 0..8,
    4 => latched: u8 => 0..8,
});

impl Registers {
    fn broadcast(&mut self, byte: u8) {
        for period in &mut self.periods {
            let high = if byte & 0x80 == 0 {
                u16::from(byte & 0x3F) << 4
            } else {
                *period & 0x3F0
            };
            *period = high | u16::from(byte & 0xF);
        }
        self.atten = [byte & 0xF; 4];
        self.noise_ctrl = byte & 7;
    }

    fn valid(self) -> bool {
        self.periods.iter().all(|&period| period < 1024)
            && self.atten.iter().all(|&atten| atten < 16)
            && self.noise_ctrl < 8
            && self.latched < 8
    }
}

// Coalesce writes presented in one input clock without discarding writes
// to different registers or to different halves of a tone period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RegisterWrites {
    bytes: [u8; 11],
    selected: u8,
}

pod_struct!(RegisterWrites {
    1 => bytes: [u8; 11], 2 => selected: u8 => 0..8,
});

impl RegisterWrites {
    const EMPTY: Self = Self {
        bytes: [u8::MAX; 11],
        selected: 0,
    };

    fn stage(&mut self, byte: u8, selection: u8) {
        self.selected = selection;
        let target = if matches!(selection, 0 | 2 | 4) && byte & 0x80 == 0 {
            8 + (selection >> 1)
        } else {
            selection
        };
        self.bytes[usize::from(target)] = byte & 0x3F;
    }

    fn apply(self, regs: &mut Registers, masked: bool) -> bool {
        for (index, byte) in self.bytes.into_iter().enumerate() {
            if byte == u8::MAX {
                continue;
            }
            match index {
                0 | 2 | 4 => {
                    let period = &mut regs.periods[index / 2];
                    *period = if masked {
                        0
                    } else {
                        (*period & 0x3F0) | u16::from(byte & 15)
                    };
                }
                1 | 3 | 5 | 7 => regs.atten[index / 2] = if masked { 15 } else { byte & 15 },
                6 => regs.noise_ctrl = if masked { 0 } else { byte & 7 },
                _ => {
                    let period = &mut regs.periods[index - 8];
                    *period = if masked {
                        0
                    } else {
                        (*period & 15) | (u16::from(byte) << 4)
                    };
                }
            }
        }
        self.bytes[6] != u8::MAX
    }

    fn valid(self) -> bool {
        self.selected < 8 && self.bytes.iter().all(|&byte| byte < 64 || byte == u8::MAX)
    }
}

/// Scalar machine state of the PSG (ADR-0003).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "separately clocked chip latches"
)]
pub struct PsgState {
    regs: Registers,
    staged_writes: RegisterWrites,
    delayed_writes: RegisterWrites,
    staged_write: bool,
    delayed_write: bool,
    retained_data: u8,
    counters: [u16; 4],
    phase: u8,
    visit: u8,
    overflow: u8,
    signs: u8,
    noise_clock: bool,
    lfsr: u16,
    noise_delay: [bool; 3],
    noise_write_pending: bool,
    noise_clear_next_visit: bool,
    ic_pin: bool,
    ic_sampled: bool,
    ic_visit_sample: bool,
    ic_previous_visit_sample: bool,
    realign_after_release: bool,
    register_reset: bool,
    data_mask: bool,
    restart_visits: bool,
    startup_clocks: u8,
    test_word: u16,
    staged_test_word: u16,
    reached: u64,
    master_phase: u8,
}

impl PsgState {
    /// Internal divider tick through which the chip has advanced. Each
    /// input corresponds to 45 of these ticks on every board.
    #[must_use]
    pub const fn reached(&self) -> u64 {
        self.reached
    }

    /// Whether a board feeding whole inputs has left no partial input.
    #[must_use]
    pub const fn input_aligned(&self) -> bool {
        self.master_phase == 0
    }
}

pod_struct!(PsgState {
    1 => regs: Registers, 2 => staged_writes: RegisterWrites, 3 => delayed_writes: RegisterWrites,
    4 => retained_data: u8, 5 => counters: [u16; 4], 6 => phase: u8 => 0..16,
    7 => visit: u8, 8 => overflow: u8, 9 => signs: u8 => 0..16,
    10 => noise_clock: bool, 11 => lfsr: u16, 12 => noise_delay: [bool; 3],
    13 => noise_write_pending: bool, 14 => ic_pin: bool, 15 => ic_sampled: bool,
    16 => register_reset: bool, 17 => data_mask: bool, 18 => restart_visits: bool,
    19 => startup_clocks: u8 => 0..6, 20 => test_word: u16, 21 => staged_test_word: u16,
    22 => reached: u64, 23 => master_phase: u8 => 0..45,
    24 => staged_write: bool, 25 => delayed_write: bool, 26 => ic_visit_sample: bool,
    27 => realign_after_release: bool, 28 => noise_clear_next_visit: bool,
    29 => ic_previous_visit_sample: bool,
});

/// One channel's gated output: its attenuation index and gate level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelOut {
    /// Attenuation register value, 0 loudest and 15 silent.
    pub attenuation: u8,
    /// Whether the channel currently contributes its level.
    pub gated: bool,
}

/// Read-only view of the chip for observers and the oracle harness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PsgView {
    /// Tone periods, registers 0/2/4.
    pub periods: [u16; 3],
    /// Attenuations: tones 0..=2 then noise.
    pub atten: [u8; 4],
    /// Noise control register 6.
    pub noise_ctrl: u8,
    /// Latched register index.
    pub latched: u8,
    /// Noise LFSR.
    pub lfsr: u16,
    /// Tone output polarities.
    pub polarity: [bool; 3],
    /// Noise output latch.
    pub noise_output: bool,
    /// Output gate in oracle order: tone 0 in bit 3, tone 1 in bit 2,
    /// tone 2 in bit 1 and noise in bit 0.
    pub gate: u8,
    /// Packed gated attenuation indices, noise in the low nibble.
    pub packed_attenuation: u16,
    /// Compare counters in visit order: noise, tone 0, tone 1, tone 2.
    pub counters: [u16; 4],
    /// Raw sign bits, including the fixed noise timer in bit 0.
    pub signs: u8,
    /// Channel visit pipeline.
    pub visit: u8,
    /// Compare result pipeline, newest result in the low bit.
    pub overflow: u8,
    /// Index of the counter being visited.
    pub visit_index: u8,
    /// IC, noise retrigger, register reset and data mask in bits 0–3.
    pub flags: u8,
    /// The sampled noise clock after source selection.
    pub noise_clock: bool,
}

/// The PSG device.
pub struct Psg {
    #[cfg(any(test, feature = "path-coverage"))]
    hits: [u64; 7],
    st: PsgState,
    cfg: PsgConfig,
}

impl Psg {
    /// Per-instance test counts in this order: settling, partial visit, fixed-clock span,
    /// tone-clock span, zero reseed, periodic shift, white shift.
    #[cfg(any(test, feature = "path-coverage"))]
    #[must_use]
    pub fn path_counts(&self) -> [u64; 7] {
        self.hits
    }

    /// Deterministic power-on with quiet attenuation and the profile's initial latch.
    #[must_use]
    pub const fn power_on(cfg: PsgConfig) -> Self {
        let regs = Registers {
            periods: [0; 3],
            atten: [15; 4],
            noise_ctrl: 0,
            latched: cfg.variant.reset_latch(),
        };
        Self {
            #[cfg(any(test, feature = "path-coverage"))]
            hits: [0; 7],
            cfg,
            st: PsgState {
                regs,
                staged_writes: RegisterWrites::EMPTY,
                delayed_writes: RegisterWrites::EMPTY,
                staged_write: false,
                delayed_write: false,
                retained_data: 0,
                counters: [1; 4],
                phase: 0,
                visit: 8,
                overflow: 15,
                signs: 0,
                noise_clock: false,
                lfsr: 0,
                noise_delay: [false; 3],
                noise_write_pending: false,
                noise_clear_next_visit: false,
                ic_pin: false,
                ic_sampled: false,
                ic_visit_sample: false,
                ic_previous_visit_sample: false,
                realign_after_release: false,
                register_reset: false,
                data_mask: false,
                restart_visits: true,
                startup_clocks: 5,
                test_word: 0,
                staged_test_word: 0,
                reached: 0,
                master_phase: 0,
            },
        }
    }

    /// Apply the §3.2 SMS2 / Game Gear direct-boot seed (ADR-0015).
    /// Both demo boards select the Sega VDP variant.
    #[must_use]
    pub const fn sms_direct_boot(cfg: PsgConfig) -> Self {
        let mut psg = Self::power_on(cfg);
        psg.st.regs.latched = 0;
        psg.st.startup_clocks = 0;
        // No compare results precede the first visit. Zero-valued Sega
        // counters use the normal one-based representation from power_on.
        psg.st.overflow = 0;
        // The spec writes $8000 in right-shift order. The Sega engine
        // shifts left, with bit 15 as the recirculating feedback bit.
        psg.st.lfsr = 0x8000u16.reverse_bits();
        psg
    }

    /// Restores power-on chip state at the current scheduler time.
    pub fn reset(&mut self) {
        let reached = self.st.reached;
        let master_phase = self.st.master_phase;
        *self = Self::power_on(self.cfg);
        self.st.reached = reached;
        self.st.master_phase = master_phase;
    }

    /// Current scalar state.
    #[must_use]
    pub const fn state(&self) -> &PsgState {
        &self.st
    }

    /// Observer view of registers, output and chip timing.
    #[must_use]
    pub fn view(&self) -> PsgView {
        let gate = self.gates();
        let starting = self.st.startup_clocks != 0;
        // The retrigger flag falls at the register step after the pre-clear visit.
        let retrigger = self.st.noise_write_pending
            || (self.st.noise_clear_next_visit && matches!(self.st.phase & 3, 0 | 3));
        let flags = u8::from(self.st.ic_sampled)
            | (u8::from(retrigger || self.st.register_reset || starting) << 1)
            | (u8::from(self.st.register_reset || starting) << 2)
            | (u8::from(self.st.data_mask || starting) << 3);
        PsgView {
            periods: self.st.regs.periods,
            atten: self.st.regs.atten,
            noise_ctrl: self.st.regs.noise_ctrl,
            latched: self.st.regs.latched,
            lfsr: self.st.lfsr,
            polarity: [8, 4, 2].map(|mask| self.st.signs & mask != 0),
            noise_output: self.noise_output(),
            gate,
            packed_attenuation: self.read_attenuation(),
            counters: self.st.counters,
            signs: self.st.signs,
            visit: self.st.visit,
            overflow: self.st.overflow,
            visit_index: if self.st.startup_clocks == 5 {
                0
            } else {
                (self.st.phase.wrapping_sub(1) & 0xF) >> 2
            },
            flags,
            noise_clock: self.st.noise_clock,
        }
    }

    /// Side-effect-free model read of the four gated attenuation codes.
    /// Tone 0 occupies the high nibble and noise occupies the low nibble.
    #[must_use]
    pub fn read_attenuation(&self) -> u16 {
        self.channels().into_iter().fold(0u16, |packed, out| {
            (packed << 4) | u16::from(if out.gated { out.attenuation } else { 15 })
        })
    }

    fn override_active(&self) -> bool {
        !self.cfg.variant.is_discrete() && self.st.test_word & 0x200 != 0
    }

    fn gates(&self) -> u8 {
        if self.override_active() {
            15
        } else {
            (self.st.signs & 0xE) | u8::from(self.noise_output())
        }
    }

    /// Attenuation and gate for tone 0, tone 1, tone 2 and noise.
    #[must_use]
    pub fn channels(&self) -> [ChannelOut; 4] {
        let gate = self.gates();
        core::array::from_fn(|ch| ChannelOut {
            attenuation: self.st.regs.atten[ch],
            gated: gate & (8 >> ch) != 0,
        })
    }

    /// Noise output latch (bit 14 in the Sega left-shift convention).
    #[must_use]
    pub const fn noise_output(&self) -> bool {
        if self.cfg.variant.is_discrete() {
            self.st.lfsr & 1 != 0
        } else {
            self.st.noise_delay[2]
        }
    }

    /// Mono stem in thousandths of one channel's full-scale level.
    /// The Sega volume-override mode includes the disabled sections' baseline.
    #[must_use]
    pub fn output_milli(&self) -> i32 {
        self.channel_levels_milli().into_iter().map(i32::from).sum()
    }

    /// Native DAC contributions. In override mode the selected section
    /// owns the test signal, including its disabled-section baseline.
    /// # Panics
    /// If an internal attenuation table exceeds the native milli-level range.
    #[must_use]
    pub fn channel_levels_milli(&self) -> [i16; 4] {
        let levels = self.cfg.variant.level_table();
        if self.override_active() {
            let selected = usize::from((self.st.test_word >> 10) & 3);
            let mut out = [0; 4];
            out[selected] = i16::try_from(
                levels[usize::from(self.st.regs.atten[selected])] - TEST_BASELINE_MILLI,
            )
            .expect("test DAC level fits i16");
            return out;
        }
        let polarity = if self.cfg.variant == Variant::Sn76489 {
            -1
        } else {
            1
        };
        self.channels().map(|ch| {
            if ch.gated {
                i16::try_from(polarity * levels[usize::from(ch.attenuation)])
                    .expect("DAC level fits i16")
            } else {
                0
            }
        })
    }

    /// Signed 16-bit projection of the mono stem. The board mixer takes
    /// the unscaled stem and owns the canonical 48 kHz stereo stream.
    #[must_use]
    pub fn output_sample(&self) -> i16 {
        i16::try_from(self.output_milli() * 32_767 / 4000).unwrap_or(0)
    }

    /// Drives a byte at the bus effect edge. The next input clock accepts
    /// the register selection. Data applies on that clock if it is a
    /// register step, or one clock later. Multiple writes between input
    /// clocks compose in bus order.
    pub fn write(&mut self, byte: u8) {
        self.st.retained_data = byte;
        let previous = if self.st.staged_write {
            self.st.staged_writes.selected
        } else {
            self.st.regs.latched
        };
        let selection = if byte & 0x80 != 0 && !self.st.data_mask {
            (byte >> 4) & 7
        } else {
            previous
        };
        self.st.staged_writes.stage(byte, selection);
        self.st.staged_write = true;
    }

    /// Drives the PSG IC pin, sampled by the reset pipeline.
    pub fn set_ic(&mut self, asserted: bool) {
        self.st.ic_pin = asserted;
    }

    #[must_use]
    pub const fn staged_test_word(&self) -> u16 {
        self.st.staged_test_word
    }

    /// Drives a VDP test word for the next PSG input clock.
    pub fn set_test_word(&mut self, word: u16) {
        self.st.staged_test_word = word;
    }

    /// Latched tone periods and DAC attenuations, before oscillator gating.
    #[must_use]
    pub const fn tone_registers(&self) -> ([u16; 3], [u8; 4]) {
        (self.st.regs.periods, self.st.regs.atten)
    }

    /// Advances one PSG input clock without changing the MD time coordinate.
    pub fn clock_input(&mut self) {
        self.clock_input_observing(&mut |_, _| {});
    }

    fn clock_input_observing(&mut self, observe: &mut impl FnMut([u8; 4], [u8; 4])) {
        let realign = self.st.realign_after_release;
        self.st.realign_after_release = self.st.ic_sampled && !self.st.ic_pin;
        self.st.ic_sampled = self.st.ic_pin;
        self.st.phase = if realign {
            // Release clock 2 has no step. Keep the current visit index
            // and schedule the visit for clock 3.
            self.st.restart_visits = true;
            (self.st.phase.wrapping_sub(1) & 0xC) | 2
        } else {
            (self.st.phase + 1) & (INPUTS_PER_VISIT - 1)
        };

        self.st.startup_clocks = self.st.startup_clocks.saturating_sub(1);
        self.st.test_word = self.st.staged_test_word;

        // Delayed data sees the old mask. Register-step data sees the
        // new mask, but both write paths keep the selection from clock 1.
        if core::mem::take(&mut self.st.delayed_write) {
            let writes = core::mem::replace(&mut self.st.delayed_writes, RegisterWrites::EMPTY);
            let old = self.st.regs.atten;
            self.st.noise_write_pending |= writes.apply(&mut self.st.regs, self.st.data_mask);
            observe(old, self.st.regs.atten);
        }
        let have_write = core::mem::take(&mut self.st.staged_write);
        if have_write {
            self.st.regs.latched = self.st.staged_writes.selected;
        }
        let register_step = self.st.phase & 3 == 1;
        if register_step {
            self.step_reset();
        }
        if have_write {
            let writes = core::mem::replace(&mut self.st.staged_writes, RegisterWrites::EMPTY);
            if register_step {
                let old = self.st.regs.atten;
                self.st.noise_write_pending |= writes.apply(&mut self.st.regs, self.st.data_mask);
                observe(old, self.st.regs.atten);
            } else {
                self.st.delayed_write = true;
                self.st.delayed_writes = writes;
            }
        }

        if self.st.register_reset {
            let old = self.st.regs.atten;
            if self.st.data_mask {
                self.st.regs.periods = [0; 3];
                self.st.regs.atten = [15; 4];
                self.st.regs.noise_ctrl = 0;
                self.st.lfsr = 0;
            } else {
                self.st.regs.broadcast(self.st.retained_data);
            }
            observe(old, self.st.regs.atten);
        }
        if self.st.phase & 3 == 3 {
            self.visit_counter();
            self.st.ic_previous_visit_sample = self.st.ic_visit_sample;
            self.st.ic_visit_sample = self.st.ic_pin;
        }
        self.st.noise_delay = [
            self.st.lfsr & 0x4000 != 0,
            self.st.noise_delay[0],
            self.st.noise_delay[1],
        ];
    }

    fn step_reset(&mut self) {
        if self.st.startup_clocks == 4 {
            self.st.visit <<= 1;
            self.st.overflow = (self.st.overflow << 1) | 1;
        }
        self.st.data_mask = self.st.ic_previous_visit_sample;
        self.st.register_reset = self.st.ic_visit_sample;
    }

    fn visit_counter(&mut self) {
        let previous = self.st.visit & 0xF;
        let previous_signs = self.st.signs;
        // Each comparison changes the counter immediately and reaches the
        // sign latches as part of the next group of four compare results.
        if self.st.data_mask {
            self.st.signs = 0;
        } else if previous == 1 {
            self.st.signs ^= self.st.overflow & 0xF;
        }
        let start = (self.st.restart_visits || previous == 8) && !self.st.ic_visit_sample;
        if start {
            self.st.restart_visits = false;
        }
        self.st.visit = (self.st.visit << 1) | u8::from(start);

        let selected = self.st.visit & 0xF;
        // The last tone still hands the compare to noise even when IC
        // prevents the next one-hot visit from entering the shifter.
        let compare = if previous == 8 { 1 } else { selected };
        let period = match compare {
            1 => NOISE_FLIP_VISITS[usize::from(self.st.regs.noise_ctrl & 3)],
            2 => self.cfg.variant.effective_period(self.st.regs.periods[0]),
            4 => self.cfg.variant.effective_period(self.st.regs.periods[1]),
            8 => self.cfg.variant.effective_period(self.st.regs.periods[2]),
            _ => 1,
        };
        let counter = &mut self.st.counters[usize::from(self.st.phase >> 2)];
        let overflow = self.st.data_mask || self.st.startup_clocks != 0 || *counter >= period;
        *counter = if overflow { 1 } else { *counter + 1 };
        self.st.overflow = (self.st.overflow << 1) | u8::from(overflow);

        let clear_write = self.st.noise_clear_next_visit;
        let clear_noise = clear_write || self.st.register_reset;
        self.st.noise_clear_next_visit = core::mem::take(&mut self.st.noise_write_pending);
        if self.st.noise_clear_next_visit
            || clear_write
            || matches!(selected, 1 | 4)
            || self.st.data_mask
        {
            let source = if self.st.regs.noise_ctrl & 3 == 3 {
                2
            } else {
                1
            };
            // The noise source samples the sign latch entering the visit.
            // A tone sign updated on this visit is visible to later samples.
            let high = previous_signs & source != 0;
            if high && !self.st.noise_clock {
                self.shift_noise();
            }
            self.st.noise_clock = high;
        }
        if clear_noise {
            self.st.lfsr = 0;
        }
    }

    /// Advances by MD ticks through the normal ÷15 divider.
    /// Splitting a span at any tick gives the same state.
    pub fn advance_master_ticks(&mut self, ticks: u64) {
        self.advance_master_ticks_observing_attenuation(ticks, |_, _| {});
    }

    /// Like `advance_master_ticks`, with the attenuation before and after each
    /// register update, including separate updates on the same input edge.
    pub fn advance_master_ticks_observing_attenuation(
        &mut self,
        ticks: u64,
        mut observe: impl FnMut([u8; 4], [u8; 4]),
    ) {
        let ticks = ticks.min(u64::MAX - self.st.reached);
        self.st.reached += ticks;
        let until_input = self.ticks_until_input();
        if ticks < until_input {
            self.st.master_phase += ticks.to_le_bytes()[0];
            return;
        }
        let rest = ticks - until_input;
        self.st.master_phase = u8::try_from(rest % MASTER_TICKS_PER_INPUT).unwrap_or(0);
        self.advance_inputs(1 + rest / MASTER_TICKS_PER_INPUT, &mut observe);
    }

    /// Elapsed MD ticks until the next input clock, including partial clocks
    /// retained by `advance_master_ticks`.
    #[must_use]
    pub fn ticks_until_input(&self) -> u64 {
        MASTER_TICKS_PER_INPUT - u64::from(self.st.master_phase)
    }

    fn shift_noise(&mut self) {
        let white = self.st.regs.noise_ctrl & 4 != 0;
        if self.cfg.variant.is_discrete() {
            if self.st.lfsr == 0 {
                self.st.lfsr = 0x4000;
                return;
            }
            let feedback = if white {
                (self.st.lfsr & 1) ^ ((self.st.lfsr >> 1) & 1)
            } else {
                self.st.lfsr & 1
            };
            self.st.lfsr = (self.st.lfsr >> 1) | (feedback << 14);
        } else {
            if self.st.lfsr == 0 {
                self.st.lfsr = 1;
                return;
            }
            let feedback = if white {
                ((self.st.lfsr >> 15) ^ (self.st.lfsr >> 12)) & 1
            } else {
                (self.st.lfsr >> 15) & 1
            };
            self.st.lfsr = (self.st.lfsr << 1) | feedback;
        }
    }
}

impl Stateful for Psg {
    type Scalars = PsgState;
    type Config = PsgConfig;
    const CHUNK: [u8; 4] = *b"PSG ";
    const VERSION: u16 = 2;

    fn config(&self) -> &Self::Config {
        &self.cfg
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.st;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.st = *src;
    }

    fn validate(scalars: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError> {
        if !scalars.regs.valid()
            || !scalars.staged_writes.valid()
            || !scalars.delayed_writes.valid()
            || scalars
                .counters
                .iter()
                .any(|&counter| !(1..=1024).contains(&counter))
            || scalars.phase >= INPUTS_PER_VISIT
            || scalars.master_phase >= 45
            || scalars.signs >= 16
            || scalars.startup_clocks > 5
            || (cfg.variant.is_discrete() && scalars.lfsr > 0x7FFF)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&top_state::MemBlock)>(&self, _f: F) {}

    fn blocks_mut<F: FnMut(&mut top_state::MemBlock)>(&mut self, _f: F) {}
}

impl Target for Psg {
    fn respond(&self, _req: &CycleReq, grant: Time) -> Response {
        Response::Timed {
            effect: grant,
            ready: grant,
        }
    }

    fn sample(&self, req: &CycleReq, _effect: Time) -> (u32, CycleStatus) {
        // Reads have no demonstrated normal readback (spec U-0131);
        // the composition models the bus consequence.
        (
            0,
            if req.kind.is_write() {
                CycleStatus::Ok
            } else {
                CycleStatus::OpenBus
            },
        )
    }

    fn change(&mut self, req: &CycleReq, effect: Time, _out: &mut dyn LineSink) {
        if effect.domain != DomainId::Md {
            return;
        }
        if effect.edge > self.st.reached {
            let span = effect.edge - self.st.reached;
            self.advance_master_ticks(span);
        }
        if req.kind.is_write() {
            self.write(u8::try_from(req.data & 0xFF).unwrap_or(0));
        }
    }
}

impl Device for Psg {
    fn advance(&mut self, to: Time, _out: &mut dyn LineSink) {
        if to.domain == DomainId::Md && to.edge > self.st.reached {
            let span = to.edge - self.st.reached;
            self.advance_master_ticks(span);
        }
    }

    fn next_output_change(&self) -> Time {
        // The PSG drives no bus lines; its audio stem is sampled by
        // the composition, so it never bounds another master.
        Time::md(u64::MAX)
    }
}
