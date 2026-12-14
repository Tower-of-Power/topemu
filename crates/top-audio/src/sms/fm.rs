// SPDX-License-Identifier: MPL-2.0
//! Accumulate multiplexed YM2413 pins and hold the native sample.

use top_state::pod_struct;
use top_ym2413::{CLOCKS_PER_STEP, STEPS, Ym2413};

use super::{OutputSource, Z};

const SLOT_TICKS: u64 = CLOCKS_PER_STEP as u64 * Z;
// In rhythm mode up to six melody and ten percussion slots can drive
// a signal, each at most 255 codes from the common idle output.
pub const MAX_LEVEL: i16 = 16 * 255;

#[derive(Clone, Copy, Default)]
pub struct Fm {
    chip: Ym2413,
    last_edge: u64,
    partial: i16,
    level: i16,
}

pod_struct!(Fm { 1 => chip: Ym2413, 2 => last_edge: u64, 3 => partial: i16, 4 => level: i16 });

impl Fm {
    #[must_use]
    pub fn power_on(at: u64) -> Self {
        Self {
            chip: Ym2413::default(),
            last_edge: at,
            partial: 0,
            level: 0,
        }
    }

    #[must_use]
    pub fn next_sample(&self) -> u64 {
        self.last_edge
            .saturating_add(u64::from(STEPS - self.chip.step()) * SLOT_TICKS)
    }

    pub(super) const fn level(&self) -> i16 {
        self.level
    }

    pub fn write(&mut self, port: u8, value: u8) {
        if port & 1 == 0 {
            self.chip.write_address(value);
        } else {
            self.chip.write_data(value);
        }
    }

    pub(super) fn advance_through(&mut self, to: u64, solo: Option<OutputSource>) {
        while to.saturating_sub(self.last_edge) >= SLOT_TICKS {
            self.last_edge += SLOT_TICKS;
            let include = solo.is_none_or(|source| self.chip.output_source() == Some(source));
            let [mo, ro] = self.chip.clock();
            // The inactive pin carries the shared sign pedestal. The
            // active pin's excursion from it is the signed signal. One
            // code contributes one milli-level to the digital board mix (U-0449, provisional).
            if include {
                self.partial += if mo.abs() >= ro.abs() {
                    mo - ro
                } else {
                    ro - mo
                };
            }
            if self.chip.step() == 0 {
                self.level = core::mem::take(&mut self.partial);
            }
        }
    }

    #[must_use]
    pub fn valid(&self, at: u64, reset_at: u64) -> bool {
        let steps = at.saturating_sub(reset_at) / SLOT_TICKS;
        self.chip.valid()
            && self.last_edge == reset_at + steps * SLOT_TICKS
            && u64::from(self.chip.step()) == steps % u64::from(STEPS)
            && (-MAX_LEVEL..=MAX_LEVEL).contains(&self.level)
            && self.partial.unsigned_abs() <= u16::from(self.chip.step()) * 255
    }
}
