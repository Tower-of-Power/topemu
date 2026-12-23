// SPDX-License-Identifier: MPL-2.0
//! Canonical mono board projection (ADR-0038 and sound wiring quirks 11–13).

use super::Machine;
use top_bus::av::{FrameSink, PcmBatch};
use top_state::Pod;
use top_time::A7800Timebase;

pub(super) const RATE: u32 = A7800Timebase::AUDIO_HZ;

fn grid_tick(index: u64, hz: u64) -> u64 {
    let rate = u64::from(RATE);
    // The fractional term is bounded by the board oscillator times RATE.
    // Splitting the quotient keeps the same floor and saturating endpoint.
    (index / rate)
        .saturating_mul(hz)
        .saturating_add((index % rate) * hz / rate)
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Mixer {
    #[id(1)]
    pub(super) index: u64,
    #[id(2)]
    pub(super) at: u64,
    #[id(3)]
    area: i64,
    #[id(4)]
    pub(super) tia_level: u16,
}

impl Mixer {
    pub(super) fn next(self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    fn integrate(&mut self, at: u64, connector_level: i32) {
        let width = i64::try_from(at - self.at).expect("within one PCM interval");
        self.area += i64::from(i32::from(self.tia_level) + connector_level) * width;
        self.at = at;
    }

    pub(super) fn width(self, hz: u64) -> u64 {
        self.at - grid_tick(self.index.saturating_sub(1), hz)
    }

    pub(super) fn close(&mut self, hz: u64) -> (u64, [i16; 2]) {
        let width = i64::try_from(self.width(hz).max(1)).expect("PCM interval width");
        let sample = i16::try_from((self.area / (2 * width)).clamp(-32_768, 32_767))
            .expect("clamped PCM sample");
        let first = self.index;
        self.index += 1;
        self.area = 0;
        (first, [sample; 2])
    }

    pub(super) fn valid(
        self,
        hz: u64,
        cut: u64,
        consumed_through: u64,
        tia_level: u16,
        pokeys: u8,
        xm: bool,
    ) -> bool {
        // Bound index before using it as a successor.
        let expected = (u128::from(consumed_through) * u128::from(RATE)).div_ceil(u128::from(hz));
        if u128::from(self.index) != expected || self.at != cut || self.tia_level != tia_level {
            return false;
        }
        let start = grid_tick(self.index.saturating_sub(1), hz);
        if start > cut || cut > self.next(hz) {
            return false;
        }
        let width = i64::try_from(cut - start).unwrap_or_default();
        let ym_peak = i64::from(xm) * 65_536;
        let positive_peak = i64::from(top_tia::audio::FULL_SCALE)
            + i64::from(pokeys + u8::from(xm)) * 32_768
            + ym_peak;
        (-width * ym_peak..=width * positive_peak).contains(&self.area)
    }
}

impl Machine {
    pub(super) fn audio_edge(
        &mut self,
        at: u64,
        pcm_edge: u64,
        hz: u64,
        xm_edge: &mut u64,
        listening: Option<u32>,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        self.integrate_audio(at, listening, output);
        if at == pcm_edge {
            if listening.is_some()
                && let Some(sink) = output.as_deref_mut()
            {
                sink.a7800_listening_sample(self.mixer.width(hz));
            }
            let (first, sample) = self.mixer.close(hz);
            if let Some(sink) = output.as_deref_mut() {
                sink.pcm(PcmBatch {
                    first,
                    rate: RATE,
                    frames: &[sample],
                });
            }
        }
        if at == *xm_edge
            && let Some(xm) = self.bus.xm.as_mut()
        {
            xm.clock(listening.map(|mask| (mask >> 14).to_le_bytes()[0]), output);
            *xm_edge = xm.next_edge(hz);
        }
    }

    pub(super) fn integrate_audio(
        &mut self,
        at: u64,
        listening: Option<u32>,
        output: &mut Option<&mut dyn FrameSink>,
    ) {
        if let Some(mask) = listening
            && at > self.mixer.at
            && let Some(sink) = output.as_deref_mut()
        {
            let [tia0, tia1] = self.bus.tia.audio.stems();
            let tia = tia0 * u8::from(mask & 1 != 0) + tia1 * u8::from(mask & 2 != 0);
            let connector = if self.bus.control.fallback() {
                0
            } else {
                let pokey = (mask >> 2).to_le_bytes();
                let xm_pokey = (mask >> 10).to_le_bytes();
                let ym = (mask >> 14).to_le_bytes()[0];
                self.bus
                    .sound
                    .listening_level(u16::from_le_bytes([pokey[0], 0]))
                    + self.bus.xm.as_ref().map_or(0, |xm| {
                        xm.listening_level(
                            u16::from(xm_pokey[0] & 15),
                            ym,
                            sink.a7800_listening_ym(),
                        )
                    })
            };
            sink.a7800_listening_interval(
                at - self.mixer.at,
                i32::from(top_tia::audio::mono_level(tia)) + connector,
            );
        }
        // The held POKEY levels are derived from the native chip states.
        let connector = if self.bus.control.fallback() {
            0
        } else {
            self.bus.sound.level() + self.bus.xm.as_ref().map_or(0, |xm| xm.level())
        };
        self.mixer.integrate(at, connector);
    }
}

impl super::System<super::A7800> {
    /// Inspect the held TIA contribution before board mixing.
    #[must_use]
    pub const fn a7800_tia_audio_level(&self) -> u16 {
        self.machine.sys.mixer.tia_level
    }
}
