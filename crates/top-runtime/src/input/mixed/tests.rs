// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use top_host_api::{
    ControlError, DeviceInput, PortDevice, PortSet, TrackballInput,
    controls::{Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest},
};
use top_session::{A2600_DRIVING, A2600_JOYSTICK, A2600_TRACKBALL};

use super::super::{
    Button, Control, ControlChange, Declares, InputProvider, Layout, ProfileBindings, Sticks,
    declared_devices,
};
use super::*;

/// A knob that takes the mouse and the stick, and a button.
static KNOB: DeviceControls = DeviceControls {
    key: "knob",
    controls: &[
        ControlSpec {
            key: "turn",
            label: "Turn",
            kind: ControlKind::Absolute {
                slot: 0,
                low: 0,
                high: 65_535,
                rest: Rest::Stays,
                travel: None,
            },
            hint: Hint::Stick {
                index: 0,
                axis: Axis::X,
            },
        },
        ControlSpec {
            key: "fire",
            label: "Fire",
            kind: ControlKind::Action {
                bit: 0,
                latching: false,
            },
            hint: Hint::Pad(0),
        },
    ],
    motors: &[],
};

const KNOB_ID: u32 = 90;

/// Two ports. Only the knob declares its controls.
struct Jacks([u32; 2]);

impl PortSet for Jacks {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, port: u32) -> Option<u32> {
        self.0.get(usize::try_from(port).ok()?).copied()
    }
    fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        (path.sockets == [0; 3] && self.device(path.port) == Some(KNOB_ID)).then_some(&KNOB)
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path).map(|_| {
            let mut state = DeviceInput::default();
            state.axes[0] = 32_768;
            state
        })
    }
}

/// What the player does, and how often the host was asked.
#[derive(Default)]
struct Hands {
    changes: Vec<ControlChange>,
    mouse: [i16; 2],
    polls: usize,
    mice: usize,
}

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<Hands>>);

impl InputProvider for Desk {
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        let mut hands = self.0.lock().unwrap();
        hands.polls += 1;
        std::mem::take(&mut hands.changes)
            .into_iter()
            .for_each(change);
    }
    fn mouse(&mut self) -> TrackballInput {
        let mut hands = self.0.lock().unwrap();
        hands.mice += 1;
        TrackballInput {
            delta: std::mem::take(&mut hands.mouse),
            buttons: 0,
        }
    }
    fn sticks(&mut self) -> Sticks {
        Sticks::default()
    }
}

struct Rig {
    desk: Desk,
    input: Input,
    field: u64,
}

impl Rig {
    fn new() -> Self {
        let desk = Desk::default();
        let layout = Layout::Atari2600;
        let mut input =
            Input::for_layout(desk.clone(), layout.defaults(), layout).declares(Declares::Mixed);
        let mut profiles = ProfileBindings::default();
        for port in [0, 1] {
            let key = format!("input.knob.{port}.turn");
            assert!(profiles.declared.read(
                &key,
                r#"[{"source":{"Mouse":"X"}},{"source":{"Controls":{"low":{"Key":80},"high":{"Key":79}}}}]"#,
            ));
        }
        input.set_profiles(profiles);
        Self {
            desk,
            input,
            field: 0,
        }
    }

    fn press(&self, control: Control, pressed: bool) {
        let change = ControlChange { control, pressed };
        self.desk.0.lock().unwrap().changes.push(change);
    }

    /// One field, where the session refuses the event number `refused`.
    fn field(&mut self, jacks: [u32; 2], refused: Option<usize>) -> Vec<HostEventKind> {
        let cut = Time::md(self.field);
        self.input
            .observe_declared(&declared_devices(&Jacks(jacks)));
        let mut events = Vec::new();
        let mut count = 0;
        let result = self.input.latch(self.field, cut, jacks.map(Some), |event| {
            count += 1;
            if refused == Some(count - 1) {
                return Err(EventError::Full);
            }
            events.push(event.kind);
            Ok(())
        });
        assert_eq!(result.is_err(), refused.is_some());
        self.field += 1;
        events
    }
}

fn ports(events: &[HostEventKind]) -> Vec<Option<u32>> {
    events.iter().map(port_of).collect()
}

