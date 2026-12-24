// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS host input (ADR-0039 §3).
//!
//! One sample per jack goes out at every field cut, shaped by what is in it:
//! the joystick, a pair of paddles or the XG-1 light gun. Start, Select and
//! Option come from either pad's rows, a console command or, while the
//! captured host keyboard drives the keyboard peripheral, F4, F3 and F2. They
//! are sent only when the machine's own level differs from the one the host
//! asks for. A power-on holds Option or Select to choose what starts, with the
//! release already queued; until that release the host leaves a held key
//! alone, also in a state loaded from those fields. Reset is a press of its
//! own.
//!
//! While the keyboard peripheral is attached, captured host keys become its
//! contacts by position (see [`top_host_api::a8::keyboard`]), one change per
//! field so that the firmware's scan sees each one. F5 is Reset, F6 Help, F7
//! Break and F8 the inverse-video key. The arrow keys press the cursor chords,
//! Control with `-`, `=`, `+` and `*`.

use std::collections::BTreeSet;

use top_host_api::{
    EventError, GunInput, HostEvent, HostEventKind, ResetKind, Time, TrackballInput, a8,
};
use top_session::a8::ConsoleContact;

pub use top_host_api::a8::keyboard::Position;

use super::{Button, Control, ControlChange, Input, apply_change, pad_masks};

/// Nothing in the jack.
pub const A8_EMPTY: u32 = 0;
/// The digital joystick.
pub const A8_JOYSTICK: u32 = 1;
/// A pair of paddles.
pub const A8_PADDLES: u32 = 2;
/// The XG-1 light gun.
pub const A8_LIGHT_GUN: u32 = 3;

/// The gun's beam, in the units of the host's aim: colour clocks across and
/// raster lines down the displayable picture.
pub const A8_GUN_BEAM: [u16; 2] = [188, 240];
/// The colour clock and raster line of the aim's origin.
const GUN_ORIGIN: [u16; 2] = [34, 8];

/// How long a momentary switch stays down when a command presses it, so that a
/// game that polls once per field cannot miss it.
const TAP_FIELDS: u8 = 4;
const PADDLE_CENTRE: i32 = 128;
const PADDLE_MAX: i32 = 255;
/// Knob travel per field while a direction key is held: about 0.75 s end to end.
const PADDLE_KEY_STEP: i32 = 6;

// USB HID keyboard usages with a meaning of their own.
const F2: u16 = 0x3b;
const F3: u16 = 0x3c;
const F4: u16 = 0x3d;
const F5: u16 = 0x3e;
const CONTROL: [u16; 2] = [0xe0, 0xe4];
const SHIFT: [u16; 2] = [0xe1, 0xe5];
/// Right, Left, Down and Up.
const ARROWS: [u16; 4] = [0x4f, 0x50, 0x51, 0x52];

/// What the desktop reads from an Atari XEGS before it samples a field.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Observed {
    /// The keyboard peripheral is attached.
    pub keyboard: bool,
    /// Start, Select and Option.
    pub console: [ConsoleContact; 3],
}

/// A momentary console key.
#[derive(Clone, Copy)]
pub(super) enum Tap {
    Start,
    Select,
    Option,
}

const CONSOLE: [a8::ConsoleKey; 3] = [
    a8::ConsoleKey::Start,
    a8::ConsoleKey::Select,
    a8::ConsoleKey::Option,
];

#[derive(Clone, Debug)]
pub(super) struct State {
    observed: Option<Observed>,
    /// Fields left for a key pressed by a command.
    taps: [u8; 3],
    /// Host keys the captured keyboard holds.
    typed: BTreeSet<u16>,
    /// The pad's Reset at the last sample.
    reset: bool,
    paddles: [[i32; 2]; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            observed: None,
            taps: [0; 3],
            typed: BTreeSet::new(),
            reset: false,
            paddles: [[PADDLE_CENTRE; 2]; 2],
        }
    }
}

impl State {
    /// A load or rewind moved the machine.
    pub(super) fn loaded(&mut self) {
        self.taps = [0; 3];
        self.typed.clear();
    }

