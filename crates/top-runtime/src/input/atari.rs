// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 host input (ADR-0020, "Power, input and identity").
//!
//! One sample per jack goes out at every field cut, shaped by the device that
//! is plugged in at that cut: a stick, a Booster Grip, a Joystick 2B+ or a
//! Mega Drive pad share the pad rows, paddles integrate keys and the mouse
//! into a knob position, the driving controller turns the wheel one Gray-code
//! step at a time, and the keypad reads fixed keys.
//!
//! The pointing devices (Trak-Ball, Atari mouse and Amiga mouse) take the
//! mouse or the direction keys as encoder counts. A guest only sees the
//! counts its encoder phase shows between two reads, so a field's counts are
//! spread over the field, one per event, instead of landing at one tick. The
//! `MindLink` keeps a sensor position that the mouse or the left and right
//! keys move, and reloads its word at every field, because the device never
//! wraps and a guest reads a word once per frame. The `CompuMate`
//! keyboard reads the captured physical keyboard and sends only the keys whose
//! level changed.
//!
//! The console switches follow the machine: Game Reset and Select are held
//! while a pad button or a console command asks for them, and the latched
//! switches flip from the level the machine reports, so a loaded state or a
//! rewind never leaves the desktop out of step.
use super::{Button, Control, Input, a8, a7800::Tap, apply_change, pad_masks};
use std::collections::BTreeSet;
use top_core::a2600::LINE_TICKS;
use top_host_api::{EventError, HostEvent, HostEventKind, Time, TrackballInput};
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
    /// Press the Atari 7800's Pause for a few fields.
    Pause,
    /// Press the Atari XEGS's Start for a few fields.
    Start,
    /// Press the Atari XEGS's Option for a few fields.
    Option,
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
/// Mouse counts per encoder count of a pointing device.
const POINTER_MOUSE_COUNTS: i32 = 2;
/// Encoder counts per field while a direction key is held.
const POINTER_KEY_COUNTS: i32 = 2;
/// The most encoder counts one field delivers on an axis. Faster motion is
/// dropped: a guest cannot follow more than a count or two per read anyway.
const POINTER_MAX_COUNTS: i32 = 8;
/// Scan lines between two encoder counts of one field.
pub(super) const POINTER_SPACING_LINES: u64 = 24;

/// The word a `MindLink` holds at power-on and after an attach.
const MINDLINK_POWER_ON: u16 = 0x2a00;
/// Travel of the sensor position, the range the I/O spec records.
const MINDLINK_MIN: i32 = 0x0b00;
const MINDLINK_MAX: i32 = 0x6500;
/// Sensor travel per mouse count, and per field while a key is held.
const MINDLINK_MOUSE_STEP: i32 = 64;
const MINDLINK_KEY_STEP: i32 = 384;
/// The host-supplied bit 15 of the word, set while a button is held.
const MINDLINK_BUTTON: u16 = 1 << 15;

const MATE_ROWS: usize = 4;
const MATE_COLUMNS: usize = 10;
/// Captured key transitions admitted per field.
const MATE_KEYS_PER_FIELD: usize = 16;
/// Key events one field may send, so that a burst never fills the queue.
const MATE_EVENTS_PER_FIELD: usize = 24;
/// Keys whose level is sent again per field after a load.
const MATE_REFRESH_CELLS: usize = 8;
/// `CompuMate` keys by HID usage, one row per matrix row and one entry per
/// column: 7 6 8 2 3 0 9 5 1 4 on the top row, then U Y I W E P O T Q R,
/// J H K S D Enter L G A F, and M N < X C Space > B Z V on the bottom row.
/// `<` and `>` are also on `[` and `]`, which are not listed here.
const MATE: [[u16; MATE_COLUMNS]; MATE_ROWS] = [
    [0x24, 0x23, 0x25, 0x1f, 0x20, 0x27, 0x26, 0x22, 0x1e, 0x21],
    [0x18, 0x1c, 0x0c, 0x1a, 0x08, 0x13, 0x12, 0x17, 0x14, 0x15],
    [0x0d, 0x0b, 0x0e, 0x16, 0x07, 0x28, 0x0f, 0x0a, 0x04, 0x09],
    [0x10, 0x11, 0x36, 0x1b, 0x06, 0x2c, 0x37, 0x05, 0x1d, 0x19],
];
/// Function is either Ctrl key and Shift is either Shift key.
const MATE_FUNCTION: [u16; 2] = [0xe0, 0xe4];
const MATE_SHIFT: [u16; 2] = [0xe1, 0xe5];

