// SPDX-License-Identifier: MPL-2.0
//! Effect-time playback for the Game Boy / Game Boy Color 4-channel APU.
//!
//! Wraps [`top_gb_apu::Apu`] on the exact `16,777,216 Hz` (`2^24 Hz`) Game Boy
//! scheduler grid (ADR-0025 §2) with canonical `131,072 / 375` integer-rational
//! 48 kHz projection (ADR-0025 §2.1, `top-gb-apu` §11):
//! - Sample `i` integrates piecewise-constant integer stems over `[B(i), B(i+1))`
//!   where `B(n) = floor(n * 131_072 / 375)`.
//! - The 512 Hz DIV-APU frame sequencer toggles every `16,384` ticks (`2,048` APU
//!   ticks), delivering alternating rising and falling edges to [`Apu`].
//! - Applies the pinned fixed-point DMG DC-blocking high-pass filter and
//!   saturates once to canonical `[i16; 2]` stereo frames.

use alloc::vec::Vec;
use core::{borrow::Borrow, ops::Range};

pub use top_gb_apu::Variant as GbVariant;
use top_gb_apu::{Apu, BusContext, PsgStems};

use crate::EventLog;

/// Game Boy family scheduler ticks per second (`2^24 Hz`, ADR-0025 §2).
pub const TICKS_PER_SECOND: u64 = 16_777_216;
/// Scheduler ticks per 2,097,152 Hz Game Boy APU step.
pub const APU_TICK: u64 = 8;
/// Scheduler ticks in one nominal Game Boy VBlank field (`154 * 456 * 4`).
pub const FIELD_TICKS: u64 = 280_896;

/// Exact rational ticks per 48 kHz sample: `16_777_216 / 48_000 = 131_072 / 375`.
const GRID_NUMERATOR: u32 = 131_072;
const GRID_DENOMINATOR: u32 = 375;
/// Half-period of the 512 Hz DIV-APU clock (`2,048` APU ticks = `16,384` scheduler ticks).
const DIV_APU_HALF_TICKS: u64 = 16_384;

const FRACTION: i64 = 1 << 16;
const GAIN: i64 = 64;
// Pinned Q24 48 kHz DC-blocking HPF pole derived from `top-gb-apu` §9's DMG
// crystal-rate pole `0.999958` at `4,194,304 Hz`:
//   0.999958^(4_194_304 / 48_000) = 0.996336633488...
//   0.996336633488... * 2^24      = 16,715,754.908733... -> rounded to 16_715_755.
const POLE_SCALE: i64 = 1 << 24;
const POLE: i64 = 16_715_755;

/// One Game Boy APU register write (`$FF10–$FF3F`), identified by its low byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbWrite {
    /// Low byte of the `$FFxx` register address (`0x10..=0x3F`).
    pub reg: u8,
    /// Value written to the register.
    pub value: u8,
}

/// One Game Boy APU stem source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbChannel {
    Pulse1,
    Pulse2,
    Wave,
    Noise,
}

impl GbChannel {
    const fn index(self) -> usize {
        match self {
            Self::Pulse1 => 0,
            Self::Pulse2 => 1,
            Self::Wave => 2,
            Self::Noise => 3,
        }
    }
}