#[test]
fn a_mixed_field_is_one_poll_and_comes_out_in_port_order() {
    for (jacks, stick) in [
        ([KNOB_ID, A2600_JOYSTICK], 1),
        ([A2600_JOYSTICK, KNOB_ID], 0),
    ] {
        let mut rig = Rig::new();
        rig.press(Control::Gamepad(stick, Button::Up), true);
        rig.press(Control::Gamepad(1 - stick, Button::B), true);
        let events = rig.field(jacks, None);
        assert_eq!(ports(&events), [Some(0), Some(1)], "{events:?}");
        let mut levels = BTreeMap::new();
        for event in &events {
            match *event {
                HostEventKind::Device { path, input } => {
                    assert_eq!(input.actions, 1);
                    levels.insert(path.port, KNOB_ID);
                }
                HostEventKind::AtariJoypadExtra {
                    port, directions, ..
                } => {
                    assert_eq!(directions, 1);
                    levels.insert(port, A2600_JOYSTICK);
                }
                _ => panic!("{event:?}"),
            }
        }
        assert!(levels.into_values().eq(jacks));
        let hands = rig.desk.0.lock().unwrap();
        assert_eq!((hands.polls, hands.mice), (1, 1));
    }
}

#[test]
fn a_tap_inside_a_mixed_field_reaches_the_declared_device() {
    let mut rig = Rig::new();
    let fire = Control::Gamepad(0, Button::B);
    rig.press(fire, true);
    rig.press(fire, false);
    let events = rig.field([KNOB_ID, A2600_JOYSTICK], None);
    let HostEventKind::Device { input, .. } = events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(input.actions, 1);
}

/// The device says who reads its port, at every cut.
#[test]
fn a_swapped_device_moves_its_port_to_the_other_latch() {
    let mut rig = Rig::new();
    let kinds = |events: &[HostEventKind]| {
        events
            .iter()
            .map(|event| matches!(event, HostEventKind::Device { .. }))
            .collect::<Vec<_>>()
    };
    let sticks = [A2600_JOYSTICK; 2];
    let knob = [A2600_JOYSTICK, KNOB_ID];
    assert_eq!(kinds(&rig.field(sticks, None)), [false, false]);
    assert_eq!(kinds(&rig.field(knob, None)), [false, true]);
    // A declared device is sent when it changes, the older one in each field.
    assert_eq!(kinds(&rig.field(knob, None)), [false]);
    assert_eq!(kinds(&rig.field([KNOB_ID; 2], None)), [true]);
    assert_eq!(kinds(&rig.field(sticks, None)), [false, false]);
    // The knob starts from the machine's place again.
    assert_eq!(kinds(&rig.field(knob, None)), [false, true]);
}

#[test]
fn the_first_port_that_takes_the_mouse_has_it_alone() {
    for (jacks, moved) in [
        ([KNOB_ID, A2600_TRACKBALL], 0),
        ([A2600_TRACKBALL, KNOB_ID], 1),
        ([A2600_JOYSTICK, KNOB_ID], 0),
    ] {
        let mut rig = Rig::new();
        rig.field(jacks, None);
        rig.desk.0.lock().unwrap().mouse = [40, 0];
        let events = rig.field(jacks, None);
        let turned = events
            .iter()
            .any(|event| matches!(event, HostEventKind::Device { .. }));
        let rolled = events.iter().any(|event| {
            matches!(event, HostEventKind::Trackball { input, .. } if input.delta != [0; 2])
        });
        assert_eq!((turned, rolled), (moved == 0, moved == 1), "{jacks:?}");
    }
}

#[test]
fn a_refused_event_is_sent_again() {
    for refused in 0..2 {
        let mut rig = Rig::new();
        rig.press(Control::Gamepad(0, Button::B), true);
        rig.press(Control::Gamepad(1, Button::B), true);
        let sent = rig.field([KNOB_ID, A2600_TRACKBALL], Some(refused));
        assert_eq!(sent.len(), refused);
        let again = rig.field([KNOB_ID, A2600_TRACKBALL], None);
        let missing: Vec<_> = (0..2).skip(refused).map(Some).collect();
        assert_eq!(ports(&again), missing, "{again:?}");
    }
}

/// The console switch of an older layout stays with it when the pad that has
/// it belongs to a port with a declared device.
#[test]
fn the_console_comes_first() {
    let mut rig = Rig::new();
    rig.input
        .observe_console(Some(top_session::ConsoleSwitches {
            reset: false,
            select: false,
            colour: true,
            difficulty_a: [true; 2],
            colour_wired: true,
        }));
    rig.press(Control::Gamepad(0, Button::Start), true);
    let events = rig.field([KNOB_ID, A2600_DRIVING], None);
    assert_eq!(ports(&events), [None, Some(0), Some(1)]);
    assert!(matches!(
        events[0],
        HostEventKind::AtariSwitches { reset: true, .. }
    ));
}
