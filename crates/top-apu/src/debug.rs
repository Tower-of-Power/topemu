// SPDX-License-Identifier: MPL-2.0
//! Strictly peek-only digital APU channel and frame-counter inspection views
//! (`S-NES-APU` §§1–6, `ADR-0029` §8).
//!
//! # Overview
//!
//! Projects live [`NesApu`](crate::NesApu) registers, counters, envelopes,
//! sweep state, noise LFSR, DMC reader/buffer/shifter state, and frame-counter
//! timing without mutating any latch, IRQ flag, or timer.
//!
//! # Guarantees
//!
//! 1. All reads borrow `&ApuState` exclusively and never clear `$4015` Frame
//!    IRQ, clock a length/envelope/sweep divider, or alter `ApuState::digest`.
//! 2. No `Pod` layout or savestate identity is affected by these debugger-only
//!    projection structs.
//!
//! # References
//!
//! 1. `crates/top-apu/src/state.rs:50-317`,
//!    `crates/top-apu/src/pulse.rs:1-157`,
//!    `crates/top-apu/src/triangle.rs:1-81`,
//!    `crates/top-apu/src/noise.rs:1-76`,
//!    `crates/top-apu/src/dmc.rs:1-285`,
//!    `crates/top-apu/src/frame.rs:1-316`.

use crate::{
    ApuState, ApuStems, NesApuRevision,
    dmc::{BUFFER_FULL, IMPLICIT_STOP, IRQ as DMC_IRQ, REQUESTED, SILENT, rate_period},
    frame::{
        FLAG_FRAME_IRQ, FLAG_FRAME_IRQ_LINE, FLAG_HAS_PENDING_MODE, FLAG_IRQ_INHIBIT,
        FLAG_MODE_5STEP, FLAG_PENDING_MODE_5STEP,
    },
    noise,
    pulse::Envelope,
};

/// Peek-only view of an APU envelope generator (Pulse 1, Pulse 2, or Noise).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuEnvelopeView {
    /// Raw control register bits (`bit 5 = loop/halt`, `bit 4 = constant`, `bits 3..0 = period/vol`).
    pub control: u8,
    /// Pending envelope restart flag set by a `$4003`/`$4007`/`$400F` write.
    pub start: bool,
    /// Current envelope divider counter (`0..=15`).
    pub divider: u8,
    /// Current decay-level counter (`0..=15`).
    pub decay: u8,
    /// Effective output volume (`0..=15`, constant volume or decay counter).
    pub volume: u8,
}

impl ApuEnvelopeView {
    #[must_use]
    const fn from_envelope(env: Envelope) -> Self {
        Self {
            control: env.control,
            start: env.start,
            divider: env.divider,
            decay: env.decay,
            volume: env.volume(),
        }
    }

    /// Whether envelope loop / length-counter halt (`control & $20`) is set.
    #[must_use]
    pub const fn loop_flag(self) -> bool {
        (self.control & 0x20) != 0
    }

    /// Whether constant-volume mode (`control & $10`) is selected.
    #[must_use]
    pub const fn constant_volume(self) -> bool {
        (self.control & 0x10) != 0
    }

    /// Raw 4-bit volume / divider reload parameter (`control & $0F`).
    #[must_use]
    pub const fn period_or_volume(self) -> u8 {
        self.control & 0x0f
    }
}

