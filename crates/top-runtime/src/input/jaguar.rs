// SPDX-License-Identifier: MPL-2.0
//! Jaguar host sampling: the pad's switches, its twelve keypad keys, Team Tap
//! sockets, rotaries and mice.
//!
//! The events are the ones `top_core::jag`'s controller ports take (`ports.rs`,
//! "Interface for implementers"). Directions, A, B, C, Option and Pause follow
//! the Jaguar binding layout; the keypad is the [`Profile::JagKeypad`] device
//! rows, joined with whatever the on-screen keypad holds.

use std::collections::BTreeSet;

use top_host_api::{EventError, HostEvent, HostEventKind, Time, multitap_pad};

use super::{Binding, Button, Control, Input, Port, Profile, apply_change, pad_masks};

/// The first keypad action of [`Profile::JagKeypad`]; lower ids are pad bits.
pub const JAG_KEYPAD_FIRST: u16 = 16;

/// The keypad legends in action order: rows `1 2 3`, `4 5 6`, `7 8 9`,
/// `* 0 #`.
pub const JAG_KEYPAD_LEGENDS: [&str; 12] =
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"];

/// USB usages of the default keypad keys: the number row, `[` for `*` and `]`
/// for `#` on port 1; the numeric keypad, with `*` for `*` and Enter for `#`,
/// on port 2.
const KEYS: [[u16; 12]; 2] = [
    [
        0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x2f, 0x27, 0x30,
    ],
    [
        0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f, 0x60, 0x61, 0x55, 0x62, 0x58,
    ],
];

/// The default keyboard key of a keypad key (0 to 11) on a port (0 or 1).
#[must_use]
pub fn jag_keypad_key(port: usize, key: usize) -> Option<u16> {
    KEYS.get(port)?.get(key).copied()
}

/// The default controller button of a keypad key. A modern pad has three
/// buttons left over, and they take the positions a `ProController` wires to
/// its top right button and shoulders: 9, 4 and 6.
#[must_use]
pub const fn jag_keypad_button(key: usize) -> Option<Button> {
    match key {
        3 => Some(Button::L),
        5 => Some(Button::R),
        8 => Some(Button::X),
        _ => None,
    }
}

const STANDARD_PAD: u32 = 1;
const TEAM_TAP: u32 = 2;
const ROTARY: [u32; 2] = [3, 4];
const MICE: [u32; 3] = [5, 6, 7];

/// Keypad keys the on-screen keypad holds, and those it pressed since the
/// last field, so a short click still reaches the game once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct State {
    held: [u16; 2],
    pressed: [u16; 2],
}

impl State {
    pub(super) fn release(&mut self) {
        *self = Self::default();
    }

    fn set(&mut self, port: usize, keys: u16) {
        let Some(held) = self.held.get_mut(port) else {
            return;
        };
        self.pressed[port] |= keys & !*held;
        *held = keys;
    }

    fn take(&mut self) -> [u16; 2] {
        let keys = [
            self.held[0] | self.pressed[0],
            self.held[1] | self.pressed[1],
        ];
        self.pressed = [0; 2];
        keys
    }
}

fn keypad_rows(keys: u16) -> [u8; 4] {
    std::array::from_fn(|row| u8::try_from((keys >> (3 * row)) & 7).unwrap_or(0))
}

/// The controls of a Team Tap socket: the port's controller bindings, read
/// from the socket's own gamepad.
fn on_slot(control: Control, slot: u8) -> Option<Control> {
    match control {
        Control::Gamepad(_, button) => Some(Control::Gamepad(slot, button)),
        Control::Key(_) => None,
    }
}

impl Input {
    /// The keys the on-screen keypad holds on one port, one bit per key in
    /// [`JAG_KEYPAD_LEGENDS`] order.
    pub(crate) fn set_jag_keys(&mut self, port: u8, keys: u16) {
        self.jaguar.set(usize::from(port), keys & 0x0fff);
    }

    /// The controls bound to a keypad key of a port: the player's choice, or
    /// the default keyboard key and controller button.
    fn jag_keypad_controls(&self, port: usize, key: usize) -> [Option<Control>; 2] {
        let action = JAG_KEYPAD_FIRST + u16::try_from(key).unwrap_or(0);
        let custom = self
            .profiles
            .devices
            .get(&(port, Profile::JagKeypad))
            .and_then(|rows| rows.get(&action));
        if let Some(&control) = custom {
            return [control, None];
        }
        // The controller that plays this port's buttons presses its keys
        // too, wherever the player moved it.
        let side = if port == 0 { Port::One } else { Port::Two };
        let slot = self
            .bindings
            .iter()
            .find_map(|binding| match binding.control {
                Control::Gamepad(slot, _) if binding.port == side => Some(slot),
                _ => None,
            })
            .unwrap_or_else(|| u8::try_from(port).unwrap_or(0));
        [
            jag_keypad_key(port, key).map(Control::Key),
            jag_keypad_button(key).map(|button| Control::Gamepad(slot, button)),
        ]
    }

