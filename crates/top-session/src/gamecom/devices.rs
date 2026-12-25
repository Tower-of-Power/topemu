// SPDX-License-Identifier: MPL-2.0
//! What the console has, as data (ADR-0065 §2 and §4).
//!
//! The keys and the touch screen are one device on port 0. An action has the
//! bit of the joypad button that is its default, which is also its bit in the
//! older `Pad` event. The stylus travels in the `Gun` event, in the pixels of
//! [`GamecomSession::gun_geometry`](super::GamecomSession::gun_geometry).

use top_core::gamecom::Key;
use top_host_api::controls::{
    ControlKind, ControlSpec, DeviceControls, Hint, PointerRole, Surface,
};

/// The key under each action bit.
pub(super) const KEYS: [(u8, Key); 12] = [
    (0, Key::B),
    (1, Key::D),
    (2, Key::Menu),
    (3, Key::Pause),
    (4, Key::Up),
    (5, Key::Down),
    (6, Key::Left),
    (7, Key::Right),
    (8, Key::A),
    (9, Key::C),
    (10, Key::Sound),
    (11, Key::Power),
];

const fn button(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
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

pub static CONSOLE: DeviceControls = DeviceControls {
    key: "gamecom",
    controls: &[
        button("up", "Up", 4),
        button("down", "Down", 5),
        button("left", "Left", 6),
        button("right", "Right", 7),
        button("a", "A", 8),
        button("b", "B", 0),
        button("c", "C", 9),
        button("d", "D", 1),
        button("menu", "Menu", 2),
        button("pause", "Pause", 3),
        button("sound", "Sound", 10),
        button("power", "Power", 11),
        ControlSpec {
            key: "stylus",
            label: "Stylus",
            kind: ControlKind::Pointer {
                index: 0,
                role: PointerRole::Contact,
                surface: Surface::Picture,
            },
            hint: Hint::None,
        },
    ],
    motors: &[],
};
