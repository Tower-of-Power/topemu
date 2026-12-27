// SPDX-License-Identifier: MPL-2.0
//! What the console has, as data (ADR-0065 §2 and §4).
//!
//! The keys and the touch screen are one device on port 0. An action has the
//! bit of the joypad button that is its default, which is also its bit in the
//! older `Pad` event. The stylus travels in the `Gun` event, in the pixels of
//! [`GamecomSession::gun_geometry`](super::GamecomSession::gun_geometry).

use top_core::gamecom::{Inputs, Key};
use top_host_api::controls::{
    ControlKind, ControlSpec, DeviceControls, Hint, PointerRole, Surface,
};

/// In display order. The declaration, both event shapes and the state
/// reported after a load must all agree on the same action bits.
const KEYS: [(Key, u8, &str, &str); 12] = [
    (Key::Up, 4, "up", "Up"),
    (Key::Down, 5, "down", "Down"),
    (Key::Left, 6, "left", "Left"),
    (Key::Right, 7, "right", "Right"),
    (Key::A, 8, "a", "A"),
    (Key::B, 0, "b", "B"),
    (Key::C, 9, "c", "C"),
    (Key::D, 1, "d", "D"),
    (Key::Menu, 2, "menu", "Menu"),
    (Key::Pause, 3, "pause", "Pause"),
    (Key::Sound, 10, "sound", "Sound"),
    (Key::Power, 11, "power", "Power"),
];

pub(super) fn keys(actions: u32) -> u16 {
    KEYS.iter()
        .filter(|(_, bit, ..)| actions & (1 << bit) != 0)
        .fold(0, |keys, (key, ..)| keys | key.mask())
}

pub(super) fn actions(held: Inputs) -> u32 {
    KEYS.iter()
        .filter(|(key, ..)| held.held(*key))
        .fold(0, |actions, (_, bit, ..)| actions | 1 << bit)
}

const STYLUS: ControlSpec = ControlSpec {
    key: "stylus",
    label: "Stylus",
    kind: ControlKind::Pointer {
        index: 0,
        role: PointerRole::Contact,
        surface: Surface::Picture,
    },
    hint: Hint::None,
};

const fn controls() -> [ControlSpec; KEYS.len() + 1] {
    let mut controls = [STYLUS; KEYS.len() + 1];
    let mut i = 0;
    while i < KEYS.len() {
        let (_, bit, key, label) = KEYS[i];
        controls[i] = ControlSpec {
            key,
            label,
            kind: ControlKind::Action {
                bit,
                latching: false,
            },
            hint: Hint::Pad(bit),
        };
        i += 1;
    }
    controls
}

pub static CONSOLE: DeviceControls = DeviceControls {
    key: "gamecom",
    controls: &controls(),
    motors: &[],
};
