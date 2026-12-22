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

use super::state::Pad;
use super::{COLOUR_TICKS, Config, Machine, SLOT_TICKS};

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
    pub(super) const fn produces(self, axes: [u8; 2]) -> bool {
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
    pub(super) fn device(self, port: usize) -> Device {
        match self.jacks.get(port) {
            Some(&device) if port < self.model.ports() => device,
            _ => Device::Disconnected,
        }
    }

    /// The identity bytes for the four jacks, two bits each with jack 1
    /// lowest. The first names the board signals, where an adapter counts as
    /// a CX52. The second names the adapters and is zero without one.
    pub(super) fn jack_identity(self) -> [u8; 2] {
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
pub(super) struct PotDrive {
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
    pub(super) const OFF: Self = Self {
        rate: [0; 8],
        partial: [0; 8],
        done: 0,
    };

    pub(super) const fn has_split(&self) -> bool {
        self.done != 0
    }

    pub(super) fn valid(&self, config: Config, pads: &[Pad; 4], consol: Option<u8>) -> bool {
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
pub(super) const fn since_input_clock(at: u64) -> u8 {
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

impl Machine {
    /// Take the pins as they are now, `elapsed` ticks after the latest
    /// input clock. A register write passes zero because it follows the
    /// clock of its own slot.
    pub(super) fn drive_pots(&mut self, elapsed: u8) {
        let rates = pot_rates(self.params.config, &self.board.pads, self.board.consol);
        let drive = &mut self.board.drive;
        if rates == drive.rate {
            return;
        }
        let elapsed = elapsed.max(drive.done);
        let held = u64::from(elapsed - drive.done);
        for (sum, rate) in drive.partial.iter_mut().zip(drive.rate) {
            *sum += u64::from(rate) * held;
        }
        drive.done = elapsed;
        drive.rate = rates;
        self.apply_pot_drive();
    }

    /// Close a split step, right after the input clock that integrated it.
    pub(super) fn settle_pots(&mut self) {
        if self.board.drive.done != 0 {
            self.board.drive.done = 0;
            self.board.drive.partial = [0; 8];
            self.apply_pot_drive();
        }
    }

    fn apply_pot_drive(&mut self) {
        let drive = &self.board.drive;
        let rest = SLOT_TICKS - u64::from(drive.done);
        let inputs = core::array::from_fn(|line| {
            let mean = (drive.partial[line] + u64::from(drive.rate[line]) * rest) / SLOT_TICKS;
            PotInput::Charge(u32::try_from(mean).unwrap_or(u32::MAX))
        });
        self.pokey.set_pot_inputs(inputs);
    }
}
