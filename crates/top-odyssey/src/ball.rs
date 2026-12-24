// SPDX-License-Identifier: MPL-2.0
//! Ball drive: the two capacitors that hold the ball's control voltages.
//!
//! Horizontal: a flip-flop output charges C1 (220 µF) through R2 (2.7 kΩ on
//! BLAK, 1 kΩ on BK12) in series with the SPEED control R3 (9 kΩ), with
//! R13 (33 kΩ) from the capacitor to ground. The capacitor voltage is the
//! HORIZ IN of the ball generator (service manual 6500-8, 6500-11).
//! Vertical: the selected ENGLISH wiper charges C4 (47 µF) through R9
//! (8.2 kΩ on BLAK, 10 kΩ on BK12).
//!
//! 1. Each node is a first-order lag. Its time constant is the capacitor
//!    times the series resistance in parallel with the shunt, and its
//!    target is the source voltage divided by the same two resistors. This
//!    is our reading of the printed parts, not a measured curve: it
//!    ignores the load of the generator input and the output resistance of
//!    the flip-flop and of the 100 kΩ ENGLISH control (U-4244).
//! 2. The manual prints 1.5 to 4.5 V for the horizontal node, a narrower
//!    range than the divider gives; the difference is part of U-4244.
//! 3. The lag is integrated once per line with a backward step,
//!    `v += (target - v) * dt / (tau + dt)`, in integer nanovolts. It is
//!    stable for any step and deterministic. Over a whole crossing it stays
//!    within 0.11 mV of the exponential it stands for, which is less than
//!    half a tick of ball position.
//! 4. Nothing detects the screen edge. An unreturned ball runs to its
//!    target and stays there, off the screen: at every SPEED the two
//!    targets lie outside the 1.8 to 3.6 V that the picture spans.
//! 5. With these values the ball crosses the printed range (3.6 to 1.8 V)
//!    in 0.46 s to the left and 0.45 s to the right at the fast end of
//!    SPEED, and in 3.3 s and 1.5 s at the slow end. The slow end is not
//!    symmetric because the divider pulls the high target down to 4.0 V,
//!    close to the edge of the picture. All four follow from item 1 and
//!    share its uncertainty (U-4244).
//! 6. SPEED moves both the time constant and the target. Turning it in
//!    flight bends the path from that line on; the voltage never jumps.

use crate::timing::rc_ticks;

const NANOVOLTS_PER_MILLIVOLT: i64 = 1_000_000;

/// A capacitor voltage that follows a target through a resistance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct Lag {
    #[id(1)]
    nanovolts: i64,
}

impl Lag {
    /// A discharged capacitor.
    pub const DISCHARGED: Self = Self { nanovolts: 0 };

    /// A capacitor already at `millivolts`.
    #[must_use]
    pub const fn at(millivolts: u16) -> Self {
        Self {
            nanovolts: millivolts as i64 * NANOVOLTS_PER_MILLIVOLT,
        }
    }

    /// The voltage now, in millivolts, rounded down.
    #[must_use]
    pub fn millivolts(self) -> u16 {
        let mv = (self.nanovolts / NANOVOLTS_PER_MILLIVOLT).clamp(0, i64::from(u16::MAX));
        u16::try_from(mv).unwrap_or(u16::MAX)
    }

    /// Advance by `dt_ticks` toward `target_mv` with time constant
    /// `tau_ticks`.
    pub fn step(&mut self, target_mv: u16, dt_ticks: u64, tau_ticks: u64) {
        let target = i64::from(target_mv) * NANOVOLTS_PER_MILLIVOLT;
        let dt = i64::try_from(dt_ticks).unwrap_or(i64::MAX);
        let tau = i64::try_from(tau_ticks).unwrap_or(i64::MAX);
        let denominator = tau.saturating_add(dt).max(1);
        let delta = (target - self.nanovolts).saturating_mul(dt) / denominator;
        self.nanovolts += delta;
    }
}

/// Printed part values of the two ball networks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BallNetwork {
    /// R2, in series with the SPEED control, in ohms.
    pub series_ohms: u32,
    /// Full resistance of the SPEED control R3, in ohms.
    pub speed_ohms: u32,
    /// R13, from the horizontal capacitor to ground, in ohms.
    pub shunt_ohms: u32,
    /// C1, the horizontal capacitor, in microfarads.
    pub horizontal_uf: u32,
    /// R9, between the ENGLISH wiper and the vertical capacitor, in ohms.
    pub english_ohms: u32,
    /// R14, a second resistor beside R9 when the card links pins 42 and 44.
    pub english_second_ohms: u32,
    /// R8, from the vertical capacitor to card pin 40.
    pub english_pull_ohms: u32,
    /// C4, the vertical capacitor, in microfarads.
    pub vertical_uf: u32,
    /// Flip-flop output when low, in millivolts.
    pub drive_low_mv: u16,
    /// Flip-flop output when high, in millivolts.
    pub drive_high_mv: u16,
}

