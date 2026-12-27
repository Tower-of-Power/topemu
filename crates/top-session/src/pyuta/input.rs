// SPDX-License-Identifier: MPL-2.0
//! Two independent samples on the paired plug and a fixed console keypad.
//! Action bits are host joypad ids. Only the board assigns electrical bits.
//! Key codes follow the two rows in docs/research/pyuta/README.md:264–276.

use alloc::vec::Vec;

use top_core::pyuta::{Button, Contact, InputError, Key, Player, PyutaExt, Row};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DeviceKeys, DevicePath, EventError, HostEvent,
    HostEventKind, KeySet, PortDevice, PortSet,
    controls::{ControlKind, ControlSpec, Hint, admit_device},
    keys::{Cap, KeySize, KeySpec, admit_keys},
};

use super::PyutaSession;

pub const DISC_ID: u32 = 1;
pub const DISC_LABEL: &str = "Disc controller";

const BUTTONS: [(u8, Button); 6] = [
    (4, Button::Up),
    (5, Button::Down),
    (6, Button::Left),
    (7, Button::Right),
    (0, Button::Sl),
    (8, Button::Sr),
];

const fn action(index: usize, key: &'static str, label: &'static str) -> ControlSpec {
    let bit = BUTTONS[index].0;
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(bit),
    }
}

pub static DISC: DeviceControls = DeviceControls {
    key: "pyuta-disc",
    controls: &[
        action(0, "up", "Up"),
        action(1, "down", "Down"),
        action(2, "left", "Left"),
        action(3, "right", "Right"),
        action(4, "sl", "SL"),
        action(5, "sr", "SR"),
    ],
    motors: &[],
};

const PANEL_KEYS: [Key; 12] = [
    Key::Enter,
    Key::Pallet,
    Key::Mode,
    Key::Monitor,
    Key::One,
    Key::Two,
    Key::ColorLeft,
    Key::ColorRight,
    Key::CursorLeft,
    Key::CursorUp,
    Key::CursorDown,
    Key::CursorRight,
];

const fn key(code: u8, key: &'static str, label: &'static str, usage: u16) -> KeySpec {
    KeySpec {
        code,
        key,
        label,
        usage: [usage, 0],
        hint: Hint::None,
        quick: true,
        modifier: false,
    }
}

const fn cap(code: u8, mark: &'static str) -> Cap {
    Cap::Key {
        mark,
        code,
        width: 8,
    }
}

// Keypad 7 and 9 flank cursor up (8), as on the panel. The ordinary
// arrows stay on disc 1 and keypad minus and plus keep their volume shortcuts.
// PALLET is the legend printed on the console.
pub static PANEL: DeviceKeys = DeviceKeys {
    key: "pyuta-panel",
    size: KeySize::Pad,
    rows: &[
        &[cap(4, "1"), cap(5, "2"), cap(0, "ENTER")],
        &[cap(3, "MONITOR"), cap(2, "MODE"), cap(1, "PALLET")],
        &[cap(6, "COLOR ←"), cap(9, "↑"), cap(7, "COLOR →")],
        &[cap(8, "←"), cap(10, "↓"), cap(11, "→")],
    ],
    keys: &[
        key(0, "enter", "ENTER", 0x58),
        key(1, "pallet", "PALLET", 0x55),
        key(2, "mode", "MODE", 0x54),
        key(3, "monitor", "MONITOR", 0x62),
        key(4, "digit-1", "1", 0x1e),
        key(5, "digit-2", "2", 0x1f),
        key(6, "color-left", "COLOR SELECT left", 0x5f),
        key(7, "color-right", "COLOR SELECT right", 0x61),
        key(8, "cursor-left", "Cursor left", 0x5c),
        key(9, "cursor-up", "Cursor up", 0x60),
        key(10, "cursor-down", "Cursor down", 0x5a),
        key(11, "cursor-right", "Cursor right", 0x5e),
    ],
    characters: &[],
    serial: false,
    tap: 2,
};

fn player(path: DevicePath) -> Option<Player> {
    if path == DevicePath::port(0) {
        Some(Player::One)
    } else if path == DevicePath::port(1) {
        Some(Player::Two)
    } else {
        None
    }
}

impl PyutaSession {
    /// Validate the complete sample, then queue just the transitions in one
    /// atomic batch. Multiple samples at one cut may also release each other.
    pub(super) fn input(&mut self, event: &HostEvent) -> Result<(), EventError> {
        let at = self.cut();
        let levels = self.system.pyuta_contacts();
        let mut changes = Vec::new();
        match event.kind {
            HostEventKind::Device { path, input } => {
                admit_device(self, at, event.at, path, &input)?;
                let pad = player(path).ok_or(EventError::Unsupported)?;
                let row = levels.read(Row::Pad(pad));
                for (bit, button) in BUTTONS {
                    let closed = input.actions & (1 << bit) != 0;
                    if closed != (row & button as u8 != 0) {
                        changes.push((at, Contact::Pad(pad, button), closed));
                    }
                }
            }
            HostEventKind::Keys { path, down } => {
                admit_keys(self, at, event.at, path, &down)?;
                for (code, key) in (0_u8..).zip(PANEL_KEYS) {
                    let closed = down.contains(code);
                    if closed != levels.key_down(key) {
                        changes.push((at, Contact::Panel(key), closed));
                    }
                }
            }
            _ => return Err(EventError::Unsupported),
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.system
            .pyuta_push_inputs(&changes)
            .map_err(|error| match error {
                InputError::Full => EventError::Full,
                InputError::Time | InputError::State(_) => EventError::Refused,
            })
    }
}

impl PortSet for PyutaSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(DISC_ID)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        player(path).map(|_| &DISC)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        let row = self.system.pyuta_contacts().read(Row::Pad(player(path)?));
        let mut input = DeviceInput::default();
        for (bit, button) in BUTTONS {
            if row & button as u8 != 0 {
                input.actions |= 1 << bit;
            }
        }
        Some(input)
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        (path == DevicePath::CONSOLE).then_some(&PANEL)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let levels = self.system.pyuta_contacts();
        let mut down = KeySet::EMPTY;
        for (code, key) in (0_u8..).zip(PANEL_KEYS) {
            if levels.key_down(key) {
                down = down.with(code);
            }
        }
        Some(down)
    }
}