    pub(super) fn tap(&mut self, key: Tap) {
        self.taps[key as usize] = TAP_FIELDS;
    }

    /// The events one change of a captured host key makes, in order.
    fn type_key(&mut self, change: ControlChange) -> Vec<HostEventKind> {
        let Control::Key(usage) = change.control else {
            return Vec::new();
        };
        let held = |typed: &BTreeSet<u16>, keys: &[u16]| keys.iter().any(|key| typed.contains(key));
        let before = (
            held(&self.typed, &CONTROL) || held(&self.typed, &ARROWS),
            held(&self.typed, &SHIFT),
        );
        if change.pressed {
            self.typed.insert(usage);
        } else {
            self.typed.remove(&usage);
        }
        let after = (
            held(&self.typed, &CONTROL) || held(&self.typed, &ARROWS),
            held(&self.typed, &SHIFT),
        );
        let contact = |position| {
            a8::keyboard::by_position(position, change.pressed).map(HostEventKind::Atari8Bit)
        };
        if usage == F5 {
            return change
                .pressed
                .then_some(HostEventKind::Reset(ResetKind::Soft))
                .into_iter()
                .collect();
        }
        let mut events = Vec::new();
        if before.1 != after.1 {
            events.extend(
                a8::keyboard::by_position(Position::Shift, after.1).map(HostEventKind::Atari8Bit),
            );
        }
        let control = (before.0 != after.0)
            .then(|| a8::keyboard::by_position(Position::Control, after.0))
            .flatten()
            .map(HostEventKind::Atari8Bit);
        // Control leads the key it modifies and outlasts it.
        if change.pressed {
            events.extend(control.clone());
        }
        if !CONTROL.contains(&usage) && !SHIFT.contains(&usage) {
            events.extend(position(usage).and_then(contact));
        }
        if !change.pressed {
            events.extend(control);
        }
        events
    }
}

/// The keyboard contact under a host key, by USB HID usage.
fn position(usage: u16) -> Option<Position> {
    // Each table lists a row of the panel's host positions from the left.
    const TOP: [u16; 13] = [
        0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13, 0x2f, 0x30, 0x31,
    ];
    const HOME: [u16; 11] = [
        0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f, 0x33, 0x34,
    ];
    const BOTTOM: [u16; 10] = [0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38];
    let row = |table: &[u16]| {
        table
            .iter()
            .position(|&key| key == usage)
            .and_then(|index| u8::try_from(index).ok())
    };
    Some(match usage {
        0x1e..=0x27 => Position::NumberRow(u8::try_from(usage - 0x1e).ok()?),
        0x28 | 0x58 => Position::Return,
        0x29 => Position::Escape,
        0x2a => Position::Backspace,
        0x2b => Position::Tab,
        0x2c => Position::Space,
        0x39 => Position::Caps,
        0x3f => Position::Help,
        0x40 | 0x48 => Position::Break,
        0x41 => Position::Inverse,
        // `-` and `=`, and the cursor keys printed on them.
        0x2d | 0x52 => Position::NumberRow(10),
        0x2e | 0x51 => Position::NumberRow(11),
        // The cursor keys printed on `+` and `*`.
        0x50 => Position::HomeRow(10),
        0x4f => Position::TopRow(12),
        _ => {
            return row(&TOP)
                .map(Position::TopRow)
                .or_else(|| row(&HOME).map(Position::HomeRow))
                .or_else(|| row(&BOTTOM).map(Position::BottomRow));
        }
    })
}

/// Convert a physical host key to a timestamped XEGS contact.
#[must_use]
pub fn key(position: Position, pressed: bool, at: Option<Time>) -> Option<HostEvent> {
    Some(event(at, a8::keyboard::by_position(position, pressed)?))
}

/// Convert a key label to a timestamped XEGS contact.
#[must_use]
pub fn character(character: char, pressed: bool, at: Option<Time>) -> Option<HostEvent> {
    Some(event(at, a8::keyboard::by_character(character, pressed)?))
}

/// Stamp an already mapped panel, device attachment, or controller report.
#[must_use]
pub const fn event(at: Option<Time>, input: a8::Input) -> HostEvent {
    HostEvent {
        at,
        kind: HostEventKind::Atari8Bit(input),
    }
}

