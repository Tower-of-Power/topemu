// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 host input (ADR-0038).
//!
//! One sample per jack goes out at every field cut, shaped by the device the
//! resolved board has in that jack: the `ProLine` pad and the 2600 joystick
//! share the pad rows, paddles integrate keys and the mouse into a knob
//! position, and the XG-1 light gun takes the mouse aim the window publishes.
//!
//! The console switches follow the machine: Reset, Select and Pause are held
//! while a pad button or a console command asks for them, and the difficulty
//! switches flip from the level the machine reports, so a loaded state or a
//! rewind never leaves the desktop out of step.
//!
//! Events carry the edge after the cut: the board refuses an event at a cut
//! while MARIA holds the bus.
use super::{Button, Input, apply_change, pad_masks};
use top_host_api::{EventError, GunInput, HostEvent, HostEventKind, Time, TrackballInput};
use top_session::a7800::ConsoleState;

/// The `ProLine` two-button pad.
pub const A7800_PROLINE: u32 = 1;
/// The 2600 joystick.
pub const A7800_JOYSTICK: u32 = 257;
/// A pair of 2600 paddles.
pub const A7800_PADDLES: u32 = 513;
/// The XG-1 light gun.
pub const A7800_LIGHT_GUN: u32 = 4;

/// The pad buttons the board reads: the left (B) and right (A) fire and the
/// four directions.
const PAD_BUTTONS: u16 = 0x01f1;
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
}

impl Default for State {
    fn default() -> Self {
        Self {
            observed: None,
            taps: [0; 3],
            flips: [false; 2],
            paddles: [[PADDLE_CENTRE; 2]; 2],
        }
    }
}

impl State {
    /// A load or rewind moved the machine: forget what was about to be sent.
    pub(super) fn loaded(&mut self) {
        self.taps = [0; 3];
        self.flips = [false; 2];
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
        let mut event = |kind| {
            push(HostEvent {
                at: Some(Time {
                    edge: cut.edge + 1,
                    ..cut
                }),
                kind,
            })
        };
        let observed = self.a7800.observed;
        if let Some(Observed { console: seen, .. }) = observed {
            let held = |button: Button| masks.iter().any(|mask| mask & (1 << button as u8) != 0);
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
                event(HostEventKind::AtariSwitches {
                    reset: want.reset,
                    select: want.select,
                    // The 7800 has no TV type switch; the board ignores this.
                    color: true,
                    difficulty_a: want.difficulty_a,
                })?;
            }
            if want.pause != seen.pause {
                event(HostEventKind::AtariPause {
                    pressed: want.pause,
                })?;
            }
        }
        // The mouse drives the first jack that holds paddles.
        let pointer = devices
            .iter()
            .position(|&device| device == Some(A7800_PADDLES));
        for (port, device) in devices.into_iter().enumerate() {
            let Some(device) = device else { continue };
            let jack = u32::try_from(port).expect("two jacks");
            let mask = masks[port];
            let bit = |button: Button| mask & (1 << button as u8) != 0;
            match device {
                A7800_PROLINE | A7800_JOYSTICK => event(HostEventKind::Pad {
                    port: jack,
                    buttons: mask & PAD_BUTTONS,
                })?,
                A7800_PADDLES => {
                    let mouse = if pointer == Some(port) {
                        mouse
                    } else {
                        TrackballInput::default()
                    };
                    let knobs = &mut self.a7800.paddles[port];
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
                    event(HostEventKind::AtariPaddles {
                        port: jack,
                        resistance: knobs.map(|knob| u16::try_from(knob).unwrap_or(u16::MAX)),
                        fire: [
                            bit(Button::B) || mouse.buttons & 1 != 0,
                            bit(Button::A) || mouse.buttons & 2 != 0,
                        ],
                    })?;
                }
                A7800_LIGHT_GUN => {
                    let top = observed.map_or(0, |observed| observed.picture_top);
                    event(HostEventKind::Gun {
                        port: jack,
                        secondary: false,
                        input: gun_sample(gun, top, bit(Button::B)),
                    })?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The board's gun sample: the aim moved down to the native beam line, and
/// the trigger from the mouse's primary button or the pad's fire.
fn gun_sample(aim: Option<GunInput>, picture_top: u16, fire: bool) -> GunInput {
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
    fn an_offscreen_gun_stays_offscreen() {
        let sample = gun_sample(None, 16, false);
        assert!(sample.offscreen);
        assert_eq!(sample.y, GunInput::default().y);
    }
}
