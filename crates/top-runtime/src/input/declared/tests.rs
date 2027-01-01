// SPDX-License-Identifier: MPL-2.0
use std::sync::{Arc, Mutex};

use top_host_api::controls::{ControlSpec, PointerRole, Surface, admit_device};
use top_host_api::{
    ControlError, GunInput, Level, PixelFormat, PortDevice, Ratio, RumbleMotor, TrackballInput,
};
use top_session::arcade::devices::DRIVING;

use super::super::{ControlChange, Declares, InputProvider, ProfileBindings};
use super::*;

const fn control(key: &'static str, kind: ControlKind, hint: Hint) -> ControlSpec {
    ControlSpec {
        key,
        label: key,
        kind,
        hint,
    }
}

const fn action(bit: u8, latching: bool) -> ControlKind {
    ControlKind::Action { bit, latching }
}

const fn axis(slot: u8, low: i32, high: i32, rest: Rest) -> ControlKind {
    ControlKind::Absolute {
        slot,
        low,
        high,
        rest,
        travel: None,
    }
}

/// One control of every kind.
const EVERY: DeviceControls = DeviceControls {
    key: "every",
    controls: &[
        control("fire", action(0, false), Hint::Pad(0)),
        control("switch", action(16, true), Hint::Pad(8)),
        control(
            "stick",
            axis(0, 0, 255, Rest::Springs(128)),
            Hint::Stick {
                index: 0,
                axis: Axis::X,
            },
        ),
        control("knob", axis(1, 0, 65_535, Rest::Stays), Hint::None),
        control(
            "wheel",
            ControlKind::Relative {
                slot: 2,
                per_turn: 60,
            },
            Hint::Spin,
        ),
        control(
            "pedal",
            axis(3, 0, 255, Rest::Springs(0)),
            Hint::Trigger(Side::Right),
        ),
        control(
            "aim",
            ControlKind::Pointer {
                index: 0,
                role: PointerRole::Aim,
                surface: Surface::Picture,
            },
            Hint::None,
        ),
    ],
    motors: &[],
};

const PLAIN: DeviceControls = DeviceControls {
    key: "plain",
    controls: &[
        control("fire", action(0, false), Hint::Pad(0)),
        control("trigger", action(12, false), Hint::Pad(12)),
        control("c-up", action(16, false), Hint::SecondPad(Direction::Up)),
    ],
    motors: &[],
};

const PACK: DeviceControls = DeviceControls {
    key: "pack",
    controls: &[],
    motors: &[RumbleMotor::Strong],
};

const CASE: DeviceControls = DeviceControls {
    key: "case",
    controls: &[control("speed", axis(0, 0, 100, Rest::Stays), Hint::Knob)],
    motors: &[],
};

/// A rifle: light, a trigger and a pump, but no link to the screen.
const PROBE: DeviceControls = DeviceControls {
    key: "probe",
    controls: &[
        control("trigger", action(0, false), Hint::Pad(0)),
        control("pump", action(1, false), Hint::Pad(8)),
        control("light", axis(0, 0, 65_535, Rest::Springs(0)), Hint::Light),
    ],
    motors: &[],
};

/// A machine that holds the levels of its devices.
#[derive(Default)]
struct Machine {
    devices: BTreeMap<DevicePath, (&'static DeviceControls, DeviceInput)>,
    /// Units without controls of their own that have sockets.
    taps: Vec<DevicePath>,
    refuses: bool,
    log: Vec<(DevicePath, DeviceInput)>,
    guns: Vec<(u32, GunInput)>,
}

impl PortSet for Machine {
    fn devices(&self, _: u32) -> &[PortDevice] {
        &[]
    }
    fn device(&self, port: u32) -> Option<u32> {
        self.devices
            .contains_key(&DevicePath::port(port))
            .then_some(port)
    }
    fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }
    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.devices.get(&path).map(|(controls, _)| *controls)
    }
    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.devices.get(&path).map(|(_, state)| *state)
    }
    fn socket_devices(&self, path: DevicePath) -> &[PortDevice] {
        const ANY: &[PortDevice] = &[PortDevice {
            id: 1,
            label: String::new(),
        }];
        let holds = parent(path)
            .is_some_and(|outer| self.taps.contains(&outer) || self.devices.contains_key(&outer));
        if holds && self.devices.contains_key(&path) {
            ANY
        } else {
            &[]
        }
    }
    /// Every device has an empty second socket.
    fn socket_device(&self, path: DevicePath) -> Option<u32> {
        let device = DevicePath::port(path.port);
        (path.sockets == [2, 0, 0] && self.devices.contains_key(&device)).then_some(0)
    }
}

impl Machine {
    fn with(devices: &[(DevicePath, &'static DeviceControls)]) -> Self {
        Self {
            devices: devices
                .iter()
                .map(|&(path, controls)| (path, (controls, DeviceInput::default())))
                .collect(),
            ..Self::default()
        }
    }

    fn push(&mut self, cut: Time, event: &HostEvent) -> Result<(), EventError> {
        let (path, input) = match event.kind {
            HostEventKind::Device { path, input } => (path, input),
            HostEventKind::Gun {
                port,
                secondary: false,
                input,
            } => {
                self.guns.push((port, input));
                return Ok(());
            }
            _ => panic!("neither a device nor a pointer: {event:?}"),
        };
        if self.refuses {
            return Err(EventError::Full);
        }
        admit_device(self, cut, event.at, path, &input).expect("inside the declaration");
        self.log.push((path, input));
        self.devices.get_mut(&path).expect("declared").1 = input;
        Ok(())
    }
}

#[derive(Default)]
struct Levels {
    changes: Vec<ControlChange>,
    sticks: Sticks,
    triggers: Triggers,
    mouse: [i16; 2],
    gun: Option<GunInput>,
    /// How often the pointer was sampled.
    aims: usize,
}

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<Levels>>);

impl InputProvider for Desk {
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        let changes = std::mem::take(&mut self.0.lock().unwrap().changes);
        changes.into_iter().for_each(change);
    }
    fn sticks(&mut self) -> Sticks {
        self.0.lock().unwrap().sticks
    }
    fn triggers(&mut self) -> Triggers {
        self.0.lock().unwrap().triggers
    }
    fn gun(&mut self) -> Option<GunInput> {
        let mut levels = self.0.lock().unwrap();
        levels.aims += 1;
        levels.gun
    }
    fn mouse(&mut self) -> TrackballInput {
        TrackballInput {
            delta: std::mem::take(&mut self.0.lock().unwrap().mouse),
            buttons: 0,
        }
    }
}

struct Rig {
    desk: Desk,
    input: Input,
    machine: Machine,
    field: u64,
}

