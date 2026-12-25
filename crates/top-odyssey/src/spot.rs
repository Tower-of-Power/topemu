// SPDX-License-Identifier: MPL-2.0
//! Spot generator module 703493 (player 1, player 2, ball and wall).
//!
//! One module makes one rectangle. On each axis a sync pulse starts a delay
//! one-shot whose length depends on a control voltage, and the end of the
//! delay starts a size one-shot. The output is high while both size pulses
//! are active (service manual 6500-8 to 6500-10, read from the schematic).
//!
//! 1. A higher control voltage is a shorter delay. Printed ranges: 3.6 V at
//!    the left edge to 1.8 V at the right, about 4 V at the top to 2 V at
//!    the bottom (6500-9).
//! 2. The delay starts when the sync pulse ends. The falling edge leaves
//!    the timing capacitor to the control voltage, and the transistor stays
//!    off until the current through the capacitor has decayed: a logarithm
//!    of the control voltage. `tools/odyssey_derive.py` has the netlist and
//!    writes [`crate::derived`]. The printed voltages then land at 8.6 and
//!    54.6 µs, and at 0.9 and 14.6 ms after the start of sync, close to the
//!    prototype ranges of US patent 3,728,480 (9 to 57 µs, 1.5 to 15.5 ms).
//!    A time-stepped simulation with exponential junctions gives delays up
//!    to 1.6 µs and 0.6 ms shorter. Not measured on a console: U-4242.
//! 3. Outside the printed range a spot leaves the picture. Below about 1.3 V
//!    the horizontal delay is longer than the line. Above 3.75 V, or 4.07 V
//!    on the vertical input, the transistor never turns off: there is no
//!    delay, no size pulse and no spot. Width and height are factory
//!    trimmers with no printed nominal value ([`crate::profile`], U-4242).
//! 4. The wall is the same module with no resistor of its own in the
//!    height network. Its height pulse then never ends before the next
//!    field starts it again, and the wall is lit from top to bottom. A card
//!    that links pin 10 puts 120 kΩ there and gets a short wall.
//! 5. A pulse still running at the next sync edge is cut there: a spot
//!    does not continue on the left of the next line, nor at the top of the
//!    next field. This is a choice of the model. What a running
//!    one-shot does when its delay stage is triggered again is part of
//!    U-4242.
//! 6. BK12 has other delay parts and no C5 in the height network, so it has
//!    its own curves and sizes ([`Curves::BK12`]).
//! 7. Module pin 8 is a disable input: the crowbar pulls it low and the
//!    spot vanishes.

use crate::{
    derived,
    timing::{SyncTiming, Window},
};

/// The four spot generators, in the order of the state arrays.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum SpotId {
    #[default]
    Player1 = 0,
    Player2 = 1,
    Ball = 2,
    Wall = 3,
}

impl SpotId {
    pub const ALL: [Self; 4] = [Self::Player1, Self::Player2, Self::Ball, Self::Wall];

    /// Index into a `[T; 4]` of spots.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Bit of this spot in a spot mask.
    #[must_use]
    pub const fn mask(self) -> u8 {
        1 << (self as u8)
    }
}

/// Delay of a one-shot as a function of its control voltage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DelayCurve {
    table: &'static [i32],
}

impl DelayCurve {
    /// The horizontal delay stage: 3.6 V gives 4.6 µs, 1.8 V gives 50.6 µs.
    pub const HORIZONTAL: Self = Self {
        table: &derived::HORIZONTAL_DELAY,
    };

    /// The vertical delay stage: 4 V gives 0.54 ms, 2 V gives 14.2 ms.
    pub const VERTICAL: Self = Self {
        table: &derived::VERTICAL_DELAY,
    };

    /// Ticks from the end of the sync pulse to the start of the size pulse,
    /// or `None` when the control voltage is too high to start the stage.
    #[must_use]
    pub fn delay(&self, control_mv: u16) -> Option<u64> {
        let index = usize::from(control_mv / derived::STEP_MV);
        let below = *self.table.get(index)?;
        let above = *self.table.get(index + 1)?;
        let part = i32::from(control_mv % derived::STEP_MV);
        let delay = below - (below - above) * part / i32::from(derived::STEP_MV);
        u64::try_from(delay).ok().filter(|ticks| *ticks > 0)
    }
}

/// The two delay curves of the spot modules on one board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Curves {
    pub horizontal: DelayCurve,
    pub vertical: DelayCurve,
}

impl Curves {
    /// Module 703493-2, on both runs of BLAK.
    pub const BLAK: Self = Self {
        horizontal: DelayCurve::HORIZONTAL,
        vertical: DelayCurve::VERTICAL,
    };

    /// Module 703493-3, on BK12.
    pub const BK12: Self = Self {
        horizontal: DelayCurve {
            table: &derived::bk12::HORIZONTAL_DELAY,
        },
        vertical: DelayCurve {
            table: &derived::bk12::VERTICAL_DELAY,
        },
    };
}

