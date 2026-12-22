// SPDX-License-Identifier: MPL-2.0
//! Controller jacks and the drive they put on the pot lines (board notes
//! 6–10, ADR-0036 §3 and §6).
//!
//! POKEY integrates charge once per input clock, at phi2. A change of
//! drive between two input clocks splits that step at its timestamp: the
//! old drive holds up to the change and the new one from there. The board
//! hands POKEY the mean rate of that single step and restores the plain
//! rate after the clock.

use top_pokey::PotInput;
use top_state::Pod;

use crate::{COLOUR_TICKS, SLOT_TICKS, board::Config};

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

    /// The key contact and the modifier line at one keypad scan code (board
    /// note 7).
    #[inline]
    #[must_use]
    pub const fn scan(self, code: u8) -> (bool, bool) {
        let key = (code >> 1) & 15;
        (
            key != 0 && self.keys & (1 << (15 - key)) != 0,
            self.upper_fire,
        )
    }
}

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
    const fn is_stick(self) -> bool {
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
    const fn adapter_code(self) -> u8 {
        match self {
            Self::Wico => 1,
            Self::Masterplay => 2,
            Self::Disconnected | Self::Cx52 | Self::Trackball => 0,
        }
    }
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
    rate: [u32; 8],
    /// Rate times ticks held in the open input clock before `done`.
    #[id(2)]
    partial: [u64; 8],
    /// Ticks of the open input clock that `partial` covers.
    #[id(3)]
    done: u8,
}

impl PotDrive {
    pub const OFF: Self = Self {
        rate: [0; 8],
        partial: [0; 8],
        done: 0,
    };

    /// Whether the open input clock is split at a change of drive.
    #[must_use]
    #[inline]
    pub const fn has_split(&self) -> bool {
        self.done != 0
    }

    /// Whether this drive can follow from these pins.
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

    /// Take the pins as they are now, `elapsed` ticks after the latest
    /// input clock. A register write passes zero because it follows the
    /// clock of its own slot. Returns whether [`inputs`](Self::inputs) changed.
    pub fn drive(
        &mut self,
        config: Config,
        pads: &[Pad; 4],
        consol: Option<u8>,
        elapsed: u8,
    ) -> bool {
        let rates = pot_rates(config, pads, consol);
        if rates == self.rate {
            return false;
        }
        let elapsed = elapsed.max(self.done);
        let held = u64::from(elapsed - self.done);
        for (sum, rate) in self.partial.iter_mut().zip(self.rate) {
            *sum += u64::from(rate) * held;
        }
        self.done = elapsed;
        self.rate = rates;
        true
    }

    /// Close a split step, right after the input clock that integrated it.
    /// Returns whether [`inputs`](Self::inputs) changed.
    #[inline]
    pub fn settle(&mut self) -> bool {
        if self.done == 0 {
            return false;
        }
        self.done = 0;
        self.partial = [0; 8];
        true
    }

    /// The mean charge of each line over the open input clock.
    #[must_use]
    pub fn inputs(&self) -> [PotInput; 8] {
        let rest = SLOT_TICKS - u64::from(self.done);
        core::array::from_fn(|line| {
            let mean = (self.partial[line] + u64::from(self.rate[line]) * rest) / SLOT_TICKS;
            PotInput::Charge(u32::try_from(mean).unwrap_or(u32::MAX))
        })
    }
}

/// Ticks from the latest POKEY input clock to `at`. Input clocks fall one
/// colour clock into each slot.
#[must_use]
pub const fn since_input_clock(at: u64) -> u8 {
    let [ticks, ..] = ((at % SLOT_TICKS + COLOUR_TICKS) % SLOT_TICKS).to_le_bytes();
    ticks
}

/// The rate that latches `count` in a slow scan.
fn charge_rate(count: u32) -> u32 {
    match PotInput::from_position(count << 16) {
        PotInput::Charge(rate) => rate,
        _ => 0,
    }
}

/// Guest position 0–255 across the stick's 1–227 counts, rounded to nearest.
fn cx52_count(position: u8) -> u32 {
    1 + (u32::from(position) * 226 + 127) / 255
}

/// One motion unit moves the target one count from its centre, within the
/// circuit's range (U-1949).
fn cx53_count(motion: i16) -> u32 {
    (114 + i32::from(motion)).clamp(38, 189).unsigned_abs()
}

/// The charge rate of every line for these pins. `CONSOL[2]` feeds the
/// stick pots. The Trak-Ball always ramps and the same bit passes its
/// motion through; low leaves the calibration reference.
fn pot_rates(config: Config, pads: &[Pad; 4], consol: Option<u8>) -> [u32; 8] {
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

    fn config(jacks: [Device; 4]) -> Config {
        Config {
            jacks,
            ..Config::default()
        }
    }

    #[test]
    fn a_digital_stick_has_three_positions_per_axis() {
        assert!(Device::Masterplay.produces([0, 255]));
        assert!(Device::Masterplay.produces([128, 128]));
        assert!(!Device::Masterplay.produces([1, 128]));
        assert!(Device::Cx52.produces([1, 254]));
    }

    #[test]
    fn a_two_port_board_has_no_device_on_jacks_three_and_four() {
        let mut config = config([Device::Trackball; 4]);
        config.model = Model::UniversalTwoPort;
        assert_eq!(config.device(1), Device::Trackball);
        assert_eq!(config.device(2), Device::Disconnected);
        assert_eq!(config.jack_identity(), [0b1010, 0]);
    }

    #[test]
    fn adapters_identify_as_a_cx52_plus_their_own_code() {
        let jacks = [
            Device::Cx52,
            Device::Wico,
            Device::Masterplay,
            Device::Disconnected,
        ];
        assert_eq!(config(jacks).jack_identity(), [0b01_01_01, 0b10_01_00]);
    }

    /// Board note 7: key 1 answers at code bits 4:1 = F, `#` at 1, and 0 has
    /// no contact because K0 decodes nothing.
    #[test]
    fn the_keypad_matrix_follows_the_scan_code() {
        let pad = Pad {
            keys: 1 | 1 << 14,
            upper_fire: true,
            ..Pad::EMPTY
        };
        assert_eq!(pad.scan(0x1e), (true, true));
        assert_eq!(pad.scan(0x02), (true, true));
        assert_eq!(pad.scan(0x1c), (false, true));
        assert_eq!(pad.scan(0x00), (false, true));
    }

    /// Board notes 8 and 9.
    #[test]
    fn device_positions_map_to_their_counts() {
        assert_eq!([0, 128, 255].map(cx52_count), [1, 114, 227]);
        assert_eq!([-200, 0, 200].map(cx53_count), [38, 114, 189]);
    }

    /// Half a slot at the old rate and half at the new one.
    #[test]
    fn a_split_step_averages_both_drives() {
        let config = config([Device::Cx52; 4]);
        let pads = [Pad::EMPTY; 4];
        let mut drive = PotDrive::OFF;
        assert!(drive.drive(config, &pads, Some(4), 45));
        assert!(!drive.drive(config, &pads, Some(4), 60));
        assert!(drive.has_split());
        assert!(drive.valid(config, &pads, Some(4)));
        let full = charge_rate(114);
        assert_eq!(drive.inputs(), [PotInput::Charge(full / 2); 8]);
        assert!(drive.settle());
        assert!(!drive.settle());
        assert_eq!(drive.inputs(), [PotInput::Charge(full); 8]);
    }
}