/// Fixed keypad keys: three columns by four rows, 1-9 and 0 on the number
/// row, `[` for `*` and `]` for `#`. The numeric keypad works too.
const KEYPAD: [[[u16; 2]; 3]; 4] = [
    [[0x1e, 0x59], [0x1f, 0x5a], [0x20, 0x5b]],
    [[0x21, 0x5c], [0x22, 0x5d], [0x23, 0x5e]],
    [[0x24, 0x5f], [0x25, 0x60], [0x26, 0x61]],
    [[0x2f, 0x55], [0x27, 0x62], [0x30, 0x63]],
];

/// What the host knows about the `CompuMate` keyboard.
#[derive(Clone, Debug)]
struct Mate {
    /// The keyboard was plugged in at the last sample.
    plugged: bool,
    /// Physical keys that are down, by HID usage.
    held: BTreeSet<u16>,
    /// The level of each matrix key as last sent, by row and column.
    sent: [[bool; MATE_COLUMNS]; MATE_ROWS],
    /// Function and Shift as last sent, or `None` when they must go again.
    modifiers: Option<[bool; 2]>,
    /// The next key to send again after a load, if a pass is under way.
    refresh: Option<usize>,
}

impl Default for Mate {
    fn default() -> Self {
        Self {
            plugged: false,
            held: BTreeSet::new(),
            sent: [[false; MATE_COLUMNS]; MATE_ROWS],
            modifiers: Some([false; 2]),
            refresh: None,
        }
    }
}

/// A paddle, a wheel, a pointing device or a head controller.
pub(super) const fn takes_mouse(device: u32) -> bool {
    matches!(
        device,
        top_session::A2600_PADDLES
            | top_session::A2600_DRIVING
            | top_session::A2600_TRACKBALL
            | top_session::A2600_ATARI_MOUSE
            | top_session::A2600_AMIGA_MOUSE
            | top_session::A2600_MINDLINK
    )
}

#[derive(Clone, Debug)]
pub(super) struct State {
    console: Option<ConsoleSwitches>,
    taps: [u8; 2],
    flips: [bool; 3],
    paddles: [[i32; 2]; 2],
    wheel: [i32; 2],
    /// Mouse counts per jack that do not yet make an encoder count.
    counts: [[i32; 2]; 2],
    /// The button level last sent to each pointing device, or `None` when it
    /// must go again.
    pointer_fire: [Option<bool>; 2],
    /// The sensor position of each `MindLink`, and the word last sent to it.
    mind_position: [i32; 2],
    /// What each jack held at the previous sample, to see an attach.
    seen: [Option<u32>; 2],
    mate: Mate,
}

impl Default for State {
    fn default() -> Self {
        Self {
            console: None,
            taps: [0; 2],
            flips: [false; 3],
            paddles: [[PADDLE_CENTRE; 2]; 2],
            wheel: [0; 2],
            counts: [[0; 2]; 2],
            pointer_fire: [Some(false); 2],
            mind_position: [i32::from(MINDLINK_POWER_ON); 2],
            seen: [None; 2],
            mate: Mate::default(),
        }
    }
}

