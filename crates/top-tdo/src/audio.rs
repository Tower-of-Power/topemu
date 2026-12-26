// SPDX-License-Identifier: MPL-2.0
//! 3DO exact integer `44,100 Hz -> 48,000 Hz` (`147/160`) audio resampler (`TAUD` v1).
//!
//! 1. Stock DAC samples arrive on the `16.9344 MHz / 384 = 44,100 Hz` `AUDWS`
//!    grid (`cdda_pair`) and canonical stereo PCM is emitted on the power-on
//!    anchored `48,000 Hz` grid (`output_pair`, `output_pair / cdda_pair = 147 / 160`).
//! 2. Derived `AUDOUT` dividers (`4 * (BITCLKR + 1) * (WRDREL + 1)` `XACLK` ticks)
//!    adjust the `AUDWS` sample interval while preserving the canonical 48 kHz
//!    output index grid.
//! 3. When digital output (`AUDOUT` bit 31) is disabled, digital silence `[0, 0]`
//!    feeds the resampler on the stock 44,100 Hz cadence.
//! 4. Each 48 kHz stereo output pair evaluates an 8-tap Q15 Blackman-windowed
//!    sinc polyphase filter (`160` phases, exact row sum `32_768`) with one
//!    round-to-nearest-even and final `i16` saturation.
//! 5. At a simultaneous output and DAC edge, ADR-0026 step 1 emits the
//!    output before step 3 shifts the history. The exact endpoint is phase
//!    zero one tap later. Its coefficient for the incoming sample is zero,
//!    so the previous seven samples suffice (exact, from the filter table).
//!
//! References: `crates/top-dspp/src/lib.rs` §4 note 16, `crates/top-clio/src/lib.rs`
//! §5 note 16, `docs/adr/0026-3do-family.md` (Audio).

use alloc::vec::Vec;

use top_bus::av::{AudioSink, PcmBatch, SourceId};
use top_state::{Pod, StateError};
use top_time::TdoTimebase;

use super::audio_coeffs::{COEFFS, FIR_PHASES, FIR_TAPS};

/// Audio resampler savestate chunk tag (`TAUD`, path `[7, 0, 0, 0]`).
pub const AUDIO_CHUNK: [u8; 4] = *b"TAUD";
/// Audio resampler savestate chunk version.
pub const AUDIO_VERSION: u16 = 1;
/// Canonical A/V source identifier for 3DO CLIO / DSPP audio.
pub const TDO_AUDIO_SOURCE_ID: SourceId = SourceId::TdoClio;
/// Canonical output sample rate (48,000 Hz).
pub const AUDIO_RATE: u32 = top_audio::RATE;
/// Exact stock `44,100 / 48,000` numerator.
pub const RESAMPLER_NUM: u16 = 147;
/// Exact stock `44,100 / 48,000` denominator (number of polyphase banks).
pub const RESAMPLER_DEN: u16 = 160;

const Q15_HALF: i64 = 1 << 14;
const Q15_MASK: i64 = (1 << 15) - 1;
const MIN_XACLK_DIVIDER: u64 = 4;
const MAX_XACLK_DIVIDER: u64 = 4 * 16 * 256;

#[allow(clippy::cast_lossless, reason = "const integer widening")]
const _: () = assert!(FIR_PHASES == RESAMPLER_DEN as usize);
const _: () = assert!(COEFFS[0][FIR_TAPS - 1] == 0);

/// Canonical 3DO audio resampler and fixed-25 MHz DSPP clock continuation
/// (`TAUD` v1, path `[7, 0, 0, 0]`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TdoAudioState {
    /// Next canonical 48 kHz output index to emit (due at `output_index * output_pair`).
    #[id(1)]
    pub output_index: u64,
    /// Exact integer `147/160` stock phase accumulator (`0..160`).
    #[id(2)]
    pub phase_num: u16,
    /// Reference tick of the most recent DAC / `AUDWS` sample shift into `taps`.
    #[id(3)]
    pub last_dac_tick: u64,
    /// Reference tick of the next scheduled `AUDWS` sample shift.
    #[id(4)]
    pub next_dac_tick: u64,
    /// Most recent effective DAC stereo pair fed into the resampler (`[0, 0]` when disabled).
    #[id(5)]
    pub held: [i16; 2],
    /// Eight-tap stereo FIR history (`taps[0]` oldest .. `taps[7]` newest).
    #[id(6)]
    pub taps: [[i16; 2]; FIR_TAPS],
    /// Next fixed-25 MHz DSPP `X25M` issue tick frontier.
    #[id(7)]
    pub dspp_next_tick: u64,
}

