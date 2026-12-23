// SPDX-License-Identifier: MPL-2.0
//! The devices on a controller jack, their levels and their pot transfer
//! (notes 6–10 of the `top_core::a5200` header, ADR-0036 §3 and §6).

use top_pokey::PotInput;
use top_state::Pod;

/// What is plugged into one jack, fixed at cold entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Device {
    /// Open pot lines, no keys and an idle trigger.
    Disconnected = 0,
    /// The stock analog joystick with its keypad.
    #[default]
    Cx52 = 1,
    /// The CX53 Trak-Ball, with the same keypad and buttons.
    Trackball = 2,
    /// Wico Command Control: an analog stick with the CX52's board signals.
    Wico = 3,
    /// Masterplay with a digital joystick: the CX52's board signals with
    /// three positions per axis (U-1950).
    Masterplay = 4,
}

impl Device {
    /// Whether the jack's pots follow a stick on the `CONSOL[2]` supply.
    #[must_use]
    pub const fn is_stick(self) -> bool {
        matches!(self, Self::Cx52 | Self::Wico | Self::Masterplay)
    }

    /// Whether the device can put these guest positions on its pot lines. A
    /// digital stick has its two ends, 0 and 255, and the centre, 128.
    #[must_use]
    pub const fn produces(self, axes: [u8; 2]) -> bool {
        let [x, y] = axes;
        !matches!(self, Self::Masterplay)
            || (matches!(x, 0 | 128 | 255) && matches!(y, 0 | 128 | 255))
    }

    /// The adapter in front of the CX52 signals, as two identity bits.
    #[must_use]
    pub const fn adapter_code(self) -> u8 {
        match self {
            Self::Wico => 1,
            Self::Masterplay => 2,
            Self::Disconnected | Self::Cx52 | Self::Trackball => 0,
        }
    }
}

/// The levels for one physical jack, in the guest input encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controller {
    /// Zero-based physical jack.
    pub port: u8,
    /// Stick position. A Trak-Ball jack ignores it.
    pub axes: [u8; 2],
    /// Key bits in keypad row order as specified by `top_host_api::a5200`.
    pub keys: u16,
    pub lower_fire: bool,
    pub upper_fire: bool,
}

/// The levels a jack holds between reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Pad {
    #[id(1)]
    pub axes: [u8; 2],
    #[id(2)]
    pub keys: u16,
    #[id(3)]
    pub lower_fire: bool,
    #[id(4)]
    pub upper_fire: bool,
    /// The latest CX53 motion report.
    #[id(5)]
    pub motion: [i16; 2],
}

impl Pad {
    pub const EMPTY: Self = Self {
        axes: [128; 2],
        keys: 0,
        lower_fire: false,
        upper_fire: false,
        motion: [0; 2],
    };
}

/// The rate that latches `count` in a slow scan.
#[must_use]
pub fn charge_rate(count: u32) -> u32 {
    match PotInput::from_position(count << 16) {
        PotInput::Charge(rate) => rate,
        _ => 0,
    }
}

/// Guest position 0–255 across the stick's 1–227 counts, rounded to nearest.
#[must_use]
pub fn cx52_count(position: u8) -> u32 {
    1 + (u32::from(position) * 226 + 127) / 255
}

/// One motion unit moves the target one count from its centre, within the
/// circuit's range (U-1949).
#[must_use]
pub fn cx53_count(motion: i16) -> u32 {
    (114 + i32::from(motion)).clamp(38, 189).unsigned_abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digital_stick_has_three_positions_per_axis() {
        assert!(Device::Masterplay.produces([0, 255]));
        assert!(Device::Masterplay.produces([128, 128]));
        assert!(!Device::Masterplay.produces([1, 128]));
        assert!(Device::Cx52.produces([1, 254]));
    }

    /// Notes 8 and 9 of the board header.
    #[test]
    fn device_positions_map_to_their_counts() {
        assert_eq!([0, 128, 255].map(cx52_count), [1, 114, 227]);
        assert_eq!([-200, 0, 200].map(cx53_count), [38, 114, 189]);
    }
}
