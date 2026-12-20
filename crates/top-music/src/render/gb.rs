// SPDX-License-Identifier: MPL-2.0
//! Direct `top-gb-apu` offline 48 kHz rendering on the canonical `131,072 / 375` grid.
//!
//! Uses pure integer arithmetic matching ADR-0025 §2.1 and `top-gb-apu` §11:
//! - Sample `i` integrates piecewise-constant integer stems over `[B(i), B(i+1))`
//!   where `B(n) = floor(n * 131_072 / 375)` on the `16,777,216 Hz` grid.
//! - The 512 Hz DIV-APU frame sequencer toggles every `16,384` ticks (`2,048` APU
//!   ticks), delivering alternating rising and falling edges to [`Apu`].
//! - Applies the pinned fixed-point DMG DC-blocking high-pass filter (`POLE =
//!   16_715_755` at `Q24`, `GAIN = 64`, `FRACTION = 1 << 16`) and saturates once
//!   to canonical `[i16; 2]` frames.

use std::ops::Range;

use top_gb_apu::{Apu, BusContext, PsgStems, Variant};
use top_sound_rig::EventLog;

use crate::{GB_APU_TICK, compiler::gb::GbWrite};

/// Exact rational ticks per 48 kHz sample: `16_777_216 / 48_000 = 131_072 / 375`.
const GRID_NUMERATOR: u32 = 131_072;
const GRID_DENOMINATOR: u32 = 375;
/// Half-period of the 512 Hz DIV-APU clock (`2,048` APU ticks = `16,384` scheduler ticks).
const DIV_APU_HALF_TICKS: u64 = 16_384;

const FRACTION: i64 = 1 << 16;
const GAIN: i64 = 64;
const POLE_SCALE: i64 = 1 << 24;
const POLE: i64 = 16_715_755;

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
pub(super) fn closed_sample_count(end_tick: u64) -> u64 {
    if end_tick == 0 {
        return 0;
    }
    let count =
        (u128::from(end_tick) * u128::from(GRID_DENOMINATOR) - 1) / u128::from(GRID_NUMERATOR);
    u64::try_from(count).expect("sample count fits u64")
}

/// Exact closing tick `B(index) = floor(index * 131_072 / 375)`.
pub(super) fn boundary_tick(index: u64) -> Option<u64> {
    let tick = (u128::from(index) * u128::from(GRID_NUMERATOR)) / u128::from(GRID_DENOMINATOR);
    u64::try_from(tick).ok()
}

/// Direct `top_gb_apu::Apu` playback rig for scheduled register writes.
pub(super) struct GbRig<'a> {
    log: &'a EventLog<GbWrite>,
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

impl<'a> GbRig<'a> {
    #[must_use]
    pub(super) fn new(log: &'a EventLog<GbWrite>, variant: Variant) -> Self {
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

    pub(super) const fn solo(&mut self, channel: Option<GbChannel>) {
        self.solo = channel;
    }

    pub(super) fn replay_window(
        &mut self,
        source: Range<u64>,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        assert!(source.start <= source.end, "backwards window");
        let log = self.log;
        let origin = source.start;
        let base = self.at;
        for event in log.window(source.clone()) {
            let at = base + (event.tick - origin);
            self.advance_to(at, true, &mut emit);
            self.apu
                .write_gb_reg(event.write.reg, event.write.value, BusContext::default());
        }
        let end = base
            .checked_add(source.end - source.start)
            .expect("GB rig tick overflow");
        self.advance_to(end, false, &mut emit);
    }

    pub(super) fn render_tail(&mut self, ticks: u64, mut emit: impl FnMut(u64, [i16; 2])) {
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
        let sub = self.at % GB_APU_TICK;
        if sub != 0 {
            let next_boundary = self.at + (GB_APU_TICK - sub);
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
        let whole_apu = (to - self.at) / GB_APU_TICK;
        if whole_apu > 0 {
            let solo = self.solo;
            let areas = &mut self.areas;
            let connected = &mut self.connected;
            self.apu.advance_apu_ticks(whole_apu, |span_apu, stems| {
                accumulate(areas, connected, span_apu * GB_APU_TICK, stems, solo);
            });
            self.at += whole_apu * GB_APU_TICK;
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
        let areas = std::mem::take(&mut self.areas);
        self.index += 1;
        self.boundary = self.at;
        self.remainder = (self.remainder + GRID_NUMERATOR) % GRID_DENOMINATOR;
        if !std::mem::take(&mut self.connected) {
            return [0; 2];
        }
        std::array::from_fn(|side| {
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