impl State {
    /// A load or rewind moved the machine: forget what was about to be sent
    /// and what the machine was last told.
    pub(super) fn loaded(&mut self) {
        self.taps = [0; 2];
        self.flips = [false; 3];
        self.wheel = [0; 2];
        self.counts = [[0; 2]; 2];
        self.pointer_fire = [None; 2];
        self.mate.modifiers = None;
        self.mate.refresh = Some(0);
    }
}

impl Input {
    /// Press or flip a console switch from the next field cut.
    pub(crate) fn console_action(&mut self, action: ConsoleAction) {
        // Only one console's latch runs, so both hear the switch.
        match action {
            ConsoleAction::GameReset => {
                self.atari.taps[0] = TAP_FIELDS;
                self.a7800.tap(Tap::Reset);
            }
            ConsoleAction::Select => {
                self.atari.taps[1] = TAP_FIELDS;
                self.a7800.tap(Tap::Select);
                self.a8.tap(a8::Tap::Select);
            }
            ConsoleAction::Start => self.a8.tap(a8::Tap::Start),
            ConsoleAction::Option => self.a8.tap(a8::Tap::Option),
            ConsoleAction::Pause => self.a7800.tap(Tap::Pause),
            ConsoleAction::ToggleColour => self.atari.flips[0] ^= true,
            ConsoleAction::ToggleLeftDifficulty => {
                self.atari.flips[1] ^= true;
                self.a7800.flip_difficulty(false);
            }
            ConsoleAction::ToggleRightDifficulty => {
                self.atari.flips[2] ^= true;
                self.a7800.flip_difficulty(true);
            }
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
        self.note_attaches(devices);
        // An event at `offset` ticks past the cut.
        let mut event = |offset: u64, kind| {
            push(HostEvent {
                at: Some(Time {
                    edge: cut.edge + offset,
                    ..cut
                }),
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
                event(
                    0,
                    HostEventKind::AtariSwitches {
                        reset: want.reset,
                        select: want.select,
                        color: want.colour,
                        difficulty_a: want.difficulty_a,
                    },
                )?;
            }
        }
        for kind in self.compumate_events(devices.contains(&Some(top_session::A2600_COMPUMATE))) {
            event(0, kind)?;
        }
        // The mouse drives the first jack that holds a paddle, a wheel, a
        // pointing device or a head controller.
        let pointer = devices
            .iter()
            .position(|device| device.is_some_and(takes_mouse));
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
                    let from_keys = i32::from(bit(Button::Right)) - i32::from(bit(Button::Left));
                    HostEventKind::AtariDriving {
                        port: jack,
                        steps: wheel_steps(&mut self.atari.wheel[port], mouse.delta[0], from_keys),
                        fire: bit(Button::B) || mouse.buttons & 1 != 0,
                    }
                }
                top_session::A2600_KEYPAD => HostEventKind::AtariKeypad {
                    port: jack,
                    rows: keypad_rows(&self.pressed),
                },
                top_session::A2600_TRACKBALL
                | top_session::A2600_ATARI_MOUSE
                | top_session::A2600_AMIGA_MOUSE => {
                    let keys = [
                        i32::from(bit(Button::Right)) - i32::from(bit(Button::Left)),
                        i32::from(bit(Button::Down)) - i32::from(bit(Button::Up)),
                    ];
                    let steps = pointer_steps(&mut self.atari.counts[port], mouse.delta, keys);
                    let fire = bit(Button::B) || mouse.buttons != 0;
                    let count = steps.map(i32::unsigned_abs).into_iter().max().unwrap_or(0);
                    // With no motion, the button level goes out only when it changed.
                    if count == 0 && self.atari.pointer_fire[port] != Some(fire) {
                        event(0, pointer_event(jack, [0; 2], fire))?;
                    }
                    for index in 0..count {
                        let unit = |axis: i32| {
                            if index < axis.unsigned_abs() {
                                i16::try_from(axis.signum()).unwrap_or(0)
                            } else {
                                0
                            }
                        };
                        let offset = u64::from(index) * POINTER_SPACING_LINES * LINE_TICKS;
                        event(
                            offset,
                            pointer_event(jack, [unit(steps[0]), unit(steps[1])], fire),
                        )?;
                    }
                    self.atari.pointer_fire[port] = Some(fire);
                    continue;
                }
                top_session::A2600_MINDLINK => {
                    let keys = i32::from(bit(Button::Right)) - i32::from(bit(Button::Left));
                    let button = bit(Button::B) || mouse.buttons != 0;
                    let word = self.mindlink_word(port, mouse.delta[0], keys, button);
                    event(0, HostEventKind::AtariMindLink { port: jack, word })?;
                    continue;
                }
                _ => continue,
            };
            event(0, kind)?;
        }
        Ok(())
    }

    /// Start a jack over when its device changed: a device that has just been
    /// plugged in starts released, at count 0 and with its power-on word.
    fn note_attaches(&mut self, devices: [Option<u32>; 2]) {
        for (port, device) in devices.into_iter().enumerate() {
            if self.atari.seen[port] != device {
                self.atari.seen[port] = device;
                self.atari.counts[port] = [0; 2];
                self.atari.pointer_fire[port] = Some(false);
                self.atari.mind_position[port] = i32::from(MINDLINK_POWER_ON);
            }
        }
    }

    /// The word a `MindLink` presents: the sensor position, which the mouse
    /// and the left and right keys move, with bit 15 set while a button is down.
    fn mindlink_word(&mut self, port: usize, mouse: i16, keys: i32, button: bool) -> u16 {
        let position = &mut self.atari.mind_position[port];
        *position = (*position + MINDLINK_MOUSE_STEP * i32::from(mouse) + MINDLINK_KEY_STEP * keys)
            .clamp(MINDLINK_MIN, MINDLINK_MAX);
        let word = u16::try_from(*position).unwrap_or(MINDLINK_POWER_ON);
        if button { word | MINDLINK_BUTTON } else { word }
    }

    /// The key and modifier events that bring a `CompuMate` up to date with
    /// the captured keyboard. The keyboard starts released when it is
    /// plugged in, and a load sends every key's level again, a few per field.
    fn compumate_events(&mut self, plugged: bool) -> Vec<HostEventKind> {
        let mate = &mut self.atari.mate;
        if mate.plugged != plugged {
            *mate = Mate {
                plugged,
                ..Mate::default()
            };
        }
        if !plugged {
            return Vec::new();
        }
        let mut keys = Vec::new();
        self.provider
            .keyboard(MATE_KEYS_PER_FIELD, &mut |change| keys.push(change));
        for change in keys {
            if let Control::Key(usage) = change.control {
                if change.pressed {
                    mate.held.insert(usage);
                } else {
                    mate.held.remove(&usage);
                }
            }
        }
        let refresh = mate.refresh.map(|from| from..from + MATE_REFRESH_CELLS);
        let mut events = Vec::new();
        for cell in 0..MATE_ROWS * MATE_COLUMNS {
            let (row, column) = (cell / MATE_COLUMNS, cell % MATE_COLUMNS);
            let down = mate_down(&mate.held, row, column);
            let resend = refresh.as_ref().is_some_and(|cells| cells.contains(&cell));
            if (down != mate.sent[row][column] || resend) && events.len() < MATE_EVENTS_PER_FIELD {
                mate.sent[row][column] = down;
                events.push(HostEventKind::AtariCompuMateKey {
                    column: u8::try_from(column).expect("ten columns"),
                    row: u8::try_from(row).expect("four rows"),
                    down,
                });
            }
        }
        mate.refresh = mate
            .refresh
            .map(|from| from + MATE_REFRESH_CELLS)
            .filter(|&from| from < MATE_ROWS * MATE_COLUMNS);
        let held = |usages: [u16; 2]| usages.iter().any(|usage| mate.held.contains(usage));
        let modifiers = [held(MATE_FUNCTION), held(MATE_SHIFT)];
        if mate.modifiers != Some(modifiers) {
            mate.modifiers = Some(modifiers);
            events.push(HostEventKind::AtariCompuMateModifiers {
                function: modifiers[0],
                shift: modifiers[1],
            });
        }
        events
    }
}

