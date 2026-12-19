// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES and MVS board mix revision 1 (ADR-0021, OPNB §8.6).
//!
//! The mix is the exact area of the YM2610 DAC and SSG levels over each 48 kHz
//! interval, like the Neo Geo CD mix without its CD-DA input. The interval is
//! one output pair of the board grid: 32,000 ticks on the MVS and 8,055,943 on
//! the AES. The period is part of the state, so a state of one board never
//! loads into the other.

use top_state::pod_struct;

const SSG_MAX: u16 = 2 * 16_382;

/// The cartridge board mixer.
#[derive(Clone, Copy)]
pub struct NeoGeoMixer {
    period: u64,
    at: u64,
    index: u64,
    dac: [i16; 2],
    ssg: u16,
    dac_area: [i64; 2],
    ssg_area: i64,
    ssg_dc: i64,
}

pod_struct!(NeoGeoMixer {
    1 => period: u64, 2 => at: u64, 3 => index: u64, 4 => dac: [i16; 2],
    5 => ssg: u16 => 0..32765, 6 => dac_area: [i64; 2], 7 => ssg_area: i64, 8 => ssg_dc: i64,
});

impl NeoGeoMixer {
    pub const PATH: [u8; 4] = *b"NCMX";
    pub const CHUNK: [u8; 4] = *b"NCMR";
    pub const VERSION: u16 = 1;

    /// A silent mixer for a board whose output pair lasts `period` ticks.
    #[must_use]
    pub const fn power_on(period: u64) -> Self {
        Self::silent_at(period, 0, 0)
    }

    /// A silent mixer synced to `(at, index)` for host-only stem preview mixing.
    #[must_use]
    pub const fn silent_at(period: u64, at: u64, index: u64) -> Self {
        Self {
            period,
            at,
            index,
            dac: [0; 2],
            ssg: 0,
            dac_area: [0; 2],
            ssg_area: 0,
            ssg_dc: 0,
        }
    }

    #[must_use]
    pub const fn period(&self) -> u64 {
        self.period
    }

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    /// The tick of the next output pair.
    #[must_use]
    pub const fn next(&self) -> u64 {
        self.index.saturating_mul(self.period)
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
        }
        self.ssg_area += dt * i64::from(self.ssg);
        self.at = at;
    }

    pub const fn set_dac(&mut self, dac: [i16; 2]) {
        self.dac = dac;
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
        let period = i64::try_from(self.period).expect("output period");
        let ac = self.ssg_area - self.ssg_dc;
        self.ssg_dc += ac / 1024;
        let sample = core::array::from_fn(|side| {
            let mixed = (self.dac_area[side] + ac) / period;
            i16::try_from(mixed.clamp(-32768, 32767)).unwrap()
        });
        self.index += 1;
        self.dac_area = [0; 2];
        self.ssg_area = 0;
        sample
    }

    /// Whether the continuation is consistent with a cut on a grid whose
    /// output pair lasts `period` ticks.
    #[must_use]
    pub fn valid_at(&self, period: u64, cut: u64) -> bool {
        if self.period != period || self.at != cut || self.index != cut.div_ceil(self.period) {
            return false;
        }
        let start = self.index.saturating_sub(1) * self.period;
        let (Ok(elapsed), Ok(span)) = (i64::try_from(cut - start), i64::try_from(self.period))
        else {
            return false;
        };
        let ssg_max = i64::from(SSG_MAX);
        self.ssg <= SSG_MAX
            && (0..=ssg_max * elapsed).contains(&self.ssg_area)
            && (0..=ssg_max * span).contains(&self.ssg_dc)
            && (self.index > 1 || self.ssg_dc == 0)
            && self
                .dac_area
                .iter()
                .all(|&area| (-32768 * elapsed..=32767 * elapsed).contains(&area))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MVS: u64 = 32_000;
    const AES: u64 = 8_055_943;

    fn first(mixer: &mut NeoGeoMixer) {
        assert_eq!(mixer.sample(), [0; 2]);
        assert_eq!(mixer.index(), 1);
    }

    fn emit(mixer: &mut NeoGeoMixer) -> [i16; 2] {
        mixer.advance(mixer.next());
        mixer.sample()
    }

    #[test]
    fn pair_zero_is_due_at_zero_and_the_period_is_the_boards() {
        for period in [MVS, AES] {
            let mut mixer = NeoGeoMixer::power_on(period);
            assert_eq!(mixer.next(), 0);
            // A cut at tick 0 excludes pair 0, so the fresh state is the valid one.
            assert!(mixer.valid_at(period, 0));
            assert!(!mixer.valid_at(MVS + AES - period, 0));
            first(&mut mixer);
            assert_eq!(mixer.next(), period);
            // Once pair 0 is out the state belongs to a later cut, not to cut 0.
            assert!(!mixer.valid_at(period, 0));
        }
    }

    #[test]
    fn dac_area_is_exact_over_each_interval() {
        let mut mixer = NeoGeoMixer::power_on(MVS);
        first(&mut mixer);
        mixer.set_dac([1000, -1000]);
        mixer.advance(MVS / 2);
        mixer.set_dac([0; 2]);
        assert_eq!(emit(&mut mixer), [500, -500]);
        assert_eq!(emit(&mut mixer), [0, 0]);
    }

    #[test]
    fn ssg_scale_and_dc_estimate_match_the_cd_mix() {
        let mut mixer = NeoGeoMixer::power_on(MVS);
        first(&mut mixer);
        mixer.set_ssg([16_382, 16_382, 0]);
        assert_eq!(emit(&mut mixer), [21_842; 2]);
    }

    #[test]
    fn a_mid_interval_cut_is_valid_and_loses_nothing() {
        let mut mixer = NeoGeoMixer::power_on(MVS);
        first(&mut mixer);
        mixer.set_dac([8, 8]);
        mixer.advance(100);
        assert!(mixer.valid_at(MVS, 100));
        assert!(!mixer.valid_at(MVS, 101));
    }
}
