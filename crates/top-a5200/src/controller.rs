// SPDX-License-Identifier: MPL-2.0
//! Controller jacks and the drive they put on the pot lines (notes 6–10 of
//! the `top_core::a5200` header, ADR-0036 §3 and §6).
//!
//! POKEY integrates charge once per input clock, at phi2. A change of
//! drive between two input clocks splits that step at its timestamp: the
//! old drive holds up to the change and the new one from there. The board
//! hands POKEY the mean rate of that single step and restores the plain
//! rate after the clock.

use top_pokey::PotInput;
use top_state::Pod;

use crate::{COLOUR_TICKS, SLOT_TICKS, board::Config};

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

impl Config {
    /// The device on a zero-based jack. Jacks the board lacks are empty.
    #[must_use]
    pub fn device(self, port: usize) -> Device {
        match self.jacks.get(port) {
            Some(&device) if port < self.model.ports() => device,
            _ => Device::Disconnected,
        }
    }

    /// The identity bytes for the four jacks, two bits each with jack 1
    /// lowest. The first names the board signals, where an adapter counts as
    /// a CX52. The second names the adapters and is zero without one.
    #[must_use]
    pub fn jack_identity(self) -> [u8; 2] {
        (0..4).fold([0; 2], |[signals, adapters], port| {
            let device = self.device(port);
            let signal = if device.is_stick() {
                Device::Cx52
            } else {
                device
            };
            [
                signals | (signal as u8) << (2 * port),
                adapters | device.adapter_code() << (2 * port),
            ]
        })
    }
}

/// The present drive of the eight lines, plus the part of the open input
/// clock that earlier drives already cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PotDrive {
    /// Charge units per input clock on each line.
    #[id(1)]
    pub rate: [u32; 8],
    /// Rate times ticks held in the open input clock before `done`.
    #[id(2)]
    pub partial: [u64; 8],
    /// Ticks of the open input clock that `partial` covers.
    #[id(3)]
    pub done: u8,
}

impl PotDrive {
    pub const OFF: Self = Self {
        rate: [0; 8],
        partial: [0; 8],
        done: 0,
    };

    #[must_use]
    pub const fn has_split(&self) -> bool {
        self.done != 0
    }

    #[must_use]
    pub fn valid(&self, config: Config, pads: &[Pad; 4], consol: Option<u8>) -> bool {
        u64::from(self.done) < SLOT_TICKS
            && self.rate == pot_rates(config, pads, consol)
            && self
                .partial
                .iter()
                // No line charges faster than the whole threshold per clock.
                .all(|&sum| sum <= (1_u64 << 30) * u64::from(self.done))
    }
}

/// Ticks from the latest POKEY input clock to `at`. Input clocks fall one
/// colour clock into each slot.
#[must_use]
pub const fn since_input_clock(at: u64) -> u8 {
    let [ticks, ..] = ((at % SLOT_TICKS + COLOUR_TICKS) % SLOT_TICKS).to_le_bytes();
    ticks
}

/// The charge rate of every line for these pins. `CONSOL[2]` feeds the
/// stick pots. The Trak-Ball always ramps and the same bit passes its
/// motion through; low leaves the calibration reference.
#[must_use]
pub fn pot_rates(config: Config, pads: &[Pad; 4], consol: Option<u8>) -> [u32; 8] {
    let supply = consol.unwrap_or(0) & 4 != 0;
    core::array::from_fn(|line| {
        let (port, axis) = (line / 2, line % 2);
        let pad = &pads[port];
        match config.device(port) {
            Device::Trackball => {
                let motion = if supply { pad.motion[axis] } else { 0 };
                charge_rate(cx53_count(motion))
            }
            device if device.is_stick() && supply => charge_rate(cx52_count(pad.axes[axis])),
            _ => 0,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Model;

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

    #[test]
    fn a_two_port_board_has_no_device_on_jacks_three_and_four() {
        let config = Config {
            model: Model::UniversalTwoPort,
            jacks: [Device::Trackball; 4],
            ..Config::default()
        };
        assert_eq!(config.device(1), Device::Trackball);
        assert_eq!(config.device(2), Device::Disconnected);
        assert_eq!(config.jack_identity(), [0b1010, 0]);
    }

    #[test]
    fn adapters_identify_as_a_cx52_plus_their_own_code() {
        let config = Config {
            jacks: [
                Device::Cx52,
                Device::Wico,
                Device::Masterplay,
                Device::Disconnected,
            ],
            ..Config::default()
        };
        assert_eq!(config.jack_identity(), [0b01_01_01, 0b10_01_00]);
    }
}