/// Encoder counts for one field from the mouse and the direction keys: right
/// and down are positive. Motion short of a whole count waits in `rest` for
/// the next field.
pub(super) fn pointer_steps(rest: &mut [i32; 2], mouse: [i16; 2], keys: [i32; 2]) -> [i32; 2] {
    let mut steps = [0; 2];
    for ((step, rest), (&delta, &key)) in steps.iter_mut().zip(rest).zip(mouse.iter().zip(&keys)) {
        *rest += i32::from(delta);
        let whole = *rest / POINTER_MOUSE_COUNTS;
        *rest -= whole * POINTER_MOUSE_COUNTS;
        *step = (whole + key * POINTER_KEY_COUNTS).clamp(-POINTER_MAX_COUNTS, POINTER_MAX_COUNTS);
    }
    steps
}

/// Driving-wheel steps for one field, with the part of a step the mouse has
/// not completed kept in `rest`.
pub(super) fn wheel_steps(rest: &mut i32, mouse: i16, keys: i32) -> i16 {
    *rest += i32::from(mouse);
    let from_mouse = *rest / DRIVING_MOUSE_COUNTS;
    *rest -= from_mouse * DRIVING_MOUSE_COUNTS;
    i16::try_from(from_mouse + keys).unwrap_or(0)
}

