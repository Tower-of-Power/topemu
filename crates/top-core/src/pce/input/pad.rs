// SPDX-License-Identifier: MPL-2.0
//! Pad and Avenue Pad line protocols (board notes 10 and 12).

use super::{PceButtons, PceDevice, PcePad3Switch, PcePad6Mode, PceTurbo, port::SlotState};

const SEL: u8 = 1;
const CLR: u8 = 2;

impl SlotState {
    fn six_button(&self, device: PceDevice) -> bool {
        matches!(device, PceDevice::AvenuePad6) && self.switch == PcePad6Mode::SixButton as u8
    }

    /// The buttons the wires see after the turbo gates and the Pad 3 wiring.
    pub(super) fn wired(&self, device: PceDevice) -> u16 {
        let mut pressed = self.pressed;
        for (switch, button) in [
            (self.turbo_one, PceButtons::I),
            (self.turbo_two, PceButtons::II),
        ] {
            let released = (switch == PceTurbo::Fast as u8 && self.counter & 2 != 0)
                || (switch == PceTurbo::Slow as u8 && self.counter & 4 != 0);
            if released {
                pressed &= !button;
            }
        }
        if matches!(device, PceDevice::AvenuePad3) && pressed & PceButtons::III != 0 {
            pressed |= if self.switch == PcePad3Switch::Run as u8 {
                PceButtons::RUN
            } else {
                PceButtons::SELECT
            };
        }
        pressed
    }

    /// D3–D0 for the current line levels, active low.
    pub(super) fn pad_nibble(&self, device: PceDevice) -> u8 {
        let six = self.six_button(device);
        if self.lines & CLR != 0 {
            return if six { 15 } else { 0 };
        }
        let extra = six && self.alternate;
        let [low, high] = self.wired(device).to_le_bytes();
        match (self.lines & SEL != 0, extra) {
            (true, true) => 0,
            (false, true) => !high & 15,
            (true, false) => !(low >> 4) & 15,
            (false, false) => !low & 15,
        }
    }

    /// One CLR rising edge delivered to this pad.
    pub(super) fn pad_clock(&mut self, device: PceDevice) {
        if self.turbo_one != PceTurbo::Off as u8 || self.turbo_two != PceTurbo::Off as u8 {
            self.counter = (self.counter + 1) & 7;
        }
        if self.six_button(device) {
            self.alternate = !self.alternate;
        }
    }
}