/// Peek-only view of one APU pulse channel (Pulse 1 or Pulse 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuPulseView {
    /// Channel enable bit from `$4015`.
    pub enabled: bool,
    /// Active length counter (`0` mutes the channel).
    pub length_counter: u8,
    /// Pending delayed length reload queued by `$4003`/`$4007` (`0` when none).
    pub pending_length: u8,
    /// Raw 2-bit duty index from `$4000`/`$4004` (`0..=3`).
    pub duty_register: u8,
    /// Effective 2-bit duty index after clone duty-swap handling (`0..=3`).
    pub effective_duty: u8,
    /// Envelope generator state.
    pub envelope: ApuEnvelopeView,
    /// 11-bit timer period (`0..=2047`).
    pub period: u16,
    /// Current timer countdown (`0..=2047`).
    pub timer: u16,
    /// Current 8-step duty sequencer position (`0..=7`).
    pub sequencer_pos: u8,
    /// Raw sweep control register (`$4001`/`$4005`).
    pub sweep_reg: u8,
    /// Current sweep divider countdown.
    pub sweep_divider: u8,
    /// Pending sweep reload flag.
    pub sweep_reload: bool,
    /// Computed sweep target period (can exceed `$7FF` or go negative).
    pub sweep_target: i32,
    /// `true` when `period < 8` or `sweep_target > $7FF` mutes the pulse DAC.
    pub sweep_muting: bool,
    /// Current raw digital DAC output (`0..=15`).
    pub output: u8,
}

impl ApuPulseView {
    /// Whether the sweep unit enable bit (`sweep_reg & $80`) is set.
    #[must_use]
    pub const fn sweep_enabled(self) -> bool {
        (self.sweep_reg & 0x80) != 0
    }

    /// 3-bit sweep divider period (`(sweep_reg >> 4) & 7`).
    #[must_use]
    pub const fn sweep_period(self) -> u8 {
        (self.sweep_reg >> 4) & 7
    }

    /// Whether the sweep unit negates (`sweep_reg & $08`).
    #[must_use]
    pub const fn sweep_negate(self) -> bool {
        (self.sweep_reg & 0x08) != 0
    }

    /// 3-bit sweep shift count (`sweep_reg & 7`).
    #[must_use]
    pub const fn sweep_shift(self) -> u8 {
        self.sweep_reg & 7
    }
}

/// Peek-only view of the APU triangle channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuTriangleView {
    /// Channel enable bit from `$4015.2`.
    pub enabled: bool,
    /// Raw `$4008` control byte (`bit 7 = control/length halt`, `bits 6..0 = linear reload`).
    pub control: u8,
    /// Active length counter.
    pub length_counter: u8,
    /// Pending delayed length reload queued by `$400B` (`0` when none).
    pub pending_length: u8,
    /// 7-bit linear counter (`0..=127`).
    pub linear_counter: u8,
    /// Linear counter reload flag set by `$400B`.
    pub linear_reload: bool,
    /// 11-bit timer period (`0..=2047`).
    pub period: u16,
    /// Current timer countdown (`0..=2047`).
    pub timer: u16,
    /// 32-step triangle sequencer position (`0..=31`).
    pub sequencer_pos: u8,
    /// Current raw digital DAC output (`0..=15`).
    pub output: u8,
}

impl ApuTriangleView {
    /// Whether the length-counter halt / linear control flag (`$4008.7`) is set.
    #[must_use]
    pub const fn control_flag(self) -> bool {
        (self.control & 0x80) != 0
    }

    /// 7-bit linear counter reload value (`$4008[6:0]`).
    #[must_use]
    pub const fn linear_reload_value(self) -> u8 {
        self.control & 0x7f
    }
}

/// Peek-only view of the APU noise channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuNoiseView {
    /// Channel enable bit from `$4015.3`.
    pub enabled: bool,
    /// Raw `$400E` control byte (`bit 7 = short/mode`, `bits 3..0 = period index`).
    pub control: u8,
    /// Active length counter.
    pub length_counter: u8,
    /// Pending delayed length reload queued by `$400F` (`0` when none).
    pub pending_length: u8,
    /// Envelope generator state.
    pub envelope: ApuEnvelopeView,
    /// Active silicon period table value in APU cycles for `control & $0F`.
    pub period: u16,
    /// Current timer countdown.
    pub timer: u16,
    /// 15-bit LFSR state (`1..=$7FFF`; bit 0 == 1 mutes output).
    pub lfsr: u16,
    /// Current raw digital DAC output (`0..=15`).
    pub output: u8,
}

