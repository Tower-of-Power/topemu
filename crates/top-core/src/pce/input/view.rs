// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free controller probe: pins, tap position and each device's
//! transaction state.

use top_time::Time;

use super::{Input, PceButtons, PceDevice, PceTurbo, port::SlotState};
use crate::{System, pce::Pce};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceMouseView {
    /// Movement not yet put on the wire, right and down positive.
    pub pending: [i32; 2],
    /// The latched X and Y wire bytes.
    pub packet: [u8; 2],
    /// Position in the packet. Four is exhausted.
    pub nibble: u8,
    pub latched: Option<Time>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceSlotView {
    pub device: PceDevice,
    /// SEL in bit 0 and CLR in bit 1, as this device sees them.
    pub lines: u8,
    /// D3–D0 the device drives now.
    pub data: u8,
    pub held: PceButtons,
    pub turbo: [PceTurbo; 2],
    pub turbo_counter: u8,
    /// The raw Pad 3 wiring or Pad 6 mode switch position.
    pub switch: u8,
    /// The Pad 6 is in its extra-button phase.
    pub alternate: bool,
    pub mouse: Option<PceMouseView>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceControllerView {
    /// SEL in bit 0 and CLR in bit 1, as the console drives them.
    pub pins: u8,
    /// With a tap fitted, the selected child 1–5 or zero for none.
    pub tap: Option<u8>,
    pub slots: [PceSlotView; 5],
}

fn slot_view(slot: &SlotState) -> PceSlotView {
    let device = slot.device();
    let [x, y] = slot.packet.to_be_bytes();
    PceSlotView {
        device,
        lines: slot.lines,
        data: slot.nibble_out(),
        held: PceButtons(slot.pressed),
        turbo: [slot.turbo_one, slot.turbo_two]
            .map(|code| PceTurbo::from_code(code).unwrap_or_default()),
        turbo_counter: slot.counter,
        switch: slot.switch,
        alternate: slot.alternate,
        mouse: (device == PceDevice::Mouse).then(|| PceMouseView {
            pending: [slot.motion_x, slot.motion_y],
            packet: [x, y],
            nibble: slot.nibble,
            latched: slot.latched.map(Time::pce),
        }),
    }
}

impl System<Pce> {
    #[must_use]
    pub fn pce_controllers(&self) -> PceControllerView {
        match &self.machine.sys.devices.input {
            Input::Pad(pad) => {
                // The CORE1 pad reports as a plain pad with no switches.
                let mut slots = [SlotState::default(); 5];
                slots[0] = SlotState {
                    kind: PceDevice::Pad as u8,
                    lines: pad.pins,
                    pressed: u16::from(pad.pressed),
                    ..SlotState::default()
                };
                PceControllerView {
                    pins: pad.pins,
                    tap: None,
                    slots: slots.each_ref().map(slot_view),
                }
            }
            Input::Port(port) => PceControllerView {
                pins: port.pins,
                tap: port.is_tap().then_some(port.selected),
                slots: port.slots.each_ref().map(slot_view),
            },
        }
    }
}
