// SPDX-License-Identifier: MPL-2.0
//! PC Engine board audio, mixer revision 1 (ADR-0033 §5).
//!
//! # Sources
//!
//! | Stem | Input | Normalization |
//! |---|---|---|
//! | PSG L/R | [`top_hucpsg::Psg::level`] | `HuC6280`: `raw × 32767 / 47430`; `HuC6280A`: `raw × 32768 / 24480` |
//! | CD-DA L/R | signed 16-bit pair | used directly |
//! | ADPCM (mono) | 12-bit predictor while playing | `(predictor − 2048) × 10`, else 0 |
//!
//! Divisions truncate toward zero. Gains are in units of 1/100,000: PSG
//! alone 100,000 on a card or backup-only output; PSG 67,800, CD-DA 50,000
//! and ADPCM 42,735 on every CD-capable output, the digital fallback of
//! U-1674.
//!
//! # Fader
//!
//! The CD `$180F` latch (CD specification §7): D3 enables, D2 selects the
//! fast fade, D1 selects ADPCM (else CD-DA). Every write records a fresh
//! origin. The selected stem is scaled by `max(0, D − (t − origin)) / D`
//! with `D = 100 × (536,931 or 1,288,636)` master clocks. The factor is
//! sampled when the selected source updates, at a fader write and at the
//! start of each output interval, and held in between.
//!
//! # Projection
//!
//! Time is the PCE reference grid, where one output pair is
//! [`PAIR_TICKS`]. Pair `i` covers `[i × PAIR_TICKS, (i + 1) × PAIR_TICKS)`.
//! The held weighted sum is integrated exactly, divided once by
//! `100,000 × PAIR_TICKS`, then passed through
//! `y = x − x_prev + 64768 × y_prev / 65536` and saturated to 16 bits.
//! The filter history is unsaturated.
//!
//! An advance to tick `t` publishes every pair that ends at or before `t`.
//! A change at `t` therefore belongs to the pair that starts at `t`. For an
//! exclusive cut at `T`, do not advance to `T`: the state is integrated
//! lazily, so any split of a run yields the same pairs.
//!
//! Per-channel mute, volume and scopes are presentation and do not belong
//! here.

use top_hucpsg::Revision;
use top_state::{StateError, pod_struct};

/// Reference ticks per 48 kHz pair.
pub const PAIR_TICKS: u64 = 551_250;
/// Reference ticks per board master clock.
pub const MASTER_TICKS: u64 = 1_232;
/// Revision of this mixer, part of the profile identity.
pub const REVISION: u16 = 1;

const UNIT: i64 = 100_000;
const CARD_GAINS: [i64; 3] = [UNIT, 0, 0];
const CD_GAINS: [i64; 3] = [67_800, 50_000, 42_735];
/// `$180F` enable, fast and ADPCM-select bits.
const FADE_ENABLE: u8 = 0x08;
const FADE_FAST: u8 = 0x04;
const FADE_ADPCM: u8 = 0x02;
const FADE_MASK: u8 = FADE_ENABLE | FADE_FAST | FADE_ADPCM;
const FAST_FADE: u64 = 100 * 536_931 * MASTER_TICKS;
const SLOW_FADE: u64 = 100 * 1_288_636 * MASTER_TICKS;
const ADPCM_RANGE: core::ops::RangeInclusive<i16> = -20_480..=20_470;
/// Largest magnitude of the weighted sum of one side.
const SUM_BOUND: i64 = 32_768 * (CD_GAINS[0] + CD_GAINS[1]) + 20_480 * CD_GAINS[2];
const FILTER_POLE: i64 = 64_768;
/// Bound of the DC blocker's output, twice the input bound plus rounding.
const HISTORY_BOUND: i64 = 1 << 17;

/// Tick counts here are bounded by the fade length or one output pair.
fn signed(ticks: u64) -> i64 {
    i64::try_from(ticks).unwrap_or(i64::MAX)
}

/// The fitted output path. It follows the fitted interface, not the System
/// Card, and keeps its identity even where gains match.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputPath {
    /// `HuCard` or backup-only output: the CD paths are silent.
    Card,
    /// IFU-30 rear stereo.
    Ifu30,
    /// TurboGrafx-CD dock.
    TurboGrafxCd,
    /// External Super CD-ROM².
    SuperCd,
    /// Duo, Duo-R, Duo-RX and `TurboDuo`.
    Duo,
}

