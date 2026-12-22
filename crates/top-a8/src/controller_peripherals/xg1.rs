// SPDX-License-Identifier: MPL-2.0
//! XG-1 mechanical trigger and optical signal (controller peripherals §6).
//!
//! Raster timestamps are absolute color-clock ticks so an odd-clock sensor
//! edge remains observable. The connector presents the sensor on pin 6.

use top_state::pod_struct;

const PULSE_CLOCKS: u64 = 34;
const ROW_WEIGHTS: [u32; 3] = [1, 2, 1];

/// Aim, partial optical sum, per-field latch, and pulse continuation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Xg1State {
    aim: Option<[u16; 2]>,
    light: u32,
    qualified: bool,
    switch: bool,
    sensor_low: bool,
    next_edge: Option<u64>,
}

pod_struct!(Xg1State {
    1 => aim: Option<[u16; 2]>,
    2 => light: u32,
    3 => qualified: bool,
    4 => switch: bool,
    5 => sensor_low: bool,
    6 => next_edge: Option<u64>,
});

/// XG-1 on one controller jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Xg1(Xg1State);

impl Default for Xg1 {
    fn default() -> Self {
        Self(Xg1State {
            aim: Some([128, 128]),
            ..Xg1State::default()
        })
    }
}

fn aim_axis(input: i32, limit: i32, scale: i32) -> u16 {
    u16::try_from(((128 << 16) + 32768 + scale * input.clamp(-limit, limit)) >> 16)
        .unwrap_or_default()
}

impl Xg1 {
    /// Set normalized signed Q16 aim, or pass None for off-screen aim.
    pub fn set_aim(&mut self, aim: Option<[i32; 2]>) {
        let aim = aim.map(|[x, y]| [aim_axis(x, 65536, 94), aim_axis(y, 41831, 188)]);
        if self.0.aim != aim {
            self.0.aim = aim;
            self.0.light = 0;
        }
    }

    /// Set the mechanical contact independently of the sensor.
    pub fn set_trigger(&mut self, pressed: bool) {
        self.0.switch = pressed;
    }

    /// Start collecting light for a new field. A pending pulse may cross the boundary.
    pub fn begin_field(&mut self) {
        self.0.light = 0;
        self.0.qualified = false;
    }

    /// Consume one rendered row, once its last aperture pixel is available.
    ///
    /// Call in raster order. Supply the absolute color-clock tick of the row
    /// start, physical scanline number, and the contiguous GTIA colors
    /// starting at hires X=68. Missing samples and blanking contribute zero.
    pub fn observe_row(&mut self, line_start: u64, scanline: u16, colors: &[u8]) {
        let Some([x, y]) = self.0.aim.filter(|_| !self.0.qualified) else {
            return;
        };
        let row = i32::from(scanline) - i32::from(y) - 2;
        let Ok(row) = usize::try_from(row) else {
            return;
        };
        let Some(&weight) = ROW_WEIGHTS.get(row) else {
            return;
        };
        let center = 2 * usize::from(x);
        let light: u32 = [1, 2, 1]
            .into_iter()
            .zip(center.saturating_sub(1)..=center + 1)
            .filter(|&(_, pixel)| (68..444).contains(&pixel))
            .filter_map(|(weight, pixel)| {
                let color = *colors.get(pixel - 68)?;
                let brightness = u32::from(color & 15) + 2 * u32::from(color & 0xF0 != 0);
                Some(weight * brightness * brightness)
            })
            .sum();
        self.0.light += weight * light;
        // U-3379: compare light/289 against 104/289 in squared brightness units.
        if self.0.light >= 104 {
            // Absolute time naturally carries X + 43 into the next line or field.
            self.0.next_edge = line_start.checked_add(u64::from(x) + 43);
            self.0.qualified = true;
        }
    }

    /// Apply optical edges through the given absolute color-clock tick.
    pub fn advance_to(&mut self, now: u64) {
        while let Some(edge) = self.0.next_edge.filter(|&edge| edge <= now) {
            self.0.sensor_low = !self.0.sensor_low;
            self.0.next_edge = if self.0.sensor_low {
                edge.checked_add(PULSE_CLOCKS)
            } else {
                None
            };
        }
    }

    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        0b1110 | self.0.switch as u8
    }

    #[must_use]
    pub const fn trigger_level(self) -> bool {
        !self.0.sensor_low
    }

    #[must_use]
    pub const fn next_deadline(self) -> Option<u64> {
        self.0.next_edge
    }

    #[must_use]
    pub const fn state(self) -> Xg1State {
        self.0
    }

    #[must_use]
    pub const fn from_state(state: Xg1State) -> Self {
        Self(state)
    }
}
