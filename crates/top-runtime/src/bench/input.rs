// SPDX-License-Identifier: MPL-2.0
//! The controls of the host players, seen by every seat through its own
//! bindings.
//!
//! The host device is polled once per distinct bench instant. Its controller
//! slot *n* is host player *n*. The router says which slot of which seat that
//! player holds, and the seat's bindings say what the slot does there. The
//! keyboard and the pointers belong to the first player and reach every seat
//! that player drives. A light probe measures the picture of its own machine.
//!
//! A seat takes its controls only when its turn begins, which may be later
//! than the poll that saw them. Until then motion adds up, a press stays
//! pressed and the order of presses is kept.
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use top_gfx::OwnedFrame;
use top_host_api::{GunInput, HostEvent, Level, Time, TrackballInput};
use top_workbench::{InputRouter, SeatIndex};

use crate::{
    gba_sensors::GbaSensorSample,
    input::{
        A8Observed, A7800Observed, Control, ControlChange, Declared, HOST_BUTTONS, HostRumble,
        Input, InputProvider, Sticks, Triggers, TypedKey, apply_change,
    },
};

/// Typed keys a seat may have waiting.
const TYPED: usize = 16;

/// A machine at the cut where its next turn begins.
pub(super) struct View {
    pub(super) field: u64,
    pub(super) cut: Time,
    pub(super) devices: [Option<u32>; 2],
    /// Typed keys the attached keyboards take in one field.
    pub(super) keys: usize,
    pub(super) console: Option<top_session::ConsoleSwitches>,
    pub(super) a7800: Option<A7800Observed>,
    pub(super) a8: Option<A8Observed>,
    pub(super) declared: Vec<Declared>,
    /// The last complete picture, for a machine with a light probe.
    pub(super) picture: Option<OwnedFrame>,
}

/// What waits for one seat.
#[derive(Default)]
struct Feed {
    changes: VecDeque<ControlChange>,
    keys: VecDeque<TypedKey>,
    typing: Option<top_host_api::DevicePath>,
    gun: Option<GunInput>,
    mouse: TrackballInput,
    trackball: TrackballInput,
    sticks: Sticks,
    triggers: Triggers,
    sensors: Option<GbaSensorSample>,
}

impl Feed {
    fn forget_pointers(&mut self) {
        self.gun = None;
        self.mouse = TrackballInput::default();
        self.trackball = TrackballInput::default();
    }
}

#[derive(Clone, Default)]
struct SharedFeed(Arc<Mutex<Feed>>);

impl SharedFeed {
    fn lock(&self) -> MutexGuard<'_, Feed> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl InputProvider for SharedFeed {
    fn gun(&mut self) -> Option<GunInput> {
        self.lock().gun
    }

    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
        self.keyboard_typed(capacity, &mut |edge| change(edge.edge()));
    }

    fn keyboard_typed(&mut self, capacity: usize, change: &mut dyn FnMut(TypedKey)) {
        let mut feed = self.lock();
        let count = feed.keys.len().min(capacity);
        feed.keys.drain(..count).for_each(change);
    }

    fn mouse(&mut self) -> TrackballInput {
        self.lock().mouse
    }

    fn gba_sensors(&mut self) -> Option<GbaSensorSample> {
        self.lock().sensors
    }

    fn trackball(&mut self) -> TrackballInput {
        self.lock().trackball
    }

    fn sticks(&mut self) -> Sticks {
        self.lock().sticks
    }

    fn triggers(&mut self) -> Triggers {
        self.lock().triggers
    }

    /// A control pressed and released since the last field stays pressed for
    /// this one: many machines read only the last level.
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        let mut feed = self.lock();
        let mut pressed = BTreeSet::new();
        let mut later = VecDeque::new();
        for next in feed.changes.drain(..) {
            let waits = later
                .iter()
                .any(|other: &ControlChange| other.control == next.control);
            if waits || (!next.pressed && pressed.contains(&next.control)) {
                later.push_back(next);
                continue;
            }
            if next.pressed {
                pressed.insert(next.control);
            }
            change(next);
        }
        feed.changes = later;
    }

    fn typing_target(&self) -> Option<top_host_api::DevicePath> {
        self.lock().typing
    }
}

