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
//!    the flip-flop and of the 100 kΩ ENGLISH control (U-4244, U-4245).
//! 2. The manual prints 1.5 to 4.5 V for the horizontal node, a narrower
//!    range than the divider gives; the difference is part of U-4244.
//! 3. The lag is integrated once per line with a backward step,
//!    `v += (target - v) * dt / (tau + dt)`, in integer nanovolts. It is
//!    stable for any step and deterministic.
//! 4. Nothing detects the screen edge. An unreturned ball runs to its
//!    target and stays there.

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

    /// Time constant of the vertical node.
    #[must_use]
    pub fn vertical_tau(&self) -> u64 {
        rc_ticks(u64::from(self.english_ohms), u64::from(self.vertical_uf))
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
    use super::{BallNetwork, Lag};
    use crate::timing::{LINE_TICKS, TICKS_PER_SECOND};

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
            assert!(lag.millivolts() >= previous && lag.millivolts() <= 4_000);
            previous = lag.millivolts();
        }
        assert!(previous >= 3_999);
    }

    #[test]
    fn slower_speed_is_a_longer_time_constant() {
        let network = BallNetwork::BLAK;
        assert!(network.horizontal_tau(u16::MAX) > network.horizontal_tau(0));
        assert!(network.horizontal_target(true, 0) > network.horizontal_target(true, u16::MAX));
    }
}
