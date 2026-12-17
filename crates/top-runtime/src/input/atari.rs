// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 host input (ADR-0020, "Power, input and identity").
//!
//! One sample per jack goes out at every field cut, shaped by the device that
//! is plugged in at that cut: a stick, a Booster Grip, a Joystick 2B+ or a
//! Mega Drive pad share the pad rows, paddles integrate keys and the mouse
//! into a knob position, the driving controller turns the wheel one Gray-code
//! step at a time, and the keypad reads fixed keys. The console switches
//! follow the machine: Game Reset and Select are held while a pad button or a
//! console command asks for them, and the latched switches flip from the level
//! the machine reports, so a loaded state or a rewind never leaves the
//! desktop out of step.
use super::{Button, Control, Input, apply_change, pad_masks};
use std::collections::BTreeSet;
use top_host_api::{EventError, HostEvent, HostEventKind, Time};
use top_session::ConsoleSwitches;

/// A console switch the desktop operates, as opposed to a pad button.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleAction {
    /// Press Game Reset for a few fields.
    GameReset,
    /// Press Select for a few fields.
    Select,
    /// Flip TV Type between Color and B&W.
    ToggleColour,
    /// Flip the left difficulty between A and B.
    ToggleLeftDifficulty,
    /// Flip the right difficulty between A and B.
    ToggleRightDifficulty,
}

/// How long a momentary switch stays down when a command presses it, so that a
/// game that polls once per field cannot miss it.
const TAP_FIELDS: u8 = 4;
const PADDLE_CENTRE: i32 = 32_768;
const PADDLE_MAX: i32 = 65_535;
/// Knob travel per field while a direction key is held: about 0.75 s end to end.
const PADDLE_KEY_STEP: i32 = 1_500;
/// Knob travel per mouse count.
const PADDLE_MOUSE_STEP: i32 = 340;
/// Mouse counts per wheel step of the driving controller.
const DRIVING_MOUSE_COUNTS: i32 = 6;

/// Fixed keypad keys: three columns by four rows, 1-9 and 0 on the number
/// row, `[` for `*` and `]` for `#`. The numeric keypad works too.
const KEYPAD: [[[u16; 2]; 3]; 4] = [
    [[0x1e, 0x59], [0x1f, 0x5a], [0x20, 0x5b]],
    [[0x21, 0x5c], [0x22, 0x5d], [0x23, 0x5e]],
    [[0x24, 0x5f], [0x25, 0x60], [0x26, 0x61]],
    [[0x2f, 0x55], [0x27, 0x62], [0x30, 0x63]],
];

#[derive(Clone, Debug)]
pub(super) struct State {
    console: Option<ConsoleSwitches>,
    taps: [u8; 2],
    flips: [bool; 3],
    paddles: [[i32; 2]; 2],
    wheel: [i32; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            console: None,
            taps: [0; 2],
            flips: [false; 3],
            paddles: [[PADDLE_CENTRE; 2]; 2],
            wheel: [0; 2],
        }
    }
}

impl State {
    /// A load or rewind moved the machine: forget what was about to be sent.
    pub(super) fn loaded(&mut self) {
        self.taps = [0; 2];
        self.flips = [false; 3];
        self.wheel = [0; 2];
    }
}

impl Input {
    /// Press or flip a console switch from the next field cut.
    pub(crate) fn console_action(&mut self, action: ConsoleAction) {
        match action {
            ConsoleAction::GameReset => self.atari.taps[0] = TAP_FIELDS,
            ConsoleAction::Select => self.atari.taps[1] = TAP_FIELDS,
            ConsoleAction::ToggleColour => self.atari.flips[0] ^= true,
            ConsoleAction::ToggleLeftDifficulty => self.atari.flips[1] ^= true,
            ConsoleAction::ToggleRightDifficulty => self.atari.flips[2] ^= true,
        }
    }

    /// The switches as the machine reads them at the cut about to be sampled.
    pub(crate) fn observe_console(&mut self, console: Option<ConsoleSwitches>) {
        self.atari.console = console;
    }