struct SeatInput {
    /// `None` for a seat that reads no controls.
    input: Option<Input>,
    feed: SharedFeed,
    /// Controls of the seat that are pressed, up to the queued changes.
    level: BTreeSet<Control>,
    /// Typed keys the seat has seen go down.
    down: BTreeSet<Control>,
    view: Option<View>,
    held: bool,
}

pub(super) struct Controls {
    host: Option<Box<dyn InputProvider>>,
    pub(super) router: InputRouter,
    polls: u64,
    pressed: BTreeSet<Control>,
    seats: Vec<SeatInput>,
}

impl Controls {
    pub(super) fn new(host: Option<Box<dyn InputProvider>>) -> Self {
        if let Some(host) = &host {
            host.set_suspended(true);
        }
        Self {
            host,
            router: InputRouter::default(),
            polls: 0,
            pressed: BTreeSet::new(),
            seats: Vec::new(),
        }
    }

    /// Seats are numbered in the order they come.
    pub(super) fn add(&mut self, mut input: Option<Input>) {
        let feed = SharedFeed::default();
        if let Some(input) = &mut input {
            input.set_provider(feed.clone());
        }
        self.seats.push(SeatInput {
            input,
            feed,
            level: BTreeSet::new(),
            down: BTreeSet::new(),
            view: None,
            held: false,
        });
    }

    pub(super) fn set_suspended(&self, suspended: bool) {
        if let Some(host) = &self.host {
            host.set_suspended(suspended);
        }
    }

    /// A held seat hears nothing. It learns the levels when it runs again.
    pub(super) fn set_held(&mut self, seat: usize, held: bool) {
        if let Some(seat) = self.seats.get_mut(seat) {
            seat.held = held;
        }
    }

    pub(super) fn observe(&mut self, seat: usize, view: View) {
        if let Some(seat) = self.seats.get_mut(seat) {
            seat.view = Some(view);
        }
    }

    pub(super) fn update(&mut self, seat: usize, update: impl FnOnce(&mut Input)) {
        if let Some(input) = self.seats.get_mut(seat).and_then(|s| s.input.as_mut()) {
            update(input);
        }
    }

    /// The motors of the seat's machine on the controllers of its players. A
    /// held seat waits with its motors where they were, so it drives none.
    pub(super) fn rumble(&self, seat: usize, levels: &[Level]) -> HostRumble {
        let index = u8::try_from(seat).map(SeatIndex);
        let input = self
            .seats
            .get(seat)
            .filter(|seat| !seat.held)
            .and_then(|seat| seat.input.as_ref());
        let (Ok(index), Some(input)) = (index, input) else {
            return HostRumble::default();
        };
        let routes = self.router.sources(index);
        input
            .rumble(levels)
            .routed(routes.map(|(player, port, _)| (player, port)))
    }

    /// The seat's machine jumped to another state.
    pub(super) fn loaded(&mut self, seat: usize) {
        self.update(seat, Input::loaded);
        if let Some(seat) = self.seats.get(seat) {
            seat.feed.lock().forget_pointers();
        }
        self.clear_gun_pulses();
    }

    pub(super) fn clear_gun_pulses(&self) {
        if let Some(host) = &self.host {
            host.clear_gun_pulses();
        }
    }

    /// Poll the host and translate its controls for the seats in `due`.
    pub(super) fn sample(&mut self, due: &[SeatIndex]) -> Vec<(SeatIndex, HostEvent)> {
        self.poll();
        let mut events = Vec::new();
        for &index in due {
            let Some(SeatInput {
                input: Some(input),
                feed,
                view: Some(view),
                ..
            }) = self.seats.get_mut(usize::from(index.0))
            else {
                continue;
            };
            input.set_keyboard_capacity(view.keys);
            input.observe_console(view.console);
            input.observe_a7800(view.a7800);
            input.observe_a8(view.a8);
            input.observe_declared(&view.declared);
            input.observe_light(|| view.picture.as_ref().map(OwnedFrame::as_frame));
            let routes = self.router.sources(index);
            input.route_controllers(routes.map(|(player, port, _)| (player, port)));
            // The bench asks the machine itself. Nothing is refused here.
            let _ = input.latch(view.field, view.cut, view.devices, |event| {
                events.push((index, event));
                Ok(())
            });
            feed.lock().forget_pointers();
        }
        events
    }