/// State of one spot generator module.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
pub struct SpotGenerator {
    /// Voltage on HORIZ IN, in millivolts.
    #[id(1)]
    pub h_control_mv: u16,
    /// Voltage on VERT IN, in millivolts.
    #[id(2)]
    pub v_control_mv: u16,
    /// Length of the width one-shot, in ticks (factory trimmer).
    #[id(3)]
    pub width_ticks: u64,
    /// Length of the height one-shot, in ticks (factory trimmer).
    #[id(4)]
    pub height_ticks: u64,
}

impl SpotGenerator {
    /// The horizontal pulse of the line that starts at `line_start`.
    #[must_use]
    pub fn h_window(&self, line_start: u64, timing: &SyncTiming, curves: &Curves) -> Window {
        let Some(delay) = curves.horizontal.delay(self.h_control_mv) else {
            return Window::EMPTY;
        };
        let start = line_start + timing.h_sync_width + delay;
        Window::new(start, start + self.width_ticks)
            .intersect(Window::new(line_start, line_start + timing.line_ticks))
    }

    /// The vertical pulse of the field that starts at `field_start`. A
    /// height pulse at least a field long is started again before it ends,
    /// so it covers the whole field.
    #[must_use]
    pub fn v_window(&self, field_start: u64, timing: &SyncTiming, curves: &Curves) -> Window {
        if self.height_ticks >= timing.field_ticks {
            return Window::new(field_start, field_start + timing.field_ticks);
        }
        let Some(delay) = curves.vertical.delay(self.v_control_mv) else {
            return Window::EMPTY;
        };
        let start = field_start + timing.v_sync_width + delay;
        Window::new(start, start + self.height_ticks)
            .intersect(Window::new(field_start, field_start + timing.field_ticks))
    }

    /// The lit part of one line: the horizontal pulse cut by the vertical
    /// pulse. The vertical pulse is in continuous time, so it can open or
    /// close in the middle of a line.
    #[must_use]
    pub fn segment(
        &self,
        line_start: u64,
        field_start: u64,
        timing: &SyncTiming,
        curves: &Curves,
    ) -> Window {
        self.h_window(line_start, timing, curves)
            .intersect(self.v_window(field_start, timing, curves))
    }
}

#[cfg(test)]
mod tests {
    use super::{Curves, DelayCurve, SpotGenerator, SpotId};
    use crate::{
        derived,
        timing::{
            Beam, FREE_FIELD_TICKS, LINE_TICKS, SyncTiming, VerticalLock, Window, nanoseconds,
        },
    };

    const BLAK: &Curves = &Curves::BLAK;
    const BOTH: [VerticalLock; 2] = [VerticalLock::Locked, VerticalLock::Free];

    /// Every line of the first field with the segment `spot` lights on it.
    fn lit(spot: SpotGenerator, timing: SyncTiming) -> impl Iterator<Item = (Window, Window)> {
        let mut beam = Beam::COLD;
        core::iter::from_fn(move || {
            (beam.field_start == 0).then(|| {
                let line = beam.line(&timing);
                let segment = spot.segment(beam.line_start, beam.field_start, &timing, BLAK);
                beam.advance(&timing);
                (line, segment)
            })
        })
    }

    #[test]
    fn a_spot_running_past_the_line_is_cut_at_its_end() {
        let timing = SyncTiming::nominal(VerticalLock::Locked);
        let spot = SpotGenerator {
            h_control_mv: 1_800,
            width_ticks: LINE_TICKS,
            ..SpotGenerator::default()
        };
        let window = spot.h_window(5 * LINE_TICKS, &timing, BLAK);
        assert_eq!(
            window,
            Window::new(5 * LINE_TICKS + derived::H_SYNC + 8_154, 6 * LINE_TICKS)
        );
    }

    #[test]
    fn a_spot_opens_and_closes_in_the_middle_of_a_line() {
        for lock in BOTH {
            let timing = SyncTiming::nominal(lock);
            let spot = SpotGenerator {
                h_control_mv: 3_600,
                v_control_mv: 3_000,
                width_ticks: LINE_TICKS,
                height_ticks: 10 * LINE_TICKS + 7,
            };
            let vertical = spot.v_window(0, &timing, BLAK);
            assert_ne!(vertical.start % LINE_TICKS, 0);
            let mut total = 0;
            for (line, segment) in lit(spot, timing) {
                // Each line lights exactly what both pulses cover.
                let expected = spot.h_window(line.start, &timing, BLAK).intersect(vertical);
                assert_eq!(segment, expected);
                if line.contains(vertical.start) {
                    assert_eq!(segment.start, vertical.start);
                }
                if line.contains(vertical.end) {
                    assert_eq!(segment.end, vertical.end);
                }
                total += u32::from(!segment.is_empty());
            }
            assert_eq!(total, 11);
        }
    }

