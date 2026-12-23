// SPDX-License-Identifier: MPL-2.0
//! XG-1 mechanical trigger and optical signal (controller peripherals §2).
//!
//! Raster timestamps are absolute color-clock ticks so an odd-clock sensor
//! edge remains observable. The connector presents the sensor on pin 6.

use top_state::{StateError, pod_struct};

/// 17 CPU cycles.
const PULSE_CLOCKS: u64 = 34;
/// From the aimed color clock to the calibrated capture point.
const LATCH_CLOCKS: u64 = 43;
/// U-3379: compares light/289 against 104/289 in squared brightness units.
const THRESHOLD: u32 = 104;
/// The sum just under the threshold, then every pixel of a bright center row.
const MAX_LIGHT: u32 = THRESHOLD - 1 + 2 * 4 * 17 * 17;
const ROW_WEIGHTS: [u32; 3] = [1, 2, 1];

/// Host-held aim and trigger contact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Xg1Levels {
    aim: Option<[u8; 2]>,
    trigger: bool,
}

pod_struct!(Xg1Levels {
    1 => aim: Option<[u8; 2]>,
    2 => trigger: bool,
});

fn aim_axis(input: i32, limit: i32, scale: i32) -> u8 {
    u8::try_from(((128 << 16) + 32768 + scale * input.clamp(-limit, limit)) >> 16)
        .unwrap_or_default()
}

impl Xg1Levels {
    /// Pointing away from the screen with the trigger released.
    pub const RELEASED: Self = Self {
        aim: None,
        trigger: false,
    };

    /// Columns the sensor can aim at, in GTIA color clocks.
    pub const COLUMNS: core::ops::RangeInclusive<u8> = 34..=222;
    /// Rows the sensor can aim at, in physical scanlines. The sampled window
    /// is centered three lines lower.
    pub const ROWS: core::ops::RangeInclusive<u8> = 8..=248;

    /// Aim at a color clock and scanline, or None for off-screen aim. Refuse
    /// a point outside the reference range.
    #[must_use]
    pub fn new(aim: Option<[u8; 2]>, trigger: bool) -> Option<Self> {
        let levels = Self { aim, trigger };
        levels.valid().then_some(levels)
    }

    /// The aim of normalized signed Q16 inputs, clamped to the range.
    #[must_use]
    pub fn aim_from_axes([x, y]: [i32; 2]) -> [u8; 2] {
        [aim_axis(x, 65536, 94), aim_axis(y, 41831, 188)]
    }

    #[must_use]
    pub const fn aim(self) -> Option<[u8; 2]> {
        self.aim
    }

    pub(crate) fn valid(self) -> bool {
        self.aim
            .is_none_or(|[x, y]| Self::COLUMNS.contains(&x) && Self::ROWS.contains(&y))
    }
}

/// Where one rendered color clock lies on the raster.
#[derive(Clone, Copy, Debug)]
pub struct SensorClock {
    /// Absolute color-clock tick of the start of its line.
    pub line_start: u64,
    /// Physical scanline.
    pub scanline: u16,
    /// Color clock on the line.
    pub x: u8,
}

/// Partial optical sum, per-field latch, and pulse continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Xg1Sensor {
    light: u32,
    qualified: bool,
    low: bool,
    next_edge: Option<u64>,
}

pod_struct!(Xg1Sensor {
    1 => light: u32,
    2 => qualified: bool,
    3 => low: bool,
    4 => next_edge: Option<u64>,
});

impl Xg1Sensor {
    /// Dark, with no pulse pending.
    pub const IDLE: Self = Self {
        light: 0,
        qualified: false,
        low: false,
        next_edge: None,
    };

    /// Forget the light seen at an earlier aim.
    pub fn retarget(&mut self) {
        if !self.qualified {
            self.light = 0;
        }
    }

    /// Start collecting light for a new field. A pending pulse may cross the boundary.
    pub fn begin_field(&mut self) {
        self.light = 0;
        self.qualified = false;
    }

    /// Consume one rendered color clock.
    ///
    /// Call in raster order for at least the aimed clock and the one before
    /// it. `luma` holds the two hires halves. Blanking supplies zeros.
    pub fn observe(&mut self, [aim_x, aim_y]: [u8; 2], at: SensorClock, luma: [u8; 2], hue: u8) {
        if self.qualified {
            return;
        }
        let row = i32::from(at.scanline) - i32::from(aim_y) - 2;
        let Some(&row_weight) = usize::try_from(row)
            .ok()
            .and_then(|row| ROW_WEIGHTS.get(row))
        else {
            return;
        };
        let brightness = luma.map(|luma| {
            let level = u32::from(luma & 15) + 2 * u32::from(hue & 15 != 0);
            level * level
        });
        // The three pixels are the second half of the preceding clock and
        // both halves of the aimed one.
        let last = at.x == aim_x;
        let light = if last {
            2 * brightness[0] + brightness[1]
        } else if at.x + 1 == aim_x {
            brightness[1]
        } else {
            return;
        };
        // The visible picture spans color clocks 34 to 221.
        if (34..222).contains(&at.x) {
            self.light += row_weight * light;
        }
        if last && self.light >= THRESHOLD {
            // Absolute time naturally carries the clock into the next line or field.
            self.next_edge = at.line_start.checked_add(u64::from(aim_x) + LATCH_CLOCKS);
            self.qualified = true;
        }
    }

    /// Apply optical edges through the given absolute color-clock tick.
    pub fn advance_to(&mut self, now: u64) {
        while let Some(edge) = self.next_edge.filter(|&edge| edge <= now) {
            self.low = !self.low;
            self.next_edge = if self.low {
                edge.checked_add(PULSE_CLOCKS)
            } else {
                None
            };
        }
    }

    /// Whether the open sensor output pulls pin 6 low.
    #[must_use]
    pub const fn low(self) -> bool {
        self.low
    }

    #[must_use]
    pub const fn next_deadline(self) -> Option<u64> {
        self.next_edge
    }

    /// Refuse a continuation that no light sequence can reach.
    ///
    /// # Errors
    ///
    /// Refuses an excessive sum or a pulse without an end.
    pub const fn validate(self) -> Result<(), StateError> {
        if self.light > MAX_LIGHT || (self.low && self.next_edge.is_none()) {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }
}

/// XG-1 on one controller jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Xg1 {
    pub levels: Xg1Levels,
    pub sensor: Xg1Sensor,
}

impl Xg1 {
    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        0b1110 | self.levels.trigger as u8
    }

    #[must_use]
    pub const fn trigger_level(self) -> bool {
        !self.sensor.low
    }
}