impl ApuNoiseView {
    /// Whether short-period mode (`$400E.7`) is selected.
    #[must_use]
    pub const fn short_mode(self) -> bool {
        (self.control & 0x80) != 0
    }

    /// 4-bit noise period table index (`$400E[3:0]`).
    #[must_use]
    pub const fn period_index(self) -> u8 {
        self.control & 0x0f
    }
}

/// Peek-only view of the APU Delta Modulation Channel (DMC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuDmcView {
    /// Raw `$4010` control byte (`bit 7 = IRQ enable`, `bit 6 = loop`, `bits 3..0 = rate`).
    pub control: u8,
    /// Resolved CPU-cycle rate period for the active silicon revision.
    pub rate_period: u16,
    /// Latched `$4012` sample address byte (`$C000 | (latch << 6)`).
    pub address_latch: u8,
    /// Latched `$4013` sample length byte (`(latch << 4) | 1` bytes).
    pub length_latch: u8,
    /// Live 16-bit sample reader address (`$8000..=$FFFF`).
    pub current_address: u16,
    /// Sample bytes remaining to fetch (`0..=4081`).
    pub bytes_remaining: u16,
    /// Current rate timer countdown in CPU cycles.
    pub timer: u16,
    /// Current 7-bit DMC DAC output level (`0..=127`).
    pub output: u8,
    /// 8-bit sample buffer byte fetched by DMA.
    pub sample_buffer: u8,
    /// 8-bit output shift register.
    pub shifter: u8,
    /// Remaining output bits in the current shift cycle (`1..=8`).
    pub bits_remaining: u8,
    /// Internal DMC status flags (`bit 0 = buffer_full`, `bit 1 = silent`,
    /// `bit 2 = irq`, `bit 3 = dma_requested`, `bit 4 = implicit_stop`).
    pub flags: u8,
    /// Pending `$4015.4 = 1` load delay countdown (`0..=4`).
    pub load_delay: u8,
    /// Pending `$4015.4 = 0` disable delay countdown (`0..=3`).
    pub disable_delay: u8,
}

impl ApuDmcView {
    /// Whether DMC IRQ generation (`$4010.7`) is enabled.
    #[must_use]
    pub const fn irq_enabled(self) -> bool {
        (self.control & 0x80) != 0
    }

    /// Whether sample looping (`$4010.6`) is enabled.
    #[must_use]
    pub const fn loop_enabled(self) -> bool {
        (self.control & 0x40) != 0
    }

    /// 4-bit DMC rate table index (`$4010[3:0]`).
    #[must_use]
    pub const fn rate_index(self) -> u8 {
        self.control & 0x0f
    }

    /// Configured sample start address (`$C000 | (address_latch << 6)`).
    #[must_use]
    pub const fn sample_start_address(self) -> u16 {
        0xc000 | (u16::from_le_bytes([self.address_latch, 0]) << 6)
    }

    /// Configured sample length in bytes (`(length_latch << 4) | 1`).
    #[must_use]
    pub const fn sample_byte_length(self) -> u16 {
        (u16::from_le_bytes([self.length_latch, 0]) << 4) | 1
    }

    /// Whether the 1-byte sample buffer currently holds an unconsumed byte.
    #[must_use]
    pub const fn buffer_full(self) -> bool {
        (self.flags & BUFFER_FULL) != 0
    }

    /// Whether the output unit is currently silent.
    #[must_use]
    pub const fn silent(self) -> bool {
        (self.flags & SILENT) != 0
    }

    /// Whether the DMC interrupt flag (`$4015.7`) is currently asserted.
    #[must_use]
    pub const fn irq_pending(self) -> bool {
        (self.flags & DMC_IRQ) != 0
    }

    /// Whether a DMC DMA fetch is currently requested from the arbiter.
    #[must_use]
    pub const fn dma_requested(self) -> bool {
        (self.flags & REQUESTED) != 0
    }

