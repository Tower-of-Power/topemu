// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD board mix revision 1 (ADR-0016).
use top_state::pod_struct;
use top_time::NgcdTimebase as Grid;

const PERIOD: i64 = i64::from_le_bytes(Grid::OUTPUT_PAIR.to_le_bytes());
const SSG_MAX: u16 = 2 * 16_382;

#[derive(Clone, Copy)]
pub struct NgcdMixer {
    at: u64,
    index: u64,
    dac: [i16; 2],
    cdda: [i16; 2],
    ssg: u16,
    dac_area: [i64; 2],
    cdda_area: [i64; 2],
    ssg_area: i64,
    ssg_dc: i64,
}

pod_struct!(NgcdMixer {
    1 => at: u64, 2 => index: u64, 3 => dac: [i16; 2], 4 => cdda: [i16; 2],
    5 => ssg: u16 => 0..32765, 6 => dac_area: [i64; 2], 7 => cdda_area: [i64; 2],
    8 => ssg_area: i64, 9 => ssg_dc: i64,
});

impl NgcdMixer {
    pub const PATH: [u8; 4] = *b"NGMX";
    pub const CHUNK: [u8; 4] = *b"NMXR";
    pub const VERSION: u16 = 1;

    #[must_use]
    pub const fn power_on() -> Self {
        Self::silent_at(0, 0)
    }

    /// A silent mixer synced to `(at, index)` for host-only stem preview mixing.
    #[must_use]
    pub const fn silent_at(at: u64, index: u64) -> Self {
        Self {
            at,
            index,
            dac: [0; 2],
            cdda: [0; 2],
            ssg: 0,
            dac_area: [0; 2],
            cdda_area: [0; 2],
            ssg_area: 0,
            ssg_dc: 0,
        }
    }

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub const fn next(&self) -> u64 {
        self.index.saturating_mul(Grid::OUTPUT_PAIR)
    }

    #[must_use]
    pub const fn cdda(&self) -> [i16; 2] {
        self.cdda
    }

    /// Integrate held values to a source change, output deadline or run cut.
    ///
    /// # Panics
    /// The caller must pass a tick at or after the last integration point
    /// and at or before the next pending output deadline.
    pub fn advance(&mut self, at: u64) {
        debug_assert!((self.at..=self.next()).contains(&at));
        let dt = i64::try_from(at - self.at).expect("one canonical interval");
        for side in 0..2 {
            self.dac_area[side] += dt * i64::from(self.dac[side]);
            self.cdda_area[side] += dt * i64::from(self.cdda[side]);
        }
        self.ssg_area += dt * i64::from(self.ssg);
        self.at = at;
    }

    pub const fn set_dac(&mut self, dac: [i16; 2]) {
        self.dac = dac;
    }

    pub const fn set_cdda(&mut self, cdda: [i16; 2]) {
        self.cdda = cdda;
    }

    /// Sum first, then apply the chip's 2/3 mono scale once.
    ///
    /// # Panics
    /// Panics if supplied levels exceed the YM2610 SSG transfer range.
    pub fn set_ssg(&mut self, levels: [u16; 3]) {
        self.ssg = u16::try_from(2 * levels.map(u32::from).iter().sum::<u32>() / 3)
            .expect("OPNB SSG range");
    }

    /// Emit and clear the completed interval. Index zero is silent.
    ///
    /// # Panics
    /// The current tick must be an output deadline.
    pub fn sample(&mut self) -> [i16; 2] {
        debug_assert_eq!(self.at, self.next());
        let ac = self.ssg_area - self.ssg_dc;
        self.ssg_dc += ac / 1024;
        let sample = core::array::from_fn(|side| {
            let mixed = (self.dac_area[side] + self.cdda_area[side] + ac) / PERIOD;
            i16::try_from(mixed.clamp(-32768, 32767)).unwrap()
        });
        self.index += 1;
        self.dac_area = [0; 2];
        self.cdda_area = [0; 2];
        self.ssg_area = 0;
        sample
    }

    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        if self.at != cut || self.index != cut.div_ceil(Grid::OUTPUT_PAIR) {
            return false;
        }
        let start = self.index.saturating_sub(1) * Grid::OUTPUT_PAIR;
        let Ok(elapsed) = i64::try_from(cut - start) else {
            return false;
        };
        let ssg_max = i64::from(SSG_MAX);
        self.ssg <= SSG_MAX
            && (0..=ssg_max * elapsed).contains(&self.ssg_area)
            && (0..=ssg_max * PERIOD).contains(&self.ssg_dc)
            && (self.index > 1 || self.ssg_dc == 0)
            && self
                .dac_area
                .iter()
                .chain(&self.cdda_area)
                .all(|&area| (-32768 * elapsed..=32767 * elapsed).contains(&area))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(mixer: &mut NgcdMixer) {
        assert_eq!(mixer.sample(), [0; 2]);
        assert_eq!(mixer.index(), 1);
    }

    fn emit(mixer: &mut NgcdMixer) -> [i16; 2] {
        mixer.advance(mixer.next());
        mixer.sample()
    }

    #[test]
    fn exact_area_carries_signed_fractions_and_clips_only_the_final_mix() {
        let mut mixer = NgcdMixer::power_on();
        first(&mut mixer);
        mixer.set_dac([i16::MAX, i16::MIN]);
        mixer.set_cdda([-i16::MAX, i16::MIN]);
        mixer.set_ssg([32; 3]);
        assert_eq!(emit(&mut mixer), [64, i16::MIN]);

        let mut mixer = NgcdMixer::power_on();
        first(&mut mixer);
        mixer.set_cdda([-3, 3]);
        mixer.advance(Grid::OUTPUT_PAIR / 2);
        mixer.set_cdda([0; 2]);
        assert_eq!(emit(&mut mixer), [-1, 1]);
    }

    #[test]
    fn ssg_scale_truncates_a_two_thirds_remainder() {
        let mut mixer = NgcdMixer::power_on();
        first(&mut mixer);
        mixer.set_ssg([16_382, 16_382, 0]);
        assert_eq!(emit(&mut mixer), [21_842; 2]);
    }

    #[test]
    fn mono_dc_estimate_retains_the_step_and_rejects_the_steady_pedestal() {
        let mut mixer = NgcdMixer::power_on();
        first(&mut mixer);
        mixer.set_ssg([32; 3]);
        assert_eq!(emit(&mut mixer), [64; 2]);
        assert_eq!(emit(&mut mixer), [63; 2]);
        for _ in 0..8192 {
            emit(&mut mixer);
        }
        assert_eq!(emit(&mut mixer), [0; 2]);
        mixer.set_ssg([0; 3]);
        assert_eq!(emit(&mut mixer), [-63; 2]);
    }
}