impl TdoAudioState {
    /// Cold power-on resampler state anchored at tick zero on `timebase`.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    #[must_use]
    pub const fn power_on(timebase: TdoTimebase) -> Self {
        Self {
            output_index: 0,
            phase_num: 0,
            last_dac_tick: 0,
            next_dac_tick: timebase.cdda_pair() as u64,
            held: [0; 2],
            taps: [[0; 2]; FIR_TAPS],
            dspp_next_tick: timebase.dspp() as u64,
        }
    }

    /// Reference tick at which `output_index` is due on the canonical 48 kHz grid.
    #[must_use]
    pub const fn next_output_tick(&self, output_pair: u64) -> u64 {
        self.output_index.saturating_mul(output_pair)
    }

    /// Shifts a new timestamped DAC stereo pair into the FIR history and schedules
    /// the following `AUDWS` edge at `at + dac_period`.
    pub fn push_dac_sample(&mut self, at: u64, dac_period: u64, sample: [i16; 2]) {
        self.taps.copy_within(1.., 0);
        self.taps[FIR_TAPS - 1] = sample;
        self.held = sample;
        self.last_dac_tick = at;
        self.next_dac_tick = at.saturating_add(dac_period).min(u64::MAX - 1);
    }

    /// Recomputes `next_dac_tick` after an `AUDOUT` register update while keeping
    /// the power-on 44,100 Hz grid aligned when the stock divider is active.
    pub fn resync_dac_schedule(&mut self, at: u64, dac_period: u64) {
        let candidate = self
            .last_dac_tick
            .saturating_add(dac_period)
            .min(u64::MAX - 1);
        if candidate > at {
            self.next_dac_tick = candidate;
        } else {
            self.last_dac_tick = at;
            self.next_dac_tick = at.saturating_add(dac_period).min(u64::MAX - 1);
        }
    }

    /// Evaluates the Q15 polyphase FIR filter at `at` and advances the canonical
    /// 48 kHz output index and `147/160` integer phase accumulator.
    #[must_use]
    pub fn emit_sample(&mut self, at: u64) -> [i16; 2] {
        let (history, phase) = if at == self.next_dac_tick {
            // The common edge occurs every 160 outputs at stock rates.
            (&self.taps[1..], 0)
        } else {
            let dac_span = self.next_dac_tick.saturating_sub(self.last_dac_tick).max(1);
            let elapsed = at.saturating_sub(self.last_dac_tick);
            let phase = u128::from(elapsed) * u128::from(RESAMPLER_DEN) / u128::from(dac_span);
            let bank = usize::try_from(phase).unwrap_or(0).min(FIR_PHASES - 1);
            (&self.taps[..], bank)
        };
        let coeffs = &COEFFS[phase];
        let mut left = 0i64;
        let mut right = 0i64;
        for (tap, &coeff) in history.iter().zip(coeffs.iter()) {
            let weight = i64::from(coeff);
            left += i64::from(tap[0]) * weight;
            right += i64::from(tap[1]) * weight;
        }
        self.output_index += 1;
        self.phase_num = (self.phase_num + RESAMPLER_NUM) % RESAMPLER_DEN;
        [round_q15_to_i16(left), round_q15_to_i16(right)]
    }

