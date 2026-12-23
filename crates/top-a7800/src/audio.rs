// SPDX-License-Identifier: MPL-2.0
//! Canonical mono board projection (ADR-0038 and sound wiring quirks 11–13).

use top_state::Pod;
use top_time::A7800Timebase;

pub const RATE: u32 = A7800Timebase::AUDIO_HZ;

fn grid_tick(index: u64, hz: u64) -> u64 {
    let rate = u64::from(RATE);
    // The fractional term is bounded by the board oscillator times RATE.
    // Splitting the quotient keeps the same floor and saturating endpoint.
    (index / rate)
        .saturating_mul(hz)
        .saturating_add((index % rate) * hz / rate)
}

#[derive(Clone, Copy, Pod)]
pub struct Mixer {
    #[id(1)]
    pub index: u64,
    #[id(2)]
    pub at: u64,
    #[id(3)]
    area: i64,
    #[id(4)]
    pub tia_level: u16,
}

impl Mixer {
    /// An empty first PCM interval that opens at power-on. The TIA starts
    /// with its volume registers clear (`Audio::COLD`), so its level is zero.
    pub const COLD: Self = Self {
        index: 0,
        at: 0,
        area: 0,
        tia_level: 0,
    };

    pub fn next(self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    pub fn integrate(&mut self, at: u64, connector_level: i32) {
        let width = i64::try_from(at - self.at).expect("within one PCM interval");
        self.area += i64::from(i32::from(self.tia_level) + connector_level) * width;
        self.at = at;
    }

    pub fn width(self, hz: u64) -> u64 {
        self.at - grid_tick(self.index.saturating_sub(1), hz)
    }

    pub fn close(&mut self, hz: u64) -> (u64, [i16; 2]) {
        let width = i64::try_from(self.width(hz).max(1)).expect("PCM interval width");
        let sample = i16::try_from((self.area / (2 * width)).clamp(-32_768, 32_767))
            .expect("clamped PCM sample");
        let first = self.index;
        self.index += 1;
        self.area = 0;
        (first, [sample; 2])
    }

    /// `pokeys` and `stereo` count the fitted sources of each kind.
    pub fn valid(
        self,
        hz: u64,
        cut: u64,
        consumed_through: u64,
        tia_level: u16,
        pokeys: u8,
        stereo: u8,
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
        // A stereo source adds both of its 16-bit sides.
        let stereo_peak = i64::from(stereo) * 65_536;
        let positive_peak =
            i64::from(top_tia::audio::FULL_SCALE) + i64::from(pokeys) * 32_768 + stereo_peak;
        (-width * stereo_peak..=width * positive_peak).contains(&self.area)
    }
}