    /// Whether the one-byte implicit-stop window flag is set.
    #[must_use]
    pub const fn implicit_stop(self) -> bool {
        (self.flags & IMPLICIT_STOP) != 0
    }
}

/// Peek-only view of the APU frame counter and shared length counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuFrameCounterView {
    /// Current CPU-cycle counter within the active 4-step or 5-step sequence.
    pub cycle_counter: u16,
    /// Raw internal frame-counter flags (`FrameState::flags`).
    pub flags: u8,
    /// Remaining CPU cycles until a pending `$4017` write resets the counter (`0..=4`).
    pub write_delay: u8,
    /// Remaining 2-cycle step-lockout window (`0..=2`).
    pub clock_lockout: u8,
    /// Remaining CPU cycles until a `$4015` read clears the frame IRQ status bit (`0..=2`).
    pub clear_irq_delay: u8,
    /// Raw `$4015` channel enable bits (`0..=$1F`).
    pub channel_enable: u8,
    /// Latched length-counter halt bits (`0..=$0F`, P1/P2/Tri/Noise).
    pub length_halt: u8,
    /// Active length counters `[pulse1, pulse2, triangle, noise]`.
    pub length_counters: [u8; 4],
    /// Pending delayed length reloads `[pulse1, pulse2, triangle, noise]`.
    pub pending_length: [u8; 4],
}

impl ApuFrameCounterView {
    /// `true` for 5-step mode (`$4017.7 = 1`), `false` for 4-step mode.
    #[must_use]
    pub const fn mode_5step(self) -> bool {
        (self.flags & FLAG_MODE_5STEP) != 0
    }

    /// Whether frame IRQ generation is inhibited (`$4017.6 = 1`).
    #[must_use]
    pub const fn irq_inhibit(self) -> bool {
        (self.flags & FLAG_IRQ_INHIBIT) != 0
    }

    /// Whether the `$4015.6` frame-interrupt status flag is set.
    #[must_use]
    pub const fn frame_irq_flag(self) -> bool {
        (self.flags & FLAG_FRAME_IRQ) != 0
    }

    /// Whether the frame counter is actively pulling `/IRQ` low.
    #[must_use]
    pub const fn frame_irq_line(self) -> bool {
        (self.flags & FLAG_FRAME_IRQ_LINE) != 0
    }

    /// Pending `$4017.7` mode selection awaiting `write_delay`, if any.
    #[must_use]
    pub const fn pending_mode_5step(self) -> Option<bool> {
        if (self.flags & FLAG_HAS_PENDING_MODE) != 0 {
            Some((self.flags & FLAG_PENDING_MODE_5STEP) != 0)
        } else {
            None
        }
    }
}

/// Complete peek-only snapshot of the digital 2A03/2A07 APU state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuDebugSnapshot {
    /// Active APU silicon revision.
    pub revision: NesApuRevision,
    /// Current raw digital DAC outputs across all five channels.
    pub stems: ApuStems,
    /// Frame sequencer and shared length-counter state.
    pub frame: ApuFrameCounterView,
    /// Pulse 1 (`$4000–$4003`) channel state.
    pub pulse1: ApuPulseView,
    /// Pulse 2 (`$4004–$4007`) channel state.
    pub pulse2: ApuPulseView,
    /// Triangle (`$4008–$400B`) channel state.
    pub triangle: ApuTriangleView,
    /// Noise (`$400C–$400F`) channel state.
    pub noise: ApuNoiseView,
    /// DMC (`$4010–$4013`) channel state.
    pub dmc: ApuDmcView,
}

impl ApuDebugSnapshot {
    /// Wired-OR of APU frame-counter and DMC `/IRQ` sources.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        self.frame.frame_irq_line() || self.dmc.irq_pending()
    }
}

