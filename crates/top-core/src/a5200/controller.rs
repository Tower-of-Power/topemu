// SPDX-License-Identifier: MPL-2.0
//! Controller jacks and the drive they put on the pot lines (board notes
//! 6–10, ADR-0036 §3 and §6). The devices are in `top_a5200::controller`.
//!
//! POKEY integrates charge once per input clock, at phi2. A change of
//! drive between two input clocks splits that step at its timestamp: the
//! old drive holds up to the change and the new one from there. The board
//! hands POKEY the mean rate of that single step and restores the plain
//! rate after the clock.

pub use top_a5200::controller::Device;
use top_a5200::controller::{Pad, charge_rate, cx52_count, cx53_count};
use top_pokey::PotInput;
use top_state::Pod;

use super::{COLOUR_TICKS, Config, Machine, SLOT_TICKS};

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
