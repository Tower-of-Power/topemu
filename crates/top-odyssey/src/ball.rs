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
//!    ignores the output resistance of the flip-flop (U-4244).
//! 2. The generator input is a load. Once per sync it gives back the
//!    charge of its timing capacitor, which on average is a resistor to
//!    4.25 V: about 34 kΩ on HORIZ IN and 90 kΩ on VERT IN on BLAK
//!    ([`crate::derived`]). With it the horizontal node settles between
//!    0.6 and 4.9 V at the fast end of SPEED and between 1.1 and 4.0 V at
//!    the slow end; the manual prints 1.5 to 4.5 V (U-4244).
//! 3. The lag is integrated once per line with a backward step,
//!    `v += (target - v) * dt / (tau + dt)`, in integer nanovolts. It is
//!    stable for any step and deterministic. Over a whole crossing it stays
//!    within 0.11 mV of the exponential it stands for, which is less than
//!    half a tick of ball position.
//! 4. Nothing detects the screen edge. An unreturned ball runs to its
//!    target and stays there, off the screen: at every SPEED the two
//!    targets lie outside the 1.8 to 3.6 V that the picture spans.
//! 5. With these values the ball crosses the printed range (3.6 to 1.8 V)
//!    in 0.44 s to the left and 0.48 s to the right at the fast end of
//!    SPEED, and in 2.5 s and 1.9 s at the slow end. All four follow from
//!    items 1 and 2 and share their uncertainty (U-4244).
//! 6. SPEED moves both the time constant and the target. Turning it in
//!    flight bends the path from that line on; the voltage never jumps.
//! 7. The ENGLISH wiper is not a stiff source: up to 30 kΩ of its own
//!    control stand before R9, so the ball's height follows ENGLISH with
//!    about 1.2 s on BLAK. The second resistor of cards 3 and 7 (R14
//!    beside R9) takes a tenth off that.
//! 8. On BK12 a divider (R56 12 kΩ to the supply, R55 15 kΩ to ground)
//!    stands on card pin 44, where R14 ends. It always loads the vertical
//!    node. The ball's height then ranges over the picture and hardly past
//!    it, and it answers in about 0.3 to 0.4 s. Pin 40 is not connected.

use crate::{derived, timing::rc_ticks};

const NANOVOLTS_PER_MILLIVOLT: i64 = 1_000_000;

/// A capacitor voltage that follows a target through a resistance.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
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

    /// Whether the voltage can stand on a capacitor of this console, which
    /// has no supply above 6.2 V.
    #[must_use]
    pub const fn is_plausible(self) -> bool {
        self.nanovolts >= 0 && self.nanovolts <= 7_000 * NANOVOLTS_PER_MILLIVOLT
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
    /// Divider on card pin 44: its open voltage and source resistance.
    /// Zero ohms: there is none.
    pub bias_mv: u16,
    pub bias_ohms: u32,
    /// R8, from the vertical capacitor to card pin 40. Zero: not connected.
    pub english_pull_ohms: u32,
    /// C4, the vertical capacitor, in microfarads.
    pub vertical_uf: u32,
    /// Load of the generator on HORIZ IN and on VERT IN, in ohms, toward
    /// `load_mv`.
    pub horizontal_load_ohms: u32,
    pub vertical_load_ohms: u32,
    pub load_mv: u16,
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
        bias_mv: 0,
        bias_ohms: 0,
        english_pull_ohms: 4_700,
        vertical_uf: 47,
        horizontal_load_ohms: derived::HORIZONTAL_LOAD_OHMS,
        vertical_load_ohms: derived::VERTICAL_LOAD_OHMS,
        load_mv: derived::LOAD_MV,
        drive_low_mv: 400,
        drive_high_mv: 5_400,
    };

    /// BK12 master board (service manual 6500-11, 6500-12).
    pub const BK12: Self = Self {
        series_ohms: 1_000,
        english_ohms: 10_000,
        // 6.2 V through 12 kΩ, 15 kΩ to ground.
        bias_mv: 3_444,
        bias_ohms: 6_667,
        english_pull_ohms: 0,
        horizontal_load_ohms: derived::bk12::HORIZONTAL_LOAD_OHMS,
        vertical_load_ohms: derived::bk12::VERTICAL_LOAD_OHMS,
        load_mv: derived::bk12::LOAD_MV,
        drive_high_mv: 6_000,
        ..Self::BLAK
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
        let (_, ohms) = self.horizontal_node(0, speed);
        rc_ticks(ohms, u64::from(self.horizontal_uf))
    }

    /// Voltage the horizontal node settles at for a flip-flop level.
    #[must_use]
    pub fn horizontal_target(&self, drive_high: bool, speed: u16) -> u16 {
        let source = if drive_high {
            self.drive_high_mv
        } else {
            self.drive_low_mv
        };
        self.horizontal_node(source, speed).0
    }

    fn horizontal_node(&self, source_mv: u16, speed: u16) -> (u16, u64) {
        node(&[
            (source_mv, self.series_for(speed)),
            (0, u64::from(self.shunt_ohms)),
            (self.load_mv, u64::from(self.horizontal_load_ohms)),
        ])
    }

    /// Target and time constant of the vertical node for an open ENGLISH
    /// wiper of `wiper_mv` behind `wiper_ohms`. `second` is the card link
    /// 42-44, which puts R14 beside R9; `pulled` grounds R8.
    #[must_use]
    pub fn vertical(
        &self,
        wiper_mv: u16,
        wiper_ohms: u64,
        second: bool,
        pulled: bool,
    ) -> (u16, u64) {
        let first = u64::from(self.english_ohms);
        let other = u64::from(self.english_second_ohms);
        let bias = u64::from(self.bias_ohms);
        let (english, biased) = if second {
            // The wiper and the divider of pin 44 meet at the card.
            let (mv, ohms) = node(&[(wiper_mv, wiper_ohms), (self.bias_mv, bias)]);
            ((mv, ohms + first * other / (first + other).max(1)), OPEN)
        } else {
            let biased = if bias == 0 {
                OPEN
            } else {
                (self.bias_mv, bias + other)
            };
            ((wiper_mv, wiper_ohms + first), biased)
        };
        let pull = if pulled {
            u64::from(self.english_pull_ohms)
        } else {
            0
        };
        let (target, ohms) = node(&[
            english,
            biased,
            (0, pull),
            (self.load_mv, u64::from(self.vertical_load_ohms)),
        ]);
        (target, rc_ticks(ohms, u64::from(self.vertical_uf)))
    }
}