    fn poll(&mut self) {
        let Some(host) = &mut self.host else {
            return;
        };
        self.polls += 1;
        let first: Vec<_> = (0..=u8::MAX)
            .map(SeatIndex)
            .take(self.seats.len())
            .map(|seat| self.router.sources(seat).any(|(player, ..)| player == 0))
            .collect();

        // Typed keys, in order, never more than every reader has room for.
        let types = |seat: &SeatInput, first: bool| {
            first
                && !seat.held
                && (seat.view.as_ref().is_some_and(|view| view.keys != 0)
                    || seat.input.as_ref().is_some_and(Input::reads_matrix))
        };
        let host_typing = host.typing_target();
        let mut typing = Vec::new();
        for (seat, &first) in self.seats.iter_mut().zip(&first) {
            if types(seat, first) {
                typing.push(seat);
            } else {
                let mut feed = seat.feed.lock();
                feed.keys
                    .extend(
                        std::mem::take(&mut seat.down)
                            .into_iter()
                            .map(|control| TypedKey {
                                control,
                                pressed: false,
                                character: None,
                            }),
                    );
            }
        }
        let room = typing
            .iter()
            .map(|seat| TYPED.saturating_sub(seat.feed.lock().keys.len()))
            .min()
            .unwrap_or(0);
        host.keyboard_typed(room, &mut |change| {
            for seat in &mut typing {
                apply_change(&mut seat.down, change.edge());
                seat.feed.lock().keys.push_back(change);
            }
        });

        let mut changes = Vec::new();
        host.poll(self.polls, &mut |change| changes.push(change));
        for change in changes {
            apply_change(&mut self.pressed, change);
            follow(&mut self.seats, &self.router, &self.pressed);
        }
        // A route may have changed without any change of the controls.
        follow(&mut self.seats, &self.router, &self.pressed);

        let (gun, mouse, trackball) = (host.gun(), host.mouse(), host.trackball());
        let (sticks, sensors) = (host.sticks(), host.gba_sensors());
        let triggers = host.triggers();
        for ((index, seat), &first) in (0..=u8::MAX).map(SeatIndex).zip(&self.seats).zip(&first) {
            if seat.held {
                continue;
            }
            let mut feed = seat.feed.lock();
            feed.typing = host_typing.filter(|_| types(seat, first));
            feed.sticks = Sticks::default();
            feed.triggers = Triggers::default();
            for (player, port, _) in self.router.sources(index) {
                if let (Some(slot), Some(stick)) =
                    (feed.sticks.get_mut(usize::from(port)), sticks.get(player))
                {
                    *slot = *stick;
                }
                if let (Some(slot), Some(trigger)) = (
                    feed.triggers.get_mut(usize::from(port)),
                    triggers.get(player),
                ) {
                    *slot = *trigger;
                }
            }
            if first {
                feed.gun = gun.map(|new| GunInput {
                    buttons: new.buttons | feed.gun.map_or(0, |old| old.buttons),
                    ..new
                });
                add_motion(&mut feed.mouse, mouse);
                add_motion(&mut feed.trackball, trackball);
                feed.sensors = sensors;
            }
        }
    }
}

fn add_motion(sum: &mut TrackballInput, new: TrackballInput) {
    for (sum, delta) in sum.delta.iter_mut().zip(new.delta) {
        *sum = sum.saturating_add(delta);
    }
    sum.buttons |= new.buttons;
}

/// Queue for every running seat what its controls have become.
fn follow(seats: &mut [SeatInput], router: &InputRouter, pressed: &BTreeSet<Control>) {
    for (index, seat) in (0..=u8::MAX).map(SeatIndex).zip(seats) {
        if seat.held {
            continue;
        }
        let wanted = translate(router, index, pressed);
        if wanted == seat.level {
            continue;
        }
        let released = seat.level.difference(&wanted).map(|&c| (c, false));
        let new = wanted.difference(&seat.level).map(|&c| (c, true));
        seat.feed.lock().changes.extend(
            released
                .chain(new)
                .map(|(control, pressed)| ControlChange { control, pressed }),
        );
        seat.level = wanted;
    }
}

