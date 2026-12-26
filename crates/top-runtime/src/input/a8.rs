// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS host input (ADR-0039 §3).
//!
//! Joysticks, paddles, the gun, the console and the keyboard use the shared
//! declared latches. F2–F5 still operate the console in typing mode. Cursor
//! keys close the Control contact along with their printed punctuation key.

use top_host_api::{
    DeviceInput, DevicePath, EventError, HostEvent, HostEventKind, ResetKind, Time, a8,
};
use top_session::a8::{A8_OPTION_BIT, A8_SELECT_BIT, A8_START_BIT, KEYBOARD};

pub use top_host_api::a8::keyboard::Position;
pub use top_session::a8::{A8_EMPTY, A8_GUN_BEAM, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES};

use super::{Control, Input};

/// How long a momentary switch stays down when a command presses it.
const TAP_FIELDS: u8 = 4;

// USB HID keyboard usages with a meaning of their own.
const F2: u16 = 0x3b;
const F3: u16 = 0x3c;
const F4: u16 = 0x3d;
const F5: u16 = 0x3e;

/// The console shortcuts have no switches on the detachable panel.
pub(super) const FUNCTION_KEYS: [u16; 4] = [F2, F3, F4, F5];

/// Each arrow is a second default on a punctuation key. Only add Control
/// while the arrow still drives that contact, so reassigning it works too.
pub(super) fn cursor_chords(lines: &mut [Vec<Control>]) {
    let mut arrows = Vec::new();
    for (spec, line) in KEYBOARD.keys.iter().zip(lines.iter()) {
        let arrow = spec.usage[1];
        if (0x4f..=0x52).contains(&arrow) && line.contains(&Control::Key(arrow)) {
            arrows.push(Control::Key(arrow));
        }
    }
    if let Some((_, control)) = KEYBOARD
        .keys
        .iter()
        .zip(lines)
        .find(|(key, _)| key.key == "control")
    {
        control.extend(arrows);
    }
}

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
    }

    pub(super) fn tap(&mut self, key: Tap) {
        self.taps[key as usize] = TAP_FIELDS;
    }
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
        if self.a8.observed.is_some_and(|last| last.keyboard)
            && observed.is_some_and(|seen| !seen.keyboard)
        {
            self.typing_path = None;
            self.typing_pressed.clear();
            self.provider.release_typing();
            self.provider.keyboard_typed(256, &mut |_| {});
        }
        self.a8.observed = observed;
    }

    /// Preserve the XEGS firmware's one captured host transition per field.
    pub(super) fn typing_capacity(&self) -> usize {
        if self.a8.observed.is_some_and(|seen| seen.keyboard) {
            1
        } else {
            256
        }
    }

    pub(super) fn sample_a8_console(
        &mut self,
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<Option<ConsoleSample>, EventError> {
        let Some(observed) = self.a8.observed else {
            return Ok(None);
        };
        let typing =
            observed.keyboard && self.provider.typing_target() == Some(DevicePath::CONSOLE);
        let change = self.provider.typed.first();
        if typing && change.is_some_and(|edge| edge.control == Control::Key(F5) && edge.pressed) {
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Reset(ResetKind::Soft),
            })?;
        }
        let mut held = 0;
        for ((key, bit), fields) in CONSOLE.into_iter().zip(&mut self.a8.taps) {
            let control = Control::Key(key);
            let down = typing
                && change.filter(|edge| edge.control == control).map_or_else(
                    || self.typing_pressed.contains(&control),
                    |edge| edge.pressed,
                );
            held |= u32::from(down || *fields > 0) << bit;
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
        GunInput, KeySet, PcmBatch, PortSet as _, RunControl, RunOutcome, StateContext,
        TrackballInput, VideoOut,
    };
    use top_session::a8::{A8Boot, A8FirmwareOrigin, A8Session};

    use crate::{
        RuntimeSession,
        input::{
            Button, ControlChange, DeclaredBindings, InputProvider, declared_devices, option_key,
        },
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
        typing: bool,
        polled: bool,
        pad: Vec<(u8, Button)>,
        typed: std::collections::VecDeque<(u16, bool)>,
        mouse: TrackballInput,
        aim: Option<GunInput>,
    }

    impl InputProvider for Host {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            self.polled = true;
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

        fn typing_target(&self) -> Option<DevicePath> {
            // The first field's target, like its edges, is published by poll.
            (self.polled && self.typing).then_some(DevicePath::CONSOLE)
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

    fn keyboard(down: KeySet) -> HostEventKind {
        HostEventKind::Keys {
            path: DevicePath::CONSOLE,
            down,
        }
    }

    pub(crate) fn attach_keyboard(session: &mut A8Session) {
        session
            .push_event(event(None, a8::Input::KeyboardConnected(true)))
            .unwrap();
        advance(session);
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
            typing: true,
            typed: [(0x04, true), (0x04, false)].into(),
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        assert!(sample(&mut input, &mut session, 1).is_empty());
        attach_keyboard(&mut session);
        assert_eq!(
            sample(&mut input, &mut session, 2),
            [keyboard(KeySet::EMPTY.with(0x3f))]
        );
        assert_eq!(
            sample(&mut input, &mut session, 3),
            [keyboard(KeySet::EMPTY)]
        );
    }

    #[test]
    fn arrows_press_the_cursor_chords_and_function_keys_the_console() {
        let mut session = session([ControllerKind::Empty; 2], Some(Boot::Game));
        attach_keyboard(&mut session);
        let host = Host {
            typing: true,
            typed: [
                (0x52, true),
                (0x52, false),
                (0xe1, true),
                (0xe5, true),
                (0xe1, false),
                (0xe5, false),
                (F5, true),
                (F5, false),
                (F4, true),
                (F4, false),
            ]
            .into(),
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        let mut field = 0;
        let mut next = || {
            field += 1;
            sample(&mut input, &mut session, field)
        };
        assert_eq!(next(), [keyboard(KeySet::EMPTY.with(0x40).with(0x0e))]);
        assert_eq!(next(), [keyboard(KeySet::EMPTY)]);
        assert_eq!(next(), [keyboard(KeySet::EMPTY.with(0x42))]);
        assert!(next().is_empty());
        assert!(next().is_empty());
        assert_eq!(next(), [keyboard(KeySet::EMPTY)]);
        assert_eq!(next(), [HostEventKind::Reset(ResetKind::Soft)]);
        assert!(next().is_empty());
        assert_eq!(next(), [console(1 << A8_START_BIT)]);
        assert_eq!(next(), [console(0)]);
    }

    #[test]
    fn xegs_keyboard_bindings_merge_with_panel_keys_and_keep_saved_console_rows() {
        let mut session = session([ControllerKind::Empty; 2], Some(Boot::Game));
        attach_keyboard(&mut session);
        let host = Host {
            typing: true,
            typed: [(0x04, true), (0x04, false), (0x64, true), (0x64, false)].into(),
            pad: vec![(0, Button::Y)],
            ..Host::default()
        };
        let mut input = Input::new(host, Vec::new());
        let mut bindings = DeclaredBindings::default();
        assert!(bindings.read("input.a8-console.console.start", r#"{"Gamepad":[0,"Y"]}"#));
        assert!(bindings.read("input.a8-keyboard.console.a", r#"{"Key":100}"#));
        input.declared.bind(&bindings);
        assert_eq!(
            sample(&mut input, &mut session, 1),
            [console(1 << A8_START_BIT), keyboard(KeySet::EMPTY)]
        );
        let shift = KeySet::EMPTY.with(0x42);
        input.set_panel_keys(DevicePath::CONSOLE, shift);
        assert_eq!(sample(&mut input, &mut session, 2), [keyboard(shift)]);
        assert_eq!(
            sample(&mut input, &mut session, 3),
            [keyboard(shift.with(0x3f))]
        );
        assert_eq!(sample(&mut input, &mut session, 4), [keyboard(shift)]);
        input.set_panel_keys(DevicePath::CONSOLE, KeySet::EMPTY);
        assert_eq!(
            sample(&mut input, &mut session, 5),
            [keyboard(KeySet::EMPTY)]
        );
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
