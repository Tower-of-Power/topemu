// SPDX-License-Identifier: MPL-2.0
//! Odyssey² family host sampling: two joysticks and the membrane keyboard.
//!
//! The joysticks follow the Odyssey² binding layout. The keyboard is the
//! [`Profile::Odyssey2Keyboard`] device rows, joined with what the on-screen
//! keyboard holds, and it reaches the session as the levels of its matrix.
//!
//! The event is [`HostEventKind::ScKeyboard`], borrowed from the SC-3000: it
//! is the one event that carries a whole matrix and a RESET key. Rows 0 to 5
//! are the rows of this keyboard. [`keyboard_event`] is the only function
//! that names it, so that a shared keyboard contract (#3341) changes one
//! place here.
//!
//! Every cartridge starts by asking for a digit. The ten digits therefore
//! always reach the console. The other keys do while the player has captured
//! the keyboard; then the joysticks ignore it.

use std::collections::BTreeSet;

use top_core::odyssey2::Key;
use top_host_api::{EventError, HostEvent, HostEventKind, Time};

use super::{Control, Input, Profile, apply_change, pad_masks};

/// The action of the RESET key, after the 48 codes of the matrix. Also its
/// bit in the levels of the on-screen keyboard.
pub const ODYSSEY2_RESET: u16 = 48;

/// Name and default USB usage of every key, by key code. Y and N are the
/// keys that also read YES and NO.
const KEYS: [(Key, &str, u16); 46] = [
    (Key::Digit0, "0", 0x27),
    (Key::Digit1, "1", 0x1e),
    (Key::Digit2, "2", 0x1f),
    (Key::Digit3, "3", 0x20),
    (Key::Digit4, "4", 0x21),
    (Key::Digit5, "5", 0x22),
    (Key::Digit6, "6", 0x23),
    (Key::Digit7, "7", 0x24),
    (Key::Digit8, "8", 0x25),
    (Key::Digit9, "9", 0x26),
    (Key::Space, "SPACE", 0x2c),
    (Key::Question, "?", 0x38),
    (Key::L, "L", 0x0f),
    (Key::P, "P", 0x13),
    (Key::Plus, "+", 0x57),
    (Key::W, "W", 0x1a),
    (Key::E, "E", 0x08),
    (Key::R, "R", 0x15),
    (Key::T, "T", 0x17),
    (Key::U, "U", 0x18),
    (Key::I, "I", 0x0c),
    (Key::O, "O", 0x12),
    (Key::Q, "Q", 0x14),
    (Key::S, "S", 0x16),
    (Key::D, "D", 0x07),
    (Key::F, "F", 0x09),
    (Key::G, "G", 0x0a),
    (Key::H, "H", 0x0b),
    (Key::J, "J", 0x0d),
    (Key::K, "K", 0x0e),
    (Key::A, "A", 0x04),
    (Key::Z, "Z", 0x1d),
    (Key::X, "X", 0x1b),
    (Key::C, "C", 0x06),
    (Key::V, "V", 0x19),
    (Key::B, "B", 0x05),
    (Key::M, "M", 0x10),
    (Key::Period, ".", 0x37),
    (Key::Minus, "-", 0x2d),
    (Key::Multiply, "×", 0x55),
    (Key::Divide, "÷", 0x54),
    (Key::Equals, "=", 0x2e),
    (Key::Yes, "Y / YES", 0x1c),
    (Key::No, "N / NO", 0x11),
    (Key::Clear, "CLEAR", 0x2a),
    (Key::Enter, "ENTER", 0x28),
];

/// Bits of the levels that belong to a key.
const WIRED: u64 = (1 << 48) - 1 - (0b11 << 10) + (1 << ODYSSEY2_RESET);

/// The rows of [`Profile::Odyssey2Keyboard`]: action, name and default key.
pub(super) fn actions() -> Vec<(u16, &'static str, Option<u16>)> {
    KEYS.iter()
        .map(|&(key, name, usage)| (u16::from(key.code()), name, Some(usage)))
        .chain([(ODYSSEY2_RESET, "RESET", Some(0x4c))])
        .collect()
}

/// Keys the on-screen keyboard holds, and those it pressed since the last
/// field, so that a short click still reaches the console once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct State {
    held: u64,
    pressed: u64,
}

impl State {
    pub(super) fn release(&mut self) {
        *self = Self::default();
    }

    fn set(&mut self, keys: u64) {
        self.pressed |= keys & !self.held;
        self.held = keys;
    }

    fn take(&mut self) -> u64 {
        self.held | std::mem::take(&mut self.pressed)
    }
}

/// The keyboard levels as the event the session takes.
fn keyboard_event(keys: u64) -> HostEventKind {
    let rows = keys.to_le_bytes();
    HostEventKind::ScKeyboard {
        rows: std::array::from_fn(|row| if row < 6 { rows[row].into() } else { 0 }),
        reset: keys & (1 << ODYSSEY2_RESET) != 0,
    }
}

impl Input {
    /// The keys the on-screen keyboard holds: one bit per key code, and
    /// [`ODYSSEY2_RESET`].
    pub(crate) fn set_odyssey2_keys(&mut self, keys: u64) {
        self.odyssey2.set(keys & WIRED);
    }

