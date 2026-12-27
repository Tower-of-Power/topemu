// SPDX-License-Identifier: MPL-2.0
//! What each controller has, as data (ADR-0065 §2 and §12).
//!
//! | Unit | Contacts | Encoders |
//! | --- | --- | --- |
//! | Hand Controller | stick, left button (bit 0), right button (8) | |
//! | Super Action Controller | stick, yellow (0), red (8), purple (1), blue (9) | speed roller (slot 0) |
//! | Expansion Module #2 | pedal (0) | steering wheel (0) |
//! | Roller Controller | those of its first Hand Controller | ball across (0) and down (1) |
//!
//! The Roller Controller fills both connectors and carries two hand
//! controllers. Port 0 is the ball with the first of them, and port 1 the
//! second, a plain Hand Controller to the host. The first has the same keys and
//! bits in both declarations. The keypads are not here.
//!
//! # Known unknowns
//!
//! - U-4009: which turn of a real encoder counts up. Positive is this
//!   machine's forward step.
//! - U-4015: how many steps one turn has.

use top_host_api::controls::{ControlKind, ControlSpec, DeviceControls, Hint};

// Encoder steps in one turn (U-4015): round numbers, not measurements. They
// only scale the host's motion.
const WHEEL_STEPS_PER_TURN: u16 = 64;
const SPEED_ROLLER_STEPS_PER_TURN: u16 = 64;
const BALL_STEPS_PER_TURN: u16 = 64;

/// Action bits, which are also the joypad ids of the default buttons.
pub(super) mod bit {
    pub const LEFT_FIRE: u8 = 0;
    pub const PURPLE: u8 = 1;
    pub const UP: u8 = 4;
    pub const DOWN: u8 = 5;
    pub const LEFT: u8 = 6;
    pub const RIGHT: u8 = 7;
    pub const RIGHT_FIRE: u8 = 8;
    pub const BLUE: u8 = 9;
}

const fn contact(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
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

const fn encoder(key: &'static str, label: &'static str, slot: u8, per_turn: u16) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Relative { slot, per_turn },
        hint: Hint::Spin,
    }
}

const UP: ControlSpec = contact("up", "Up", bit::UP);
const DOWN: ControlSpec = contact("down", "Down", bit::DOWN);
const LEFT: ControlSpec = contact("left", "Left", bit::LEFT);
const RIGHT: ControlSpec = contact("right", "Right", bit::RIGHT);
const LEFT_FIRE: ControlSpec = contact("left-button", "Left button", bit::LEFT_FIRE);
const RIGHT_FIRE: ControlSpec = contact("right-button", "Right button", bit::RIGHT_FIRE);

pub static HAND: DeviceControls = DeviceControls {
    key: "coleco-hand",
    controls: &[UP, DOWN, LEFT, RIGHT, LEFT_FIRE, RIGHT_FIRE],
    motors: &[],
};

/// Pin 8 is ground in the adapter jack. Only the stick and left button
/// reach the module (U-4016).
pub(super) static MODULE_HAND: DeviceControls = DeviceControls {
    key: "coleco-em1-hand",
    controls: &[UP, DOWN, LEFT, RIGHT, LEFT_FIRE],
    motors: &[],
};

pub static SUPER_ACTION: DeviceControls = DeviceControls {
    key: "coleco-super-action",
    controls: &[
        UP,
        DOWN,
        LEFT,
        RIGHT,
        contact("yellow", "Yellow button", bit::LEFT_FIRE),
        contact("red", "Red button", bit::RIGHT_FIRE),
        contact("purple", "Purple button", bit::PURPLE),
        contact("blue", "Blue button", bit::BLUE),
        encoder("roller", "Speed roller", 0, SPEED_ROLLER_STEPS_PER_TURN),
    ],
    motors: &[],
};

pub static DRIVING: DeviceControls = DeviceControls {
    key: "coleco-driving",
    controls: &[
        encoder("wheel", "Steering wheel", 0, WHEEL_STEPS_PER_TURN),
        contact("pedal", "Pedal", bit::LEFT_FIRE),
    ],
    motors: &[],
};

pub static ROLLER: DeviceControls = DeviceControls {
    key: "coleco-roller",
    controls: &[
        UP,
        DOWN,
        LEFT,
        RIGHT,
        LEFT_FIRE,
        RIGHT_FIRE,
        encoder("ball-x", "Ball, left and right", 0, BALL_STEPS_PER_TURN),
        encoder("ball-y", "Ball, up and down", 1, BALL_STEPS_PER_TURN),
    ],
    motors: &[],
};
