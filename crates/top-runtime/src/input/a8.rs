// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS host input (ADR-0039 §3).
//!
//! The ports and console use the declared controls latch. The detachable
//! keyboard continues to use its serial contacts until ADR-0067 step 6.
//!
//! While the keyboard peripheral is attached, captured host keys become its
//! contacts by position (see [`top_host_api::a8::keyboard`]), one change per
//! field so that the firmware's scan sees each one. F5 is Reset, F6 Help, F7
//! Break and F8 the inverse-video key. The arrow keys press the cursor chords,
//! Control with `-`, `=`, `+` and `*`.

use std::collections::BTreeSet;

use top_host_api::{DeviceInput, EventError, HostEvent, HostEventKind, ResetKind, Time, a8};
use top_session::a8::{A8_OPTION_BIT, A8_SELECT_BIT, A8_START_BIT};

pub use top_host_api::a8::keyboard::Position;
pub use top_session::a8::{A8_EMPTY, A8_GUN_BEAM, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES};

use super::{Control, ControlChange, Input};

/// How long a momentary switch stays down when a command presses it.
const TAP_FIELDS: u8 = 4;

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
    /// The console contacts closed at this cut.
    pub console: u32,
    /// The contacts that the machine's queued release owns.
    pub boot: u32,
}

/// A momentary console key.
#[derive(Clone, Copy)]
pub(super) enum Tap {
    Start,
    Select,
    Option,
}

const CONSOLE: [(u16, u8); 3] = [(F4, A8_START_BIT), (F3, A8_SELECT_BIT), (F2, A8_OPTION_BIT)];

#[derive(Clone, Debug, Default)]
pub(super) struct State {
    observed: Option<Observed>,
    /// Fields left for a key pressed by a command.
    taps: [u8; 3],
    /// Host keys the captured keyboard holds.
    typed: BTreeSet<u16>,
}

#[derive(Clone, Copy)]
pub(super) struct ConsoleSample {
    observed: Observed,
    held: u32,
}