impl Rig {
    fn new(devices: &[(DevicePath, &'static DeviceControls)]) -> Self {
        let desk = Desk::default();
        Self {
            input: Input::new(desk.clone(), Vec::new()),
            desk,
            machine: Machine::with(devices),
            field: 0,
        }
    }

    fn bound(devices: &[(DevicePath, &'static DeviceControls)], rows: &[(&str, &str)]) -> Self {
        let mut rig = Self::new(devices);
        rig.rebind(rows);
        rig
    }

    fn rebind(&mut self, rows: &[(&str, &str)]) {
        let mut profiles = ProfileBindings::default();
        for (key, value) in rows {
            assert!(profiles.declared.read(key, value), "{key} = {value}");
        }
        self.input.set_profiles(profiles);
    }

    fn press(&self, control: Control, pressed: bool) {
        self.desk
            .0
            .lock()
            .unwrap()
            .changes
            .push(ControlChange { control, pressed });
    }

    fn try_field(&mut self) -> Result<Vec<(DevicePath, DeviceInput)>, EventError> {
        let cut = Time::default();
        self.input
            .observe_declared(&declared_devices(&self.machine));
        let machine = &mut self.machine;
        let result = self.input.latch(self.field, cut, [None; 2], |event| {
            machine.push(cut, &event)
        });
        self.field += 1;
        result.map(|()| std::mem::take(&mut self.machine.log))
    }

    fn field(&mut self) -> Vec<(DevicePath, DeviceInput)> {
        self.try_field().unwrap()
    }

    /// The one device after a field.
    fn state(&mut self) -> DeviceInput {
        self.field();
        self.machine.devices.values().next().expect("a device").1
    }

    fn stick(&self, slot: usize, stick: [i16; 4]) {
        self.desk.0.lock().unwrap().sticks[slot] = stick;
    }
}

const PORT: DevicePath = DevicePath::port(0);
const PAD_B: Control = Control::Gamepad(0, Button::B);

#[test]
fn the_test_devices_are_sound() {
    for device in [EVERY, PLAIN, PACK, CASE, PROBE] {
        assert_eq!(device.validate(), Ok(()));
    }
}

#[test]
fn the_ends_and_the_rest_are_exact() {
    let centred = Rest::Springs(128);
    for (low, high, rest, at) in [
        (0, 255, centred, [0, 128, 255]),
        (0, 65_535, Rest::Stays, [0, 32_768, 65_535]),
        (85, -85, Rest::Springs(0), [85, 0, -85]),
        (0, 255, Rest::Springs(0), [0, 0, 255]),
        (
            i32::MIN,
            i32::MAX,
            Rest::Springs(0),
            [i32::MIN, 0, i32::MAX],
        ),
    ] {
        assert_eq!(
            [-1.0, 0.0, 1.0].map(|value| quantise(value, low, high, rest)),
            at
        );
        let steps = (-1000..=1000).map(|step| quantise(f64::from(step) / 1000.0, low, high, rest));
        let forward = i64::from(high) - i64::from(low);
        assert!(
            steps
                .collect::<Vec<_>>()
                .windows(2)
                .all(|pair| (i64::from(pair[1]) - i64::from(pair[0])) * forward.signum() >= 0),
            "{low}..{high} never goes back"
        );
    }
    for value in 0..=65_535 {
        let place = fraction(value, 0, 65_535);
        assert_eq!(quantise(place, 0, 65_535, Rest::Stays), value);
    }
}

#[test]
fn every_kind_reaches_the_machine_and_a_quiet_device_sends_nothing() {
    let mut rig = Rig::new(&[(PORT, &EVERY)]);
    let rest = rig.state();
    assert_eq!((rest.actions, rest.axes[0], rest.axes[3]), (0, 128, 0));
    assert_eq!(rig.field(), [], "nothing changed");

    rig.press(PAD_B, true);
    rig.press(Control::Gamepad(0, Button::A), true);
    rig.press(Control::Gamepad(0, Button::A), false);
    rig.stick(0, [i16::MIN, 0, 0, 0]);
    rig.desk.0.lock().unwrap().triggers[0] = [0, i16::MAX];
    let state = rig.state();
    assert_eq!(state.actions, 1 | 1 << 16, "a short press moves the switch");
    assert_eq!((state.axes[0], state.axes[3]), (0, 255));

    rig.press(PAD_B, false);
    rig.stick(0, [0; 4]);
    rig.desk.0.lock().unwrap().triggers[0] = [0; 2];
    let state = rig.state();
    assert_eq!(state.actions, 1 << 16, "the switch keeps its place");
    assert_eq!((state.axes[0], state.axes[3]), (128, 0));
    rig.press(Control::Gamepad(0, Button::A), true);
    assert_eq!(rig.state().actions, 0, "the next press moves it back");
}

#[test]
fn a_short_press_lasts_one_field() {
    let mut rig = Rig::new(&[(PORT, &PLAIN)]);
    rig.field();
    rig.press(PAD_B, true);
    rig.press(PAD_B, false);
    assert_eq!(rig.state().actions, 1);
    assert_eq!(rig.state().actions, 0);
}

#[test]
fn a_stick_presses_an_action_at_half_and_releases_below_forty_percent() {
    let mut rig = Rig::bound(
        &[(PORT, &PLAIN)],
        &[(
            "input.plain.0.c-up",
            r#"{"source":{"Stick":{"slot":0,"stick":"Right","axis":"Y"}},"invert":true,"dead_zone":0}"#,
        )],
    );
    for (percent, on) in [(49, 0), (51, 1), (41, 1), (39, 0), (45, 0), (-100, 0)] {
        rig.stick(0, [0, 0, 0, -i16::MAX / 100 * percent]);
        assert_eq!(rig.state().actions >> 16, on, "{percent}");
    }
}

#[test]
fn an_event_that_is_not_accepted_is_sent_again_with_its_motion() {
    let mut rig = Rig::new(&[(PORT, &EVERY)]);
    rig.field();
    rig.press(PAD_B, true);
    rig.desk.0.lock().unwrap().mouse = [100, 0];
    rig.machine.refuses = true;
    assert_eq!(rig.try_field(), Err(EventError::Full));
    rig.machine.refuses = false;
    let state = rig.state();
    assert_eq!((state.actions, state.axes[2]), (1, 30), "half a turn of 60");
    assert_eq!(rig.field(), [], "the motion counts once");
}

#[test]
fn slow_motion_keeps_its_fractions() {
    let mut rig = Rig::new(&[(PORT, &EVERY)]);
    let mut sum = 0;
    for _ in 0..200 {
        rig.desk.0.lock().unwrap().mouse = [1, 0];
        sum += rig
            .field()
            .iter()
            .map(|(_, input)| input.axes[2])
            .sum::<i32>();
    }
    assert!((59..=60).contains(&sum), "200 counts are one turn: {sum}");
}

const TURNED: &str =
    r#"{"source":{"Stick":{"slot":0,"stick":"Right","axis":"X"}},"dead_zone":0,"turn":true}"#;
const PLACED: &str = r#"{"source":{"Stick":{"slot":0,"stick":"Right","axis":"X"}},"dead_zone":0}"#;

#[test]
fn a_loaded_knob_stays_until_the_player_moves_it() {
    for (binding, after) in [(TURNED, 1_000 + 1_092), (PLACED, 65_535)] {
        let mut rig = Rig::bound(&[(PORT, &EVERY)], &[("input.every.0.knob", binding)]);
        rig.stick(0, [0, 0, i16::MAX, 0]);
        for _ in 0..10 {
            rig.field();
        }
        rig.stick(0, [0; 4]);
        rig.field();
        // A state from another moment.
        rig.machine.devices.get_mut(&PORT).unwrap().1.axes[1] = 1_000;
        rig.input.loaded();
        for _ in 0..3 {
            assert_eq!(rig.state().axes[1], 1_000);
        }
        rig.stick(0, [0, 0, i16::MAX, 0]);
        assert_eq!(rig.state().axes[1], after);
    }
}

#[test]
fn a_movie_that_ends_leaves_the_knob_where_it_put_it() {
    let mut rig = Rig::bound(&[(PORT, &EVERY)], &[("input.every.0.knob", TURNED)]);
    rig.field();
    rig.input.skipped();
    let state = &mut rig.machine.devices.get_mut(&PORT).unwrap().1;
    state.axes[1] = 77;
    state.actions = 1 << 16;
    let state = rig.state();
    assert_eq!((state.axes[1], state.actions), (77, 1 << 16));
}

#[test]
fn a_load_always_sends_the_levels() {
    let mut rig = Rig::new(&[(PORT, &PLAIN)]);
    assert_eq!(rig.field().len(), 1);
    assert_eq!(rig.field().len(), 0);
    rig.input.loaded();
    assert_eq!(rig.field().len(), 1);
}

#[test]
fn two_keys_turn_a_knob_at_the_same_speed_each_field() {
    let mut rig = Rig::bound(
        &[(PORT, &EVERY)],
        &[(
            "input.every.0.knob",
            r#"{"source":{"Controls":{"low":{"Key":4},"high":{"Key":7}}}}"#,
        )],
    );
    rig.press(Control::Key(7), true);
    // The state of the test machine starts at the low end.
    for _ in 0..30 {
        rig.field();
    }
    assert!((32_767..=32_768).contains(&rig.state_now().axes[1]));
    for _ in 0..40 {
        rig.field();
    }
    assert_eq!(rig.state_now().axes[1], 65_535, "it stops at the end");
}

impl Rig {
    fn state_now(&self) -> DeviceInput {
        self.machine.devices.values().next().expect("a device").1
    }
}

#[test]
fn a_mouse_moves_a_spring_that_returns() {
    let mut rig = Rig::bound(
        &[(PORT, &EVERY)],
        &[("input.every.0.stick", r#"{"source":{"Mouse":"X"}}"#)],
    );
    rig.field();
    rig.desk.0.lock().unwrap().mouse = [256, 0];
    let pushed = rig.state().axes[0];
    assert!((191..=192).contains(&pushed), "half way: {pushed}");
    assert!(rig.state().axes[0] < pushed);
    for _ in 0..80 {
        rig.field();
    }
    assert_eq!(rig.state_now().axes[0], 128);
}

static TABLET: DeviceControls = DeviceControls {
    key: "test-tablet",
    controls: &[ControlSpec {
        key: "place",
        label: "Place",
        kind: ControlKind::Pointer {
            index: 0,
            role: PointerRole::Position,
            surface: Surface::Own {
                width: 400,
                height: 320,
            },
        },
        hint: Hint::None,
    }],
    motors: &[],
};

#[test]
fn a_pointer_still_arrives_as_a_gun_beside_the_device() {
    let aim = GunInput {
        x: 31,
        y: 17,
        offscreen: false,
        buttons: 1,
    };
    let second = DevicePath::port(1);
    let every: &[(DevicePath, &'static DeviceControls)] = &[(PORT, &PLAIN), (second, &EVERY)];
    let two: &[(DevicePath, &'static DeviceControls)] = &[(PORT, &EVERY), (second, &EVERY)];
    let other: &[(DevicePath, &'static DeviceControls)] = &[(PORT, &EVERY), (second, &TABLET)];
    for (devices, sampled, ports) in [
        (every, 2, &[1][..]),
        // One host pointer feeds two guns.
        (two, 2, &[0, 1]),
        // The units of the first mean nothing to a device of another kind, and
        // a device that is only a pointer has no sample of its own.
        (other, 1, &[0]),
        (&every[..1], 1, &[]),
    ] {
        let mut rig = Rig::new(devices);
        rig.desk.0.lock().unwrap().gun = Some(aim);
        assert_eq!(rig.field().len(), sampled);
        rig.desk.0.lock().unwrap().gun = None;
        assert_eq!(rig.field(), []);
        // Without a host pointer it is offscreen, not where it was.
        let expected: Vec<_> = [aim, GunInput::default()]
            .into_iter()
            .flat_map(|input| ports.iter().map(move |&port| (port, input)))
            .collect();
        assert_eq!(rig.machine.guns, expected);
    }
}

#[test]
fn a_motor_drives_the_controller_that_plays_its_device() {
    let pack = DevicePath {
        port: 1,
        sockets: [1, 0, 0],
    };
    let mut rig = Rig::new(&[(PORT, &PLAIN), (DevicePath::port(1), &PLAIN), (pack, &PACK)]);
    rig.field();
    let level = |at, strength| Level::Rumble {
        at,
        motor: RumbleMotor::Strong,
        strength,
    };
    let felt = |rig: &Rig| {
        let levels = [
            level(PORT, 5),
            level(pack, 70),
            level(DevicePath::port(1), 6),
        ];
        rig.input.rumble(&levels).0.map(|[strong, _]| strong)
    };
    // The pack is in the second pad, and the stronger of the two wins.
    assert_eq!(felt(&rig), [5, 70, 0, 0, 0, 0, 0, 0]);
    // The player's strength is for one unit in one place.
    let weaker = vibration_key(pack, PACK.key);
    assert_eq!(weaker, "input.pack.1-1.vibration");
    rig.rebind(&[(&weaker, "50")]);
    assert_eq!(felt(&rig), [5, 35, 0, 0, 0, 0, 0, 0]);
    rig.rebind(&[(&weaker, "0")]);
    assert_eq!(felt(&rig), [5, 6, 0, 0, 0, 0, 0, 0]);
    rig.rebind(&[]);
    assert_eq!(felt(&rig), [5, 70, 0, 0, 0, 0, 0, 0]);
    // Behind a multitap each pad has a player. A path without a device has
    // none, also in the first port.
    let tap = |number| DevicePath {
        port: 0,
        sockets: [number, 0, 0],
    };
    let mut behind = Rig::new(&[(tap(1), &PLAIN), (tap(2), &PLAIN)]);
    behind.machine.taps = vec![PORT];
    behind.field();
    let levels = [
        level(tap(1), 1),
        level(tap(2), 2),
        level(tap(3), 3),
        level(PORT, 4),
    ];
    let found = behind.input.rumble(&levels).0.map(|[strong, _]| strong);
    assert_eq!(found, [1, 2, 0, 0, 0, 0, 0, 0]);
    // The second player takes another controller.
    let row =
        |path, control: &str, source: &str| (option_key(path, "plain", control), source.to_owned());
    let every = |path, source: &str| -> Vec<_> {
        let controls = PLAIN.controls.iter();
        controls
            .map(|control| row(path, control.key, source))
            .collect()
    };
    let rebind = |rig: &mut Rig, rows: Vec<(String, String)>| {
        let rows: Vec<_> = rows.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        rig.rebind(&rows);
    };
    let pad = r#"{"Gamepad":[3,"A"]}"#;
    rebind(&mut rig, every(DevicePath::port(1), pad));
    assert_eq!(felt(&rig), [5, 0, 0, 70, 0, 0, 0, 0]);
    // A player with keys only has no controller that vibrates.
    rebind(&mut rig, every(DevicePath::port(1), r#"{"Key":4}"#));
    assert_eq!(felt(&rig), [5, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn each_port_and_socket_has_its_player() {
    let socket = |port, number| DevicePath {
        port,
        sockets: [number, 0, 0],
    };
    // Two pads with a pack, then two more ports: as many controllers.
    let four = Machine::with(&[
        (DevicePath::CONSOLE, &CASE),
        (PORT, &PLAIN),
        (socket(0, 1), &PACK),
        (DevicePath::port(1), &PLAIN),
        (DevicePath::port(2), &PLAIN),
        (DevicePath::port(3), &PLAIN),
    ]);
    let found = declared_devices(&four);
    assert_eq!(found[0].path, DevicePath::CONSOLE);
    assert_eq!(players(&found), [0, 0, 0, 1, 2, 3]);
    // An empty first port keeps the second controller on the second port.
    let second = Machine::with(&[(DevicePath::port(1), &PLAIN)]);
    assert_eq!(players(&declared_devices(&second)), [1]);
    // A multitap in the first port moves the second port behind it.
    let mut tap = Machine::with(&[
        (socket(0, 1), &PLAIN),
        (socket(0, 2), &PLAIN),
        (socket(0, 3), &PLAIN),
        (DevicePath::port(1), &PLAIN),
    ]);
    tap.taps = vec![PORT];
    assert_eq!(players(&declared_devices(&tap)), [0, 1, 2, 3]);
    // The first player has the mouse, so a gun is theirs in any port.
    let gun = Machine::with(&[(PORT, &PLAIN), (DevicePath::port(2), &EVERY)]);
    assert_eq!(players(&declared_devices(&gun)), [0, 0]);
}

#[test]
fn the_fourth_controller_drives_the_fourth_port_alone() {
    let ports: Vec<_> = (0..4)
        .map(|port| (DevicePath::port(port), &PLAIN))
        .collect();
    let mut rig = Rig::new(&ports);
    assert_eq!(rig.field().len(), 4);
    rig.press(Control::Gamepad(3, Button::L2), true);
    rig.press(Control::Gamepad(4, Button::L2), true);
    let events = rig.field();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, DevicePath::port(3));
    assert_eq!(events[0].1.actions, 1 << 12);
}

#[test]
fn a_changed_device_starts_from_the_machine_and_the_others_go_on() {
    let mut rig = Rig::new(&[(PORT, &PLAIN), (DevicePath::port(1), &PLAIN)]);
    rig.press(PAD_B, true);
    rig.field();
    rig.machine
        .devices
        .insert(DevicePath::port(1), (&CASE, DeviceInput::default()));
    let events = rig.field();
    assert_eq!(events.len(), 1, "only the new device speaks: {events:?}");
    assert_eq!(events[0].0, DevicePath::port(1));
    assert_eq!(rig.machine.devices[&PORT].1.actions, 1);
}

#[test]
fn stored_rows_replace_the_defaults() {
    let key = option_key(PORT, "plain", "fire");
    assert_eq!(key, "input.plain.0.fire");
    let nested = DevicePath {
        port: 0,
        sockets: [2, 1, 0],
    };
    assert_eq!(option_key(nested, "a", "b"), "input.a.0-2-1.b");
    assert_eq!(
        option_key(DevicePath::CONSOLE, "case", "speed"),
        "input.case.console.speed"
    );

    let mut rig = Rig::new(&[(PORT, &PLAIN)]);
    rig.field();
    for (value, fires) in [
        (r#"{"Key":9}"#, [true, false, false]),
        (r#"[{"Key":9},{"Gamepad":[0,"X"]}]"#, [true, true, false]),
        ("null", [false; 3]),
    ] {
        rig.rebind(&[(&key, value)]);
        for (control, fires) in [Control::Key(9), Control::Gamepad(0, Button::X), PAD_B]
            .into_iter()
            .zip(fires)
        {
            rig.press(control, true);
            assert_eq!(rig.state().actions == 1, fires, "{value} {control:?}");
            rig.press(control, false);
            rig.field();
        }
    }
    rig.rebind(&[]);
    rig.press(PAD_B, true);
    assert_eq!(rig.state().actions, 1, "the default is back");
}

#[test]
fn other_settings_are_not_declared_rows() {
    let mut bindings = DeclaredBindings::default();
    for (key, value) in [
        ("input.md6.0.4", r#"{"Key":4}"#),
        ("input.pad_layout_version", "1"),
        ("input.plain.0.vibration", "101"),
        ("input.plain.0.vibration", "-1"),
        ("input.plain.0.vibration", r#"{"Key":4}"#),
        ("input.plain.0.layout", "other"),
        ("input.plain.0.typing", "other"),
        ("input.plain.0.picker", "not-json"),
        ("input.plain.0.fire", "nonsense"),
        ("input.plain.0.fire", r#"{"Later":1}"#),
        ("audio.plain.0.fire", r#"{"Key":4}"#),
    ] {
        assert!(!bindings.read(key, value), "{key} = {value}");
    }
    assert_eq!(bindings, DeclaredBindings::default());
}

#[test]
fn key_settings_read_back_and_stay_out_of_control_rows() {
    let mut bindings = DeclaredBindings::default();
    let console = DevicePath::CONSOLE;
    assert_eq!(layout_key(console, "kbd"), "input.kbd.console.layout");
    assert_eq!(typing_key(console, "kbd"), "input.kbd.console.typing");
    assert_eq!(picker_key(PORT, "pad"), "input.pad.0.picker");
    assert!(bindings.read(&layout_key(console, "kbd"), "character"));
    assert!(bindings.read(&typing_key(console, "kbd"), "start"));
    assert!(bindings.read(&picker_key(PORT, "pad"), r#"{"Gamepad":[0,"R3"]}"#));
    assert!(bindings.read(&picker_key(DevicePath::port(1), "pad"), "null"));
    assert_eq!(bindings.key_layout(console, "kbd"), KeyLayout::Character);
    assert_eq!(bindings.key_layout(PORT, "pad"), KeyLayout::Position);
    assert_eq!(bindings.typing_start(console, "kbd"), TypingStart::Start);
    assert_eq!(bindings.typing_start(PORT, "pad"), TypingStart::Menu);
    assert_eq!(
        bindings.picker(PORT, "pad"),
        Some(Some(Control::Gamepad(0, Button::R3)))
    );
    assert_eq!(bindings.picker(DevicePath::port(1), "pad"), Some(None));
    assert_eq!(bindings.picker(DevicePath::port(2), "pad"), None);
    assert_eq!(bindings.row(console, "kbd", "layout"), None);
    assert_eq!(bindings.row(console, "kbd", "typing"), None);
    assert_eq!(bindings.row(PORT, "pad", "picker"), None);
}

#[test]
fn a_binding_reads_back_the_same() {
    for source in [
        HostSource::Control(PAD_B),
        HostSource::Axis(AxisBinding {
            invert: true,
            sensitivity: 250,
            ..AxisSource::Trigger {
                slot: 1,
                side: Side::Left,
            }
            .into()
        }),
        HostSource::Axis(AxisSource::Mouse(Axis::Y).into()),
        HostSource::Axis(AxisBinding {
            digital: true,
            counts: true,
            ..AxisSource::Mouse(Axis::X).into()
        }),
    ] {
        let text = serde_json::to_string(&source).unwrap();
        assert_eq!(
            serde_json::from_str::<HostSource>(&text).unwrap(),
            source,
            "{text}"
        );
    }
}

/// Rows of the other families, as files have them, are written the same: a new
/// setting that is off leaves no mark.
#[test]
fn a_row_of_an_older_file_is_written_the_same() {
    for text in [
        r#"{"Key":4}"#,
        r#"{"Gamepad":[1,"L2"]}"#,
        r#"{"source":{"Stick":{"slot":0,"stick":"Left","axis":"X"}},"invert":true,"dead_zone":25,"sensitivity":60,"turn":true}"#,
        r#"{"source":{"Trigger":{"slot":2,"side":"Right"}},"invert":false,"dead_zone":15,"sensitivity":100,"turn":false}"#,
        r#"{"source":{"Mouse":"Y"},"invert":false,"dead_zone":15,"sensitivity":100,"turn":false,"counts":true}"#,
        r#"{"source":{"Stick":{"slot":0,"stick":"Left","axis":"X"}},"invert":false,"dead_zone":15,"sensitivity":100,"turn":false,"digital":true}"#,
        r#"{"source":{"Controls":{"low":{"Key":80},"high":null}},"invert":false,"dead_zone":15,"sensitivity":100,"turn":false}"#,
        r#"{"source":"PointerLight","invert":false,"dead_zone":15,"sensitivity":100,"turn":false}"#,
    ] {
        let source: HostSource = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&source).unwrap(), text);
    }
}

#[test]
fn a_mouse_in_counts_leaves_a_spring_where_it_is() {
    let mut rig = Rig::bound(
        &[(PORT, &EVERY)],
        &[(
            "input.every.0.stick",
            r#"[{"source":{"Controls":{"low":{"Key":80},"high":null}}},
                {"source":{"Mouse":"X"},"counts":true,"sensitivity":200}]"#,
        )],
    );
    rig.field();
    rig.desk.0.lock().unwrap().mouse = [10, 0];
    assert_eq!(rig.state().axes[0], 148);
    rig.desk.0.lock().unwrap().mouse = [-20, 0];
    assert_eq!(rig.state().axes[0], 108);
    for _ in 0..80 {
        rig.field();
    }
    assert_eq!(rig.state_now().axes[0], 108);
    // A held direction wins, and the mouse's place is there again after it.
    rig.press(Control::Key(80), true);
    assert_eq!(rig.state().axes[0], 0);
    rig.press(Control::Key(80), false);
    assert_eq!(rig.state().axes[0], 108);
}

#[test]
fn a_family_that_declares_sends_nothing_with_empty_ports() {
    let desk = Desk::default();
    let mut input = Input::new(desk, Vec::new()).declares(Declares::Everything);
    let sent = input.latch(0, Time::default(), [None; 2], |event| panic!("{event:?}"));
    assert_eq!(sent, Ok(()));
}

#[test]
fn a_digital_stick_only_has_the_ends() {
    let mut rig = Rig::bound(
        &[(PORT, &EVERY)],
        &[(
            "input.every.0.stick",
            r#"{"source":{"Stick":{"slot":0,"stick":"Left","axis":"X"}},"dead_zone":0,"digital":true}"#,
        )],
    );
    for (raw, place) in [
        (0, 128),
        (16_000, 128),
        (17_000, 255),
        (i16::MAX, 255),
        (-16_000, 128),
        (-17_000, 0),
        (i16::MIN, 0),
    ] {
        rig.desk.0.lock().unwrap().sticks[0][0] = raw;
        assert_eq!(rig.state().axes[0], place, "{raw}");
    }
}

#[test]
fn odyssey_pads_drive_six_knobs_and_two_resets_across_a_load() {
    use std::num::NonZeroU64;

    use crate::launch::odyssey::{Card, for_card};
    use top_host_api::{CoreSession as _, StateContext};
    use top_session::OdysseySession;

    let console = for_card(Card::Card1, &crate::config::Config::default());
    let mut session = OdysseySession::boot(console, NonZeroU64::MIN).unwrap();
    let desk = Desk::default();
    let mut input = Input::for_layout(desk.clone(), Vec::new(), Layout::Declared);
    let sample = |input: &mut Input, session: &mut OdysseySession, field| {
        input.observe_declared(&declared_devices(session));
        input
            .latch(field, session.cut(), [None; 2], |event| {
                session.push_event(event)
            })
            .unwrap();
        [0, 1].map(|port| session.device_state(DevicePath::port(port)).unwrap())
    };
    let reset = |slot, pressed| {
        desk.0.lock().unwrap().changes.push(ControlChange {
            control: Control::Gamepad(slot, Button::B),
            pressed,
        });
    };
    let middle = sample(&mut input, &mut session, 0);
    reset(0, true);
    {
        let mut host = desk.0.lock().unwrap();
        host.sticks[0] = [i16::MIN, 0, 0, i16::MAX];
        host.sticks[1] = [i16::MAX, 0, 0, i16::MIN];
    }
    let across = sample(&mut input, &mut session, 1);
    assert_eq!(across.map(|unit| unit.actions), [1, 0]);
    assert_eq!(across.map(|unit| unit.axes[0]), [0, 65_535]);
    assert_eq!(
        across.map(|unit| unit.axes[1]),
        middle.map(|unit| unit.axes[1])
    );
    assert_eq!(across.map(|unit| unit.axes[2]), [65_535, 0]);

    reset(0, false);
    reset(1, true);
    {
        let mut host = desk.0.lock().unwrap();
        host.sticks[0][1] = i16::MAX;
        host.sticks[1][1] = i16::MIN;
    }
    let down = sample(&mut input, &mut session, 2);
    assert_eq!(down.map(|unit| unit.actions), [0, 1]);
    assert_eq!(down.map(|unit| unit.axes[0]), [0, 65_535]);
    assert_eq!(down.map(|unit| unit.axes[1]), [65_535, 0]);
    assert_eq!(down.map(|unit| unit.axes[2]), [65_535, 0]);
    let saved = session.save_bytes(StateContext::File).unwrap();
    let hash = session.state_hash().unwrap();
    desk.0.lock().unwrap().sticks = Sticks::default();
    assert_ne!(sample(&mut input, &mut session, 3), down);
    session.load_bytes(StateContext::File, &saved).unwrap();
    input.loaded();
    // The host sticks are still centred. Restoring is not a turn of a dial.
    assert_eq!(sample(&mut input, &mut session, 3), down);
    assert_eq!(session.state_hash().unwrap(), hash);
}

/// The first two ports of a console with two knobs and one button.
#[test]
fn a_knob_controller_works_without_sticks() {
    const KNOBS: DeviceControls = DeviceControls {
        key: "knobs",
        controls: &[
            control("reset", action(0, false), Hint::Pad(0)),
            control(
                "across",
                axis(0, 0, 65_535, Rest::Stays),
                Hint::Stick {
                    index: 0,
                    axis: Axis::X,
                },
            ),
            control(
                "spin",
                axis(1, 0, 65_535, Rest::Stays),
                Hint::Stick {
                    index: 1,
                    axis: Axis::Y,
                },
            ),
        ],
        motors: &[],
    };
    let mut rig = Rig::new(&[(PORT, &KNOBS)]);
    rig.field();
    rig.press(Control::Gamepad(0, Button::Right), true);
    let across = rig.state();
    assert!(across.axes[0] > 0 && across.axes[1] == 0);
    rig.press(Control::Gamepad(0, Button::R), true);
    assert!(rig.state().axes[1] > 0);
    rig.press(Control::Gamepad(0, Button::Right), false);
    rig.press(Control::Gamepad(0, Button::R), false);
    let left = rig.state();
    assert_eq!(rig.state(), left, "released, they stay");
    // A stick places the knob, and holding it still does not turn it.
    rig.stick(0, [i16::MAX, 0, 0, i16::MIN]);
    assert_eq!(rig.state().axes[..2], [65_535, 0]);
    rig.stick(0, [i16::MIN, 0, 0, i16::MIN]);
    for _ in 0..3 {
        assert_eq!(rig.state().axes[..2], [0, 0]);
    }
}

#[test]
fn a_second_pad_has_the_right_stick_and_free_keys() {
    const PADS: DeviceControls = DeviceControls {
        key: "pads",
        controls: &[
            control("up", action(16, false), Hint::SecondPad(Direction::Up)),
            control("down", action(17, false), Hint::SecondPad(Direction::Down)),
            control("left", action(18, false), Hint::SecondPad(Direction::Left)),
            control(
                "right",
                action(19, false),
                Hint::SecondPad(Direction::Right),
            ),
        ],
        motors: &[],
    };
    let keys = |player| -> Vec<_> {
        defaults(PORT, &PADS, None, player, true, &[])
            .into_iter()
            .map(|row| {
                assert!(matches!(row[0], HostSource::Axis(_)));
                row.get(1).copied()
            })
            .collect()
    };
    // T, G, F and H.
    let expected = [0x17, 0x0a, 0x09, 0x0b].map(|key| Some(HostSource::Control(Control::Key(key))));
    assert_eq!(keys(0), expected);
    assert_eq!(keys(1), [None; 4]);
    for row in Layout::Libretro.defaults() {
        assert!(!SECOND_PAD_KEYS.map(Control::Key).contains(&row.control));
    }
}

#[test]
fn a_panel_places_what_stays_and_nothing_else() {
    const CONSOLE: DevicePath = DevicePath::CONSOLE;
    let mut rig = Rig::new(&[(CONSOLE, &CASE)]);
    rig.field();
    rig.input.set_control(CONSOLE, "speed", 80);
    rig.input.set_control(CONSOLE, "nothing", 5);
    assert_eq!(rig.state().axes[0], 80);
    assert!(rig.field().is_empty(), "it stays without another event");
    rig.input.set_control(CONSOLE, "speed", 1_000);
    assert_eq!(rig.state().axes[0], 100, "inside the range");

    // A load goes before what was asked for the state that is gone.
    rig.input.set_control(CONSOLE, "speed", 10);
    rig.machine.devices.get_mut(&CONSOLE).unwrap().1.axes[0] = 40;
    rig.input.loaded();
    assert_eq!(rig.state().axes[0], 40);
}

#[test]
fn a_panel_presses_a_button_for_a_few_fields() {
    let mut rig = Rig::new(&[(PORT, &PLAIN)]);
    rig.field();
    rig.input.set_control(PORT, "trigger", 1);
    for _ in 0..TAP_FIELDS {
        assert_eq!(rig.state().actions, 1 << 12);
    }
    assert_eq!(rig.state().actions, 0);
    rig.input.set_control(PORT, "trigger", 0);
    assert_eq!(rig.state().actions, 0);

    // A load forgets the rest of the press.
    rig.input.set_control(PORT, "trigger", 1);
    rig.field();
    rig.input.loaded();
    assert_eq!(rig.state().actions, 0);
}

#[test]
fn a_recorded_travel_belongs_to_one_stick() {
    let mut bindings = DeclaredBindings::default();
    let record = "0,0,-16000,-16000,16000,16000";
    assert!(bindings.read(&calibration_key(1, Side::Left), record));
    assert!(!bindings.read(&calibration_key(1, Side::Right), "junk"));
    assert!(!bindings.read("stick.9.left.calibration", record));
    let shape = |slot, stick| bindings.calibrations.of(slot, stick).shape([16_000, 0], 0)[0];
    assert!((shape(1, Side::Left) - 1.0).abs() < 1e-3);
    assert!(shape(1, Side::Right) < 0.5 && shape(0, Side::Left) < 0.5);
}

#[test]
fn every_port_reports_its_device_and_its_levels() {
    let mut rig = Rig::new(&[(DevicePath::CONSOLE, &CASE), (DevicePath::port(3), &CASE)]);
    rig.machine
        .devices
        .get_mut(&DevicePath::port(3))
        .unwrap()
        .1
        .axes[0] = 7;
    let status = crate::PortStatus::read(&rig.machine);
    let speed = |path| status.levels(path).map(|levels| levels.axes[0]);
    assert_eq!(speed(DevicePath::CONSOLE), Some(0));
    assert_eq!(speed(DevicePath::port(3)), Some(7));
    assert_eq!(speed(DevicePath::port(0)), None);
    assert_eq!(status.device(DevicePath::CONSOLE), None);
    assert_eq!(status.device(DevicePath::port(3)), Some(3));
    let nested = |sockets| DevicePath { port: 3, sockets };
    assert_eq!(status.device(nested([2, 0, 0])), Some(0));
    assert_eq!(status.device(nested([1, 0, 0])), None);
    assert_eq!(status.device(nested([2, 1, 0])), None);
    assert_eq!(status.levels(nested([2, 0, 0])), None);
}

/// A picture of one level.
fn plain_picture(level: u8) -> Vec<u8> {
    [level; 4].repeat(16)
}

fn picture(pixels: &[u8]) -> FrameRef<'_> {
    FrameRef {
        pixels,
        width: 4,
        height: 4,
        pitch: 16,
        format: PixelFormat::Xrgb8888,
        aspect: Ratio {
            numerator: 4,
            denominator: std::num::NonZeroU64::new(3).unwrap(),
        },
        field: None,
    }
}

impl Rig {
    /// A field with the pointer over a picture of one level.
    fn aimed(&mut self, level: u8, offscreen: bool, buttons: u8) -> DeviceInput {
        self.desk.0.lock().unwrap().gun = Some(GunInput {
            x: 1000,
            y: 60_000,
            offscreen,
            buttons,
        });
        self.input
            .observe_declared(&declared_devices(&self.machine));
        let pixels = plain_picture(level);
        self.input.observe_light(|| Some(picture(&pixels)));
        self.state()
    }
}

#[test]
fn a_light_probe_sees_the_picture_and_the_pointer_fires_it() {
    let mut rig = Rig::new(&[(PORT, &PROBE)]);
    let grey = rig.aimed(0x40, false, 0);
    assert_eq!((grey.axes[0], grey.actions), (0x4040, 0));
    let shot = rig.aimed(0xff, false, 1);
    assert_eq!((shot.axes[0], shot.actions), (65_535, 1));
    // The other buttons of the pointer are not the trigger.
    assert_eq!(rig.aimed(0xff, false, 0b110).actions, 0);
    let miss = rig.aimed(0xff, true, 1);
    assert_eq!((miss.axes[0], miss.actions), (0, 1));
    // A field without a measure is dark, and holds no trigger.
    let dark = rig.state();
    assert_eq!((dark.axes[0], dark.actions), (0, 0));
    // The pump keeps its button.
    rig.press(Control::Gamepad(0, Button::A), true);
    assert_eq!(rig.state().actions, 2);
    // No pointer event goes with it.
    assert_eq!(rig.machine.guns, []);
}

#[test]
fn every_measured_level_reaches_the_machine_as_it_is() {
    let full = f64::from(u16::MAX);
    for level in 0..=u16::MAX {
        let value = f64::from(level) / full;
        let guest = quantise(value, 0, 65_535, Rest::Springs(0));
        assert_eq!(guest, i32::from(level));
    }
}

#[test]
fn a_bound_button_is_a_lamp_and_a_bound_trigger_replaces_the_pointer() {
    let trigger = option_key(PORT, "probe", "trigger");
    let light = option_key(PORT, "probe", "light");
    let source = |button| {
        let source = HostSource::Control(Control::Gamepad(0, button));
        serde_json::to_string(&source).unwrap()
    };
    let (fire, lamp) = (source(Button::X), source(Button::Y));
    let mut rig = Rig::bound(&[(PORT, &PROBE)], &[(&trigger, &fire), (&light, &lamp)]);
    assert_eq!(rig.aimed(0xff, false, 1), DeviceInput::default());
    rig.press(Control::Gamepad(0, Button::X), true);
    rig.press(Control::Gamepad(0, Button::Y), true);
    let shot = rig.state();
    assert_eq!((shot.axes[0], shot.actions), (65_535, 1));
}

#[test]
fn a_device_without_a_probe_never_asks_for_the_picture() {
    let mut rig = Rig::new(&[(PORT, &EVERY)]);
    rig.field();
    rig.input
        .observe_light(|| panic!("the picture is not needed"));
}

#[test]
fn the_page_names_the_pointer_and_can_clear_it() {
    let mut rows = defaults(PORT, &PROBE, None, 0, true, &[]);
    assert_eq!(
        edit::moves(&rows[0], edit::Way::High),
        [edit::HostMove::PointerPress]
    );
    assert_eq!(
        edit::moves(&rows[2], edit::Way::High),
        [edit::HostMove::PointerLight]
    );
    assert_eq!(edit::ways(PROBE.controls[2].kind), [edit::Way::High]);
    for row in [0, 2] {
        edit::clear(&mut rows[row], edit::Way::High);
        assert_eq!(rows[row], []);
    }
}

#[test]
fn a_probe_and_a_pointer_share_one_sample_of_the_host() {
    let mut rig = Rig::new(&[(PORT, &PROBE), (DevicePath::port(1), &EVERY)]);
    let shot = rig.aimed(0xff, false, 1);
    assert_eq!((shot.axes[0], shot.actions), (65_535, 1));
    assert_eq!(rig.desk.0.lock().unwrap().aims, 1);
    let [(1, aim)] = rig.machine.guns[..] else {
        panic!("one pointer event: {:?}", rig.machine.guns);
    };
    assert_eq!((aim.x, aim.y, aim.buttons), (1000, 60_000, 1));
}

/// The limit of the wheel of [`DRIVING`].
const TRAVEL: i32 = 16;
const PAD_LEFT: Control = Control::Gamepad(0, Button::Left);
const PAD_RIGHT: Control = Control::Gamepad(0, Button::Right);

impl Rig {
    fn driving(rows: &[(&str, &str)]) -> Self {
        let mut rig = Self::bound(&[(PORT, &DRIVING)], rows);
        rig.put_wheel(128);
        rig
    }

    fn put_wheel(&mut self, at: i32) {
        self.machine.devices.get_mut(&PORT).unwrap().1.axes[0] = at;
    }

    /// Where the wheel is after each of `fields` fields, from where it was.
    fn wheel(&mut self, fields: usize) -> Vec<i32> {
        let mut places = vec![self.state_now().axes[0]];
        places.extend((0..fields).map(|_| self.state().axes[0]));
        places
    }
}

/// The filter of Rad Mobile. Returns whether it takes every reading, for a
/// program that reads the wheel in one field of `every`.
fn game_takes(places: &[i32], every: usize) -> bool {
    places
        .iter()
        .step_by(every)
        .collect::<Vec<_>>()
        .windows(2)
        .all(|pair| (pair[0] - pair[1] + 0x40).rem_euclid(256) < 0x80)
}

#[test]
fn the_filter_of_the_game_drops_the_jump_to_a_stop() {
    for stop in [0, 255] {
        assert!(!game_takes(&[128, stop], 1));
        assert!(!game_takes(&[stop, 128], 1));
    }
    assert!(game_takes(&[128, 65, 128], 1));
}

#[test]
fn every_source_turns_the_wheel_in_steps_the_game_takes() {
    let key = |button| {
        let rows = Layout::Libretro.defaults();
        let row = rows
            .iter()
            .find(|row| row.port == Port::One && row.button == button && row.control.is_key());
        row.expect("a key").control
    };
    let pairs = [
        [PAD_LEFT, PAD_RIGHT],
        [key(Button::Left), key(Button::Right)],
    ];
    for (side, stop) in [0, 255].into_iter().enumerate() {
        for source in 0..3 {
            let mut rig = Rig::driving(&[]);
            let hold = |rig: &Rig, held: bool| {
                if let Some(pair) = pairs.get(source) {
                    rig.press(pair[side], held);
                } else {
                    let full = [-i16::MAX, i16::MAX][side];
                    rig.stick(0, [if held { full } else { 0 }, 0, 0, 0]);
                }
            };
            hold(&rig, true);
            let out = rig.wheel(10);
            hold(&rig, false);
            let back = rig.wheel(10);
            for (places, end) in [(&out, stop), (&back, 128)] {
                assert_eq!(places[8..], [end; 3], "source {source}: {places:?}");
                assert!(
                    places
                        .windows(2)
                        .all(|pair| (pair[0] - pair[1]).abs() <= TRAVEL)
                );
                for every in 1..=3 {
                    assert!(game_takes(places, every), "{every}: {places:?}");
                }
            }
            // It arrived, so nothing more is sent.
            assert!(rig.field().is_empty());
        }
    }
}

#[test]
fn a_thrown_mouse_moves_the_wheel_inside_its_travel() {
    let mut rig = Rig::driving(&[(
        "input.arcade-driving.0.steering",
        r#"{"source":{"Mouse":"X"}}"#,
    )]);
    rig.desk.0.lock().unwrap().mouse = [4_000, 0];
    let places = rig.wheel(80);
    assert!(places.iter().any(|&place| place > 160), "{places:?}");
    assert_eq!(places.last(), Some(&128));
    assert!(
        places
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() <= TRAVEL)
    );
}

#[test]
fn a_control_without_a_limit_still_jumps() {
    let mut rig = Rig::driving(&[]);
    rig.field();
    rig.desk.0.lock().unwrap().triggers[0] = [i16::MAX; 2];
    assert_eq!(rig.state().axes[1..3], [255, 255]);
    rig.desk.0.lock().unwrap().triggers[0] = [0; 2];
    assert_eq!(rig.state().axes[1..3], [0, 0]);
    let mut rig = Rig::new(&[(PORT, &EVERY)]);
    rig.field();
    rig.stick(0, [i16::MAX, 0, 0, 0]);
    assert_eq!(rig.state().axes[0], 255);
}

#[test]
fn a_refused_step_is_sent_again_and_no_step_is_lost() {
    let mut rig = Rig::driving(&[]);
    rig.field();
    rig.press(PAD_RIGHT, true);
    assert_eq!(rig.state().axes[0], 144);
    rig.machine.refuses = true;
    for _ in 0..5 {
        assert_eq!(rig.try_field(), Err(EventError::Full));
    }
    rig.machine.refuses = false;
    assert_eq!(rig.state().axes[0], 160);
}

#[test]
fn a_wheel_goes_on_from_the_value_of_the_machine() {
    for movie in [false, true] {
        let mut rig = Rig::driving(&[]);
        rig.press(PAD_RIGHT, true);
        rig.wheel(10);
        // A state from another moment, with the button still down.
        rig.put_wheel(40);
        if movie {
            rig.input.skipped();
        } else {
            rig.input.loaded();
        }
        assert_eq!(rig.wheel(3), [40, 56, 72, 88]);
        rig.press(PAD_RIGHT, false);
        rig.put_wheel(250);
        rig.input.loaded();
        assert_eq!(rig.wheel(3), [250, 234, 218, 202]);
    }
}

#[test]
fn a_released_port_leaves_the_wheel_for_the_sampler() {
    let mut turned = DeviceInput {
        actions: 1 << 4,
        ..DeviceInput::default()
    };
    turned.axes[..3].copy_from_slice(&[255, 200, 100]);
    let neutral = neutral_device_input(&DRIVING, Some(turned));
    assert_eq!(
        (neutral.actions, neutral.axes[..3].to_vec()),
        (0, vec![255, 0, 0])
    );
    assert_eq!(neutral_device_input(&DRIVING, None).axes[0], 128);

    let mut rig = Rig::driving(&[]);
    rig.field();
    rig.put_wheel(255);
    rig.input.route_released_port(0);
    assert_eq!(rig.wheel(8), [255, 239, 223, 207, 191, 175, 159, 143, 128]);
}
