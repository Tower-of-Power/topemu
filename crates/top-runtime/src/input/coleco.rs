// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host sampling: the stick and buttons of each connector, the
//! twelve-key keypad, and the wheels and the ball as encoder steps.
//!
//! No contract of its own. The events are the ones listed in
//! `top_session::coleco`; the keypad rows and the on-screen keypad are the
//! ones the Jaguar pad uses. When the shared keypad (#3341) and named-control
//! (#3334) contracts exist, this file is what they replace.

use top_host_api::{EventError, HostEvent, HostEventKind, Time, TrackballInput};
use top_session::coleco::{COLECO_DRIVING, COLECO_HAND, COLECO_NONE, COLECO_ROLLER};

use super::{
    Binding, Button, Control, Input, JAG_KEYPAD_LEGENDS, Port, Profile, apply_change,
    jaguar::keypad_rows, pad_masks,
};

/// Encoder steps per field while a key turns a wheel. A host choice: a key
/// has no speed of its own.
const KEY_STEPS: i16 = 2;

/// The default controller button of a keypad key. Games ask for a skill
/// level at the start and offer a replay on `*`, so `1` and `*` take the two
/// buttons the stick rows leave over.
#[must_use]
pub const fn coleco_keypad_button(key: usize) -> Option<Button> {
    match key {
        0 => Some(Button::Start),
        9 => Some(Button::Select),
        _ => None,
    }
}

/// Stick, the two side buttons (yellow and red on a Super Action Controller),
/// its purple and blue triggers, and the two ways its speed roller turns.
/// Port 1 uses the arrows, A, S, D, F, Q and W; port 2 I/K/J/L, N, M, comma,
/// full stop, Y and U.
pub(crate) fn default_coleco_bindings() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
        Button::Y,
        Button::X,
        Button::L,
        Button::R,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (
            0,
            Port::One,
            [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16, 0x07, 0x09, 0x14, 0x1a],
        ),
        (
            1,
            Port::Two,
            [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10, 0x36, 0x37, 0x1c, 0x18],
        ),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
    }
    bindings
}

/// Mouse motion and a key pair as one signed step count.
fn steps(motion: i32, back: bool, forward: bool) -> i16 {
    let keys = (i16::from(forward) - i16::from(back)) * KEY_STEPS;
    let motion = i16::try_from(motion).unwrap_or(if motion < 0 { i16::MIN } else { i16::MAX });
    motion.saturating_add(keys)
}

impl Input {
    fn coleco_keypad(&self, port: usize) -> u16 {
        (0..JAG_KEYPAD_LEGENDS.len()).fold(0, |keys, key| {
            let button = coleco_keypad_button(key);
            let down = self
                .keypad_controls(Profile::ColecoKeypad, port, key, button)
                .into_iter()
                .flatten()
                .any(|control| self.pressed.contains(&control));
            keys | u16::from(down) << key
        })
    }

    pub(super) fn latch_coleco(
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
        let motion = self.provider.mouse().delta.map(i32::from);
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
            let device = device.unwrap_or(COLECO_HAND);
            if device == COLECO_NONE {
                continue;
            }
            if device == COLECO_DRIVING {
                push(HostEventKind::AtariDriving {
                    port,
                    steps: steps(motion[0], pressed(Button::Left), pressed(Button::Right)),
                    fire: pressed(Button::B),
                })?;
                continue;
            }
            push(HostEventKind::Pad { port, buttons })?;
            push(HostEventKind::AtariKeypad {
                port,
                rows: keypad_rows(self.coleco_keypad(index) | screen[index]),
            })?;
            // The ball fills both connectors and reports once.
            let delta = if device == COLECO_HAND || device == COLECO_ROLLER && port == 1 {
                [0; 2]
            } else if device == COLECO_ROLLER {
                motion.map(|axis| steps(axis, false, false))
            } else {
                [steps(0, pressed(Button::L), pressed(Button::R)), 0]
            };
            if delta != [0; 2] {
                push(HostEventKind::Trackball {
                    port,
                    input: TrackballInput { delta, buttons: 0 },
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::input::{Layout, jag_keypad_key};

    #[test]
    fn default_controls_are_distinct_on_both_ports() {
        let mut used = BTreeSet::new();
        for binding in Layout::ColecoVision.defaults() {
            assert!(used.insert(binding.control), "{:?}", binding.control);
        }
        for port in 0..2 {
            let slot = u8::try_from(port).unwrap();
            for key in 0..JAG_KEYPAD_LEGENDS.len() {
                if let Some(usage) = jag_keypad_key(port, key) {
                    assert!(used.insert(Control::Key(usage)), "{port}: {key}");
                }
                if let Some(button) = coleco_keypad_button(key) {
                    assert!(used.insert(Control::Gamepad(slot, button)), "{port}: {key}");
                }
            }
        }
    }

    #[test]
    fn motion_and_keys_add_up_without_overflow() {
        assert_eq!(steps(0, false, true), KEY_STEPS);
        assert_eq!(steps(-3, true, false), -3 - KEY_STEPS);
        assert_eq!(steps(5, true, true), 5);
        assert_eq!(steps(i32::MAX, false, true), i16::MAX);
        assert_eq!(steps(i32::MIN, true, false), i16::MIN);
    }
}