pub(crate) fn snapshot(revision: NesApuRevision, state: &ApuState) -> ApuDebugSnapshot {
    let swapped = revision == NesApuRevision::DendySwappedDuty;
    let [len_p1, len_p2, len_tri, len_noise] = state.frame.length_counter;
    let p1 = pulse_view(
        state.pulse[0],
        (state.frame.channel_enable & 0x01) != 0,
        len_p1,
        state.pending_length[0],
        true,
        swapped,
    );
    let p2 = pulse_view(
        state.pulse[1],
        (state.frame.channel_enable & 0x02) != 0,
        len_p2,
        state.pending_length[1],
        false,
        swapped,
    );
    let tri = ApuTriangleView {
        enabled: (state.frame.channel_enable & 0x04) != 0,
        control: state.triangle.control,
        length_counter: len_tri,
        pending_length: state.pending_length[2],
        linear_counter: state.triangle.linear,
        linear_reload: state.triangle.reload,
        period: state.triangle.period,
        timer: state.triangle.timer,
        sequencer_pos: state.triangle.position,
        output: state.triangle.level,
    };
    let noise_view = ApuNoiseView {
        enabled: (state.frame.channel_enable & 0x08) != 0,
        control: state.noise.control,
        length_counter: len_noise,
        pending_length: state.pending_length[3],
        envelope: ApuEnvelopeView::from_envelope(state.noise.envelope),
        period: noise::period(revision, state.noise.control & 0x0f),
        timer: state.noise.timer,
        lfsr: state.noise.lfsr,
        output: state.noise.output(len_noise),
    };
    let dmc_view = ApuDmcView {
        control: state.dmc.control,
        rate_period: rate_period(revision, state.dmc.control),
        address_latch: state.dmc.address_latch,
        length_latch: state.dmc.length_latch,
        current_address: state.dmc.address,
        bytes_remaining: state.dmc.remaining,
        timer: state.dmc.timer,
        output: state.dmc.level,
        sample_buffer: state.dmc.buffer,
        shifter: state.dmc.shifter,
        bits_remaining: state.dmc.bits,
        flags: state.dmc.flags,
        load_delay: state.dmc.load_delay,
        disable_delay: state.dmc.disable_delay,
    };
    let stems = ApuStems {
        pulse1: p1.output,
        pulse2: p2.output,
        triangle: tri.output,
        noise: noise_view.output,
        dmc: dmc_view.output,
    };
    let frame = ApuFrameCounterView {
        cycle_counter: state.frame.cycle_counter,
        flags: state.frame.flags,
        write_delay: state.frame.write_delay,
        clock_lockout: state.frame.clock_lockout,
        clear_irq_delay: state.frame.clear_irq_delay,
        channel_enable: state.frame.channel_enable,
        length_halt: state.frame.length_halt,
        length_counters: state.frame.length_counter,
        pending_length: state.pending_length,
    };
    ApuDebugSnapshot {
        revision,
        stems,
        frame,
        pulse1: p1,
        pulse2: p2,
        triangle: tri,
        noise: noise_view,
        dmc: dmc_view,
    }
}

fn pulse_view(
    pulse: crate::pulse::Pulse,
    enabled: bool,
    length_counter: u8,
    pending_length: u8,
    first: bool,
    swapped: bool,
) -> ApuPulseView {
    let duty_register = pulse.envelope.control >> 6;
    let effective_duty = if swapped {
        ((duty_register & 1) << 1) | (duty_register >> 1)
    } else {
        duty_register
    };
    let sweep_target = pulse.target(first);
    let sweep_muting = pulse.period < 8 || sweep_target > 0x7ff;
    ApuPulseView {
        enabled,
        length_counter,
        pending_length,
        duty_register,
        effective_duty,
        envelope: ApuEnvelopeView::from_envelope(pulse.envelope),
        period: pulse.period,
        timer: pulse.timer,
        sequencer_pos: pulse.position,
        sweep_reg: pulse.sweep,
        sweep_divider: pulse.sweep_divider,
        sweep_reload: pulse.sweep_reload,
        sweep_target,
        sweep_muting,
        output: pulse.output(length_counter, first, swapped),
    }
}