impl OutputPath {
    /// PSG, CD-DA and ADPCM gains in units of 1/100,000.
    #[must_use]
    pub const fn gains(self) -> [i64; 3] {
        match self {
            Self::Card => CARD_GAINS,
            Self::Ifu30 | Self::TurboGrafxCd | Self::SuperCd | Self::Duo => CD_GAINS,
        }
    }
}

/// A change or advance was stamped before work the mixer already did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Past;

/// The saved continuation of the mixer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceMixState {
    /// Last integrated tick.
    at: u64,
    /// Pair being integrated.
    index: u64,
    area: [i64; 2],
    psg: [i32; 2],
    cdda: [i16; 2],
    adpcm: i16,
    fader: u8,
    fade_origin: u64,
    /// `D − (t − origin)` at the last fader sample, 0 while disabled.
    fade_left: u64,
    filter_in: [i64; 2],
    filter_out: [i64; 2],
}

pod_struct!(PceMixState {
    1 => at: u64, 2 => index: u64, 3 => area: [i64; 2], 4 => psg: [i32; 2],
    5 => cdda: [i16; 2], 6 => adpcm: i16, 7 => fader: u8, 8 => fade_origin: u64,
    9 => fade_left: u64, 10 => filter_in: [i64; 2], 11 => filter_out: [i64; 2],
});

impl PceMixState {
    /// A silent mixer at tick 0. It is our output stage, not a chip (ADR-0033
    /// section 5).
    const POWER_ON: Self = Self {
        // Pair 0 starts at tick 0 with nothing integrated.
        at: 0,
        index: 0,
        area: [0; 2],
        // Every stem is silent until its source reports a level.
        psg: [0; 2],
        cdda: [0; 2],
        adpcm: 0,
        // The `$180F` latch is clear, so the fader is off and has no origin.
        fader: 0,
        fade_origin: 0,
        fade_left: 0,
        // Section 5 starts the DC block history at zero on cold power.
        filter_in: [0; 2],
        filter_out: [0; 2],
    };
}

const fn fade_length(fader: u8) -> u64 {
    if fader & FADE_FAST != 0 {
        FAST_FADE
    } else {
        SLOW_FADE
    }
}

/// The board mixer. The profile (PSG revision, output path, [`REVISION`]) is
/// configuration; [`PceMixState`] is the continuation.
///
/// Every change names its tick. The mixer first publishes the pairs that
/// end at or before that tick to `sink` as `(index, [left, right])`, then
/// applies the change.
/// NEC PAC routing applied after the CD fader and before the board mix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LdAudio {
    pub analog: [i16; 2],
    pub digital_gain: u8,
    pub digital_route: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceMixer {
    revision: Revision,
    path: OutputPath,
    s: PceMixState,
    ld: Option<LdAudio>,
}

impl PceMixer {
    /// Silent mixer at tick 0 with a zero filter history.
    #[must_use]
    pub fn power_on(revision: Revision, path: OutputPath) -> Self {
        Self {
            revision,
            path,
            s: PceMixState::POWER_ON,
            ld: None,
        }
    }

