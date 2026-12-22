// SPDX-License-Identifier: MPL-2.0
//! Canonical mono board projection (ADR-0038 and sound wiring quirks 11–13).

use super::Machine;
use top_state::Pod;
use top_time::A7800Timebase;

pub(super) const RATE: u32 = A7800Timebase::AUDIO_HZ;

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
        top_audio::grid_tick(self.index, hz)
    }

    fn integrate(&mut self, at: u64, connector_level: i32) {
        let width = i64::try_from(at - self.at).expect("within one PCM interval");
        self.area += i64::from(i32::from(self.tia_level) + connector_level) * width;
        self.at = at;
    }

    pub(super) fn width(self, hz: u64) -> u64 {
        self.at - top_audio::grid_tick(self.index.saturating_sub(1), hz)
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
        pokeys: u64,
    ) -> bool {
        // Bound index before using it as a successor.
        let expected = (u128::from(consumed_through) * u128::from(RATE)).div_ceil(u128::from(hz));
        if u128::from(self.index) != expected || self.at != cut || self.tia_level != tia_level {
            return false;
        }
        let start = top_audio::grid_tick(self.index.saturating_sub(1), hz);
        start <= cut
            && cut <= self.next(hz)
            && self.area >= 0
            && self.area.unsigned_abs()
                <= (cut - start) * (u64::from(top_tia::audio::FULL_SCALE) + pokeys * 32_768)
    }
}

impl Machine {
    pub(super) fn integrate_audio(
        &mut self,
        at: u64,
        listening: Option<u16>,
        output: &mut Option<&mut dyn top_bus::av::FrameSink>,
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
                self.bus.sound.listening_level(mask >> 2)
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
            self.bus.sound.level()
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