    #[allow(clippy::too_many_lines)] // One sample per jack and the switches, in cut order.
    pub(super) fn latch_atari(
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
        let mut event = |kind| {
            push(HostEvent {
                at: Some(cut),
                kind,
            })
        };
        if let Some(seen) = self.atari.console {
            let held = |button: Button| masks.iter().any(|mask| mask & (1 << button as u8) != 0);
            let [mut flip_colour, flip_left, flip_right] = std::mem::take(&mut self.atari.flips);
            // A SECAM console ignores TV Type: there is nothing to flip.
            flip_colour &= seen.colour_wired;
            let want = ConsoleSwitches {
                reset: held(Button::Start) || self.atari.taps[0] > 0,
                select: held(Button::Select) || self.atari.taps[1] > 0,
                colour: seen.colour ^ flip_colour,
                difficulty_a: [
                    seen.difficulty_a[0] ^ flip_left,
                    seen.difficulty_a[1] ^ flip_right,
                ],
                colour_wired: seen.colour_wired,
            };
            self.atari.taps = self.atari.taps.map(|left| left.saturating_sub(1));
            if want != seen {
                event(HostEventKind::AtariSwitches {
                    reset: want.reset,
                    select: want.select,
                    color: want.colour,
                    difficulty_a: want.difficulty_a,
                })?;
            }
        }
        // The mouse drives the first jack that holds a paddle or a wheel.
        let pointer = devices.iter().position(|device| {
            matches!(
                device,
                Some(top_session::A2600_PADDLES | top_session::A2600_DRIVING)
            )
        });
        for (port, device) in devices.into_iter().enumerate() {
            let Some(device) = device else { continue };
            let jack = u32::try_from(port).expect("two jacks");
            let mask = masks[port];
            let bit = |button: Button| mask & (1 << button as u8) != 0;
            let mouse = if pointer == Some(port) {
                mouse
            } else {
                top_host_api::TrackballInput::default()
            };
            let kind = match device {
                top_session::A2600_JOYSTICK
                | top_session::A2600_BOOSTER_GRIP
                | top_session::A2600_MEGA_DRIVE_PAD
                | top_session::A2600_JOYSTICK_2B => HostEventKind::AtariJoypadExtra {
                    port: jack,
                    directions: ((mask >> Button::Up as u8) & 0xf) as u8,
                    fire: bit(Button::B),
                    extra: [bit(Button::A), bit(Button::Y)],
                },
                top_session::A2600_PADDLES => {
                    let knobs = &mut self.atari.paddles[port];
                    let turn = |negative: Button, positive: Button| {
                        i32::from(bit(positive)) - i32::from(bit(negative))
                    };
                    knobs[0] += PADDLE_KEY_STEP * turn(Button::Left, Button::Right)
                        + PADDLE_MOUSE_STEP * i32::from(mouse.delta[0]);
                    knobs[1] += PADDLE_KEY_STEP * turn(Button::Up, Button::Down)
                        + PADDLE_MOUSE_STEP * i32::from(mouse.delta[1]);
                    for knob in knobs.iter_mut() {
                        *knob = (*knob).clamp(0, PADDLE_MAX);
                    }
                    let knobs = *knobs;
                    HostEventKind::AtariPaddles {
                        port: jack,
                        resistance: knobs.map(|knob| u16::try_from(knob).unwrap_or(u16::MAX)),
                        fire: [
                            bit(Button::B) || mouse.buttons & 1 != 0,
                            bit(Button::A) || mouse.buttons & 2 != 0,
                        ],
                    }
                }
                top_session::A2600_DRIVING => {
                    let wheel = &mut self.atari.wheel[port];
                    *wheel += i32::from(mouse.delta[0]);
                    let from_mouse = *wheel / DRIVING_MOUSE_COUNTS;
                    *wheel -= from_mouse * DRIVING_MOUSE_COUNTS;
                    let from_keys = i32::from(bit(Button::Right)) - i32::from(bit(Button::Left));
                    HostEventKind::AtariDriving {
                        port: jack,
                        steps: i16::try_from(from_mouse + from_keys).unwrap_or(0),
                        fire: bit(Button::B) || mouse.buttons & 1 != 0,
                    }
                }
                top_session::A2600_KEYPAD => HostEventKind::AtariKeypad {
                    port: jack,
                    rows: keypad_rows(&self.pressed),
                },
                _ => continue,
            };
            event(kind)?;
        }
        Ok(())
    }
}

