// SPDX-License-Identifier: MPL-2.0
//! Exact box reconstruction of CD expansion holds (`crates/top-core/src/mcd/pcm.rs` C7, `crates/top-mcd/src/cdd.rs` §4).
use top_state::pod_struct;
use top_time::Epoch;

/// One expansion stem (RF5C164 or CD-DA). Coordinates are relative to the preceding MD grid
/// tick, so long sessions do not overflow an absolute scaled timestamp.
#[derive(Clone, Copy)]
pub struct PcmInput {
    start: u64,
    scale: u64,
    elapsed: u64,
    sum: [i64; 2],
    held: [i16; 2],
}
pod_struct!(PcmInput {1=>start:u64,2=>elapsed:u64,3=>sum:[i64;2],4=>held:[i16;2],5=>scale:u64});
impl PcmInput {
    pub const SILENT: Self = Self {
        start: 0,
        scale: 1,
        elapsed: 0,
        sum: [0; 2],
        held: [0; 2],
    };

    /// Publish at an exact foreign-domain edge, including oscillator phase.
    /// Multiple clock domains share an exact common subtick denominator.
    ///
    /// # Panics
    /// The caller must deliver changes in order within the current grid
    /// interval and sample every grid tick. Common denominators, durations
    /// and signed areas must fit in their integer representations.
    pub fn change(&mut self, edge: u64, epoch: Epoch, held: [i16; 2]) {
        self.rescale(epoch.ratio().1);
        let elapsed = u64::try_from(
            self.position(edge, epoch) - u128::from(self.start) * u128::from(self.scale),
        )
        .expect("audio change within a grid interval");
        self.integrate(elapsed);
        self.held = held;
    }

    fn rescale(&mut self, denominator: u64) {
        if self.scale % denominator == 0 {
            return;
        }
        let factor = denominator / gcd(self.scale, denominator);
        self.scale = self
            .scale
            .checked_mul(factor)
            .expect("bounded audio clock denominator");
        self.elapsed = self
            .elapsed
            .checked_mul(factor)
            .expect("bounded audio interval");
        for sum in &mut self.sum {
            *sum = sum
                .checked_mul(i64::try_from(factor).expect("bounded audio clock ratio"))
                .expect("bounded audio area");
        }
    }

    fn position(&self, edge: u64, epoch: Epoch) -> u128 {
        let (num, den) = epoch.ratio();
        (u128::from(epoch.ref_origin()) * u128::from(den)
            + u128::from(edge - epoch.edge_origin()) * u128::from(num)
            + u128::from(epoch.phase()))
        .checked_mul(u128::from(self.scale / den))
        .expect("bounded audio coordinates")
    }

    fn integrate(&mut self, elapsed: u64) {
        let duration = i64::try_from(elapsed - self.elapsed).expect("bounded grid interval");
        integrate(&mut self.sum, self.held, duration);
        self.elapsed = elapsed;
    }

    /// Whether the last publication in this interval precedes the grid edge.
    /// A tied CD-DA pair belongs to the following interval even if the drive
    /// ran before the console at the coincidence.
    #[must_use]
    pub fn published_before(&self, tick: u64) -> bool {
        self.elapsed < tick.saturating_sub(self.start).saturating_mul(self.scale)
    }

    /// Called once per canonical grid tick, before the final mix saturation.
    ///
    /// # Panics
    /// Panics if ticks go backwards, skip an unbounded interval, or precede
    /// an already delivered level change. Call once per grid tick.
    #[must_use]
    pub fn sample(&mut self, tick: u64, epoch: Epoch) -> [i32; 2] {
        self.rescale(epoch.ratio().1);
        let duration = (tick - self.start) * self.scale;
        self.integrate(duration);
        let out = if duration == 0 {
            [0; 2]
        } else {
            self.sum
                .map(|sum| i32::try_from(sum.div_euclid(i64::try_from(duration).unwrap())).unwrap())
        };
        self.start = tick;
        self.elapsed = 0;
        self.sum = [0; 2];
        self.scale = epoch.ratio().1;
        out
    }

    /// Whether omitted level publications cannot change the integrated area.
    #[must_use]
    pub fn quiescent(&self) -> bool {
        self.held == [0; 2] && self.sum == [0; 2]
    }

    /// Restore the cursor of the last omitted silent frame after sampling a
    /// window. A frame preceding the latest grid tick leaves the cursor at zero.
    /// No area, level or rounding state changes.
    ///
    /// # Panics
    /// The input must be quiescent and the frame must be live in this epoch.
    pub fn skip_silent(&mut self, edge: u64, epoch: Epoch) {
        assert!(self.quiescent());
        self.rescale(epoch.ratio().1);
        self.elapsed = u64::try_from(
            self.position(edge, epoch)
                .saturating_sub(u128::from(self.start) * u128::from(self.scale)),
        )
        .expect("PCM frame within a grid interval");
    }