impl ConsoleSample {
    pub(super) fn sample(self, input: &mut DeviceInput) -> bool {
        let Observed { console, boot, .. } = self.observed;
        // The machine owns these contacts until the queued release. On the
        // next field, compare with the new level so a player can hold it again.
        input.actions = ((input.actions | self.held) & !boot) | (console & boot);
        input.actions != console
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

/// Every USB HID keyboard usage bound to the Atari XEGS keyboard (position
/// keys, Control, Shift, and console F2–F5).
pub(super) fn keyboard_usages() -> Vec<u16> {
    let mut usages: Vec<u16> = (1..256_u16)
        .filter(|&usage| position(usage).is_some())
        .collect();
    usages.extend(CONTROL);
    usages.extend(SHIFT);
    usages.extend(CONSOLE.into_iter().map(|(usage, _)| usage));
    usages.push(F5);
    usages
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

impl Input {
    /// The peripheral and console contacts at the cut about to be sampled.
    pub(crate) fn observe_a8(&mut self, observed: Option<Observed>) {
        self.a8.observed = observed;
    }

    pub(super) fn has_a8_keyboard(&self) -> bool {
        self.a8.observed.is_some_and(|observed| observed.keyboard)
    }

    pub(super) fn sample_a8_keyboard(
        &mut self,
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<Option<ConsoleSample>, EventError> {
        let Some(observed) = self.a8.observed else {
            return Ok(None);
        };
        if observed.keyboard {
            let mut changes = Vec::new();
            self.provider
                .keyboard(1, &mut |change| changes.push(change));
            for change in changes {
                for kind in self.a8.type_key(change) {
                    push(HostEvent {
                        at: Some(cut),
                        kind,
                    })?;
                }
            }
        } else {
            // A detached panel forgets what it held.
            self.a8.typed.clear();
        }

        let mut held = 0;
        for ((key, bit), fields) in CONSOLE.into_iter().zip(&mut self.a8.taps) {
            held |= u32::from(self.a8.typed.contains(&key) || *fields > 0) << bit;
            *fields = fields.saturating_sub(1);
        }
        Ok(Some(ConsoleSample { observed, held }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::num::NonZeroU64;

    use top_core::a8::{Boot, ControllerKind, RomImages};
    use top_host_api::{
        AudioSink, CoreSession, DevicePath, Effect, EffectSink, ExecutionPhase, FrameOutputs,
        GunInput, PcmBatch, PortSet as _, RunControl, RunOutcome, StateContext, TrackballInput,
        VideoOut,
    };
    use top_session::a8::{A8Boot, A8FirmwareOrigin, A8Session};

    use crate::{
        RuntimeSession,
        input::{Button, DeclaredBindings, InputProvider, declared_devices, option_key},
    };

    pub(crate) fn session(ports: [ControllerKind; 2], boot: Option<Boot>) -> A8Session {
        let mut setup = A8Boot {
            ports,
            ..A8Boot::default()
        };
        if let Some(boot) = boot {
            setup.config.boot = boot;
        }
        let mut os = vec![0; 0x4000];
        os[..3].copy_from_slice(&[0x4c, 0x00, 0xc0]);
        os[0x3ffa..].copy_from_slice(&[0x00, 0xc0, 0x00, 0xc0, 0x00, 0xc0]);
        A8Session::boot(
            setup,
            RomImages {
                os: Some(os.into()),
                basic: Some(vec![0; 0x2000].into()),
                game: Some(vec![0; 0x2000].into()),
            },
            A8FirmwareOrigin::Test,
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }
    fn advance(session: &mut A8Session) {
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert_eq!(
            session
                .run_unpaced_frame(
                    RunControl {
                        video: false,
                        audio: false,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut outputs
                )
                .unwrap(),
            RunOutcome::FrameDone,
        );
    }

    /// Holds pad keys down and types a script, one change per field.
    #[derive(Default)]
    struct Host {
        held: Vec<u16>,
        pad: Vec<(u8, Button)>,
        typed: std::collections::VecDeque<(u16, bool)>,
        mouse: TrackballInput,
        aim: Option<GunInput>,
    }

    impl InputProvider for Host {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for &key in &self.held {
                change(ControlChange {
                    control: Control::Key(key),
                    pressed: true,
                });
            }
            for &(slot, button) in &self.pad {
                change(ControlChange {
                    control: Control::Gamepad(slot, button),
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

        fn mouse(&mut self) -> TrackballInput {
            self.mouse
        }

        fn gun(&mut self) -> Option<GunInput> {
            self.aim
        }
    }

    fn sample(input: &mut Input, session: &mut A8Session, field: u64) -> Vec<HostEventKind> {
        input.observe_a8(RuntimeSession::a8_observed(session));
        input.observe_declared(&declared_devices(session));
        let devices = [session.device(0), session.device(1)];
        let mut events = Vec::new();
        input
            .latch(field, session.cut(), devices, |event| {
                events.push(event.kind.clone());
                session.push_event(event)
            })
            .unwrap();
        events
    }

    fn console(actions: u32) -> HostEventKind {
        HostEventKind::Device {
            path: DevicePath::CONSOLE,
            input: DeviceInput {
                actions,
                ..DeviceInput::default()
            },
        }
    }

    fn contact(position: Position, pressed: bool) -> HostEventKind {
        HostEventKind::Atari8Bit(a8::keyboard::by_position(position, pressed).unwrap())
    }

    #[test]
    fn the_console_keys_are_reported_only_when_they_change() {
        let mut session = session([ControllerKind::Empty; 2], Some(Boot::Game));
        let open = session.save_bytes(StateContext::File).unwrap();
        let host = Host {
            held: vec![0x28],
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        assert_eq!(
            sample(&mut input, &mut session, 1),
            [console(1 << A8_START_BIT)]
        );
        assert!(sample(&mut input, &mut session, 2).is_empty());

        // Restore a state with Option held in place of Start.
        session.load_bytes(StateContext::File, &open).unwrap();
        session
            .push_event(HostEvent {
                at: None,
                kind: console(1 << A8_OPTION_BIT),
            })
            .unwrap();
        let option = session.save_bytes(StateContext::File).unwrap();
        session.load_bytes(StateContext::File, &option).unwrap();
        input.loaded();
        assert_eq!(
            sample(&mut input, &mut session, 3),
            [console(1 << A8_START_BIT)]
        );
        assert_eq!(
            session.device_state(DevicePath::CONSOLE).unwrap().actions,
            1 << A8_START_BIT
        );
    }

    #[test]
    fn a_power_on_releases_its_own_key_and_a_player_can_keep_it() {
        for (boot, key, bit, usage) in [
            (Boot::BasicOff, a8::ConsoleKey::Option, A8_OPTION_BIT, 0x12),
            (Boot::Basic, a8::ConsoleKey::Select, A8_SELECT_BIT, 0x15),
        ] {
            let mut session = session([ControllerKind::Empty; 2], Some(boot));
            assert_eq!(
                session.device_state(DevicePath::CONSOLE).unwrap().actions,
                1 << bit
            );
            session
                .push_event(event(
                    Some(Time::md(8)),
                    a8::Input::Console {
                        key,
                        pressed: false,
                    },
                ))
                .unwrap();
            let booting = session.save_bytes(StateContext::File).unwrap();

            let mut idle = Input::new(Host::default(), Vec::new());
            assert!(sample(&mut idle, &mut session, 1).is_empty());
            session.load_bytes(StateContext::File, &booting).unwrap();
            idle.loaded();
            assert!(sample(&mut idle, &mut session, 2).is_empty());

            let host = Host {
                held: vec![usage],
                ..Host::default()
            };
            let mut held = Input::new(host, Vec::new());
            assert!(sample(&mut held, &mut session, 1).is_empty());
            advance(&mut session);
            assert_eq!(
                session.device_state(DevicePath::CONSOLE).unwrap().actions,
                0
            );
            assert_eq!(sample(&mut held, &mut session, 2), [console(1 << bit)]);
        }
    }

    #[test]
    fn a_captured_key_reaches_only_an_attached_keyboard() {
        let mut session = session([ControllerKind::Empty; 2], Some(Boot::Game));
        let host = Host {
            typed: [(0x04, true), (0x04, false)].into(),
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        assert!(sample(&mut input, &mut session, 1).is_empty());
        session
            .push_event(event(None, a8::Input::KeyboardConnected(true)))
            .unwrap();
        advance(&mut session);
        assert_eq!(
            sample(&mut input, &mut session, 2),
            [contact(Position::HomeRow(0), true)]
        );
        assert_eq!(
            sample(&mut input, &mut session, 3),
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
        let mut session = session(
            [ControllerKind::Joystick, ControllerKind::Paddles],
            Some(Boot::Game),
        );
        let host = Host {
            held: vec![0x04, 0x4f],
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        let mut bindings = DeclaredBindings::default();
        assert!(bindings.read(
            &option_key(DevicePath::port(1), "a8-paddles", "first-knob"),
            r#"{"source":{"Controls":{"low":null,"high":{"Key":79}}},"counts":true}"#,
        ));
        input.declared.bind(&bindings);
        assert_eq!(sample(&mut input, &mut session, 1).len(), 2);
        // The first joystick has the arrow keys by default: trigger and right.
        assert_eq!(
            session.device_state(DevicePath::port(0)).unwrap().actions,
            0x81
        );
        let paddles = session.device_state(DevicePath::port(1)).unwrap();
        assert_eq!(paddles.axes[..2], [122, 128]);
        assert_eq!(paddles.actions, 0);

        session.set_device(0, A8_EMPTY).unwrap();
        session.set_device(1, A8_EMPTY).unwrap();
        advance(&mut session);
        assert!(sample(&mut input, &mut session, 2).is_empty());
    }

    #[test]
    fn the_mouse_turns_only_the_first_pair_of_paddles() {
        let mut session = session([ControllerKind::Paddles; 2], Some(Boot::Game));
        let host = Host {
            held: vec![0x4f],
            pad: vec![(0, Button::Right)],
            mouse: TrackballInput {
                delta: [5, -2],
                buttons: 3,
            },
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        sample(&mut input, &mut session, 1);
        let first = session.device_state(DevicePath::port(0)).unwrap();
        assert_eq!(first.axes[..2], [117, 130]);
        assert_eq!(first.actions, 0x101);
        let second = session.device_state(DevicePath::port(1)).unwrap();
        assert_eq!(second.axes[..2], [128, 128]);
        assert_eq!(second.actions, 0);

        session.set_device(0, A8_EMPTY).unwrap();
        advance(&mut session);
        sample(&mut input, &mut session, 2);
        let second = session.device_state(DevicePath::port(1)).unwrap();
        assert_eq!(second.axes[..2], [123, 130]);
        assert_eq!(second.actions, first.actions);
    }

    #[test]
    fn the_gun_sends_the_pad_trigger_with_the_aim() {
        let mut session = session(
            [ControllerKind::Empty, ControllerKind::LightGun],
            Some(Boot::Game),
        );
        let aim = GunInput {
            x: 25,
            y: 30,
            offscreen: false,
            buttons: 0,
        };
        let host = Host {
            held: vec![0x11],
            aim: Some(aim),
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        assert_eq!(
            sample(&mut input, &mut session, 1),
            [HostEventKind::Gun {
                port: 1,
                secondary: false,
                input: GunInput { buttons: 1, ..aim },
            }]
        );
    }
}