    #[test]
    fn a_spot_at_the_bottom_is_cut_by_the_next_field() {
        for lock in BOTH {
            let timing = SyncTiming::nominal(lock);
            let spot = SpotGenerator {
                v_control_mv: 2_000,
                height_ticks: FREE_FIELD_TICKS / 4,
                ..SpotGenerator::default()
            };
            let window = spot.v_window(0, &timing, BLAK);
            assert_eq!(window.start, derived::V_SYNC + 2_288_889);
            assert_eq!(window.end, timing.field_ticks);
        }
    }

    #[test]
    fn a_wall_without_a_height_resistor_lights_every_line() {
        for lock in BOTH {
            let timing = SyncTiming::nominal(lock);
            let wall = SpotGenerator {
                h_control_mv: 2_700,
                v_control_mv: 2_700,
                width_ticks: 600,
                height_ticks: FREE_FIELD_TICKS,
            };
            for (line, segment) in lit(wall, timing) {
                // The free field ends inside its last line, before the wall.
                let whole = line.end <= timing.field_ticks;
                assert_eq!(segment.end - segment.start, if whole { 600 } else { 0 });
            }
        }
    }

    #[test]
    fn higher_voltage_is_a_shorter_delay() {
        let curve = DelayCurve::HORIZONTAL;
        assert_eq!(curve.delay(1_800), Some(8_154));
        assert_eq!(curve.delay(1_850), Some(7_973));
        assert_eq!(curve.delay(3_600), Some(746));
        for curve in [Curves::BLAK, Curves::BK12]
            .into_iter()
            .flat_map(|board| [board.horizontal, board.vertical])
        {
            let mut previous = u64::MAX;
            for delay in (0..=4_900).map_while(|mv| curve.delay(mv)) {
                assert!(delay <= previous);
                previous = delay;
            }
        }
    }

    #[test]
    fn the_curve_covers_the_ranges_of_the_prototype() {
        // US patent 3,728,480: 9 to 57 µs and 1.5 to 15.5 ms, from the start
        // of sync, for the voltages the production manual prints.
        let at = |curve: DelayCurve, sync, mv| sync + curve.delay(mv).unwrap();
        let near = |ticks: u64, ns, slack| ticks.abs_diff(nanoseconds(ns)) < nanoseconds(slack);
        let horizontal = |mv| at(DelayCurve::HORIZONTAL, derived::H_SYNC, mv);
        let vertical = |mv| at(DelayCurve::VERTICAL, derived::V_SYNC, mv);
        assert!(near(horizontal(3_600), 9_000, 3_000));
        assert!(near(horizontal(1_800), 57_000, 3_000));
        assert!(near(vertical(4_000), 1_500_000, 1_000_000));
        assert!(near(vertical(2_000), 15_500_000, 1_000_000));
    }

    #[test]
    fn the_knob_range_of_bk12_spans_the_same_places() {
        use derived::bk12;
        // One step of the rounded voltage moves the edge by less than this.
        for (blak, new, ends, slack) in [
            (
                Curves::BLAK.horizontal,
                Curves::BK12.horizontal,
                [(3_600, bk12::LEFT_MV), (1_800, bk12::RIGHT_MV)],
                nanoseconds(300),
            ),
            (
                Curves::BLAK.vertical,
                Curves::BK12.vertical,
                [(4_000, bk12::TOP_MV), (2_000, bk12::BOTTOM_MV)],
                nanoseconds(80_000),
            ),
        ] {
            for (before, now) in ends {
                let (before, now) = (blak.delay(before).unwrap(), new.delay(now).unwrap());
                assert!(before.abs_diff(now) < slack, "{before} {now}");
            }
        }
    }

    #[test]
    fn a_control_outside_the_range_puts_the_spot_off_the_picture() {
        let timing = SyncTiming::nominal(VerticalLock::Locked);
        let spot = |h_control_mv, v_control_mv| SpotGenerator {
            h_control_mv,
            v_control_mv,
            width_ticks: 700,
            height_ticks: 200_000,
        };
        for (h, v, seen) in [
            (2_700, 3_000, true),
            (0, 3_000, false),
            (3_800, 3_000, false),
            (u16::MAX, 3_000, false),
            (2_700, 0, false),
            (2_700, 4_100, false),
        ] {
            let spot = spot(h, v);
            let lit = !spot.h_window(0, &timing, BLAK).is_empty()
                && !spot.v_window(0, &timing, BLAK).is_empty();
            assert_eq!(lit, seen, "{h} {v}");
        }
    }

    #[test]
    fn spot_masks_follow_the_array_order() {
        for (index, spot) in SpotId::ALL.into_iter().enumerate() {
            assert_eq!(spot.index(), index);
            assert_eq!(spot.mask(), 1 << index);
        }
    }
}