    #[must_use]
    pub const fn held(&self) -> [i16; 2] {
        self.held
    }

    /// Reject a saved denominator that cannot arise from the attached clocks.
    #[must_use]
    pub fn valid_clocks(&self, primary: Epoch, secondary: Option<Epoch>) -> bool {
        let den = primary.ratio().1;
        self.scale == den
            || self.scale == 1 && self.elapsed == 0 && self.quiescent()
            || secondary.is_some_and(|epoch| {
                let other = epoch.ratio().1;
                den.checked_mul(other / gcd(den, other)) == Some(self.scale)
            })
    }

    #[must_use]
    pub fn valid(&self, epoch: Epoch, previous_tick: u64, next_tick: u64) -> bool {
        let Some(duration) = next_tick
            .checked_sub(self.start)
            .and_then(|ticks| ticks.checked_mul(self.scale))
        else {
            return false;
        };
        self.scale != 0
            && self.scale <= i64::MAX as u64 / (3360 * 32768)
            && (self.scale % epoch.ratio().1 == 0
                || self.scale == 1 && self.elapsed == 0 && self.quiescent())
            && duration <= i64::MAX as u64 / 32768
            && self.start == previous_tick
            && self.start <= next_tick
            && next_tick - self.start <= 3360
            && self.elapsed <= duration
            && self
                .sum
                .iter()
                .all(|s| s.unsigned_abs() <= self.elapsed * 32768)
    }
}

fn integrate(sum: &mut [i64; 2], held: [i16; 2], duration: i64) {
    for (area, level) in sum.iter_mut().zip(held) {
        *area += i64::from(level) * duration;
    }
}

/// Exact integer box projection of a stereo hold on a shared reference grid.
/// The caller supplies the number of grid ticks in a canonical interval.
#[derive(Clone, Copy)]
pub struct StereoBox {
    index: u64,
    at: u64,
    sum: [i64; 2],
    held: [i16; 2],
}

pod_struct!(StereoBox {1=>index:u64,2=>at:u64,3=>sum:[i64;2],4=>held:[i16;2]});

impl Default for StereoBox {
    /// An empty first interval that opens at grid tick zero, holding silence
    /// until the source drives a level.
    fn default() -> Self {
        Self::SILENT
    }
}

impl StereoBox {
    const SILENT: Self = Self {
        index: 0,
        at: 0,
        sum: [0; 2],
        held: [0; 2],
    };

    #[must_use]
    pub fn deadline(self, period: u64) -> u64 {
        self.index.saturating_add(1).saturating_mul(period)
    }

    /// Account for an open interval up to an exclusive cut or source edge.
    ///
    /// # Panics
    /// The caller must pass ordered ticks within the current interval.
    /// Durations and accumulated signed areas must fit in an `i64`.
    pub fn advance(&mut self, at: u64) {
        let duration = i64::try_from(at - self.at).expect("bounded stereo interval");
        integrate(&mut self.sum, self.held, duration);
        self.at = at;
    }

    /// Change the held pair after advancing coverage to this edge.
    pub fn hold(&mut self, pair: [i16; 2]) {
        self.held = pair;
    }

    /// Close an interval after advancing to its deadline. Divide toward
    /// zero with one final saturation.
    ///
    /// # Panics
    /// The period must be positive and fit in an `i64`.
    #[must_use]
    pub fn close(&mut self, period: u64) -> (u64, [i16; 2]) {
        debug_assert_eq!(self.at, self.deadline(period));
        let period = i64::try_from(period).expect("bounded stereo interval");
        let sample = self.sum.map(|sum| {
            let mean = sum / period;
            i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX })
        });
        let index = self.index;
        self.index += 1;
        self.sum = [0; 2];
        (index, sample)
    }

    #[must_use]
    pub fn valid_at(self, cut: u64, period: u64) -> bool {
        self.at == cut
            && self.index == cut.saturating_sub(1) / period
            && self.sum.iter().all(|sum| {
                let elapsed = cut - self.index * period;
                let bound = if *sum < 0 { 32768 } else { 32767 };
                sum.unsigned_abs() <= elapsed.saturating_mul(bound)
            })
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_box_rounds_toward_zero_and_closes_before_a_tied_change() {
        let mut input = StereoBox::default();
        input.advance(1);
        input.hold([2, -2]);
        input.advance(2);
        assert!(input.valid_at(2, 3));
        input.advance(3);
        assert_eq!(input.close(3), (0, [1, -1]));

        input.hold([i16::MIN, i16::MAX]);
        input.advance(6);
        assert_eq!(input.close(3), (1, [i16::MIN, i16::MAX]));
    }

    #[test]
    fn r10_constant_level_and_signed_box_weights() {
        for (pal, hz, table) in [
            (false, 161_079_525, [0, -7911, -14297, 0]),
            (true, 159_610_272, [0, -7913, -14298, 0]),
        ] {
            let epoch = test_epoch(pal, 0);
            let mut input = PcmInput::SILENT;
            input.change(0, epoch, [15060, -15061]);
            assert_eq!(input.sample(0, epoch), [0; 2]);
            for i in 1..100 {
                assert_eq!(
                    input.sample(crate::grid_tick(i, hz), epoch),
                    [15060, -15061]
                );
            }
            let mut pulse = PcmInput::SILENT;
            assert_eq!(pulse.sample(0, epoch), [0; 2]);
            assert_eq!(pulse.sample(crate::grid_tick(1, hz), epoch), [0; 2]);
            pulse.change(1536, epoch, [-15061; 2]);
            assert_eq!(pulse.sample(crate::grid_tick(2, hz), epoch), [table[1]; 2]);
            pulse.change(3072, epoch, [0; 2]);
            assert_eq!(pulse.sample(crate::grid_tick(3, hz), epoch), [table[2]; 2]);
            assert_eq!(pulse.sample(crate::grid_tick(4, hz), epoch), [0; 2]);
        }
    }
}