fn keypad_rows(pressed: &BTreeSet<Control>) -> [u8; 4] {
    KEYPAD.map(|row| {
        row.iter().enumerate().fold(0, |bits, (column, keys)| {
            let down = keys
                .iter()
                .any(|&usage| pressed.contains(&Control::Key(usage)));
            bits | (u8::from(down) << column)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Binding, Layout, Port, ScriptedInput};

    fn input(script: ScriptedInput) -> Input {
        Input::for_layout(script, Layout::Atari2600.defaults(), Layout::Atari2600)
    }

    fn collect(input: &mut Input, field: u64, devices: [Option<u32>; 2]) -> Vec<HostEventKind> {
        let mut events = Vec::new();
        input
            .latch(field, Time::md(field), devices, |event| {
                events.push(event.kind);
                Ok(())
            })
            .unwrap();
        events
    }

    fn switches(colour: bool) -> ConsoleSwitches {
        ConsoleSwitches {
            reset: false,
            select: false,
            colour,
            difficulty_a: [true, true],
            colour_wired: true,
        }
    }

    #[test]
    fn a_joystick_sample_carries_the_stick_fire_and_extra_buttons() {
        let mut script = ScriptedInput::default();
        for key in [0x52, 0x04, 0x16] {
            script.push(
                0,
                crate::input::ControlChange {
                    control: Control::Key(key),
                    pressed: true,
                },
            );
        }
        let mut input = input(script);
        let events = collect(&mut input, 0, [Some(1), Some(1)]);
        assert_eq!(
            events[0],
            HostEventKind::AtariJoypadExtra {
                port: 0,
                directions: 0b0001,
                fire: true,
                extra: [true, false],
            }
        );
        assert_eq!(events.len(), 2, "one sample per jack");
    }

    #[test]
    fn a_jack_with_nothing_or_storage_gets_no_sample() {
        let mut input = input(ScriptedInput::default());
        let events = collect(&mut input, 0, [Some(0), Some(8)]);
        assert!(events.is_empty());
    }

    #[test]
    fn game_reset_is_held_for_a_few_fields_then_released() {
        let mut input = input(ScriptedInput::default());
        input.observe_console(Some(switches(true)));
        input.console_action(ConsoleAction::GameReset);
        let first = collect(&mut input, 0, [None, None]);
        assert_eq!(
            first,
            [HostEventKind::AtariSwitches {
                reset: true,
                select: false,
                color: true,
                difficulty_a: [true, true],
            }]
        );
        // The machine now reports the press; it stays pressed for the tap.
        let mut held = switches(true);
        held.reset = true;
        for field in 1..TAP_FIELDS.into() {
            input.observe_console(Some(held));
            assert!(collect(&mut input, field, [None, None]).is_empty());
        }
        input.observe_console(Some(held));
        let release = collect(&mut input, 9, [None, None]);
        assert_eq!(
            release,
            [HostEventKind::AtariSwitches {
                reset: false,
                select: false,
                color: true,
                difficulty_a: [true, true],
            }]
        );
    }

    #[test]
    fn a_flip_follows_the_level_the_machine_reports() {
        let mut input = input(ScriptedInput::default());
        input.observe_console(Some(switches(false)));
        input.console_action(ConsoleAction::ToggleColour);
        let events = collect(&mut input, 0, [None, None]);
        assert_eq!(
            events,
            [HostEventKind::AtariSwitches {
                reset: false,
                select: false,
                color: true,
                difficulty_a: [true, true],
            }]
        );
        // Flipped once: the next field has nothing left to send.
        input.observe_console(Some(switches(true)));
        assert!(collect(&mut input, 1, [None, None]).is_empty());
    }

    #[test]
    fn paddle_keys_turn_the_knob_and_stay_inside_the_travel() {
        // Right is pressed once and held: the knob keeps turning until it
        // reaches the end of its travel and then stays there.
        let mut script = ScriptedInput::default();
        script.push(
            0,
            crate::input::ControlChange {
                control: Control::Key(0x4f),
                pressed: true,
            },
        );
        let mut input = input(script);
        let mut last = 0;
        for field in 0..40 {
            let events = collect(&mut input, field, [Some(2), None]);
            let HostEventKind::AtariPaddles { resistance, .. } = &events[0] else {
                panic!("expected a paddle sample");
            };
            assert!(resistance[0] >= last);
            last = resistance[0];
        }
        assert_eq!(last, u16::MAX);
    }

    #[test]
    fn keypad_keys_fill_the_matrix() {
        let mut script = ScriptedInput::default();
        for key in [0x1e, 0x27] {
            script.push(
                0,
                crate::input::ControlChange {
                    control: Control::Key(key),
                    pressed: true,
                },
            );
        }
        let mut input = input(script);
        let events = collect(&mut input, 0, [Some(4), None]);
        assert_eq!(
            events,
            [HostEventKind::AtariKeypad {
                port: 0,
                rows: [0b001, 0, 0, 0b010],
            }]
        );
    }

    #[test]
    fn default_bindings_press_each_row_once() {
        let rows = Layout::Atari2600.defaults();
        let count = |port, button| {
            rows.iter()
                .filter(|row: &&Binding| row.port == port && row.button == button)
                .count()
        };
        assert_eq!(count(Port::One, Button::B), 2);
        assert_eq!(count(Port::One, Button::Start), 2);
        assert_eq!(
            count(Port::Two, Button::Start),
            0,
            "console buttons are port one's"
        );
    }
}