fn pointer_event(port: u32, delta: [i16; 2], fire: bool) -> HostEventKind {
    HostEventKind::Trackball {
        port,
        input: TrackballInput {
            delta,
            buttons: u8::from(fire),
        },
    }
}

/// Whether the physical keys put a `CompuMate` key down. `[` and `]` are a
/// second way to type `<` and `>`.
fn mate_down(held: &BTreeSet<u16>, row: usize, column: usize) -> bool {
    let key = |usage| held.contains(&usage);
    key(MATE[row][column])
        || match (row, column) {
            (3, 2) => key(0x2f),
            (3, 6) => key(0x30),
            _ => false,
        }
}

pub(super) fn keypad_rows(pressed: &BTreeSet<Control>) -> [u8; 4] {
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
    use crate::input::{Binding, ControlChange, InputProvider, Layout, Port, ScriptedInput};
    use std::collections::VecDeque;

    /// A mouse and a keyboard that hand over one entry per field.
    #[derive(Default)]
    struct Rig {
        mice: VecDeque<TrackballInput>,
        keys: VecDeque<Vec<ControlChange>>,
    }

    impl InputProvider for Rig {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
        fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
            for key in self.keys.pop_front().into_iter().flatten().take(capacity) {
                change(key);
            }
        }
        fn mouse(&mut self) -> TrackballInput {
            self.mice.pop_front().unwrap_or_default()
        }
    }

    fn rigged(rig: Rig) -> Input {
        Input::for_layout(rig, Layout::Atari2600.defaults(), Layout::Atari2600)
    }

    /// The events of one field with their offsets from the cut.
    fn collect_timed(
        input: &mut Input,
        field: u64,
        devices: [Option<u32>; 2],
    ) -> Vec<(u64, HostEventKind)> {
        let mut events = Vec::new();
        input
            .latch(field, Time::md(field), devices, |event| {
                let at = event.at.expect("stamped").edge;
                events.push((at - field, event.kind));
                Ok(())
            })
            .unwrap();
        events
    }

    fn key(usage: u16, pressed: bool) -> ControlChange {
        ControlChange {
            control: Control::Key(usage),
            pressed,
        }
    }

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
    fn a_trackball_gets_its_counts_one_at_a_time_across_the_field() {
        let mut rig = Rig::default();
        rig.mice.push_back(TrackballInput {
            delta: [6, -2],
            buttons: 1,
        });
        let mut input = rigged(rig);
        let step = POINTER_SPACING_LINES * LINE_TICKS;
        let count = |dx, dy, buttons| HostEventKind::Trackball {
            port: 0,
            input: TrackballInput {
                delta: [dx, dy],
                buttons,
            },
        };
        assert_eq!(
            collect_timed(&mut input, 0, [Some(10), None]),
            [
                (0, count(1, -1, 1)),
                (step, count(1, 0, 1)),
                (2 * step, count(1, 0, 1)),
            ]
        );
        // No motion: the released button is the only news, and then nothing.
        assert_eq!(
            collect_timed(&mut input, 1, [Some(10), None]),
            [(0, count(0, 0, 0))]
        );
        assert!(collect_timed(&mut input, 2, [Some(10), None]).is_empty());
    }

    #[test]
    fn a_mindlink_reloads_its_word_every_field() {
        let mut rig = Rig::default();
        rig.mice.push_back(TrackballInput::default());
        rig.mice.push_back(TrackballInput {
            delta: [4, 0],
            buttons: 0,
        });
        let mut input = rigged(rig);
        let word = |word| [(0, HostEventKind::AtariMindLink { port: 0, word })];
        // The device never wraps, so even a still sensor sends its word again.
        assert_eq!(collect_timed(&mut input, 0, [Some(14), None]), word(0x2a00));
        assert_eq!(collect_timed(&mut input, 1, [Some(14), None]), word(0x2b00));
        assert_eq!(collect_timed(&mut input, 2, [Some(14), None]), word(0x2b00));
    }

    #[test]
    fn the_compumate_sends_the_keys_whose_level_changed() {
        let mut rig = Rig::default();
        // Key 1 sits at column 8 of the top row; Shift is a modifier.
        rig.keys.push_back(vec![key(0x1e, true), key(0xe1, true)]);
        rig.keys.push_back(vec![key(0x1e, false)]);
        let mut input = rigged(rig);
        let both = [Some(13), Some(13)];
        let key_event = |down| HostEventKind::AtariCompuMateKey {
            column: 8,
            row: 0,
            down,
        };
        assert_eq!(
            collect_timed(&mut input, 0, both),
            [
                (0, key_event(true)),
                (
                    0,
                    HostEventKind::AtariCompuMateModifiers {
                        function: false,
                        shift: true
                    }
                )
            ]
        );
        assert_eq!(collect_timed(&mut input, 1, both), [(0, key_event(false))]);
        assert!(collect_timed(&mut input, 2, both).is_empty());
    }

    #[test]
    fn a_load_sends_the_keyboard_levels_again_a_few_keys_per_field() {
        let mut input = rigged(Rig::default());
        let both = [Some(13), Some(13)];
        assert!(collect_timed(&mut input, 0, both).is_empty());
        input.loaded();
        let events = collect_timed(&mut input, 1, both);
        // Eight keys of the top row, then the modifiers.
        assert_eq!(events.len(), MATE_REFRESH_CELLS + 1);
        assert_eq!(
            events[0].1,
            HostEventKind::AtariCompuMateKey {
                column: 0,
                row: 0,
                down: false
            }
        );
        assert_eq!(
            events[MATE_REFRESH_CELLS].1,
            HostEventKind::AtariCompuMateModifiers {
                function: false,
                shift: false
            }
        );
        // The pass covers all forty keys in five fields.
        for field in 2..5 {
            assert_eq!(
                collect_timed(&mut input, field, both).len(),
                MATE_REFRESH_CELLS
            );
        }
        assert_eq!(collect_timed(&mut input, 5, both).len(), MATE_REFRESH_CELLS);
        assert!(collect_timed(&mut input, 6, both).is_empty());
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