#[cfg(test)]
#[test]
fn r10_fractional_epoch_box_weights() {
    for (pal, hz, phase, first, second) in [
        (false, 161_079_525, 551, 7895, 14309),
        (true, 159_610_272, 1_000_000, 7908, 14299),
    ] {
        let epoch = test_epoch(pal, phase);
        let mut pulse = PcmInput::SILENT;
        assert_eq!(pulse.sample(0, epoch), [0; 2]);
        assert_eq!(pulse.sample(crate::grid_tick(1, hz), epoch), [0; 2]);
        pulse.change(1536, epoch, [15060; 2]);
        assert_eq!(pulse.sample(crate::grid_tick(2, hz), epoch), [first; 2]);
        pulse.change(3072, epoch, [0; 2]);
        assert_eq!(pulse.sample(crate::grid_tick(3, hz), epoch), [second; 2]);
    }
}

#[cfg(test)]
fn test_epoch(pal: bool, phase: u64) -> Epoch {
    let (num, den) = if pal {
        (4_987_821, 1_562_500)
    } else {
        (567, 176)
    };
    Epoch::new(0, 0, num, den, phase).unwrap()
}

#[cfg(test)]
#[test]
fn epoch_ratio_and_origins_define_the_box_coordinates() {
    let epoch = Epoch::new(1000, 100, 3, 2, 1).unwrap();
    assert_eq!(epoch.md_ceiling(100), 1001);
    let mut input = PcmInput::SILENT;
    assert_eq!(input.sample(1000, epoch), [0; 2]);
    // Edge 100 is at 1000.5 MD ticks: 3/4 of the next interval sounds.
    input.change(100, epoch, [20, -20]);
    assert_eq!(input.sample(1002, epoch), [15, -15]);
    assert!(input.valid(epoch, 1002, 1004));
    assert_eq!(input.sample(1004, epoch), [20, -20]);
}

#[cfg(test)]
#[test]
fn mixed_clock_changes_keep_exact_area_without_rounding_the_event() {
    // A drive level at 1/3 MD tick, muted by the other clock at 3/2:
    // 20 * (3/2 - 1/3) / 2 = 35/3 -> 11, negative -> -12.
    let drive = Epoch::new(0, 0, 1, 3, 0).unwrap();
    let cd = Epoch::new(0, 0, 1, 2, 0).unwrap();
    let mut input = PcmInput::SILENT;
    let _ = input.sample(0, drive);
    input.change(1, drive, [20, -20]);
    input.change(3, cd, [0; 2]);
    assert!(input.valid(drive, 0, 2));
    assert_eq!(input.sample(2, drive), [11, -12]);
    assert_eq!(
        input.scale,
        drive.ratio().1,
        "completed boxes have canonical units"
    );
    input.change(5, cd, [20, -20]);
    assert_eq!(input.sample(4, drive), [15, -15]);
    assert_eq!(input.scale, drive.ratio().1);
    assert_eq!(input.sample(6, drive), [20, -20]);
}

#[cfg(test)]
#[test]
fn saved_denominators_are_bounded_and_belong_to_the_attached_clocks() {
    let drive = Epoch::new(0, 0, 1, 3, 0).unwrap();
    let cd = Epoch::new(0, 0, 1, 2, 0).unwrap();
    let mut input = PcmInput::SILENT;
    for scale in [0, u64::MAX] {
        input.scale = scale;
        assert!(!input.valid(drive, 0, 0));
    }
    input.scale = 12;
    assert!(input.valid(drive, 0, 2));
    assert!(!input.valid_clocks(drive, Some(cd)));
    input.scale = 6;
    assert!(input.valid_clocks(drive, Some(cd)));
    assert!(!input.valid_clocks(drive, None));
}
