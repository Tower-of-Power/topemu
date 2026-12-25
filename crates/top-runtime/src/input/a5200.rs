// SPDX-License-Identifier: MPL-2.0
//! The host controls of an Atari 5200 jack as declared rows (ADR-0065 §13,
//! step 10).
//!
//! [`rows`] answers what a pad layout and a way to steer give to a jack. The
//! defaults of the family come from it with [`Setup::default`], and the reader
//! of older settings calls it with what a file has
//! (`config/a5200.rs`), so the two cannot drift apart.
//!
//! # Rules
//!
//! 1. A held direction wins over the stick and the mouse, so it stands first in
//!    the row of an axis.
//! 2. Jacks 3 and 4 take the third and fourth controllers with the layout of
//!    the first player's one, and no keyboard key.
//! 3. A Masterplay joystick only has ends and a centre: the stick presses its
//!    directions, however the jack is steered.
//! 4. A Trak-Ball takes the directions, the left stick and the mouse together.

use top_host_api::{
    DeviceControls, DevicePath,
    controls::{Axis, ControlKind, ControlSpec, Hint, Side},
};
use top_session::{A5200_MASTERPLAY, A5200_STICK, A5200_TRAKBALL};

use super::{
    AxisBinding, AxisSource, Binding, Button, Control, HOST_BUTTONS, HostSource, Port,
    STICK_DEAD_ZONE,
};

/// The controller jacks of a four-port console.
pub const A5200_JACKS: u8 = 4;

/// Percent for a mouse count that moves the stick by two of its 256 places.
const MOUSE_STICK: u16 = 200;
/// Percent for a mouse count that rolls the ball by four counts.
const MOUSE_BALL: u16 = 36;
/// Percent for a held direction that rolls the ball by 40 counts in a field.
const KEY_BALL: u16 = 53;

/// How the host steers the stick of a jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Method {
    /// The controller's left stick.
    #[default]
    Analog,
    /// The left stick as an on or off joystick.
    Digital,
    /// Mouse motion moves a position that stays where it is left.
    Mouse,
    /// The first player's right stick, for games played with two joysticks.
    RightStick,
}

/// How the host drives one jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Setup {
    pub method: Method,
    /// Percent of travel.
    pub dead_zone: u8,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            method: Method::default(),
            dead_zone: STICK_DEAD_ZONE,
        }
    }
}

const fn port(jack: u8) -> Option<Port> {
    match jack {
        0 => Some(Port::One),
        1 => Some(Port::Two),
        _ => None,
    }
}

/// The controller whose left stick drives a jack: the one that its pad rows
/// name, or the one of its own number.
fn controller(pad: &[Binding], jack: u8) -> u8 {
    port(jack)
        .and_then(|port| {
            pad.iter().find_map(|row| match row.control {
                Control::Gamepad(slot, _) if row.port == port => Some(slot),
                _ => None,
            })
        })
        .unwrap_or(jack)
        .min(A5200_JACKS - 1)
}

/// The host stick that steers a jack.
pub(crate) fn stick(pad: &[Binding], jack: u8, method: Method) -> (u8, Side) {
    if method == Method::RightStick {
        (controller(pad, 0), Side::Right)
    } else {
        (controller(pad, jack), Side::Left)
    }
}

/// What presses `button` on a jack.
pub(crate) fn pressers(pad: &[Binding], jack: u8, button: Button) -> Vec<Control> {
    pad.iter()
        .filter(|row| row.button == button)
        .filter_map(|row| match port(jack) {
            Some(port) => (row.port == port).then_some(row.control),
            None => match row.control {
                Control::Gamepad(0, source) if row.port == Port::One => {
                    Some(Control::Gamepad(jack, source))
                }
                _ => None,
            },
        })
        .collect()
}

/// The directions of an axis, a controller's and a keyboard's apart.
fn directions(
    pad: &[Binding],
    jack: u8,
    axis: Axis,
    sensitivity: u16,
) -> impl Iterator<Item = HostSource> {
    let (low, high) = match axis {
        Axis::X => (Button::Left, Button::Right),
        Axis::Y => (Button::Up, Button::Down),
    };
    let (low, high) = (pressers(pad, jack, low), pressers(pad, jack, high));
    [false, true].into_iter().flat_map(move |keys| {
        let of = |controls: &[Control]| -> Vec<Control> {
            let mut controls = controls.to_vec();
            controls.retain(|control| control.is_key() == keys);
            controls
        };
        let (low, high) = (of(&low), of(&high));
        (0..low.len().max(high.len())).map(move |at| {
            HostSource::Axis(AxisBinding {
                sensitivity,
                ..AxisSource::Controls {
                    low: low.get(at).copied(),
                    high: high.get(at).copied(),
                }
                .into()
            })
        })
    })
}