    /// Validates static resampler invariants independent of cut edge.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if phase or DAC bounds are malformed.
    ///
    /// # Panics
    /// Never panics; `FIR_TAPS - 1` is a compile-time constant within `taps`.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.phase_num >= RESAMPLER_DEN
            || self.phase_num != expected_phase(self.output_index)
            || self.last_dac_tick >= self.next_dac_tick
            || self.next_dac_tick == u64::MAX
            || self.dspp_next_tick == u64::MAX
            || self.held != self.taps[FIR_TAPS - 1]
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Validates resampler and DSPP clock frontiers against `cut` on `timebase`.
    /// `serviced` is the oldest tick the devices may still wait at. It equals
    /// `cut` unless the machine services devices in turns.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any frontier falls outside the live
    /// cut window or violates the legal `XACLK` divider range.
    pub fn validate_cut(
        &self,
        serviced: u64,
        cut: u64,
        timebase: TdoTimebase,
    ) -> Result<(), StateError> {
        self.validate()?;
        let out_period = u64::from(timebase.output_pair());
        let next_out = self
            .output_index
            .checked_mul(out_period)
            .ok_or(StateError::InvalidScalar)?;
        if next_out < serviced || next_out.saturating_sub(cut) >= out_period {
            return Err(StateError::InvalidScalar);
        }
        let xaclk = u64::from(timebase.xaclk());
        let dac_span = self.next_dac_tick - self.last_dac_tick;
        if self.last_dac_tick > cut
            || self.next_dac_tick < serviced
            || dac_span < MIN_XACLK_DIVIDER * xaclk
            || dac_span > MAX_XACLK_DIVIDER * xaclk
        {
            return Err(StateError::InvalidScalar);
        }
        let dspp_period = u64::from(timebase.dspp());
        if self.dspp_next_tick < serviced || self.dspp_next_tick.saturating_sub(cut) > dspp_period {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Non-serialized staging buffer for `System::<Tdo>::tdo_run_until_audio`.
pub struct TdoPcmCapture {
    armed: bool,
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl TdoPcmCapture {
    #[must_use]
    #[expect(
        clippy::new_without_default,
        reason = "The assembly constructs its capture buffer explicitly"
    )]
    pub const fn new() -> Self {
        Self {
            armed: false,
            first: 0,
            frames: Vec::new(),
        }
    }

    pub fn arm(&mut self, first: u64) {
        self.armed = true;
        self.first = first;
        self.frames.clear();
    }

    pub fn sync_index(&mut self, index: u64) {
        if self.armed {
            self.first = index;
            self.frames.clear();
        }
    }

    pub fn record(&mut self, frame: [i16; 2]) {
        if self.armed {
            self.frames.push(frame);
        }
    }

    pub fn finish(&mut self, keep: bool, sink: &mut impl AudioSink) {
        self.armed = false;
        if keep && !self.frames.is_empty() {
            sink.push(PcmBatch {
                first: self.first,
                rate: AUDIO_RATE,
                frames: &self.frames,
            });
        }
        self.frames.clear();
    }
}

fn expected_phase(output_index: u64) -> u16 {
    let rem = (u128::from(output_index) * u128::from(RESAMPLER_NUM)) % u128::from(RESAMPLER_DEN);
    u16::try_from(rem).unwrap_or(0)
}

/// Divides a Q15 fixed-point accumulator by `32_768` using round-to-nearest-even
/// and saturates once to `i16`.
#[must_use]
fn round_q15_to_i16(acc: i64) -> i16 {
    let q = acc >> 15;
    let rem = acc & Q15_MASK;
    let rounded = if rem > Q15_HALF || (rem == Q15_HALF && (q & 1) != 0) {
        q + 1
    } else {
        q
    };
    let clamped = rounded.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
    i16::try_from(clamped).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_time::TdoStandard;

    #[test]
    fn coincident_dac_and_output_edges_land_exactly_on_the_ramp() {
        let tb = TdoTimebase::new(TdoStandard::Ntsc);
        let mut audio = TdoAudioState::power_on(tb);
        let period = u64::from(tb.cdda_pair());
        for i in 0_i16..8 {
            audio.push_dac_sample(audio.next_dac_tick, period, [i * 2048, -i * 1024]);
        }
        // Four samples of group delay from input 8, exactly midway on
        // the ramp. Emitting first must agree with shifting first.
        let edge = audio.next_dac_tick;
        let mut shifted = audio;
        shifted.push_dac_sample(edge, period, [i16::MIN, i16::MAX]);
        assert_eq!(audio.emit_sample(edge), [8192, -4096]);
        assert_eq!(shifted.emit_sample(edge), [8192, -4096]);
    }

    #[test]
    fn resampler_ratio_unity_dc_and_rounding() {
        assert_eq!(TDO_AUDIO_SOURCE_ID, SourceId::TdoClio);
        assert_eq!(AUDIO_RATE, 48_000);
        assert_eq!((RESAMPLER_NUM, RESAMPLER_DEN), (147, 160));

        // Exact round-to-nearest-even and final i16 saturation.
        assert_eq!(round_q15_to_i16(1 << 14), 0);
        assert_eq!(round_q15_to_i16(3 << 14), 2);
        assert_eq!(round_q15_to_i16(-(1 << 14)), 0);
        assert_eq!(round_q15_to_i16(-(3 << 14)), -2);
        assert_eq!(
            round_q15_to_i16(i64::from(i16::MAX) * 32_768 + 65_536),
            i16::MAX
        );
        assert_eq!(
            round_q15_to_i16(i64::from(i16::MIN) * 32_768 - 65_536),
            i16::MIN
        );

        // Exact 147/160 phase wrap and unity DC gain on both NTSC and PAL grids.
        for standard in [TdoStandard::Ntsc, TdoStandard::Pal] {
            let tb = TdoTimebase::new(standard);
            let dac_p = u64::from(tb.cdda_pair());
            let out_p = u64::from(tb.output_pair());
            let mut audio = TdoAudioState::power_on(tb);
            let level = [12_345i16, -23_456i16];
            for i in 0..8u64 {
                audio.push_dac_sample(i * dac_p, dac_p, level);
            }
            let base_tick = 7 * dac_p;
            audio.output_index = 0;
            audio.phase_num = 0;
            for step in 0..160u64 {
                let at = base_tick + step * out_p;
                while audio.next_dac_tick <= at {
                    let next_at = audio.next_dac_tick;
                    audio.push_dac_sample(next_at, dac_p, level);
                }
                assert_eq!(audio.emit_sample(at), level);
            }
            assert_eq!(audio.output_index, 160);
            assert_eq!(audio.phase_num, 0);
        }
    }
}
