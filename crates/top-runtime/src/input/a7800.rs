// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 host input (ADR-0038).
//!
//! One sample per jack goes out at every field cut, shaped by the device the
//! resolved board has in that jack: the `ProLine` pad and the 2600 joystick
//! share the pad rows, a SNES2Atari adapter takes all twelve SNES buttons,
//! paddles integrate keys and the mouse into a knob position, and the XG-1
//! light gun takes the mouse aim the window publishes. The driving controller,
//! keypad, Trak-Ball and the ST and Amiga mice follow the 2600 rules: the
//! mouse or the direction keys step them, and the keypad has fixed keys.
//!
//!
//! The console switches follow the machine: Reset, Select and Pause are held
//! while either jack's pad or a console command asks for them (a SNES2Atari
//! adapter keeps its own Start, Select and X), and the difficulty
//! switches flip from the level the machine reports, so a loaded state or a
//! rewind never leaves the desktop out of step.
//!
//! Events carry the edge after the cut: the board refuses an event at a cut
//! while MARIA holds the bus.
use super::atari::{POINTER_SPACING_LINES, Wheel, keypad_rows, pointer_steps};
use super::{Button, Input, apply_change, pad_masks};
use top_host_api::{EventError, GunInput, HostEvent, HostEventKind, Time, TrackballInput};
use top_session::a7800::ConsoleState;
use top_time::A7800Timebase;

/// The `ProLine` two-button pad.
pub const A7800_PROLINE: u32 = 1;
/// The 2600 joystick.
pub const A7800_JOYSTICK: u32 = 257;
/// A pair of 2600 paddles.
pub const A7800_PADDLES: u32 = 513;
/// The XG-1 light gun.
pub const A7800_LIGHT_GUN: u32 = 4;
/// The 2600 driving controller.
pub const A7800_DRIVING: u32 = 769;
/// The 2600 keypad.
pub const A7800_KEYPAD: u32 = 1025;
/// The CX22 Trak-Ball.
pub const A7800_TRACKBALL: u32 = 1281;
/// The Atari ST mouse.
pub const A7800_ST_MOUSE: u32 = 258;
/// The Amiga mouse.
pub const A7800_AMIGA_MOUSE: u32 = 514;
/// The SNES2Atari adapter with a SNES pad.
pub const A7800_SNES2ATARI: u32 = 1537;
/// The `SaveKey` or `AtariVox` in the right jack, which has nothing to press.
pub const A7800_ATARIVOX: u32 = 1792;

/// The pad buttons the board reads: the left (B) and right (A) fire and the
/// four directions.
const PAD_BUTTONS: u16 = 0x01f1;
/// All twelve SNES buttons, which the SNES2Atari adapter shifts out.
const SNES_BUTTONS: u16 = 0x0fff;
/// How long a momentary switch stays down when a command presses it, so that a
/// game that polls once per field cannot miss it.
const TAP_FIELDS: u8 = 4;
const PADDLE_CENTRE: i32 = 32_768;
const PADDLE_MAX: i32 = 65_535;
/// Knob travel per field while a direction key is held: about 0.75 s end to end.
const PADDLE_KEY_STEP: i32 = 1_500;
/// Knob travel per mouse count.
const PADDLE_MOUSE_STEP: i32 = 340;

/// What the desktop reads from an Atari 7800 before it samples a field.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Observed {
    pub console: ConsoleState,
    /// The native beam line of the presented picture's first row, which turns
    /// a gun aim inside the picture into the line the board expects.
    pub picture_top: u16,
}

#[derive(Clone, Debug)]
pub(super) struct State {
    observed: Option<Observed>,
    /// Fields left for Reset, Select and Pause pressed by a command.
    taps: [u8; 3],
    /// Pending flips of the left and right difficulty.
    flips: [bool; 2],
    paddles: [[i32; 2]; 2],
    wheel: [Wheel; 2],
    /// Mouse motion short of a whole encoder count.
    counts: [[i32; 2]; 2],
    /// The fire level a pointing device last sent.
    pointer_fire: [Option<bool>; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            observed: None,
            taps: [0; 3],
            flips: [false; 2],
            paddles: [[PADDLE_CENTRE; 2]; 2],
            wheel: [Wheel::default(); 2],
            counts: [[0; 2]; 2],
            pointer_fire: [None; 2],
        }
    }
}