/// The sources of one control of the unit `device` in `jack`. `mouse` says
/// whether the jack has the mouse when its unit is a Trak-Ball.
pub(crate) fn row(
    device: &DeviceControls,
    control: &ControlSpec,
    jack: u8,
    pad: &[Binding],
    setup: Setup,
    mouse: bool,
) -> Vec<HostSource> {
    let lean = |axis, method| {
        let (slot, stick) = stick(pad, jack, method);
        AxisBinding {
            dead_zone: setup.dead_zone,
            ..AxisSource::Stick { slot, stick, axis }.into()
        }
    };
    let across = |slot: u8| if slot == 0 { Axis::X } else { Axis::Y };
    let steers = device == &A5200_STICK && setup.method == Method::Mouse;
    match control.kind {
        ControlKind::Absolute { slot, .. } => {
            let axis = across(slot);
            let mut row: Vec<_> = directions(pad, jack, axis, 100).collect();
            row.push(HostSource::Axis(match setup.method {
                Method::Analog | Method::RightStick => lean(axis, setup.method),
                Method::Digital => AxisBinding {
                    digital: true,
                    ..lean(axis, setup.method)
                },
                Method::Mouse => AxisBinding {
                    counts: true,
                    sensitivity: MOUSE_STICK,
                    ..AxisSource::Mouse(axis).into()
                },
            }));
            row
        }
        ControlKind::Relative { slot, .. } => {
            let axis = across(slot);
            let mut row: Vec<_> = directions(pad, jack, axis, KEY_BALL).collect();
            row.push(HostSource::Axis(lean(axis, Method::Analog)));
            if mouse {
                row.push(HostSource::Axis(AxisBinding {
                    sensitivity: MOUSE_BALL,
                    ..AxisSource::Mouse(axis).into()
                }));
            }
            row
        }
        ControlKind::Action { .. } => {
            let Hint::Pad(id) = control.hint else {
                return Vec::new();
            };
            let button = HOST_BUTTONS[usize::from(id)];
            let mut row: Vec<_> = pressers(pad, jack, button)
                .into_iter()
                .map(HostSource::Control)
                .collect();
            let push = match button {
                Button::Up => Some((Axis::Y, true)),
                Button::Down => Some((Axis::Y, false)),
                Button::Left => Some((Axis::X, true)),
                Button::Right => Some((Axis::X, false)),
                _ => None,
            };
            if let Some((axis, invert)) = push {
                row.push(HostSource::Axis(AxisBinding {
                    invert,
                    ..lean(axis, Method::Analog)
                }));
            } else if steers || device == &A5200_TRAKBALL && mouse {
                let second = u8::from(button == Button::A);
                row.push(HostSource::Axis(AxisSource::MouseButton(second).into()));
            }
            row
        }
        ControlKind::Pointer { .. } => Vec::new(),
    }
}

/// The default sources of a control, or `None` for a unit of another family.
pub(crate) fn defaults(
    path: DevicePath,
    device: &DeviceControls,
    control: &ControlSpec,
    first_of_kind: bool,
) -> Option<Vec<HostSource>> {
    if ![&A5200_STICK, &A5200_MASTERPLAY, &A5200_TRAKBALL].contains(&device) {
        return None;
    }
    let jack = u8::try_from(path.port).ok()?;
    let pad = default_pad();
    Some(row(
        device,
        control,
        jack,
        &pad,
        Setup::default(),
        first_of_kind,
    ))
}

/// The pad layout: the stick directions, the lower fire button on `B`, the
/// upper one on `A`, and the keypad's Start and Pause on `Start` and `Select`.
/// Older settings files store it as `a52_bindings` when it is changed.
pub(crate) fn default_pad() -> Vec<Binding> {
    let buttons = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::B,
        Button::A,
    ];
    let mut bindings = Vec::new();
    for (slot, port, keys) in [
        (0, Port::One, [0x52, 0x51, 0x50, 0x4f, 0x04, 0x16]),
        (1, Port::Two, [0x0c, 0x0e, 0x0d, 0x0f, 0x11, 0x10]),
    ] {
        for (button, key) in buttons.into_iter().zip(keys) {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
            bindings.push(Binding::new(Control::Key(key), port, button));
        }
        for button in [Button::Start, Button::Select] {
            bindings.push(Binding::new(Control::Gamepad(slot, button), port, button));
        }
    }
    bindings.push(Binding::new(Control::Key(0x28), Port::One, Button::Start));
    bindings.push(Binding::new(Control::Key(0x13), Port::One, Button::Select));
    bindings
}