impl BallNetwork {
    /// BLAK master board (service manual 6500-8).
    pub const BLAK: Self = Self {
        series_ohms: 2_700,
        speed_ohms: 9_000,
        shunt_ohms: 33_000,
        horizontal_uf: 220,
        english_ohms: 8_200,
        english_second_ohms: 6_800,
        english_pull_ohms: 4_700,
        vertical_uf: 47,
        drive_low_mv: 400,
        drive_high_mv: 5_400,
    };

    /// Series resistance for a SPEED position, 0 (fastest) to 65,535.
    #[must_use]
    pub fn series_for(&self, speed: u16) -> u64 {
        u64::from(self.series_ohms)
            + u64::from(self.speed_ohms) * u64::from(speed) / u64::from(u16::MAX)
    }

    /// Time constant of the horizontal node for a SPEED position.
    #[must_use]
    pub fn horizontal_tau(&self, speed: u16) -> u64 {
        let series = self.series_for(speed);
        let shunt = u64::from(self.shunt_ohms);
        let parallel = series * shunt / (series + shunt).max(1);
        rc_ticks(parallel, u64::from(self.horizontal_uf))
    }

    /// Voltage the horizontal node settles at for a flip-flop level.
    #[must_use]
    pub fn horizontal_target(&self, drive_high: bool, speed: u16) -> u16 {
        let source = u64::from(if drive_high {
            self.drive_high_mv
        } else {
            self.drive_low_mv
        });
        let series = self.series_for(speed);
        let shunt = u64::from(self.shunt_ohms);
        u16::try_from(source * shunt / (series + shunt).max(1)).unwrap_or(u16::MAX)
    }

    /// Target and time constant of the vertical node for an ENGLISH wiper
    /// voltage. `second` puts R14 beside R9; `pulled` grounds R8.
    #[must_use]
    pub fn vertical(&self, wiper_mv: u16, second: bool, pulled: bool) -> (u16, u64) {
        let beside = |a: u64, b: u64| a * b / (a + b).max(1);
        let mut series = u64::from(self.english_ohms);
        if second {
            series = beside(series, u64::from(self.english_second_ohms));
        }
        let mut target = wiper_mv;
        if pulled {
            let pull = u64::from(self.english_pull_ohms);
            let divided = u64::from(wiper_mv) * pull / (series + pull).max(1);
            target = u16::try_from(divided).unwrap_or(wiper_mv);
            series = beside(series, pull);
        }
        (target, rc_ticks(series, u64::from(self.vertical_uf)))
    }
}

/// The two capacitor voltages of the ball.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct BallDrive {
    #[id(1)]
    pub horizontal: Lag,
    #[id(2)]
    pub vertical: Lag,
}

impl BallDrive {
    /// Both capacitors discharged, as after a long time without a card.
    pub const COLD: Self = Self {
        horizontal: Lag::DISCHARGED,
        vertical: Lag::DISCHARGED,
    };
}

#[cfg(test)]
mod tests {
    use super::{BallNetwork, Lag, NANOVOLTS_PER_MILLIVOLT};
    use crate::timing::{LINE_TICKS, TICKS_PER_SECOND, rc_ticks};

    /// The picture's horizontal range on the control voltage, right to left.
    const RIGHT_MV: u16 = 1_800;
    const LEFT_MV: u16 = 3_600;

    /// Lines the ball needs to cross the picture after a hit.
    fn crossing_lines(speed: u16, to_left: bool) -> u64 {
        let network = BallNetwork::BLAK;
        let tau = network.horizontal_tau(speed);
        let target = network.horizontal_target(to_left, speed);
        let mut lag = Lag::at(network.horizontal_target(!to_left, speed));
        let mut lines = 0;
        for _ in 0..200_000 {
            lag.step(target, LINE_TICKS, tau);
            let mv = lag.millivolts();
            lines += u64::from(mv > RIGHT_MV && mv < LEFT_MV);
        }
        lines
    }