/// Number of canonical 48 kHz samples whose closing boundary `B(k)` lies
/// strictly before `end_tick` (ADR-0025 §2.1).
#[must_use]
pub fn closed_sample_count(end_tick: u64) -> u64 {
    if end_tick == 0 {
        return 0;
    }
    let count =
        (u128::from(end_tick) * u128::from(GRID_DENOMINATOR) - 1) / u128::from(GRID_NUMERATOR);
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// Exact closing tick `B(index) = floor(index * 131_072 / 375)`.
#[must_use]
pub fn boundary_tick(index: u64) -> Option<u64> {
    let tick = (u128::from(index) * u128::from(GRID_NUMERATOR)) / u128::from(GRID_DENOMINATOR);
    u64::try_from(tick).ok()
}

/// Power-on Game Boy APU and canonical 48 kHz integer projection.
pub struct GbRig<L> {
    log: L,
    apu: Apu,
    solo: Option<GbChannel>,
    at: u64,
    boundary: u64,
    remainder: u32,
    index: u64,
    next_div_edge: u64,
    div_rising: bool,
    areas: [[i64; 2]; 4],
    connected: bool,
    charge: [i64; 2],
}

impl<L: Borrow<EventLog<GbWrite>>> GbRig<L> {
    /// A rig at power-on for the chosen silicon revision (`Dmg` or `CgbE`).
    #[must_use]
    pub fn new(log: L, variant: GbVariant) -> Self {
        Self {
            log,
            apu: Apu::power_on(variant, [0; 16]),
            solo: None,
            at: 0,
            boundary: 0,
            remainder: 0,
            index: 0,
            next_div_edge: DIV_APU_HALF_TICKS,
            div_rising: true,
            areas: [[0; 2]; 4],
            connected: false,
            charge: [0; 2],
        }
    }

    /// Solo one Game Boy APU channel, or restore the full 4-channel mix with `None`.
    pub const fn solo(&mut self, channel: Option<GbChannel>) {
        self.solo = channel;
    }

    /// Render from the current cut to the exclusive `end` tick.
    ///
    /// # Panics
    /// Panics if `end` precedes the current cut or overflows the tick domain.
    pub fn render_until(&mut self, end: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.replay_window(self.at..end, emit);
    }

    /// Replay a half-open source interval, retaining chip, divider and HPF state.
    ///
    /// # Panics
    /// Panics for a backwards window or a destination tick overflow.
    pub fn replay_window(&mut self, source: Range<u64>, mut emit: impl FnMut(u64, [i16; 2])) {
        assert!(source.start <= source.end, "backwards window");
        let pending: Vec<(u64, GbWrite)> = self
            .log
            .borrow()
            .window(source.clone())
            .iter()
            .map(|event| (event.tick, event.write))
            .collect();
        let origin = source.start;
        let base = self.at;
        for (tick, write) in pending {
            let at = base + (tick - origin);
            self.advance_to(at, true, &mut emit);
            self.apu
                .write_gb_reg(write.reg, write.value, BusContext::default());
        }
        let end = base
            .checked_add(source.end - source.start)
            .expect("GB rig tick overflow");
        self.advance_to(end, false, &mut emit);
    }

    /// Advance without reading more writes.
    ///
    /// # Panics
    /// Panics on tick overflow.
    pub fn render_tail(&mut self, ticks: u64, mut emit: impl FnMut(u64, [i16; 2])) {
        let end = self.at.checked_add(ticks).expect("GB rig tick overflow");
        self.advance_to(end, false, &mut emit);
    }

    fn next_pcm_tick(&self) -> u64 {
        let interval = (self.remainder + GRID_NUMERATOR) / GRID_DENOMINATOR;
        self.boundary.saturating_add(u64::from(interval))
    }

    fn advance_to(&mut self, target: u64, inclusive: bool, emit: &mut impl FnMut(u64, [i16; 2])) {
        loop {
            let pcm_at = self.next_pcm_tick();
            let div_at = self.next_div_edge;
            let event_at = pcm_at.min(div_at);
            if event_at > target || (event_at == target && !inclusive) {
                self.advance_plain(target);
                return;
            }
            self.advance_plain(event_at);
            if pcm_at == event_at {
                let index = self.index;
                let frame = self.close_sample();
                emit(index, frame);
            }
            if div_at == event_at {
                if self.div_rising {
                    self.apu.div_apu_rising_edge();
                } else {
                    self.apu.div_apu_falling_edge();
                }
                self.div_rising = !self.div_rising;
                self.next_div_edge = self.next_div_edge.saturating_add(DIV_APU_HALF_TICKS);
            }
        }
    }

    fn advance_plain(&mut self, to: u64) {
        if to == self.at {
            return;
        }
        let sub = self.at % APU_TICK;
        if sub != 0 {
            let next_boundary = self.at + (APU_TICK - sub);
            let step_to = to.min(next_boundary);
            let stems = self.apu.current_stems([0; 2]);
            accumulate(
                &mut self.areas,
                &mut self.connected,
                step_to - self.at,
                stems,
                self.solo,
            );
            self.at = step_to;
            if self.at == next_boundary {
                self.apu.advance_apu_ticks(1, |_, _| {});
            }
            if self.at == to {
                return;
            }
        }
        let whole_apu = (to - self.at) / APU_TICK;
        if whole_apu > 0 {
            let solo = self.solo;
            let areas = &mut self.areas;
            let connected = &mut self.connected;
            self.apu.advance_apu_ticks(whole_apu, |span_apu, stems| {
                accumulate(areas, connected, span_apu * APU_TICK, stems, solo);
            });
            self.at += whole_apu * APU_TICK;
        }
        if self.at < to {
            let stems = self.apu.current_stems([0; 2]);
            accumulate(
                &mut self.areas,
                &mut self.connected,
                to - self.at,
                stems,
                self.solo,
            );
            self.at = to;
        }
    }

    fn close_sample(&mut self) -> [i16; 2] {
        let elapsed = i64::try_from(self.at - self.boundary).unwrap_or(1);
        let areas = core::mem::take(&mut self.areas);
        self.index += 1;
        self.boundary = self.at;
        self.remainder = (self.remainder + GRID_NUMERATOR) % GRID_DENOMINATOR;
        if !core::mem::take(&mut self.connected) {
            return [0; 2];
        }
        core::array::from_fn(|side| {
            let area: i64 = areas.iter().map(|stem| stem[side]).sum();
            let input = round_div(area * GAIN * FRACTION, elapsed);
            let filtered = input - self.charge[side];
            self.charge[side] = input - round_div(filtered * POLE, POLE_SCALE);
            let pcm = round_div(filtered, FRACTION);
            i16::try_from(pcm).unwrap_or(if pcm < 0 { i16::MIN } else { i16::MAX })
        })
    }
}

fn accumulate(
    areas: &mut [[i64; 2]; 4],
    connected: &mut bool,
    ticks: u64,
    stems: PsgStems,
    solo: Option<GbChannel>,
) {
    let elapsed = i64::try_from(ticks).unwrap_or(0);
    let mask = match solo {
        Some(ch) => 1u8 << ch.index(),
        None => 0x0F,
    };
    *connected |= (stems.dac_enabled & mask) != 0;
    for (channel, (area, frame)) in areas.iter_mut().zip(stems.channels).enumerate() {
        if solo.is_some_and(|only| only.index() != channel) {
            continue;
        }
        for ((side, level), volume) in area.iter_mut().zip(frame).zip(stems.volumes) {
            *side += i64::from(level) * i64::from(volume) * elapsed;
        }
    }
}

const fn round_div(value: i64, divisor: i64) -> i64 {
    (value + divisor / 2).div_euclid(divisor)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::TimedWrite;

    fn pulse_log() -> EventLog<GbWrite> {
        EventLog::new(vec![
            TimedWrite {
                tick: 512,
                seq: 0,
                write: GbWrite {
                    reg: 0x26,
                    value: 0x80,
                },
            },
            TimedWrite {
                tick: 768,
                seq: 1,
                write: GbWrite {
                    reg: 0x24,
                    value: 0x77,
                },
            },
            TimedWrite {
                tick: 1024,
                seq: 2,
                write: GbWrite {
                    reg: 0x25,
                    value: 0x11,
                },
            },
            TimedWrite {
                tick: 1280,
                seq: 3,
                write: GbWrite {
                    reg: 0x11,
                    value: 0x80,
                },
            },
            TimedWrite {
                tick: 1536,
                seq: 4,
                write: GbWrite {
                    reg: 0x12,
                    value: 0xF0,
                },
            },
            TimedWrite {
                tick: 1792,
                seq: 5,
                write: GbWrite {
                    reg: 0x13,
                    value: 0xD6,
                },
            },
            TimedWrite {
                tick: 2048,
                seq: 6,
                write: GbWrite {
                    reg: 0x14,
                    value: 0x86,
                },
            },
        ])
        .unwrap()
    }

    #[test]
    fn rig_renders_audible_pulse_matches_split_cuts_and_respects_solo() {
        let log = pulse_log();
        let end = FIELD_TICKS;

        let mut whole = GbRig::new(&log, GbVariant::Dmg);
        let mut got_whole = Vec::new();
        whole.render_until(end, |idx, frame| got_whole.push((idx, frame)));
        assert_eq!(got_whole.len() as u64, closed_sample_count(end));
        assert!(got_whole.iter().any(|&(_, f)| f[0] != 0 && f[1] != 0));

        // Splitting at arbitrary non-multiple-of-8 ticks matches a straight run bit-for-bit.
        let mut split = GbRig::new(&log, GbVariant::Dmg);
        let mut got_split = Vec::new();
        for cut in [349, 1003, 16_384, 50_005, end] {
            split.render_until(cut, |idx, frame| got_split.push((idx, frame)));
        }
        assert_eq!(got_split, got_whole);

        // Soloing Pulse 2 stays silent when only Pulse 1 is triggered.
        let mut muted = GbRig::new(&log, GbVariant::Dmg);
        muted.solo(Some(GbChannel::Pulse2));
        let mut got_muted = Vec::new();
        muted.render_until(end, |idx, frame| got_muted.push((idx, frame)));
        assert!(got_muted.iter().all(|&(_, f)| f == [0, 0]));
    }
}