    fn jag_keypad(&self, port: usize, held: &BTreeSet<Control>) -> u16 {
        (0..JAG_KEYPAD_LEGENDS.len()).fold(0, |keys, key| {
            let down = self
                .jag_keypad_controls(port, key)
                .into_iter()
                .flatten()
                .any(|control| held.contains(&control));
            keys | u16::from(down) << key
        })
    }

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
        let masks = pad_masks(&self.bindings, &self.pressed, false);
        let screen = self.jaguar.take();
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
            let pressed = |button: Button| buttons & (1 << button as u8) != 0;
            let device = device.unwrap_or(STANDARD_PAD);
            if MICE.contains(&device) {
                // Left pulls A, B, C and Option; right pulls Pause. A pad's
                // A and B click too.
                let clicks = mouse.buttons
                    | u8::from(pressed(Button::A))
                    | u8::from(pressed(Button::B)) << 1;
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
            push(HostEventKind::AtariKeypad {
                port,
                rows: keypad_rows(self.jag_keypad(index, &self.pressed) | screen[index]),
            })?;
            if rotary {
                // The rotary has no Left or Right switch: they turn it, as
                // the mouse does.
                let turn = i32::from(pressed(Button::Right)) - i32::from(pressed(Button::Left));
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
                                .is_some_and(|control| self.pressed.contains(&control))
                        })
                        .fold(0, |mask, binding| mask | 1 << binding.button as u8);
                    push(HostEventKind::TapPad {
                        ea: false,
                        port,
                        socket,
                        buttons,
                    })?;
                    let keys = (0..JAG_KEYPAD_LEGENDS.len()).fold(0, |keys, key| {
                        let down = self
                            .jag_keypad_controls(index, key)
                            .into_iter()
                            .flatten()
                            .filter_map(|control| on_slot(control, slot))
                            .any(|control| self.pressed.contains(&control));
                        keys | u16::from(down) << key
                    });
                    push(HostEventKind::JagTapKeypad {
                        port,
                        socket,
                        rows: keypad_rows(keys),
                    })?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Layout;

    #[test]
    fn the_declared_keypad_has_the_default_keys_of_this_layout() {
        for (index, key) in top_session::jag::KEYPAD.keys.iter().enumerate() {
            assert_eq!(usize::from(key.code), index);
            assert_eq!(key.label, JAG_KEYPAD_LEGENDS[index]);
            for port in 0..2 {
                assert_eq!(jag_keypad_key(port, index), Some(key.usage[port]));
            }
            let button = match key.hint {
                top_host_api::controls::Hint::Pad(9) => Some(Button::X),
                top_host_api::controls::Hint::Pad(10) => Some(Button::L),
                top_host_api::controls::Hint::Pad(11) => Some(Button::R),
                _ => None,
            };
            assert_eq!(jag_keypad_button(index), button);
        }
    }

    #[test]
    fn default_keypad_keys_are_distinct_and_leave_the_pad_rows_alone() {
        let mut used = BTreeSet::new();
        for binding in Layout::Jaguar.defaults() {
            used.insert(binding.control);
        }
        for port in 0..2 {
            let slot = u8::try_from(port).unwrap();
            for key in 0..12 {
                let usage = jag_keypad_key(port, key).unwrap();
                assert!(used.insert(Control::Key(usage)), "key {usage:#x}");
                if let Some(button) = jag_keypad_button(key) {
                    assert!(used.insert(Control::Gamepad(slot, button)));
                }
            }
        }
        assert_eq!(jag_keypad_key(2, 0), None);
    }

    #[test]
    fn keypad_masks_split_into_matrix_rows() {
        assert_eq!(keypad_rows(0b1), [1, 0, 0, 0]);
        assert_eq!(keypad_rows(1 << 11), [0, 0, 0, 4]);
        assert_eq!(keypad_rows(0x0fff), [7; 4]);
    }

    #[test]
    fn a_click_between_two_fields_is_seen_once() {
        let mut state = State::default();
        state.set(0, 0b10);
        state.set(0, 0);
        assert_eq!(state.take(), [0b10, 0]);
        assert_eq!(state.take(), [0, 0]);
        state.set(1, 1);
        assert_eq!(state.take(), [0, 1]);
        assert_eq!(state.take(), [0, 1]);
        state.release();
        assert_eq!(state.take(), [0, 0]);
    }
}
