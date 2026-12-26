// SPDX-License-Identifier: MPL-2.0
//! Jaguar host sampling: the pad's switches, Team Tap sockets, rotaries and
//! mice.
//!
//! The events are the ones `top_core::jag`'s controller ports take (`ports.rs`,
//! "Interface for implementers"). Directions, A, B, C, Option and Pause follow
//! the Jaguar binding layout; the twelve keypad keys on direct pads, rotaries
//! and Team Tap sockets travel through declared [`DeviceKeys`](top_host_api::DeviceKeys)
//! (`HostEventKind::Keys`, ADR-0067 step 12).

use top_host_api::{EventError, HostEvent, HostEventKind, Time, multitap_pad};

use super::{Binding, Button, Control, Input, Port, apply_change, pad_masks};

const STANDARD_PAD: u32 = 1;
const TEAM_TAP: u32 = 2;
const ROTARY: [u32; 2] = [3, 4];
const MICE: [u32; 3] = [5, 6, 7];

/// The controls of a Team Tap socket: the port's controller bindings, read
/// from the socket's own gamepad.
fn on_slot(control: Control, slot: u8) -> Option<Control> {
    match control {
        Control::Gamepad(_, button) => Some(Control::Gamepad(slot, button)),
        Control::Key(_) => None,
    }
}

impl Input {
    pub(super) fn latch_jaguar(
        &mut self,
        field: u64,
        cut: Time,
        devices: [Option<u32>; 2],
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        self.provider.poll(field, &mut |change| {
            apply_change(&mut self.pressed, change);
        });
        let suppress_keys = self.provider.typing_target().is_some() || self.keyboard_quick_only;
        let picking = self
            .declared
            .picking_controllers(&self.pressed, suppress_keys);
        let filtered;
        let pressed = if picking.is_empty() {
            &self.pressed
        } else {
            filtered = self
                .pressed
                .iter()
                .copied()
                .filter(|c| !c.slot().is_some_and(|slot| picking.contains(slot)))
                .collect();
            &filtered
        };
        let masks = pad_masks(&self.bindings, pressed, suppress_keys);
        let mouse = self.provider.mouse();
        let mut push = |kind| {
            push(HostEvent {
                at: Some(cut),
                kind,
            })
        };
        for (port, device) in [0, 1].into_iter().zip(devices) {
            let index = port as usize;
            let buttons = masks[index];
            let held = |button: Button| buttons & (1 << button as u8) != 0;
            let device = device.unwrap_or(STANDARD_PAD);
            if MICE.contains(&device) {
                // Left pulls A, B, C and Option; right pulls Pause. A pad's
                // A and B click too.
                let clicks =
                    mouse.buttons | u8::from(held(Button::A)) | u8::from(held(Button::B)) << 1;
                push(HostEventKind::Mouse {
                    port,
                    dx: i32::from(mouse.delta[0]),
                    dy: -i32::from(mouse.delta[1]),
                    buttons: clicks,
                })?;
                continue;
            }
            let rotary = ROTARY.contains(&device);
            if device != STANDARD_PAD && device != TEAM_TAP && !rotary {
                continue;
            }
            push(HostEventKind::Pad { port, buttons })?;
            if rotary {
                // The rotary has no Left or Right switch: they turn it, as
                // the mouse does.
                let turn = i32::from(held(Button::Right)) - i32::from(held(Button::Left));
                push(HostEventKind::Mouse {
                    port,
                    dx: i32::from(mouse.delta[0]) + turn,
                    dy: 0,
                    buttons: 0,
                })?;
            }
            if device == TEAM_TAP {
                let side = if index == 0 { Port::One } else { Port::Two };
                for socket in 1..4 {
                    let slot = multitap_pad(u8::try_from(port).unwrap_or(0), socket, false);
                    let buttons = self
                        .bindings
                        .iter()
                        .filter(|binding: &&Binding| binding.port == side)
                        .filter(|binding| {
                            on_slot(binding.control, slot)
                                .is_some_and(|control| pressed.contains(&control))
                        })
                        .fold(0, |mask, binding| mask | 1 << binding.button as u8);
                    push(HostEventKind::TapPad {
                        ea: false,
                        port,
                        socket,
                        buttons,
                    })?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::input::{HOST_BUTTONS, Layout};

    #[test]
    fn default_keypad_keys_are_distinct_and_leave_the_pad_rows_alone() {
        let mut used = BTreeSet::new();
        for binding in Layout::Jaguar.defaults() {
            used.insert(binding.control);
        }
        for port in 0..2 {
            let slot = u8::try_from(port).unwrap();
            for key in top_session::jag::KEYPAD.keys {
                let usage = key.usage[port];
                assert!(used.insert(Control::Key(usage)), "key {usage:#x}");
                if let Some(button) = key
                    .hint
                    .pad()
                    .and_then(|id| HOST_BUTTONS.get(usize::from(id)))
                {
                    assert!(used.insert(Control::Gamepad(slot, *button)));
                }
            }
        }
    }
}