impl State {
    /// A load or rewind moved the machine: forget what was about to be sent.
    pub(super) fn loaded(&mut self) {
        self.taps = [0; 3];
        self.flips = [false; 2];
        self.wheel = [Wheel::default(); 2];
        self.counts = [[0; 2]; 2];
        self.pointer_fire = [None; 2];
    }

    pub(super) fn tap(&mut self, switch: Tap) {
        self.taps[switch as usize] = TAP_FIELDS;
    }

    pub(super) fn flip_difficulty(&mut self, right: bool) {
        self.flips[usize::from(right)] ^= true;
    }
}

/// A momentary console switch.
#[derive(Clone, Copy)]
pub(super) enum Tap {
    Reset,
    Select,
    Pause,
}

impl Input {
    /// The switches and the picture as the machine has them at the cut about
    /// to be sampled.
    pub(crate) fn observe_a7800(&mut self, observed: Option<Observed>) {
        self.a7800.observed = observed;
    }

    #[allow(clippy::too_many_lines)] // One sample per jack and the switches, in cut order.
    pub(super) fn latch_a7800(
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
        // An event `offset` ticks after the first edge past the cut.
        let mut event = |offset: u64, kind| {
            push(HostEvent {
                at: Some(Time {
                    edge: cut.edge + 1 + offset,
                    ..cut
                }),
                kind,
            })
        };
        let observed = self.a7800.observed;
        if let Some(Observed { console: seen, .. }) = observed {
            // Either jack's pad works the console, except through a SNES2Atari
            // adapter, whose Start, Select and X belong to the game.
            let held = |button: Button| {
                devices.iter().zip(masks).any(|(&device, mask)| {
                    device != Some(A7800_SNES2ATARI) && mask & (1 << button as u8) != 0
                })
            };
            let [flip_left, flip_right] = std::mem::take(&mut self.a7800.flips);
            let taps = self.a7800.taps;
            let want = ConsoleState {
                reset: held(Button::X) || taps[Tap::Reset as usize] > 0,
                select: held(Button::Select) || taps[Tap::Select as usize] > 0,
                pause: held(Button::Start) || taps[Tap::Pause as usize] > 0,
                difficulty_a: [
                    seen.difficulty_a[0] ^ flip_left,
                    seen.difficulty_a[1] ^ flip_right,
                ],
            };
            self.a7800.taps = taps.map(|left| left.saturating_sub(1));
            if (want.reset, want.select, want.difficulty_a)
                != (seen.reset, seen.select, seen.difficulty_a)
            {
                event(
                    0,
                    HostEventKind::AtariSwitches {
                        reset: want.reset,
                        select: want.select,
                        // The 7800 has no TV type switch; the board ignores this.
                        color: true,
                        difficulty_a: want.difficulty_a,
                    },
                )?;
            }
            if want.pause != seen.pause {
                event(
                    0,
                    HostEventKind::AtariPause {
                        pressed: want.pause,
                    },
                )?;
            }
        }
        // The mouse drives the first jack that holds paddles, a wheel or a
        // pointing device.
        let pointer = devices.iter().position(|device| {
            matches!(
                device,
                Some(
                    A7800_PADDLES
                        | A7800_DRIVING
                        | A7800_TRACKBALL
                        | A7800_ST_MOUSE
                        | A7800_AMIGA_MOUSE
                )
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
                TrackballInput::default()
            };
            match device {
                A7800_PROLINE | A7800_JOYSTICK => event(
                    0,
                    HostEventKind::Pad {
                        port: jack,
                        buttons: mask & PAD_BUTTONS,
                    },
                )?,
                A7800_SNES2ATARI => event(
                    0,
                    HostEventKind::Pad {
                        port: jack,
                        buttons: mask & SNES_BUTTONS,
                    },
                )?,
                A7800_PADDLES => {
                    let knobs = &mut self.a7800.paddles[port];
                    let turn = |negative: Button, positive: Button| {
                        i32::from(bit(positive)) - i32::from(bit(negative))
                    };
                    // To the right, a knob has less resistance.
                    knobs[0] -= PADDLE_KEY_STEP * turn(Button::Left, Button::Right)
                        + PADDLE_MOUSE_STEP * i32::from(mouse.delta[0]);
                    knobs[1] -= PADDLE_KEY_STEP * turn(Button::Up, Button::Down)
                        + PADDLE_MOUSE_STEP * i32::from(mouse.delta[1]);
                    for knob in knobs.iter_mut() {
                        *knob = (*knob).clamp(0, PADDLE_MAX);
                    }
                    let resistance = knobs.map(|knob| u16::try_from(knob).unwrap_or(u16::MAX));
                    event(
                        0,
                        HostEventKind::AtariPaddles {
                            port: jack,
                            resistance,
                            fire: [
                                bit(Button::B) || mouse.buttons & 1 != 0,
                                bit(Button::A) || mouse.buttons & 2 != 0,
                            ],
                        },
                    )?;
                }
                A7800_DRIVING => {
                    let keys = i16::from(bit(Button::Right)) - i16::from(bit(Button::Left));
                    let steps = self.a7800.wheel[port].steps(mouse.delta[0], keys);
                    event(
                        0,
                        HostEventKind::AtariDriving {
                            port: jack,
                            steps,
                            fire: bit(Button::B) || mouse.buttons & 1 != 0,
                        },
                    )?;
                }
                A7800_KEYPAD => event(
                    0,
                    HostEventKind::AtariKeypad {
                        port: jack,
                        rows: keypad_rows(&self.pressed),
                    },
                )?,
                A7800_TRACKBALL | A7800_ST_MOUSE | A7800_AMIGA_MOUSE => {
                    let keys = [
                        i32::from(bit(Button::Right)) - i32::from(bit(Button::Left)),
                        i32::from(bit(Button::Down)) - i32::from(bit(Button::Up)),
                    ];
                    let steps = pointer_steps(&mut self.a7800.counts[port], mouse.delta, keys);
                    let fire = bit(Button::B) || mouse.buttons != 0;
                    let trackball = device == A7800_TRACKBALL;
                    for (offset, delta) in
                        pointer_samples(steps, fire, self.a7800.pointer_fire[port])
                    {
                        event(offset, pointer_event(trackball, jack, delta, fire))?;
                    }
                    self.a7800.pointer_fire[port] = Some(fire);
                }
                A7800_LIGHT_GUN => {
                    let top = observed.map_or(0, |observed| observed.picture_top);
                    event(
                        0,
                        HostEventKind::Gun {
                            port: jack,
                            secondary: false,
                            input: gun_sample(gun, top, bit(Button::B)),
                        },
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The encoder steps to send for one field and their tick offsets from the
/// first. The mouse encoders carry one phase per sample, so each count goes
/// out on its own, spread down the field. With no motion, the button level
/// goes out only when it changed.
fn pointer_samples(steps: [i32; 2], fire: bool, sent: Option<bool>) -> Vec<(u64, [i16; 2])> {
    let count = steps.map(i32::unsigned_abs).into_iter().max().unwrap_or(0);
    if count == 0 {
        return if sent == Some(fire) {
            Vec::new()
        } else {
            vec![(0, [0; 2])]
        };
    }
    (0..count)
        .map(|index| {
            let unit = |axis: i32| {
                if index < axis.unsigned_abs() {
                    i16::try_from(axis.signum()).unwrap_or(0)
                } else {
                    0
                }
            };
            let offset = u64::from(index) * POINTER_SPACING_LINES * A7800Timebase::MARIA_LINE;
            (offset, [unit(steps[0]), unit(steps[1])])
        })
        .collect()
}

/// A Trak-Ball or mouse sample. `delta` is positive right and down; the mouse
/// event counts up as positive.
fn pointer_event(trackball: bool, port: u32, delta: [i16; 2], fire: bool) -> HostEventKind {
    if trackball {
        HostEventKind::Trackball {
            port,
            input: TrackballInput {
                delta,
                buttons: u8::from(fire),
            },
        }
    } else {
        HostEventKind::Mouse {
            port,
            dx: i32::from(delta[0]),
            dy: -i32::from(delta[1]),
            buttons: u8::from(fire),
        }
    }
}

/// The board's gun sample: the aim moved down to the native beam line, and
/// the trigger from the mouse's primary button or the pad's fire.
pub(super) fn gun_sample(aim: Option<GunInput>, picture_top: u16, fire: bool) -> GunInput {
    let mut sample = aim.unwrap_or_default();
    if !sample.offscreen {
        sample.y = sample.y.saturating_add(picture_top);
    }
    sample.buttons = u8::from(fire || sample.buttons & 1 != 0);
    sample
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Binding, Control, ControlChange, InputProvider, Layout, Port};

    /// Holds one key down.
    struct Held(u16);

    impl InputProvider for Held {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            change(ControlChange {
                control: Control::Key(self.0),
                pressed: true,
            });
        }
    }

    #[test]
    fn either_pad_works_the_console_but_an_adapter_keeps_its_start() {
        let paused = |right: u32| {
            let key = 0x13;
            let bindings = vec![Binding::new(Control::Key(key), Port::Two, Button::Start)];
            let mut input = Input::for_layout(Held(key), bindings, Layout::Atari7800);
            input.observe_a7800(Some(Observed::default()));
            let mut pressed = false;
            input
                .latch(
                    1,
                    Time::a7800(1),
                    [Some(A7800_PROLINE), Some(right)],
                    |event| {
                        pressed |= event.kind == HostEventKind::AtariPause { pressed: true };
                        Ok(())
                    },
                )
                .unwrap();
            pressed
        };
        assert!(paused(A7800_PROLINE));
        assert!(!paused(A7800_SNES2ATARI));
    }

    #[test]
    fn a_paddle_turned_to_the_right_has_less_resistance() {
        let first_knob = |button: Button| {
            let key = 0x13;
            let bindings = vec![Binding::new(Control::Key(key), Port::One, button)];
            let mut input = Input::for_layout(Held(key), bindings, Layout::Atari7800);
            input.observe_a7800(Some(Observed::default()));
            let mut place = None;
            input
                .latch(1, Time::a7800(1), [Some(A7800_PADDLES), None], |event| {
                    if let HostEventKind::AtariPaddles { resistance, .. } = event.kind {
                        place = Some(resistance[0]);
                    }
                    Ok(())
                })
                .unwrap();
            place
        };
        assert_eq!(first_knob(Button::Right), Some(31_268));
        assert_eq!(first_knob(Button::Left), Some(34_268));
    }

    /// Issue #5388: the same rhythm as on the 2600.
    #[test]
    fn a_held_direction_turns_the_wheel_every_four_fields() {
        let key = 0x13;
        let bindings = vec![Binding::new(Control::Key(key), Port::One, Button::Left)];
        let mut input = Input::for_layout(Held(key), bindings, Layout::Atari7800);
        input.observe_a7800(Some(Observed::default()));
        let mut turned = Vec::new();
        for field in 0..9 {
            let devices = [Some(A7800_DRIVING), None];
            input
                .latch(field, Time::a7800(field), devices, |event| {
                    if let HostEventKind::AtariDriving { steps, .. } = event.kind {
                        turned.push(steps);
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(turned, [-1, 0, 0, 0, -1, 0, 0, 0, -1]);
    }

    #[test]
    fn gun_aim_moves_to_the_native_line_and_keeps_only_the_trigger() {
        let aim = GunInput {
            x: 40,
            y: 10,
            offscreen: false,
            buttons: 0b0000_0110,
        };
        let sample = gun_sample(Some(aim), 16, false);
        assert_eq!((sample.x, sample.y, sample.buttons), (40, 26, 0));
        assert_eq!(gun_sample(Some(aim), 16, true).buttons, 1);
    }

    #[test]
    fn pointer_counts_go_out_one_phase_at_a_time() {
        let samples = pointer_samples([2, -1], false, Some(false));
        assert_eq!(
            samples,
            vec![
                (0, [1, -1]),
                (POINTER_SPACING_LINES * A7800Timebase::MARIA_LINE, [1, 0]),
            ]
        );
        assert!(pointer_samples([0, 0], true, Some(true)).is_empty());
        assert_eq!(
            pointer_samples([0, 0], true, Some(false)),
            vec![(0, [0, 0])]
        );
    }

    #[test]
    fn a_mouse_sample_counts_up_as_positive() {
        assert_eq!(
            pointer_event(false, 1, [1, 1], true),
            HostEventKind::Mouse {
                port: 1,
                dx: 1,
                dy: -1,
                buttons: 1
            }
        );
        assert!(matches!(
            pointer_event(true, 0, [1, 1], false),
            HostEventKind::Trackball { .. }
        ));
    }

    #[test]
    fn an_offscreen_gun_stays_offscreen() {
        let sample = gun_sample(None, 16, false);
        assert!(sample.offscreen);
        assert_eq!(sample.y, GunInput::default().y);
    }
}
