// SPDX-License-Identifier: MPL-2.0
//! The gamepad as a USB HID part (developer guide §2.2, §6.1, §6.3.7).
//!
//! Physical controls: one directional pad, two analogue sticks that can also be pressed,
//! four face buttons numbered 1 to 4, two triggers, and a Home button. Up to three devices
//! hang on the console's USB host ports ([`crate::hardware::USB_HOST_PORTS`]); the machine
//! models them as parts in a tree (plan D13).
//!
//! What key event a control becomes is the operating environment's business, not the
//! pad's: the machine crate joins [`Control`] to it.
//!
//! Not sourced, and therefore absent here: the HID report layout, axis ranges and report
//! rate (ticket R-20), and which of the system's two shoulder layers the console pad's
//! triggers report as (the guide tells developers who test with a third-party pad to
//! ignore its second layer, without saying which layer that is).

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

/// Whether a control is the system's, not the game's: Home pauses on a short press and
/// leaves the game when held.
#[must_use]
pub const fn is_system_control(control: Control) -> bool {
    matches!(control, Control::Home)
}