    /// Last integrated tick.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.s.at
    }

    /// Index of the next pair to publish.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.s.index
    }

    /// Tick at which the next pair is complete.
    #[must_use]
    pub const fn next_deadline(&self) -> u64 {
        self.s.index.saturating_add(1).saturating_mul(PAIR_TICKS)
    }

    /// Fader control bits and reference ticks remaining at the last PCM boundary.
    #[must_use]
    pub const fn fader_view(&self) -> (u8, u64) {
        (self.s.fader, self.s.fade_left)
    }

    /// The held, normalized PSG stem.
    #[must_use]
    pub fn psg_stem(&self) -> [i16; 2] {
        self.s.psg.map(|raw| {
            let raw = i64::from(raw);
            let value = match self.revision {
                Revision::HuC6280 => raw * 32_767 / 47_430,
                Revision::HuC6280A => raw * 32_768 / 24_480,
            };
            i16::try_from(value).unwrap_or(0)
        })
    }

    /// The held CD-DA stem after the fader.
    #[must_use]
    pub fn cdda_stem(&self) -> [i16; 2] {
        if self.s.fader & FADE_ADPCM == 0 {
            self.s.cdda.map(|v| self.faded(v))
        } else {
            self.s.cdda
        }
    }

    /// Reapply the NEC PAC's routing latches after restoring their state.
    pub fn restore_ld_audio(&mut self, audio: LdAudio) {
        self.ld = Some(audio);
    }

    /// Integrate up to an LD audio change before applying its routing latches.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn set_ld_audio(
        &mut self,
        at: u64,
        audio: LdAudio,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance(at, sink)?;
        self.restore_ld_audio(audio);
        Ok(())
    }

    fn disc_stem(&self) -> [i16; 2] {
        let cdda = self.cdda_stem();
        let Some(ld) = self.ld else { return cdda };
        let (routed, divisor) = match ld.digital_route {
            1 => ([cdda[0]; 2], 255),
            2 => ([cdda[1]; 2], 255),
            3 => (cdda, 510),
            _ => (cdda, 255),
        };
        core::array::from_fn(|i| {
            let digital = i32::from(routed[i]) * i32::from(ld.digital_gain) / divisor;
            i16::try_from(digital)
                .unwrap_or_default()
                .saturating_add(ld.analog[i])
        })
    }

    /// The held ADPCM stem after the fader.
    #[must_use]
    pub fn adpcm_stem(&self) -> i16 {
        if self.s.fader & FADE_ADPCM != 0 {
            self.faded(self.s.adpcm)
        } else {
            self.s.adpcm
        }
    }

    fn faded(&self, value: i16) -> i16 {
        if self.s.fader & FADE_ENABLE == 0 {
            return value;
        }
        // `fade_left` is at most 2^38, so the product fits.
        let scaled =
            i64::from(value) * signed(self.s.fade_left) / signed(fade_length(self.s.fader));
        i16::try_from(scaled).unwrap_or(value)
    }

    fn sample_fader(&mut self, tick: u64) {
        self.s.fade_left = if self.s.fader & FADE_ENABLE == 0 {
            0
        } else {
            fade_length(self.s.fader).saturating_sub(tick - self.s.fade_origin)
        };
    }

    fn weighted(&self) -> [i64; 2] {
        let [psg_gain, cd_gain, adpcm_gain] = self.path.gains();
        let psg = self.psg_stem();
        let cdda = self.disc_stem();
        let adpcm = i64::from(self.adpcm_stem()) * adpcm_gain;
        [0, 1].map(|side| i64::from(psg[side]) * psg_gain + i64::from(cdda[side]) * cd_gain + adpcm)
    }

    fn integrate(&mut self, to: u64) {
        let span = signed(to - self.s.at);
        let sum = self.weighted();
        for (area, sum) in self.s.area.iter_mut().zip(sum) {
            *area += sum * span;
        }
        self.s.at = to;
    }

    fn close(&mut self) -> [i16; 2] {
        let divisor = UNIT * signed(PAIR_TICKS);
        let frame = [0, 1].map(|side| {
            let x = self.s.area[side] / divisor;
            let y = x - self.s.filter_in[side] + FILTER_POLE * self.s.filter_out[side] / 65_536;
            self.s.filter_in[side] = x;
            self.s.filter_out[side] = y;
            let clamped = y.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
            i16::try_from(clamped).unwrap_or(0)
        });
        self.s.area = [0; 2];
        frame
    }

    /// Integrate through `to` and publish every pair ending at or before it.
    ///
    /// # Errors
    /// `to` precedes work already integrated.
    pub fn advance(&mut self, to: u64, mut sink: impl FnMut(u64, [i16; 2])) -> Result<(), Past> {
        if to < self.s.at {
            return Err(Past);
        }
        while self.next_deadline() <= to {
            let edge = self.next_deadline();
            self.integrate(edge);
            let frame = self.close();
            sink(self.s.index, frame);
            self.s.index += 1;
            // The start of the next interval samples the fader.
            self.sample_fader(edge);
        }
        self.integrate(to);
        Ok(())
    }

    /// A new PSG level (`Psg::level`) from tick `at` on.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn set_psg(
        &mut self,
        at: u64,
        level: [i32; 2],
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance(at, sink)?;
        let (low, high) = self.revision.level_range();
        self.s.psg = level.map(|v| v.clamp(low, high));
        Ok(())
    }

    /// A new CD-DA sample pair from tick `at` on.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn set_cdda(
        &mut self,
        at: u64,
        pair: [i16; 2],
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance(at, sink)?;
        self.s.cdda = pair;
        if self.s.fader & FADE_ADPCM == 0 {
            self.sample_fader(at);
        }
        Ok(())
    }

    /// The ADPCM decoder's 12-bit predictor from tick `at` on, or `None`
    /// while it is not playing.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn set_adpcm(
        &mut self,
        at: u64,
        predictor: Option<u16>,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance(at, sink)?;
        self.s.adpcm = predictor.map_or(0, |p| {
            (i16::try_from(p & 0x0FFF).unwrap_or(2048) - 2048) * 10
        });
        if self.s.fader & FADE_ADPCM != 0 {
            self.sample_fader(at);
        }
        Ok(())
    }

    /// A `$180F` write at tick `at`.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn write_fader(
        &mut self,
        at: u64,
        value: u8,
        sink: impl FnMut(u64, [i16; 2]),
    ) -> Result<(), Past> {
        self.advance(at, sink)?;
        self.s.fader = value & FADE_MASK;
        self.s.fade_origin = at;
        self.sample_fader(at);
        Ok(())
    }

    /// Device reset at tick `at`: the held stems and fader clear. The 48 kHz
    /// origin and the filter history are kept.
    ///
    /// # Errors
    /// `at` precedes work already integrated.
    pub fn reset(&mut self, at: u64, sink: impl FnMut(u64, [i16; 2])) -> Result<(), Past> {
        self.advance(at, sink)?;
        self.s.psg = [0; 2];
        self.s.cdda = [0; 2];
        self.s.adpcm = 0;
        self.s.fader = 0;
        self.s.fade_origin = at;
        self.s.fade_left = 0;
        Ok(())
    }

    /// The continuation to save.
    #[must_use]
    pub const fn state(&self) -> PceMixState {
        self.s
    }

    /// Whether this profile can have reached `s`.
    #[must_use]
    pub fn valid(&self, s: &PceMixState) -> bool {
        let Some(start) = s.index.checked_mul(PAIR_TICKS) else {
            return false;
        };
        if s.at < start || s.at - start >= PAIR_TICKS {
            return false;
        }
        let area_bound = (s.at - start) * SUM_BOUND.unsigned_abs();
        let (low, high) = self.revision.level_range();
        let fade = if s.fader & FADE_ENABLE == 0 {
            s.fade_left == 0
        } else {
            // Sampled between the later of the origin and the interval
            // start, and the last integrated tick.
            let length = fade_length(s.fader);
            s.fade_left <= length.saturating_sub(start.saturating_sub(s.fade_origin))
                && s.fade_left >= length.saturating_sub(s.at.saturating_sub(s.fade_origin))
        };
        s.area.iter().all(|a| a.unsigned_abs() <= area_bound)
            && s.psg.iter().all(|v| (low..=high).contains(v))
            && ADPCM_RANGE.contains(&s.adpcm)
            && s.adpcm % 10 == 0
            && s.fader & !FADE_MASK == 0
            && s.fade_origin <= s.at
            && fade
            && s.filter_in
                .iter()
                .all(|x| x.unsigned_abs() <= SUM_BOUND.unsigned_abs() / UNIT.unsigned_abs())
            && s.filter_out
                .iter()
                .all(|y| y.unsigned_abs() <= HISTORY_BOUND.unsigned_abs())
    }

    /// Install a saved continuation, or leave the mixer unchanged.
    ///
    /// # Errors
    /// The state is outside what [`PceMixer::valid`] accepts.
    pub fn restore(&mut self, s: PceMixState) -> Result<(), StateError> {
        if !self.valid(&s) {
            return Err(StateError::InvalidScalar);
        }
        self.s = s;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::vec::Vec;

    use super::*;

    const PATHS: [OutputPath; 4] = [
        OutputPath::Ifu30,
        OutputPath::TurboGrafxCd,
        OutputPath::SuperCd,
        OutputPath::Duo,
    ];

    fn pairs(mixer: &mut PceMixer, to: u64) -> Vec<(u64, [i16; 2])> {
        let mut out = Vec::new();
        mixer.advance(to, |i, f| out.push((i, f))).unwrap();
        out
    }

    fn quiet(_: u64, _: [i16; 2]) {}

    #[test]
    fn pce_psg_normalizes_each_revision_to_full_scale() {
        for (revision, level, stem) in [
            (Revision::HuC6280, [47_430, 0], [32_767, 0]),
            (Revision::HuC6280A, [-24_480, 22_950], [-32_768, 30_720]),
            // Truncation toward zero: −255 × 32768 / 24480 = −341.33.
            (Revision::HuC6280A, [-255, 255], [-341, 341]),
        ] {
            let mut mixer = PceMixer::power_on(revision, OutputPath::Card);
            mixer.set_psg(0, level, quiet).unwrap();
            assert_eq!(mixer.psg_stem(), stem);
            assert_eq!(pairs(&mut mixer, PAIR_TICKS), [(0, stem)]);
        }
    }

    #[test]
    fn pce_each_profile_applies_its_gains() {
        let mixed = |path| {
            let mut mixer = PceMixer::power_on(Revision::HuC6280, path);
            mixer.set_psg(0, [47_430, 0], quiet).unwrap();
            mixer.set_cdda(0, [10_000, -10_000], quiet).unwrap();
            mixer.set_adpcm(0, Some(2148), quiet).unwrap();
            pairs(&mut mixer, PAIR_TICKS)[0].1
        };
        assert_eq!(mixed(OutputPath::Card), [32_767, 0]);
        // Left: (32767×67800 + 10000×50000 + 1000×42735) / 100000 = 27643.
        // Right: (−10000×50000 + 1000×42735) / 100000 = −4572.
        for path in PATHS {
            assert_eq!(mixed(path), [27_643, -4_572]);
        }
    }

    #[test]
    fn pce_adpcm_scales_all_twelve_bits_and_is_silent_when_idle() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::Duo);
        for (predictor, stem) in [
            (Some(2078), 300),
            (Some(0), -20_480),
            (Some(4095), 20_470),
            (None, 0),
        ] {
            mixer.set_adpcm(0, predictor, quiet).unwrap();
            assert_eq!(mixer.adpcm_stem(), stem);
        }
    }

    #[test]
    fn pce_integrates_exact_areas_and_blocks_dc() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::Card);
        // Full scale for the second half of interval 0.
        mixer.set_psg(PAIR_TICKS / 2, [47_430; 2], quiet).unwrap();
        assert_eq!(pairs(&mut mixer, PAIR_TICKS - 1), []);
        assert_eq!(pairs(&mut mixer, PAIR_TICKS), [(0, [16_383; 2])]);
        // x: 16383, 32767, 32767. y1 = 32767 − 16383 + 16383×64768/65536
        // = 16384 + 16191 = 32575. y2 = 32575×64768/65536 = 32193.
        assert_eq!(
            pairs(&mut mixer, 3 * PAIR_TICKS),
            [(1, [32_575; 2]), (2, [32_193; 2])]
        );
    }

    #[test]
    fn pce_saturates_output_but_not_filter_history() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280A, OutputPath::Card);
        mixer.set_psg(0, [-24_480; 2], quiet).unwrap();
        assert_eq!(pairs(&mut mixer, PAIR_TICKS)[0], (0, [-32_768; 2]));
        // The blocker has settled to zero long before pair 2000.
        assert_eq!(
            pairs(&mut mixer, 2000 * PAIR_TICKS).last(),
            Some(&(1999, [0; 2]))
        );
        mixer
            .set_psg(2000 * PAIR_TICKS, [22_950; 2], quiet)
            .unwrap();
        // 30720 + 32768 = 63488, then 63488×64768/65536 = 62744.
        assert_eq!(
            pairs(&mut mixer, 2002 * PAIR_TICKS),
            [(2000, [32_767; 2]), (2001, [32_767; 2])]
        );
        assert_eq!(mixer.state().filter_out, [62_744; 2]);
    }

    #[test]
    fn pce_fader_scales_only_its_selected_stem() {
        for (value, length) in [(0x08, SLOW_FADE), (0x0C, FAST_FADE)] {
            let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::SuperCd);
            mixer.write_fader(0, value, quiet).unwrap();
            mixer.set_cdda(length / 4, [1000, -1000], quiet).unwrap();
            mixer.set_adpcm(length / 4, Some(2148), quiet).unwrap();
            assert_eq!(mixer.cdda_stem(), [750, -750]);
            assert_eq!(mixer.adpcm_stem(), 1000);
            // D1 moves the fade to ADPCM, from a fresh origin.
            mixer.write_fader(length / 4, value | 2, quiet).unwrap();
            assert_eq!(mixer.cdda_stem(), [1000, -1000]);
            assert_eq!(mixer.adpcm_stem(), 1000);
            mixer
                .set_adpcm(length / 4 + length / 2, Some(2148), quiet)
                .unwrap();
            assert_eq!(mixer.adpcm_stem(), 500);
            mixer.set_adpcm(3 * length, Some(2148), quiet).unwrap();
            assert_eq!(mixer.adpcm_stem(), 0, "the floor is silence");
            mixer.write_fader(3 * length, 0, quiet).unwrap();
            assert_eq!(mixer.adpcm_stem(), 1000);
        }
    }

    #[test]
    fn pce_fader_is_held_between_sample_points() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::Duo);
        mixer.set_cdda(0, [20_000; 2], quiet).unwrap();
        mixer.write_fader(0, 0x0C, quiet).unwrap();
        mixer.advance(PAIR_TICKS - 1, quiet).unwrap();
        assert_eq!(mixer.cdda_stem(), [20_000; 2]);
        // The next interval start samples it again.
        mixer.advance(PAIR_TICKS, quiet).unwrap();
        assert_eq!(mixer.cdda_stem(), [19_999; 2]);
    }

    fn drive(cuts: &[u64]) -> (Vec<(u64, [i16; 2])>, PceMixer) {
        let mut mixer = PceMixer::power_on(Revision::HuC6280A, OutputPath::Ifu30);
        let mut out = Vec::new();
        let mut cuts = cuts.iter().copied().peekable();
        for step in 0..40_u64 {
            let at = step * 300_007;
            while let Some(cut) = cuts.next_if(|&c| c <= at) {
                mixer.advance(cut, |i, f| out.push((i, f))).unwrap();
                // A split run restores here.
                let mut restored = PceMixer::power_on(Revision::HuC6280A, OutputPath::Ifu30);
                restored.restore(mixer.state()).unwrap();
                mixer = restored;
            }
            let sink = |i, f| out.push((i, f));
            let level = i32::try_from(step * 511).unwrap() - 8_000;
            let sample = i16::try_from(step * 700).unwrap();
            match step % 4 {
                0 => mixer.set_psg(at, [level, -level], sink),
                1 => mixer.set_cdda(at, [sample, -sample], sink),
                2 => mixer.set_adpcm(at, Some(u16::try_from(step * 90).unwrap()), sink),
                _ => mixer.write_fader(at, 0x0C | (u8::from(step & 4 != 0) << 1), sink),
            }
            .unwrap();
        }
        mixer.advance(13_000_000, |i, f| out.push((i, f))).unwrap();
        (out, mixer)
    }

    #[test]
    fn pce_any_split_and_restore_emits_the_same_pairs() {
        let whole = drive(&[]);
        assert_eq!(whole.0.len(), 23);
        let cuts = [1, 551_249, 551_250, 551_251, 900_021, 4_000_000, 4_000_001];
        assert_eq!(drive(&cuts), whole);
    }

    #[test]
    fn pce_reset_keeps_the_grid_and_the_filter() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::Card);
        mixer.set_psg(0, [47_430; 2], quiet).unwrap();
        mixer.reset(PAIR_TICKS, quiet).unwrap();
        assert_eq!(mixer.index(), 1);
        // 0 − 32767 + 32767×64768/65536 = −32767 + 32383 = −384.
        assert_eq!(pairs(&mut mixer, 2 * PAIR_TICKS), [(1, [-384; 2])]);
        assert_eq!(mixer.advance(PAIR_TICKS, quiet), Err(Past));
    }

    #[test]
    fn pce_restore_refuses_impossible_state() {
        let mut mixer = PceMixer::power_on(Revision::HuC6280, OutputPath::Duo);
        mixer.write_fader(10, 0x08, quiet).unwrap();
        let valid = mixer.state();
        assert!(mixer.valid(&valid));
        let changes: [fn(&mut PceMixState); 10] = [
            |s| s.index = 1,
            |s| s.at = PAIR_TICKS,
            |s| s.area[0] = i64::MAX,
            |s| s.psg[1] = -1,
            |s| s.adpcm = 5,
            |s| s.fader = 1,
            |s| s.fade_origin = 11,
            |s| s.fade_left = 0,
            |s| s.filter_in[0] = 50_000,
            |s| s.filter_out[1] = 1 << 20,
        ];
        for change in changes {
            let mut s = valid;
            change(&mut s);
            assert_eq!(mixer.restore(s), Err(StateError::InvalidScalar), "{s:?}");
            assert_eq!(mixer.state(), valid);
        }
    }
}
