// SPDX-License-Identifier: MPL-2.0
//! Slot-clocked Mega Drive OPN2/OPN2C. See docs/specs/md/ym2612.md.
#![no_std]
#![forbid(unsafe_code)]

mod envelope;
mod registers;
mod state;
mod synthesis;
mod tables;

pub use state::{EnvelopeStage, Opn2State};
use top_state::{MemBlock, StateError, Stateful};
use top_time::MCLK_TICKS;

/// Length of one OPN2 slot in MD-domain reference ticks (ADR-0002).
pub const SLOT_TICKS: u32 = 42 * MCLK_TICKS;

/// Silicon identity. Both parts share the same slot engine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Variant {
    Ym2612,
    Ym3438,
}

/// Selects the measured discrete or die-derived CSM trigger (spec D6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CsmTrigger {
    Overflow,
    LoadAndOverflow,
}

/// Immutable chip identity and model options. Include all fields in the
/// board's machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub variant: Variant,
    pub csm_trigger: CsmTrigger,
    pub all_status_ports: bool,
}

impl Config {
    pub const YM2612: Self = Self {
        variant: Variant::Ym2612,
        csm_trigger: CsmTrigger::Overflow,
        all_status_ports: false,
    };

    pub const YM3438: Self = Self {
        variant: Variant::Ym3438,
        csm_trigger: CsmTrigger::LoadAndOverflow,
        all_status_ports: true,
    };
}

// Operator pipeline positions relative to this slot.
#[derive(Clone, Copy)]
struct SlotOffsets {
    accumulate: u8,
    operator: u8,
    envelope: u8,
    attenuation: u8,
    pitch: u8,
}

impl SlotOffsets {
    const fn new(slot: u8) -> Self {
        Self {
            accumulate: (slot + 18) % 24,
            operator: (slot + 19) % 24,
            envelope: (slot + 22) % 24,
            attenuation: (slot + 23) % 24,
            pitch: (slot + 1) % 24,
        }
    }
}

// Keep the runtime selection at the pipeline boundary. Each stage then receives
// constant slot coordinates, while the reference uses the saved slot directly.
const SLOT_PIPELINES: [fn(&mut Opn2) -> [i16; 2]; 24] = {
    macro_rules! pipelines {
        ($($slot:literal),*) => {
            [$(Opn2::slot_pipeline::<$slot, true>),*]
        };
    }
    pipelines!(
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23
    )
};

pub struct Opn2 {
    #[cfg(any(test, feature = "path-coverage"))]
    hits: [u64; 37],
    config: Config,
    state: Opn2State,
    // Only the pending write can change its destination or the shared pitch
    // latches. Repeating a deposit is therefore idempotent until new data or
    // an address selection arrives. The hardware pending latch stays saved.
    write_retired: bool,
    // Pure function memo, indexed by operator. A stale entry is safe even
    // across a reset or restore because the key contains every input.
    increments: [(u32, u32); 24],
}

impl Opn2 {
    /// Per-instance test counts in this order: idle host, active host, phase miss, phase hit,
    /// full/silent operator output, full/released envelope, skipped/clocked timer stage,
    /// waiting/retired rotating write, idle with a retired write, slots 0 through 23.
    #[cfg(any(test, feature = "path-coverage"))]
    #[must_use]
    pub fn path_counts(&self) -> [u64; 37] {
        self.hits
    }

    #[must_use]
    pub const fn new(config: Config) -> Self {
        Self {
            #[cfg(any(test, feature = "path-coverage"))]
            hits: [0; 37],
            config,
            state: Opn2State::RESET,
            write_retired: false,
            increments: [(u32::MAX, 0); 24],
        }
    }

    /// Reset internal latches while keeping chip identity and external TEST.
    pub fn reset(&mut self) {
        let test_input = self.state.test_input;
        self.state = Opn2State::RESET;
        self.write_retired = false;
        self.state.test_input = test_input;
    }

    /// Read-only inspection at a scheduler cut.
    #[must_use]
    pub const fn state(&self) -> &Opn2State {
        &self.state
    }

    pub fn set_test_input(&mut self, high: bool) {
        self.state.test_input = high;
    }

    /// TEST output at the current slot boundary, after the previous slot.
    #[must_use]
    pub const fn test_output(&self) -> bool {
        self.state.test2c & 0x80 != 0 && self.state.slot == 23
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.state.timer_a.flag || self.state.timer_b.flag
    }