/// The board's gun report: the aim moved into the beam's coordinates, and the
/// trigger from the mouse's primary button or the pad's fire.
fn gun_report(port: u8, aim: Option<GunInput>, fire: bool) -> a8::LightGunInput {
    let sample = aim.unwrap_or_default();
    let offscreen = aim.is_none() || sample.offscreen;
    let place = |value: u16, axis: usize| {
        let inside = value.min(A8_GUN_BEAM[axis] - 1) + GUN_ORIGIN[axis];
        u8::try_from(inside).unwrap_or(u8::MAX)
    };
    a8::LightGunInput {
        port,
        x: place(sample.x, 0),
        y: place(sample.y, 1),
        offscreen,
        trigger: fire || sample.buttons & 1 != 0,
    }
}

impl Input {
    /// The peripheral as the machine has it at the cut about to be sampled.
    pub(crate) fn observe_a8(&mut self, observed: Option<Observed>) {
        self.a8.observed = observed;
    }

    #[allow(clippy::too_many_lines)] // Keyboard, console and one sample per jack, in cut order.
    pub(super) fn latch_a8(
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
        let mouse = self.provider.mouse();
        let gun = self.provider.gun();
        let mut event = |kind| {
            push(HostEvent {
                at: Some(cut),
                kind,
            })
        };

        if self.a8.observed.is_some_and(|seen| seen.keyboard) {
            let mut changes = Vec::new();
            self.provider
                .keyboard(1, &mut |change| changes.push(change));
            for change in changes {
                for kind in self.a8.type_key(change) {
                    event(kind)?;
                }
            }
        } else {
            // A detached panel forgets what it held.
            self.a8.typed.clear();
        }

        // Either pad works the console.
        let held = |button: Button| masks.iter().any(|mask| mask & (1 << button as u8) != 0);
        let reset = held(Button::R);
        if reset && !self.a8.reset {
            event(HostEventKind::Reset(ResetKind::Soft))?;
        }
        self.a8.reset = reset;
        let taps = self.a8.taps;
        let typed = |usage| self.a8.typed.contains(&usage);
        let want = [
            held(Button::Start) || typed(F4) || taps[Tap::Start as usize] > 0,
            held(Button::Select) || typed(F3) || taps[Tap::Select as usize] > 0,
            held(Button::X) || typed(F2) || taps[Tap::Option as usize] > 0,
        ];
        self.a8.taps = taps.map(|left| left.saturating_sub(1));
        let contacts = self.a8.observed.unwrap_or_default().console;
        for (index, key) in CONSOLE.into_iter().enumerate() {
            let seen = contacts[index];
            if want[index] != seen.pressed && (want[index] || !seen.releasing) {
                event(HostEventKind::Atari8Bit(a8::Input::Console {
                    key,
                    pressed: want[index],
                }))?;
            }
        }

        // The mouse turns the first pair of paddles.
        let pointer = devices
            .iter()
            .position(|&device| device == Some(A8_PADDLES));
        for (port, device) in devices.into_iter().enumerate() {
            let Some(device) = device else { continue };
            let jack = u8::try_from(port).expect("two jacks");
            let mask = masks[port];
            let bit = |button: Button| mask & (1 << button as u8) != 0;
            let input = match device {
                A8_JOYSTICK => a8::Input::Joystick(a8::JoystickInput {
                    port: jack,
                    up: bit(Button::Up),
                    down: bit(Button::Down),
                    left: bit(Button::Left),
                    right: bit(Button::Right),
                    trigger: bit(Button::B),
                }),
                A8_PADDLES => {
                    let mouse = if pointer == Some(port) {
                        mouse
                    } else {
                        TrackballInput::default()
                    };
                    let knobs = &mut self.a8.paddles[port];
                    let turn = |negative: Button, positive: Button| {
                        i32::from(bit(positive)) - i32::from(bit(negative))
                    };
                    // Clockwise, to the right, lowers the POT count.
                    knobs[0] -= PADDLE_KEY_STEP * turn(Button::Left, Button::Right)
                        + i32::from(mouse.delta[0]);
                    knobs[1] -= PADDLE_KEY_STEP * turn(Button::Up, Button::Down)
                        + i32::from(mouse.delta[1]);
                    for knob in knobs.iter_mut() {
                        *knob = (*knob).clamp(0, PADDLE_MAX);
                    }
                    a8::Input::Paddles(a8::PaddleInput {
                        port: jack,
                        positions: knobs.map(|knob| u8::try_from(knob).unwrap_or(u8::MAX)),
                        buttons: [
                            bit(Button::B) || mouse.buttons & 1 != 0,
                            bit(Button::A) || mouse.buttons & 2 != 0,
                        ],
                    })
                }
                A8_LIGHT_GUN => a8::Input::LightGun(gun_report(jack, gun, bit(Button::B))),
                _ => continue,
            };
            event(HostEventKind::Atari8Bit(input))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Binding, InputProvider, Layout, Port};

    /// Holds pad keys down and types a script, one change per field.
    #[derive(Default)]
    struct Host {
        held: Vec<u16>,
        typed: std::collections::VecDeque<(u16, bool)>,
    }

    impl InputProvider for Host {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for &key in &self.held {
                change(ControlChange {
                    control: Control::Key(key),
                    pressed: true,
                });
            }
        }

        fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
            for _ in 0..capacity {
                if let Some((key, pressed)) = self.typed.pop_front() {
                    change(ControlChange {
                        control: Control::Key(key),
                        pressed,
                    });
                }
            }
        }
    }

    fn sample(input: &mut Input, field: u64, devices: [Option<u32>; 2]) -> Vec<HostEventKind> {
        let mut events = Vec::new();
        input
            .latch(field, Time::md(field), devices, |event| {
                events.push(event.kind);
                Ok(())
            })
            .unwrap();
        events
    }

    fn console(key: a8::ConsoleKey, pressed: bool) -> HostEventKind {
        HostEventKind::Atari8Bit(a8::Input::Console { key, pressed })
    }

    fn contact(position: Position, pressed: bool) -> HostEventKind {
        HostEventKind::Atari8Bit(a8::keyboard::by_position(position, pressed).unwrap())
    }

    #[test]
    fn the_console_keys_are_reported_only_when_they_change() {
        let bindings = vec![Binding::new(Control::Key(0x28), Port::One, Button::Start)];
        let host = Host {
            held: vec![0x28],
            ..Host::default()
        };
        let mut input = Input::for_layout(host, bindings, Layout::Atari8Bit);
        let see = |input: &mut Input, console| {
            input.observe_a8(Some(Observed {
                console,
                ..Observed::default()
            }));
        };
        let open = ConsoleContact::default();
        let closed = ConsoleContact {
            pressed: true,
            releasing: false,
        };
        assert_eq!(
            sample(&mut input, 1, [None; 2]),
            [console(a8::ConsoleKey::Start, true)]
        );
        see(&mut input, [closed, open, open]);
        assert!(sample(&mut input, 2, [None; 2]).is_empty());
        // A loaded state may hold a key that nobody holds now, and may lack
        // the one that is held.
        input.loaded();
        see(&mut input, [open, open, closed]);
        assert_eq!(
            sample(&mut input, 3, [None; 2]),
            [
                console(a8::ConsoleKey::Start, true),
                console(a8::ConsoleKey::Option, false),
            ]
        );
    }

    #[test]
    fn a_power_on_releases_its_own_key_and_a_player_can_keep_it() {
        let booting = [
            ConsoleContact::default(),
            ConsoleContact::default(),
            ConsoleContact {
                pressed: true,
                releasing: true,
            },
        ];
        let observed = |console| {
            Some(Observed {
                console,
                ..Observed::default()
            })
        };
        // Nobody holds Option: the queued release stands, after a load too.
        let mut idle = Input::for_layout(Host::default(), Vec::new(), Layout::Atari8Bit);
        idle.observe_a8(observed(booting));
        assert!(sample(&mut idle, 1, [None; 2]).is_empty());
        idle.loaded();
        assert!(sample(&mut idle, 2, [None; 2]).is_empty());
        // The player holds it: it goes down again after that release.
        let host = Host {
            held: vec![0x1b],
            ..Host::default()
        };
        let bindings = vec![Binding::new(Control::Key(0x1b), Port::One, Button::X)];
        let mut held = Input::for_layout(host, bindings, Layout::Atari8Bit);
        held.observe_a8(observed(booting));
        assert!(sample(&mut held, 1, [None; 2]).is_empty());
        held.observe_a8(observed([ConsoleContact::default(); 3]));
        assert_eq!(
            sample(&mut held, 2, [None; 2]),
            [console(a8::ConsoleKey::Option, true)]
        );
    }

    #[test]
    fn a_captured_key_reaches_only_an_attached_keyboard() {
        let host = || Host {
            typed: [(0x04, true), (0x04, false)].into(),
            ..Host::default()
        };
        let mut input = Input::for_layout(host(), Vec::new(), Layout::Atari8Bit);
        assert!(sample(&mut input, 1, [None; 2]).is_empty());
        input.observe_a8(Some(Observed {
            keyboard: true,
            ..Observed::default()
        }));
        assert_eq!(
            sample(&mut input, 2, [None; 2]),
            [contact(Position::HomeRow(0), true)]
        );
        assert_eq!(
            sample(&mut input, 3, [None; 2]),
            [contact(Position::HomeRow(0), false)]
        );
    }

    #[test]
    fn arrows_press_the_cursor_chords_and_function_keys_the_console() {
        let mut state = State::default();
        let change = |usage, pressed| ControlChange {
            control: Control::Key(usage),
            pressed,
        };
        assert_eq!(
            state.type_key(change(0x52, true)),
            [
                contact(Position::Control, true),
                contact(Position::NumberRow(10), true),
            ]
        );
        assert_eq!(
            state.type_key(change(0x52, false)),
            [
                contact(Position::NumberRow(10), false),
                contact(Position::Control, false),
            ]
        );
        // The second Shift keeps the contact closed.
        assert_eq!(
            state.type_key(change(0xe1, true)),
            [contact(Position::Shift, true)]
        );
        assert!(state.type_key(change(0xe5, true)).is_empty());
        assert!(state.type_key(change(0xe1, false)).is_empty());
        assert_eq!(
            state.type_key(change(0xe5, false)),
            [contact(Position::Shift, false)]
        );
        assert_eq!(
            state.type_key(change(F5, true)),
            [HostEventKind::Reset(ResetKind::Soft)]
        );
        assert!(state.type_key(change(F5, false)).is_empty());
        assert!(state.type_key(change(F4, true)).is_empty());
        assert!(state.typed.contains(&F4));
    }

    #[test]
    fn each_jack_reports_the_device_in_it() {
        let bindings = vec![
            Binding::new(Control::Key(0x04), Port::One, Button::B),
            Binding::new(Control::Key(0x4f), Port::Two, Button::Right),
        ];
        let host = Host {
            held: vec![0x04, 0x4f],
            ..Host::default()
        };
        let mut input = Input::for_layout(host, bindings, Layout::Atari8Bit);
        let events = sample(&mut input, 1, [Some(A8_JOYSTICK), Some(A8_PADDLES)]);
        assert_eq!(
            events,
            [
                HostEventKind::Atari8Bit(a8::Input::Joystick(a8::JoystickInput {
                    port: 0,
                    up: false,
                    down: false,
                    left: false,
                    right: false,
                    trigger: true,
                })),
                HostEventKind::Atari8Bit(a8::Input::Paddles(a8::PaddleInput {
                    port: 1,
                    positions: [122, 128],
                    buttons: [false; 2],
                })),
            ]
        );
        assert!(sample(&mut input, 2, [Some(A8_EMPTY), None]).is_empty());
    }

    #[test]
    fn the_gun_aim_lands_inside_the_beam() {
        let aim = GunInput {
            x: 0,
            y: 500,
            offscreen: false,
            buttons: 1,
        };
        let report = gun_report(1, Some(aim), false);
        assert_eq!(
            (report.x, report.y, report.offscreen, report.trigger),
            (34, 247, false, true)
        );
        assert!(gun_report(0, None, false).offscreen);
    }
}