    fn odyssey2_keys(&self, held: &BTreeSet<Control>, captured: bool) -> u64 {
        let custom = self.profiles.devices.get(&(0, Profile::Odyssey2Keyboard));
        actions()
            .into_iter()
            .filter(|&(action, _, usage)| {
                custom
                    .and_then(|rows| rows.get(&action).copied())
                    .unwrap_or(usage.map(Control::Key))
                    .is_some_and(|control| {
                        (captured || !control.is_key() || action < 10) && held.contains(&control)
                    })
            })
            .fold(0, |keys, (action, _, _)| keys | 1 << action)
    }

    pub(super) fn latch_odyssey2(
        &mut self,
        field: u64,
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        self.provider.poll(field, &mut |change| {
            apply_change(&mut self.pressed, change);
        });
        let captured = self.provider.typing_target() == Some(top_host_api::DevicePath::CONSOLE);
        if captured {
            let mut changes = Vec::new();
            self.provider
                .keyboard(256, &mut |change| changes.push(change));
            for change in changes {
                apply_change(&mut self.typing_pressed, change);
            }
        } else {
            self.provider.keyboard(256, &mut |_| {});
            self.typing_pressed.clear();
        }
        let keys = if captured {
            let mut all = self.pressed.clone();
            all.extend(&self.typing_pressed);
            self.odyssey2_keys(&all, true)
        } else {
            self.odyssey2_keys(&self.pressed, false)
        } | self.odyssey2.take();
        let mut push = |kind| {
            push(HostEvent {
                at: Some(cut),
                kind,
            })
        };
        push(keyboard_event(keys))?;
        let pads = pad_masks(&self.bindings, &self.pressed, captured);
        for (port, buttons) in [0, 1].into_iter().zip(pads) {
            push(HostEventKind::Pad { port, buttons })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{ControlChange, InputProvider, Layout, ScriptedInput};

    struct Desk {
        script: ScriptedInput,
        captured: bool,
    }

    impl InputProvider for Desk {
        fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
            if !self.captured {
                self.script.poll(field, change);
            }
        }

        fn typing_target(&self) -> Option<top_host_api::DevicePath> {
            self.captured.then_some(top_host_api::DevicePath::CONSOLE)
        }

        fn keyboard(&mut self, _capacity: usize, change: &mut dyn FnMut(ControlChange)) {
            if self.captured {
                self.script.poll(0, change);
            }
        }
    }

    fn latch(input: &mut Input, field: u64) -> ([u16; 7], bool, [u16; 2]) {
        let mut seen = ([0; 7], false, [0; 2]);
        let cut = Time::odyssey2(0);
        input
            .latch_odyssey2(field, cut, |event| {
                match event.kind {
                    HostEventKind::ScKeyboard { rows, reset } => (seen.0, seen.1) = (rows, reset),
                    HostEventKind::Pad { port, buttons } => seen.2[port as usize] = buttons,
                    other => panic!("{other:?}"),
                }
                Ok(())
            })
            .unwrap();
        seen
    }

    fn with_keys(captured: bool, usages: &[u16]) -> Input {
        let mut script = ScriptedInput::default();
        for &usage in usages {
            script.push(
                0,
                ControlChange {
                    control: Control::Key(usage),
                    pressed: true,
                },
            );
        }
        let desk = Desk { script, captured };
        Input::for_layout(desk, Layout::Odyssey2.defaults(), Layout::Odyssey2)
    }

    #[test]
    fn the_declared_keyboard_has_the_actions_of_this_layout() {
        let declared: BTreeSet<_> = top_session::odyssey2::KEYBOARD
            .keys
            .iter()
            .map(|key| (u16::from(key.code), Some(key.usage[0])))
            .collect();
        let actions: BTreeSet<_> = actions()
            .into_iter()
            .map(|(code, _, usage)| (code, usage))
            .collect();
        assert_eq!(declared, actions);
    }

    #[test]
    fn every_key_has_its_own_default() {
        assert!(KEYS.iter().map(|&(key, ..)| key).eq(Key::ALL));
        let usages: BTreeSet<_> = actions().into_iter().map(|(_, _, usage)| usage).collect();
        assert_eq!(usages.len(), 47);
        assert_eq!(WIRED.count_ones(), 47);
    }

    #[test]
    fn only_digits_reach_the_console_until_the_keyboard_is_captured() {
        // 3, Y, A (also the first joystick's button) and Delete.
        let keys = [0x20, 0x1c, 0x04, 0x4c];
        let (rows, reset, pads) = latch(&mut with_keys(false, &keys), 0);
        assert_eq!((rows, reset), ([1 << 3, 0, 0, 0, 0, 0, 0], false));
        assert_eq!(pads, [1, 0]);

        let (rows, reset, pads) = latch(&mut with_keys(true, &keys), 0);
        assert_eq!((rows, reset), ([1 << 3, 0, 0, 0, 1, 1 << 4, 0], true));
        assert_eq!(pads, [0, 0]);
    }

    #[test]
    fn a_short_click_on_the_screen_reaches_one_field() {
        let mut input = with_keys(false, &[]);
        input.set_odyssey2_keys(1 << 1 | 1 << 10 | 1 << ODYSSEY2_RESET);
        input.set_odyssey2_keys(0);
        let (rows, reset, _) = latch(&mut input, 0);
        // Position 10 has no key.
        assert_eq!((rows, reset), ([2, 0, 0, 0, 0, 0, 0], true));
        assert_eq!(latch(&mut input, 1).0, [0; 7]);
    }
}
