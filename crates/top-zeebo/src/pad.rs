// SPDX-License-Identifier: MPL-2.0
//! The gamepad as a USB HID part (developer guide §2.2, §6.1, §6.3.7).
//!
//! Physical controls: one directional pad, two analogue sticks that can also be pressed,
//! four face buttons numbered 1 to 4, two triggers, and a Home button. Up to three devices
//! hang on the console's USB host ports ([`crate::hardware::USB_HOST_PORTS`]); the machine
//! models them as parts in a tree (plan D13).
//!
//! Not sourced, and therefore absent here: the HID report layout, axis ranges and report
//! rate (ticket R-20), and which of the system's two shoulder layers the console pad's
//! triggers report as (the guide tells developers who test with a third-party pad to
//! ignore its second layer, without saying which layer that is).

use top_brew::event::Key;

/// A physical control of the console's gamepad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    Button1,
    Button2,
    Button3,
    Button4,
    TriggerLeft,
    TriggerRight,
    LeftStickPress,
    RightStickPress,
    Home,
}

/// An analogue axis of the gamepad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

/// The key event the system sends for a control when a game does not take the device for
/// itself. `None` where the mapping of the physical control is not sourced (module header).
/// The Home button reaches a game as the "clear" key (guide §6.4); the right stick press
/// follows the guide's table (`top-brew` crate header, quirk 5).
#[must_use]
pub const fn default_key(control: Control) -> Option<Key> {
    match control {
        Control::DpadUp => Some(Key::Up),
        Control::DpadDown => Some(Key::Down),
        Control::DpadLeft => Some(Key::Left),
        Control::DpadRight => Some(Key::Right),
        Control::Button1 => Some(Key::Gamepad1),
        Control::Button2 => Some(Key::Gamepad2),
        Control::Button3 => Some(Key::Gamepad3),
        Control::Button4 => Some(Key::Gamepad4),
        Control::LeftStickPress => Some(Key::Soft1),
        Control::RightStickPress => Some(Key::Soft2),
        Control::Home => Some(Key::Clear),
        Control::TriggerLeft | Control::TriggerRight => None,
    }
}

/// Whether a control is the system's, not the game's: Home pauses on a short press and
/// leaves the game when held ([`top_brew::limits::HOME_HOLD_MS`]).
#[must_use]
pub const fn is_system_control(control: Control) -> bool {
    matches!(control, Control::Home)
}