    /// Advance by MD-domain reference ticks. Each completed slot emits one
    /// stereo pin sample. The board mixer converts this stream to the ADR-0005
    /// 48 kHz grid. Call this up to each bus boundary before accessing a port.
    pub fn advance(&mut self, ticks: u64, mut output: impl FnMut([i16; 2])) {
        self.advance_channels(ticks, |_, pins| output(pins));
    }

    /// Attribute each stereo pin sample to FM 0–5 or DAC 6 before the
    /// slot retires its register write. DAC test drives all six cells.
    pub fn advance_channels(&mut self, mut ticks: u64, mut output: impl FnMut(usize, [i16; 2])) {
        let mut remaining = u64::from(SLOT_TICKS) - u64::from(self.state.remainder);
        while ticks >= remaining {
            ticks -= remaining;
            let channel = synthesis::OUTPUT_CHANNELS[usize::from(self.state.slot / 4)];
            let source =
                if self.state.test2c & 0x20 != 0 || (channel == 5 && self.state.dac_enabled) {
                    6
                } else {
                    channel
                };
            output(source, self.clock_slot());
            remaining = u64::from(SLOT_TICKS);
        }
        self.state.remainder = (u64::from(SLOT_TICKS) - remaining + ticks).to_le_bytes()[0];
    }

    fn clock_slot(&mut self) -> [i16; 2] {
        SLOT_PIPELINES[usize::from(self.state.slot)](self)
    }

    #[allow(clippy::needless_bitwise_bool)] // Combine latch bits before branching.
    fn slot_pipeline<const SLOT: u8, const FAST: bool>(&mut self) -> [i16; 2] {
        let slot = if FAST { SLOT } else { self.state.slot };
        let c = usize::from(slot);
        let offsets = SlotOffsets::new(slot);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[13 + c] += 1;
        }
        self.advance_envelope_clock(c);
        if c == 0 {
            let q = self.state.q;
            self.state.pm = q >> 2;
            self.state.am = (if q < 64 { 63 - q } else { q - 64 }) * 2;
        }

        let h = &self.state.host;
        let active = !FAST
            || ((h.pending & !self.write_retired)
                | h.address_strobe
                | h.data_strobe
                | h.address_high
                | h.data_high
                | h.busy
                | h.busy_latch);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[usize::from(active)] += 1;
            self.hits[12] += u64::from(!active && h.pending);
        }
        if active {
            self.sample_host();
        }
        // Outside the divider tick and load sample, a timer can change only
        // on a fast-test increment, flag clear, or carry/reload in flight.
        let s = &self.state;
        let clock_timers = !FAST
            || matches!(c, 1 | 2)
            || ((s.test21 & 4 != 0)
                | (s.timer_control & 0x30 != 0)
                | s.timer_a.carry
                | s.timer_a.reload
                | s.timer_b.carry
                | s.timer_b.reload);
        #[cfg(any(test, feature = "path-coverage"))]
        if FAST {
            self.hits[8 + usize::from(clock_timers)] += 1;
        }
        if clock_timers {
            self.advance_timers(c);
        }
        self.sample_key(c);

        let pins = self.output_pins(c);
        self.accumulate(usize::from(offsets.accumulate));
        self.route_modulation(c);
        self.operator_output::<FAST>(usize::from(offsets.operator));
        self.advance_phase::<FAST>(c);

        self.update_envelope::<FAST>(usize::from(offsets.envelope));
        self.envelope_output(usize::from(offsets.attenuation));
        self.update_ssg(c);
        self.prepare_envelope(c);

        self.latch_pitch(usize::from(offsets.pitch));
        self.advance_lfo(c);
        if active {
            self.commit_write::<FAST>(c);
        }
        self.state.slot = (slot + 1) % 24;
        self.state.host.retention = self.state.host.retention.saturating_sub(1);
        pins
    }
}

impl Stateful for Opn2 {
    type Config = Config;
    type Scalars = Opn2State;
    const CHUNK: [u8; 4] = *b"OPN2";
    const VERSION: u16 = 2;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Opn2State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Opn2State) {
        self.state = *src;
        // A saved pending write might still be on its way to the register.
        self.write_retired = false;
    }

    fn validate(s: &Opn2State, _: &Config) -> Result<(), StateError> {
        if s.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests;