    #[test]
    fn the_line_step_follows_the_exponential() {
        // v(t) = target - (target - 1 V) exp(-t / tau) in microvolts, worked
        // out outside the crate for the high target at both ends of SPEED.
        let network = BallNetwork::BLAK;
        for (speed, points) in [
            (
                0,
                [(1_000, 1_436_377), (8_000, 3_410_566), (30_000, 4_867_281)],
            ),
            (
                u16::MAX,
                [(1_000, 1_098_228), (8_000, 1_701_062), (30_000, 2_891_332)],
            ),
        ] {
            let tau = network.horizontal_tau(speed);
            let target = network.horizontal_target(true, speed);
            let mut lag = Lag::at(1_000);
            let mut line = 0;
            for (at, microvolts) in points {
                while line < at {
                    lag.step(target, LINE_TICKS, tau);
                    line += 1;
                }
                let error = (lag.nanovolts - microvolts * 1_000).abs();
                assert!(error < 110_000, "speed {speed} line {at}: {error} nV");
            }
        }
    }

    #[test]
    fn an_unreturned_ball_leaves_the_picture_on_both_sides() {
        let network = BallNetwork::BLAK;
        for speed in [0, u16::MAX / 2, u16::MAX] {
            assert!(network.horizontal_target(true, speed) > LEFT_MV);
            assert!(network.horizontal_target(false, speed) < RIGHT_MV);
        }
    }

    #[test]
    fn crossing_times_are_the_ones_in_the_header() {
        let milliseconds =
            |speed, left| crossing_lines(speed, left) * LINE_TICKS * 1_000 / TICKS_PER_SECOND;
        assert!((450..=460).contains(&milliseconds(0, true)));
        assert!((440..=450).contains(&milliseconds(0, false)));
        assert!((3_250..=3_350).contains(&milliseconds(u16::MAX, true)));
        assert!((1_450..=1_550).contains(&milliseconds(u16::MAX, false)));
    }

    #[test]
    fn turning_speed_in_flight_never_makes_the_ball_jump() {
        let network = BallNetwork::BLAK;
        let mut lag = Lag::at(1_000);
        let mut previous = lag.nanovolts;
        for line in 0..40_000_u16 {
            // The control swept over its travel and back, once a second.
            let speed = (line % 16_000).abs_diff(8_000) * 8;
            lag.step(
                network.horizontal_target(true, speed),
                LINE_TICKS,
                network.horizontal_tau(speed),
            );
            // The steepest slope is the full drive at the fast end.
            assert!((lag.nanovolts - previous).abs() < NANOVOLTS_PER_MILLIVOLT);
            previous = lag.nanovolts;
        }
    }

    #[test]
    fn an_open_drive_lets_the_capacitor_run_down_through_the_shunt() {
        let network = BallNetwork::BLAK;
        let tau = rc_ticks(
            u64::from(network.shunt_ohms),
            u64::from(network.horizontal_uf),
        );
        // 33 kΩ and 220 µF: 7.26 s to fall to 36.8 percent.
        let mut lag = Lag::at(4_000);
        for _ in 0..tau / LINE_TICKS {
            lag.step(0, LINE_TICKS, tau);
        }
        assert!((1_470..=1_473).contains(&lag.millivolts()));
    }

    #[test]
    fn lag_approaches_its_target_and_never_passes_it() {
        let network = BallNetwork::BLAK;
        let tau = network.horizontal_tau(0);
        // 2.7 kΩ in parallel with 33 kΩ, times 220 µF, is about 0.55 s.
        assert!(tau > TICKS_PER_SECOND / 2 && tau < TICKS_PER_SECOND * 3 / 5);
        let mut lag = Lag::at(1_000);
        let mut previous = lag.millivolts();
        for _ in 0..100_000 {
            lag.step(4_000, LINE_TICKS, tau);
            assert!((previous..=4_000).contains(&lag.millivolts()));
            previous = lag.millivolts();
        }
        assert!(previous >= 3_999);
    }

    #[test]
    fn the_second_english_resistor_halves_the_lag_and_the_pull_lowers_the_ball() {
        let network = BallNetwork::BLAK;
        let (plain, slow) = network.vertical(3_000, false, false);
        let (second, fast) = network.vertical(3_000, true, false);
        assert_eq!((plain, second), (3_000, 3_000));
        assert!(fast * 2 < slow && fast * 9 > slow * 4);
        // 4.7 kΩ against 8.2 kΩ.
        let (pulled, quick) = network.vertical(3_000, false, true);
        assert_eq!(pulled, 1_093);
        assert!(quick < slow);
    }

    #[test]
    fn slower_speed_is_a_longer_time_constant() {
        let network = BallNetwork::BLAK;
        assert!(network.horizontal_tau(u16::MAX) > network.horizontal_tau(0));
        assert!(network.horizontal_target(true, 0) > network.horizontal_target(true, u16::MAX));
    }
}
