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
//! 2. The production delay curve is not published. [`DelayCurve`] is linear
//!    between two end points taken from the prototype ranges of US patent
//!    3,728,480 (9 to 57 µs, 1.5 to 15.5 ms). This is provisional: U-4242.
//! 3. Width and height are factory trimmers with no printed nominal value;
//!    the defaults in [`crate::profile`] are RC estimates (U-4242).
//! 4. The wall is the same module with no resistor of its own in the
//!    height network. Its height pulse then never ends before the next
//!    field starts it again, and the wall is lit from top to bottom. A card
//!    that links pin 10 puts 120 kΩ there and gets a short wall.
//! 5. A pulse still running at the next sync edge is cut there: a spot
//!    does not continue on the left of the next line, nor at the top of the
//!    next field. This is a choice of the model. What a running
//!    one-shot does when its delay stage is triggered again is part of
//!    U-4242.
//! 6. Module pin 8 is a disable input: the crowbar pulls it low and the
//!    spot vanishes.

use crate::timing::{SyncTiming, Window, nanoseconds};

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
    /// Lowest control voltage of the range, in millivolts (longest delay).
    pub low_mv: u16,
    /// Highest control voltage of the range, in millivolts (shortest delay).
    pub high_mv: u16,
    /// Delay at `low_mv`, in ticks.
    pub long_ticks: u64,
    /// Delay at `high_mv`, in ticks.
    pub short_ticks: u64,
}

impl DelayCurve {
    /// Provisional horizontal curve: 1.8 V gives 57 µs, 3.6 V gives 9 µs.
    pub const HORIZONTAL: Self = Self {
        low_mv: 1_800,
        high_mv: 3_600,
        long_ticks: nanoseconds(57_000),
        short_ticks: nanoseconds(9_000),
    };

    /// Provisional vertical curve: 2 V gives 15.5 ms, 4 V gives 1.5 ms.
    pub const VERTICAL: Self = Self {
        low_mv: 2_000,
        high_mv: 4_000,
        long_ticks: nanoseconds(15_500_000),
        short_ticks: nanoseconds(1_500_000),
    };

    /// Delay for a control voltage. Voltages outside the range take the
    /// nearest end; the real module keeps moving a little further, which
    /// the derived table of plan ticket T11 will carry (U-4242).
    #[must_use]
    pub fn delay(&self, control_mv: u16) -> u64 {
        if self.high_mv <= self.low_mv || self.long_ticks < self.short_ticks {
            return self.long_ticks;
        }
        let mv = control_mv.clamp(self.low_mv, self.high_mv);
        let above = u64::from(mv - self.low_mv);
        let span = u64::from(self.high_mv - self.low_mv);
        self.long_ticks - (self.long_ticks - self.short_ticks) * above / span
    }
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
    pub fn h_window(&self, line_start: u64, timing: &SyncTiming) -> Window {
        let delay = DelayCurve::HORIZONTAL.delay(self.h_control_mv);
        let start = line_start + delay;
        Window::new(start, start + self.width_ticks)
            .intersect(Window::new(line_start, line_start + timing.line_ticks))
    }

    /// The vertical pulse of the field that starts at `field_start`. A
    /// height pulse at least a field long is started again before it ends,
    /// so it covers the whole field.
    #[must_use]
    pub fn v_window(&self, field_start: u64, timing: &SyncTiming) -> Window {
        if self.height_ticks >= timing.field_ticks {
            return Window::new(field_start, field_start + timing.field_ticks);
        }
        let delay = DelayCurve::VERTICAL.delay(self.v_control_mv);
        let start = field_start + delay;
        Window::new(start, start + self.height_ticks)
            .intersect(Window::new(field_start, field_start + timing.field_ticks))
    }

    /// The lit part of one line: the horizontal pulse cut by the vertical
    /// pulse. The vertical pulse is in continuous time, so it can open or
    /// close in the middle of a line.
    #[must_use]
    pub fn segment(&self, line_start: u64, field_start: u64, timing: &SyncTiming) -> Window {
        self.h_window(line_start, timing)
            .intersect(self.v_window(field_start, timing))
    }
}

#[cfg(test)]
mod tests {
    use super::{DelayCurve, SpotGenerator, SpotId};
    use crate::timing::{Beam, FREE_FIELD_TICKS, LINE_TICKS, SyncTiming, VerticalLock, Window};

    const BOTH: [VerticalLock; 2] = [VerticalLock::Locked, VerticalLock::Free];

    /// Every line of the first field with the segment `spot` lights on it.
    fn lit(spot: SpotGenerator, timing: SyncTiming) -> impl Iterator<Item = (Window, Window)> {
        let mut beam = Beam::COLD;
        core::iter::from_fn(move || {
            (beam.field_start == 0).then(|| {
                let line = beam.line(&timing);
                let segment = spot.segment(beam.line_start, beam.field_start, &timing);
                beam.advance(&timing);
                (line, segment)
            })
        })
    }

    #[test]
    fn a_spot_running_past_the_line_is_cut_at_its_end() {
        let timing = SyncTiming::nominal(VerticalLock::Locked);
        let spot = SpotGenerator {
            h_control_mv: DelayCurve::HORIZONTAL.low_mv,
            width_ticks: LINE_TICKS,
            ..SpotGenerator::default()
        };
        let window = spot.h_window(5 * LINE_TICKS, &timing);
        assert_eq!(
            window,
            Window::new(
                5 * LINE_TICKS + DelayCurve::HORIZONTAL.long_ticks,
                6 * LINE_TICKS
            )
        );
    }

    #[test]
    fn a_spot_opens_and_closes_in_the_middle_of_a_line() {
        for lock in BOTH {
            let timing = SyncTiming::nominal(lock);
            let spot = SpotGenerator {
                h_control_mv: DelayCurve::HORIZONTAL.high_mv,
                v_control_mv: 3_000,
                width_ticks: LINE_TICKS,
                height_ticks: 10 * LINE_TICKS + 7,
            };
            let vertical = spot.v_window(0, &timing);
            assert_ne!(vertical.start % LINE_TICKS, 0);
            let mut total = 0;
            for (line, segment) in lit(spot, timing) {
                // Each line lights exactly what both pulses cover.
                let expected = spot.h_window(line.start, &timing).intersect(vertical);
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
                v_control_mv: DelayCurve::VERTICAL.low_mv,
                height_ticks: FREE_FIELD_TICKS / 8,
                ..SpotGenerator::default()
            };
            let window = spot.v_window(0, &timing);
            assert_eq!(window.start, DelayCurve::VERTICAL.long_ticks);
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
        assert_eq!(curve.delay(1_800), curve.long_ticks);
        assert_eq!(curve.delay(3_600), curve.short_ticks);
        assert!(curve.delay(3_000) < curve.delay(2_000));
        assert_eq!(curve.delay(0), curve.long_ticks);
        assert_eq!(curve.delay(u16::MAX), curve.short_ticks);
    }

    #[test]
    fn spot_masks_follow_the_array_order() {
        for (index, spot) in SpotId::ALL.into_iter().enumerate() {
            assert_eq!(spot.index(), index);
            assert_eq!(spot.mask(), 1 << index);
        }
    }
}