/// The controls of `seat` that the host's pressed ones amount to.
fn translate(
    router: &InputRouter,
    seat: SeatIndex,
    pressed: &BTreeSet<Control>,
) -> BTreeSet<Control> {
    let mut wanted = BTreeSet::new();
    for (player, port, map) in router.sources(seat) {
        for &control in pressed {
            match control {
                Control::Key(_) if player == 0 => {
                    wanted.insert(control);
                }
                Control::Gamepad(slot, button) if usize::from(slot) == player => {
                    let targets = map.apply(1 << button as u8);
                    let targets = HOST_BUTTONS
                        .into_iter()
                        .filter(|&target| targets >> target as u8 & 1 != 0);
                    wanted.extend(targets.map(|target| Control::Gamepad(port, target)));
                }
                _ => {}
            }
        }
    }
    wanted
}

#[cfg(test)]
mod tests {
    use top_gfx::{LIGHT_SURFACE, Rect, gun_aim};
    use top_host_api::{
        ControlError, DeviceInput, DevicePath, HostEventKind, PortDevice, PortSet, RumbleMotor,
        controls::{Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest, Side},
    };
    use top_workbench::{PadMap, Route};

    use super::*;
    use crate::{
        bench::seat::FieldSeat,
        driver::{Opened, movie_tests::light::Lamp},
        input::{
            Binding, Button, Declares, Port, ProfileBindings, ScriptedInput, calibration_key,
            declared_devices, default_bindings,
        },
    };

    const fn to(seat: u8, port: u8) -> Route {
        Route::Seat {
            seat: SeatIndex(seat),
            port,
        }
    }

    fn mirrored() -> InputRouter {
        InputRouter::new(vec![Route::Mirror {
            seats: vec![(SeatIndex(0), 0), (SeatIndex(1), 0)],
        }])
    }

    /// A machine at the start of `field` with these devices.
    fn view(field: u64, declared: Vec<Declared>) -> View {
        View {
            field,
            cut: Time::md(field),
            devices: [None; 2],
            keys: 0,
            console: None,
            a7800: None,
            a8: None,
            declared,
            picture: None,
        }
    }

    /// A pad family with another layout: the face buttons change places and
    /// the direction pad drives the second port too.
    fn other_layout() -> Vec<Binding> {
        let mut rows = default_bindings();
        for row in &mut rows {
            row.button = match row.button {
                Button::A => Button::B,
                Button::B => Button::A,
                button => button,
            };
        }
        rows.push(Binding::new(
            Control::Gamepad(0, Button::Up),
            Port::Two,
            Button::Down,
        ));
        rows
    }

    fn script() -> ScriptedInput {
        let mut script = ScriptedInput::default();
        for (poll, button, pressed) in [
            (1, Button::A, true),
            (2, Button::Up, true),
            (3, Button::A, false),
            (3, Button::B, true),
            (5, Button::Up, false),
            (6, Button::B, false),
        ] {
            let control = Control::Gamepad(0, button);
            script.push(poll, ControlChange { control, pressed });
        }
        script
    }

    /// The events of eight fields of a machine that plays without a bench.
    fn alone(rows: Vec<Binding>) -> Vec<HostEvent> {
        let mut input = Input::new(script(), rows);
        let mut events = Vec::new();
        for field in 1..=8 {
            let mut keep = |event| {
                events.push(event);
                Ok(())
            };
            input
                .latch(field, Time::md(field), [None; 2], &mut keep)
                .unwrap();
        }
        events
    }

    #[test]
    fn two_pad_families_on_one_player_hear_what_each_hears_alone() {
        let layouts = [default_bindings(), other_layout()];
        let mut controls = Controls::new(Some(Box::new(script())));
        controls.router = mirrored();
        for rows in &layouts {
            controls.add(Some(Input::new(SharedFeed::default(), rows.clone())));
        }
        let mut heard = [Vec::new(), Vec::new()];
        for field in 1..=8 {
            for seat in 0..2 {
                controls.observe(seat, view(field, Vec::new()));
            }
            for (seat, event) in controls.sample(&[SeatIndex(0), SeatIndex(1)]) {
                heard[usize::from(seat.0)].push(event);
            }
        }
        let expected = layouts.map(alone);
        assert_eq!(heard, expected);
        assert_ne!(expected[0], expected[1]);
        let pressed = |event: &HostEvent| matches!(event.kind, HostEventKind::Pad { buttons, .. } if buttons != 0);
        assert!(expected.iter().flatten().any(pressed));
    }