/// Conductances are in picosiemens, so that they stay integers.
const PICO: u64 = 1_000_000_000_000;

/// A branch that is not there. Zero ohms stands for an open branch.
const OPEN: (u16, u64) = (0, 0);

/// Voltage and source resistance of a node fed by several branches, each a
/// voltage in millivolts behind a resistance in ohms.
fn node(branches: &[(u16, u64)]) -> (u16, u64) {
    let (current, total) = branches
        .iter()
        .filter(|(_, ohms)| *ohms != 0)
        .map(|(mv, ohms)| (u64::from(*mv), PICO / ohms))
        .fold((0, 0), |(current, total), (mv, siemens)| {
            (current + mv * siemens, total + siemens)
        });
    let total = total.max(1);
    (
        u16::try_from(current / total).unwrap_or(u16::MAX),
        PICO / total,
    )
}

/// The two capacitor voltages of the ball.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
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
    use crate::{
        controls::{ControlCircuit, PlayerUnit},
        timing::{LINE_TICKS, TICKS_PER_SECOND, rc_ticks},
    };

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
                [(1_000, 1_460_758), (8_000, 3_483_189), (30_000, 4_845_562)],
            ),
            (
                u16::MAX,
                [(1_000, 1_125_172), (8_000, 1_868_358), (30_000, 3_178_900)],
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
        assert!((430..=440).contains(&milliseconds(0, true)));
        assert!((473..=483).contains(&milliseconds(0, false)));
        assert!((2_440..=2_480).contains(&milliseconds(u16::MAX, true)));
        assert!((1_910..=1_950).contains(&milliseconds(u16::MAX, false)));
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
        // 2.7 kΩ, 33 kΩ and 33.6 kΩ in parallel, times 220 µF: 0.51 s.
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
    fn the_second_english_resistor_shortens_the_lag_and_the_pull_lowers_the_ball() {
        let network = BallNetwork::BLAK;
        let (plain, slow) = network.vertical(3_000, 30_000, false, false);
        let (second, fast) = network.vertical(3_000, 30_000, true, false);
        // 38.2 kΩ, or 33.7 kΩ, against the 90.3 kΩ of the generator.
        assert_eq!((plain, second), (3_371, 3_339));
        assert!(fast < slow && fast * 10 > slow * 9);
        // 4.7 kΩ to ground beside them.
        let (pulled, quick) = network.vertical(3_000, 30_000, false, true);
        assert_eq!(pulled, 502);
        assert!(quick * 5 < slow);
    }

    #[test]
    fn bk12_keeps_the_ball_near_the_picture_and_ignores_pin_40() {
        let network = BallNetwork::BK12;
        let circuit = ControlCircuit::BK12;
        let (top, bottom) = circuit.vertical_mv;
        for second in [false, true] {
            let height = |english| {
                let unit = PlayerUnit {
                    english,
                    ..PlayerUnit::CENTRED
                };
                let (mv, ohms) = (unit.english_mv(&circuit), unit.english_ohms(&circuit));
                let settled = network.vertical(mv, ohms, second, false);
                assert_eq!(settled, network.vertical(mv, ohms, second, true));
                assert!(settled.1 < TICKS_PER_SECOND / 2);
                settled.0
            };
            let (low, high) = (height(0), height(u16::MAX));
            assert!(high < top && high > top - 500, "{high}");
            assert!(low < bottom && low > bottom - 700, "{low}");
        }
        // The flip-flop still throws the ball past both sides.
        let (left, right) = circuit.horizontal_mv;
        for speed in [0, u16::MAX] {
            assert!(network.horizontal_target(true, speed) > left);
            assert!(network.horizontal_target(false, speed) < right);
        }
        assert!(network.horizontal_tau(0) * 2 < BallNetwork::BLAK.horizontal_tau(0));
    }

    #[test]
    fn slower_speed_is_a_longer_time_constant() {
        let network = BallNetwork::BLAK;
        assert!(network.horizontal_tau(u16::MAX) > network.horizontal_tau(0));
        assert!(network.horizontal_target(true, 0) > network.horizontal_target(true, u16::MAX));
    }
}
