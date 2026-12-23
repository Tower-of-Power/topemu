// SPDX-License-Identifier: MPL-2.0
//! Application events and the default gamepad-to-key mapping, by name.
//!
//! Numeric event and key codes are part of U-5420 and are not written here: this file
//! fixes the vocabulary and the mapping the developer guide documents (§4.2, §6.3.7, §6.4,
//! §11.8), so that the runtime and the debugger share one set of names.

/// Events an applet receives through `IApplet::HandleEvent` that the developer guide
/// tells every game to handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppEvent {
    /// The applet is started.
    Start,
    /// The applet is being closed.
    Stop,
    /// The applet is suspended (Home held for three seconds, or a system screen).
    Suspend,
    /// The applet is resumed after a suspend.
    Resume,
    /// The system asks whether it may sleep.
    NoSleep,
    /// A key was pressed (sent once per press).
    Key,
    /// A key went down and is being held.
    KeyPress,
    /// A held key was released.
    KeyRelease,
    /// A character was typed (keyboard).
    Char,
}

/// Key names used by the default mapping. The four `Gamepad*` shoulder names follow the
/// guide's upper / lower pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Select,
    Clear,
    Soft1,
    Soft2,
    Gamepad1,
    Gamepad2,
    Gamepad3,
    Gamepad4,
    Gamepad5,
    Gamepad6,
    GamepadShoulderLeft,
    GamepadShoulderRight,
    /// Released when the power button is pressed during a game (§11.8).
    End,
}

/// Controls of the gamepad as the HID interface names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadControl {
    DpadUp,
    DpadLeft,
    DpadDown,
    DpadRight,
    Start,
    Back,
    LeftStickPress,
    RightStickPress,
    Button1,
    Button2,
    Button3,
    Button4,
    LeftShoulderUpper,
    RightShoulderUpper,
    LeftShoulderLower,
    RightShoulderLower,
}

/// The system's default translation of pad controls to key events, used when a game does
/// not take the HID device for itself (§6.3.7, §6.4; crate header, quirk 5).
pub const DEFAULT_KEY_MAP: [(PadControl, Key); 16] = [
    (PadControl::DpadUp, Key::Up),
    (PadControl::DpadLeft, Key::Left),
    (PadControl::DpadDown, Key::Down),
    (PadControl::DpadRight, Key::Right),
    (PadControl::Start, Key::Select),
    (PadControl::Back, Key::Clear),
    (PadControl::LeftStickPress, Key::Soft1),
    (PadControl::RightStickPress, Key::Soft2),
    (PadControl::Button1, Key::Gamepad1),
    (PadControl::Button2, Key::Gamepad2),
    (PadControl::Button3, Key::Gamepad3),
    (PadControl::Button4, Key::Gamepad4),
    (PadControl::LeftShoulderUpper, Key::Gamepad5),
    (PadControl::RightShoulderUpper, Key::Gamepad6),
    (PadControl::LeftShoulderLower, Key::GamepadShoulderLeft),
    (PadControl::RightShoulderLower, Key::GamepadShoulderRight),
];

/// The key a pad control produces under the default mapping.
#[must_use]
pub const fn default_key(control: PadControl) -> Key {
    match control {
        PadControl::DpadUp => Key::Up,
        PadControl::DpadLeft => Key::Left,
        PadControl::DpadDown => Key::Down,
        PadControl::DpadRight => Key::Right,
        PadControl::Start => Key::Select,
        PadControl::Back => Key::Clear,
        PadControl::LeftStickPress => Key::Soft1,
        PadControl::RightStickPress => Key::Soft2,
        PadControl::Button1 => Key::Gamepad1,
        PadControl::Button2 => Key::Gamepad2,
        PadControl::Button3 => Key::Gamepad3,
        PadControl::Button4 => Key::Gamepad4,
        PadControl::LeftShoulderUpper => Key::Gamepad5,
        PadControl::RightShoulderUpper => Key::Gamepad6,
        PadControl::LeftShoulderLower => Key::GamepadShoulderLeft,
        PadControl::RightShoulderLower => Key::GamepadShoulderRight,
    }
}

/// Kinds of notification the HID interface delivers through a signal (§6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HidEvent {
    /// A button changed.
    Button,
    /// An axis moved (the two sticks).
    Axis,
    /// A device was attached or removed.
    Device,
}