    const fn dial(low: i32, high: i32) -> ControlSpec {
        ControlSpec {
            key: "dial",
            label: "Dial",
            kind: ControlKind::Absolute {
                slot: 0,
                low,
                high,
                rest: Rest::Springs((low + high) / 2),
            },
            hint: Hint::Stick {
                index: 0,
                axis: Axis::X,
            },
        }
    }

    const FIRE: ControlSpec = ControlSpec {
        key: "fire",
        label: "Fire",
        kind: ControlKind::Action {
            bit: 3,
            latching: false,
        },
        hint: Hint::Pad(0),
    };

    static PADDLE: DeviceControls = DeviceControls {
        key: "paddle",
        controls: &[dial(0, 200), FIRE],
        motors: &[],
    };

    static WHEEL: DeviceControls = DeviceControls {
        key: "wheel",
        controls: &[dial(-1_000, 1_000)],
        motors: &[],
    };

    /// A machine with one device in its first port.
    struct Jack(&'static DeviceControls);

    impl PortSet for Jack {
        fn devices(&self, _: u32) -> &[PortDevice] {
            &[]
        }
        fn device(&self, port: u32) -> Option<u32> {
            (port == 0).then_some(1)
        }
        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }
        fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
            (path == DevicePath::port(0)).then_some(self.0)
        }
        fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
            (path == DevicePath::port(0)).then(DeviceInput::default)
        }
    }

    /// Two controllers whose left sticks stand still.
    struct Held([i16; 2]);

    impl InputProvider for Held {
        fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
            if field == 1 {
                change(ControlChange {
                    control: Control::Gamepad(0, Button::B),
                    pressed: true,
                });
            }
        }
        fn sticks(&mut self) -> Sticks {
            let mut sticks = Sticks::default();
            for (pad, x) in sticks.iter_mut().zip(self.0) {
                pad[0] = x;
            }
            sticks
        }
    }

    /// The first sample of both machines: a paddle and a wheel.
    fn sampled(
        router: InputRouter,
        sticks: [i16; 2],
        settings: &[(String, &str)],
    ) -> [DeviceInput; 2] {
        let mut profiles = ProfileBindings::default();
        for (key, value) in settings {
            assert!(profiles.declared.read(key, value));
        }
        let mut controls = Controls::new(Some(Box::new(Held(sticks))));
        controls.router = router;
        for (seat, device) in [&PADDLE, &WHEEL].into_iter().enumerate() {
            let mut input = Input::new(SharedFeed::default(), Vec::new());
            input.set_profiles(profiles.clone());
            controls.add(Some(input));
            controls.observe(seat, view(1, declared_devices(&Jack(device))));
        }
        let mut seen = [DeviceInput::default(); 2];
        for (seat, event) in controls.sample(&[SeatIndex(0), SeatIndex(1)]) {
            if let HostEventKind::Device { input, .. } = event.kind {
                seen[usize::from(seat.0)] = input;
            }
        }
        seen
    }

    #[test]
    fn one_knob_drives_two_machines_through_their_own_declarations() {
        let [paddle, wheel] = sampled(mirrored(), [i16::MAX, 0], &[]);
        assert_eq!((paddle.axes[0], paddle.actions), (200, 1 << 3));
        assert_eq!((wheel.axes[0], wheel.actions), (1_000, 0));

        // A rebound route moves the button and leaves the knob.
        let mut map = PadMap::IDENTITY;
        map.0[Button::B as usize] = 0;
        let mapped = InputRouter::new(vec![Route::Mapped {
            seat: SeatIndex(0),
            port: 0,
            map,
        }]);
        let [paddle, wheel] = sampled(mapped, [i16::MAX, 0], &[]);
        assert_eq!((paddle.axes[0], paddle.actions), (200, 0));
        assert_eq!(wheel.axes[0], 0);
    }

    /// One machine has a declared device and a pad without a declaration, the
    /// other has pads only.
    #[test]
    fn one_controller_drives_a_declared_port_and_an_older_port() {
        let mut controls = Controls::new(Some(Box::new(Held([i16::MAX, 0]))));
        controls.router = mirrored();
        for declared in [declared_devices(&Jack(&PADDLE)), Vec::new()] {
            let input =
                Input::new(SharedFeed::default(), default_bindings()).declares(Declares::Mixed);
            controls.add(Some(input));
            controls.observe(controls.seats.len() - 1, view(1, declared));
        }
        let mut heard = [Vec::new(), Vec::new()];
        for (seat, event) in controls.sample(&[SeatIndex(0), SeatIndex(1)]) {
            heard[usize::from(seat.0)].push(event.kind);
        }
        let pad = |port, buttons| HostEventKind::Pad { port, buttons };
        let mut input = DeviceInput {
            actions: 1 << 3,
            ..DeviceInput::default()
        };
        input.axes[0] = 200;
        let path = DevicePath::port(0);
        assert_eq!(heard[0], [HostEventKind::Device { path, input }, pad(1, 0)]);
        assert_eq!(heard[1], [pad(0, 1 << Button::B as u8), pad(1, 0)]);
    }

    /// The second controller has a short travel and holds the first slot of
    /// the second machine.
    #[test]
    fn a_stick_keeps_the_travel_of_its_controller_in_another_slot() {
        let short = "0,0,-16000,-16000,16000,16000";
        let settings = [(calibration_key(1, Side::Left), short)];
        let router = InputRouter::new(vec![to(0, 0), to(1, 0)]);
        let [paddle, wheel] = sampled(router, [16_000; 2], &settings);
        assert_eq!(wheel.axes[0], 1_000);
        assert!(paddle.axes[0] < 160, "{}", paddle.axes[0]);
    }

    /// A pointer that rests on the lamp in the middle of the picture.
    struct AtLamp;

    impl InputProvider for AtLamp {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
        fn gun(&mut self) -> Option<GunInput> {
            let window = Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 80,
            };
            Some(gun_aim([40.5, 40.5], window, LIGHT_SURFACE))
        }
    }

    #[test]
    fn a_light_probe_measures_the_picture_of_its_own_machine() {
        let opened = Opened {
            session: Box::new(Lamp::new()),
            saves: Vec::new(),
            pce_save_dir: None,
            refused: Vec::new(),
            content: Vec::new(),
        };
        let mut seat = FieldSeat::open(opened, "lamp".into(), [1; 32], [2; 32])
            .unwrap()
            .0;
        let mut controls = Controls::new(Some(Box::new(AtLamp)));
        controls.router = mirrored();
        let mut dark = seat.view();
        assert!(dark.picture.take().is_some());
        for view in [seat.view(), dark] {
            controls.add(Some(Input::new(SharedFeed::default(), Vec::new())));
            controls.observe(controls.seats.len() - 1, view);
        }
        let light: Vec<_> = controls
            .sample(&[SeatIndex(0), SeatIndex(1)])
            .into_iter()
            .filter_map(|(seat, event)| match event.kind {
                HostEventKind::Device { input, .. } => Some((seat.0, input.axes[0])),
                _ => None,
            })
            .collect();
        assert_eq!(light, [(0, 65_535), (1, 0)]);
    }

    #[test]
    fn a_machine_without_a_probe_asks_for_no_picture() {
        assert!(!crate::input::sees_picture(&declared_devices(&Jack(
            &PADDLE
        ))));
    }

    /// The second host player holds the first port of the second seat.
    #[test]
    fn a_motor_reaches_the_player_of_the_seat_that_runs() {
        let mut controls = Controls::new(None);
        for _ in 0..2 {
            let rows = vec![Binding::new(
                Control::Gamepad(0, Button::A),
                Port::One,
                Button::A,
            )];
            controls.add(Some(Input::new(SharedFeed::default(), rows)));
        }
        controls.router = InputRouter::new(vec![to(0, 0), to(1, 0)]);
        let levels = [Level::Rumble {
            at: DevicePath::port(0),
            motor: RumbleMotor::Weak,
            strength: 9,
        }];
        let felt = |controls: &Controls, seat| controls.rumble(seat, &levels).0;
        let mut second = HostRumble::default();
        second.0[1] = [0, 9];
        assert_eq!(felt(&controls, 1), second.0);
        assert_eq!(felt(&controls, 0)[0], [0, 9]);
        assert_eq!(felt(&controls, 0)[1], [0, 0]);
        controls.set_held(1, true);
        assert_eq!(felt(&controls, 1), HostRumble::default().0);
        assert_eq!(felt(&controls, 7), HostRumble::default().0);
    }
}
