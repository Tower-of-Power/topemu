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
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use top_gfx::OwnedFrame;
use top_host_api::{DevicePath, GunInput, HostEvent, Level, Time, TrackballInput};
use top_workbench::{InputRouter, SeatIndex};

use crate::{
    gba_sensors::GbaSensorSample,
    input::{
        A8Observed, A7800Observed, Control, ControlChange, Declared, HOST_BUTTONS, HostRumble,
        Input, InputProvider, KeyPickers, Sticks, Triggers, TypedKey, apply_change,
        has_non_quick_keys,
    },
};

/// Typed keys drained per poll from the host.
const TYPED: usize = 16;
/// Upper bound on typed keys queued for one slow seat before excess presses
/// are dropped while keeping releases paired (ADR-0067 §8 B6).
const MAX_TYPED: usize = 256;

/// A machine at the cut where its next turn begins.
pub(super) struct View {
    pub(super) field: u64,
    pub(super) cut: Time,
    pub(super) devices: [Option<u32>; 2],
    /// Typed keys the attached keyboards take in one field.
    pub(super) keys: usize,
    pub(super) console: Option<top_session::ConsoleSwitches>,
    pub(super) a2600_gun: Option<[u16; 2]>,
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
    /// Reconcile `down` against the host's held typing keys on the first poll
    /// after leaving a hold (ADR-0067 §8 B5).
    resync_typing: bool,
    view: Option<View>,
    held: bool,
}

pub(super) struct Controls {
    host: Option<Box<dyn InputProvider>>,
    pub(super) router: InputRouter,
    polls: u64,
    pressed: BTreeSet<Control>,
    /// Physical host keys currently held in typing mode.
    typing_down: BTreeSet<Control>,
    /// Seat chosen for typing mode, or `None` for every running seat driven by
    /// host player 1 (ADR-0067 §8 B2).
    typing_seat: Option<SeatIndex>,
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
            typing_down: BTreeSet::new(),
            typing_seat: None,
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
            resync_typing: false,
            view: None,
            held: false,
        });
    }

    pub(super) fn set_suspended(&self, suspended: bool) {
        if let Some(host) = &self.host {
            host.set_suspended(suspended);
        }
    }

    pub(super) fn set_typing_seat(&mut self, seat: Option<SeatIndex>) {
        self.typing_seat = seat;
    }

    pub(super) const fn typing_seat(&self) -> Option<SeatIndex> {
        self.typing_seat
    }

    /// A held seat hears nothing. It learns the levels when it runs again.
    pub(super) fn set_held(&mut self, seat: usize, held: bool) {
        if let Some(seat) = self.seats.get_mut(seat) {
            if seat.held && !held {
                seat.resync_typing = true;
            }
            seat.held = held;
        }
    }

    /// Synchronise per-seat latch state after `Bench::route` released lost
    /// ports and console keys directly on the machines (ADR-0067 §8 B5).
    pub(super) fn route_changed(&mut self, before: &InputRouter, after: &InputRouter) {
        self.router = after.clone();
        for (seat_idx, seat) in self.seats.iter_mut().enumerate() {
            let Ok(seat_num) = u8::try_from(seat_idx) else {
                break;
            };
            let seat_id = SeatIndex(seat_num);
            let before_ports: Vec<u8> = before.sources(seat_id).map(|(_, port, _)| port).collect();
            let after_ports: Vec<u8> = after.sources(seat_id).map(|(_, port, _)| port).collect();
            let lost_first = before.sources(seat_id).any(|(player, ..)| player == 0)
                && !after.sources(seat_id).any(|(player, ..)| player == 0);
            let lost_all = !before_ports.is_empty() && after_ports.is_empty();

            for port in before_ports {
                if after_ports.contains(&port) {
                    continue;
                }
                seat.level.retain(
                    |control| !matches!(control, Control::Gamepad(slot, _) if *slot == port),
                );
                seat.feed.lock().changes.retain(
                    |change| !matches!(change.control, Control::Gamepad(slot, _) if slot == port),
                );
                if let Some(input) = &mut seat.input {
                    input.route_released_port(port);
                }
            }

            if lost_first || lost_all {
                seat.level.retain(|control| !control.is_key());
                seat.down.clear();
                seat.resync_typing = false;
                let mut feed = seat.feed.lock();
                feed.changes.retain(|change| !change.control.is_key());
                feed.keys.clear();
                feed.typing = None;
                drop(feed);
                if let Some(input) = &mut seat.input {
                    input.route_released_console();
                }
            }
        }
    }

    pub(super) fn profile(&self, seat: usize, port: u32) -> Option<crate::input::Profile> {
        let seat = self.seats.get(seat)?;
        let device = *seat
            .view
            .as_ref()?
            .devices
            .get(usize::try_from(port).ok()?)?;
        seat.input.as_ref()?.attached_profile(device)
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

    pub(super) fn played_after_start_key(&self, seat: usize) -> bool {
        self.seats
            .get(seat)
            .and_then(|seat| seat.input.as_ref())
            .is_some_and(Input::played_after_start_key)
    }

    /// Open in-play key pickers of `seat`, with each picker's player mapped to
    /// the host player routed to that seat port (ADR-0067 §8 B4). A held seat
    /// publishes none.
    pub(super) fn key_pickers(&self, seat: usize) -> KeyPickers {
        let index = u8::try_from(seat).map(SeatIndex);
        let input = self
            .seats
            .get(seat)
            .filter(|seat| !seat.held)
            .and_then(|seat| seat.input.as_ref());
        let (Ok(index), Some(input)) = (index, input) else {
            return KeyPickers::default();
        };
        let mut pickers = input.key_pickers();
        let routes: Vec<_> = self.router.sources(index).collect();
        for picker in pickers.0.iter_mut().flatten() {
            let host_player = if picker.path.port == DevicePath::CONSOLE.port {
                routes.iter().map(|&(player, ..)| player).min()
            } else {
                routes
                    .iter()
                    .find(|&&(_, port, _)| port == picker.player)
                    .map(|&(player, ..)| player)
            };
            if let Some(player) = host_player
                && let Ok(player) = u8::try_from(player)
            {
                picker.player = player;
            }
        }
        pickers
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
        let columns = bench_key_columns(&self.seats, &self.router);
        self.poll(&columns);
        let mut events = Vec::new();
        for &index in due {
            let seat_idx = usize::from(index.0);
            let has_first = self.router.sources(index).any(|(player, ..)| player == 0);
            let Some(SeatInput {
                input: Some(input),
                feed,
                view: Some(view),
                ..
            }) = self.seats.get_mut(seat_idx)
            else {
                continue;
            };
            input.set_keyboard_capacity(view.keys);
            input.set_keyboard_quick_only(!has_first);
            input.set_bench_key_columns(columns.get(seat_idx).cloned().unwrap_or_default());
            input.observe_console(view.console);
            input.observe_a2600_gun(view.a2600_gun);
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

    fn poll(&mut self, columns: &[BTreeMap<DevicePath, [bool; 2]>]) {
        let Some(host) = &mut self.host else {
            return;
        };
        self.polls += 1;
        let first: Vec<_> = (0..=u8::MAX)
            .map(SeatIndex)
            .take(self.seats.len())
            .map(|seat| self.router.sources(seat).any(|(player, ..)| player == 0))
            .collect();

        let host_typing = host.typing_target();
        let receives_typing = self.poll_typing(host_typing, &first);

        // B3 & B4: in play mode, host keyboard keys reach host player 1's seats
        // and any host player 2 seat with a quick-key column; in typing mode,
        // keyboard pad bindings and quick keys stay silent everywhere (H5).
        let allow_keyboard: Vec<bool> = first
            .iter()
            .zip(columns)
            .map(|(&is_first, seat_cols)| {
                host_typing.is_none()
                    && (is_first || seat_cols.values().any(|&cols| cols != [false, false]))
            })
            .collect();

        let Some(host) = &mut self.host else {
            return;
        };
        let mut changes = Vec::new();
        host.poll(self.polls, &mut |change| changes.push(change));
        for change in changes {
            apply_change(&mut self.pressed, change);
            follow(
                &mut self.seats,
                &self.router,
                &self.pressed,
                &allow_keyboard,
            );
        }
        // A route or typing-mode change may have happened without any control edge.
        follow(
            &mut self.seats,
            &self.router,
            &self.pressed,
            &allow_keyboard,
        );

        let (gun, mouse, trackball) = (host.gun(), host.mouse(), host.trackball());
        let (sticks, sensors) = (host.sticks(), host.gba_sensors());
        let triggers = host.triggers();
        for (((index, seat), &first), &receives) in (0..=u8::MAX)
            .map(SeatIndex)
            .zip(&self.seats)
            .zip(&first)
            .zip(&receives_typing)
        {
            if seat.held {
                continue;
            }
            let mut feed = seat.feed.lock();
            feed.typing = host_typing
                .filter(|_| receives)
                .map(|requested| resolve_typing_target(seat, requested));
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

    fn poll_typing(&mut self, host_typing: Option<DevicePath>, first: &[bool]) -> Vec<bool> {
        if host_typing.is_none() {
            self.typing_down.clear();
        }
        let typing_seat = self.typing_seat;
        let receives_typing: Vec<bool> = self
            .seats
            .iter()
            .enumerate()
            .map(|(idx, seat)| {
                first[idx]
                    && !seat.held
                    && typing_seat.is_none_or(|only| usize::from(only.0) == idx)
                    && seat_has_keyboard(seat)
            })
            .collect();

        let mut typing = Vec::new();
        for (seat, &receives) in self.seats.iter_mut().zip(&receives_typing) {
            if seat.held {
                continue;
            }
            if receives {
                if std::mem::take(&mut seat.resync_typing) {
                    let empty = BTreeSet::new();
                    let wanted = if host_typing.is_some() {
                        &self.typing_down
                    } else {
                        &empty
                    };
                    let mut feed = seat.feed.lock();
                    for &control in seat.down.difference(wanted) {
                        feed.keys.push_back(TypedKey {
                            control,
                            pressed: false,
                            character: None,
                        });
                    }
                    for &control in wanted.difference(&seat.down) {
                        feed.keys.push_back(TypedKey {
                            control,
                            pressed: true,
                            character: None,
                        });
                    }
                    seat.down.clone_from(wanted);
                }
                typing.push(seat);
            } else {
                seat.resync_typing = false;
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
        // B6: each seat has its own queue — use `.max()` so a full slow seat
        // never stalls a fast seat. When every typing seat is held, keep
        // draining into `typing_down` so it catches up on release (B5).
        let room = if !typing.is_empty() {
            typing
                .iter()
                .map(|seat| TYPED.saturating_sub(seat.feed.lock().keys.len()))
                .max()
                .unwrap_or(0)
        } else if host_typing.is_some() {
            TYPED
        } else {
            0
        };
        if let Some(host) = &mut self.host {
            host.keyboard_typed(room, &mut |change| {
                apply_change(&mut self.typing_down, change.edge());
                for seat in &mut typing {
                    let mut feed = seat.feed.lock();
                    if feed.keys.len() < MAX_TYPED {
                        apply_change(&mut seat.down, change.edge());
                        feed.keys.push_back(change);
                    } else if !change.pressed && seat.down.remove(&change.control) {
                        feed.keys.push_back(change);
                    }
                }
            });
        }
        receives_typing
    }
}

fn seat_has_keyboard(seat: &SeatInput) -> bool {
    let declared_kb = seat.view.as_ref().is_some_and(|view| {
        view.declared
            .iter()
            .any(|decl| decl.keys.is_some_and(has_non_quick_keys))
    });
    declared_kb
        || seat.view.as_ref().is_some_and(|view| view.keys != 0)
        || seat.input.as_ref().is_some_and(Input::reads_matrix)
}

fn resolve_typing_target(seat: &SeatInput, requested: DevicePath) -> DevicePath {
    if let Some(view) = &seat.view {
        let mut keyboards = view
            .declared
            .iter()
            .filter(|decl| decl.keys.is_some_and(has_non_quick_keys))
            .map(|decl| decl.path);
        if let Some(first_path) = keyboards.next() {
            return if first_path == requested || keyboards.any(|path| path == requested) {
                requested
            } else {
                first_path
            };
        }
    }
    if let Some(input) = &seat.input
        && let Some(path) = input.typing_path(requested)
    {
        return path;
    }
    requested
}

/// Compute §4.3 default host-key columns across the entire bench (ADR-0067 §8 B3).
///
/// Routed quick-key devices played by host player 1 (0) or host player 2 (1)
/// are ordered by `(host_player, seat, path)`. Seats mirrored for the same
/// player count as one device in the list.
fn bench_key_columns(
    seats: &[SeatInput],
    router: &InputRouter,
) -> Vec<BTreeMap<DevicePath, [bool; 2]>> {
    #[derive(Clone, Copy, Eq, PartialEq)]
    struct GroupKey {
        player: usize,
        console: bool,
        sockets: [u8; 3],
    }

    let mut items: Vec<(usize, SeatIndex, DevicePath, GroupKey)> = Vec::new();
    for (seat_idx, seat) in seats.iter().enumerate() {
        let Ok(seat_num) = u8::try_from(seat_idx) else {
            break;
        };
        let seat_id = SeatIndex(seat_num);
        let Some(view) = &seat.view else {
            continue;
        };
        let mut declared_paths: Vec<DevicePath> = view
            .declared
            .iter()
            .filter(|decl| {
                decl.keys
                    .is_some_and(|keys| keys.keys.iter().any(|key| key.quick))
            })
            .map(|decl| decl.path)
            .collect();
        declared_paths.sort();
        for path in declared_paths {
            let is_console = path.port == DevicePath::CONSOLE.port;
            let player = if is_console {
                router.sources(seat_id).map(|(player, ..)| player).min()
            } else {
                u8::try_from(path.port).ok().and_then(|port| {
                    router
                        .sources(seat_id)
                        .find(|&(_, target_port, _)| target_port == port)
                        .map(|(player, ..)| player)
                })
            };
            let Some(player) = player.filter(|&player| player <= 1) else {
                continue;
            };
            let group = GroupKey {
                player,
                console: is_console,
                sockets: path.sockets,
            };
            items.push((player, seat_id, path, group));
        }
    }
    items.sort_by_key(|&(player, seat, path, _)| (player, seat, path));

    let mut order: Vec<GroupKey> = Vec::new();
    for &(_, _, _, group) in &items {
        if !order.contains(&group) {
            order.push(group);
        }
    }

    let mut out = vec![BTreeMap::new(); seats.len()];
    for &(_, seat, path, group) in &items {
        let rank = order.iter().position(|g| *g == group).unwrap_or(usize::MAX);
        let cols = if order.len() == 1 {
            [true, true]
        } else {
            [rank == 0, rank == 1]
        };
        out[usize::from(seat.0)].insert(path, cols);
    }
    out
}

fn add_motion(sum: &mut TrackballInput, new: TrackballInput) {
    for (sum, delta) in sum.delta.iter_mut().zip(new.delta) {
        *sum = sum.saturating_add(delta);
    }
    sum.buttons |= new.buttons;
}

/// Queue for every running seat what its controls have become.
fn follow(
    seats: &mut [SeatInput],
    router: &InputRouter,
    pressed: &BTreeSet<Control>,
    allow_keyboard: &[bool],
) {
    for ((index, seat), &keyboard) in (0..=u8::MAX).map(SeatIndex).zip(seats).zip(allow_keyboard) {
        if seat.held {
            continue;
        }
        let wanted = translate(router, index, pressed, keyboard);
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
    allow_keyboard: bool,
) -> BTreeSet<Control> {
    let mut wanted = BTreeSet::new();
    if allow_keyboard {
        for &control in pressed {
            if control.is_key() {
                wanted.insert(control);
            }
        }
    }
    for (player, port, map) in router.sources(seat) {
        for &control in pressed {
            if let Control::Gamepad(slot, button) = control
                && usize::from(slot) == player
            {
                let targets = map.apply(1 << button as u8);
                let targets = HOST_BUTTONS
                    .into_iter()
                    .filter(|&target| targets >> target as u8 & 1 != 0);
                wanted.extend(targets.map(|target| Control::Gamepad(port, target)));
            }
        }
    }
    wanted
}

#[cfg(test)]
mod tests {
    use top_gfx::{LIGHT_SURFACE, Rect, Rotation, gun_aim};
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
            a2600_gun: None,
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
                travel: None,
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
            Some(gun_aim([40.5, 40.5], window, Rotation::R0, LIGHT_SURFACE))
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

    mod bench_keys_tests {
        use std::sync::{Arc, Mutex};

        use top_host_api::{
            DeviceKeys, KeySet,
            keys::{Cap, KeySize, KeySpec},
        };
        use top_session::{coleco::HAND_KEYS, intv::KEYS as INTV_KEYS};

        use super::*;

        static PAD_CONTROLS: DeviceControls = DeviceControls {
            key: "pad-ctrl",
            controls: &[FIRE],
            motors: &[],
        };

        const WIDE_A_CAPS: &[&[Cap]] = &[&[Cap::Key {
            mark: "A",
            code: 64,
            width: 4,
        }]];
        const WIDE_A_KEYS: &[KeySpec] = &[KeySpec {
            code: 64,
            key: "key-a",
            label: "A",
            usage: [0x04, 0],
            hint: Hint::None,
            quick: false,
            modifier: false,
        }];
        static WIDE_A: DeviceKeys = DeviceKeys {
            key: "wide-a",
            size: KeySize::Wide,
            rows: WIDE_A_CAPS,
            keys: WIDE_A_KEYS,
            characters: &[],
            serial: false,
            tap: 1,
        };

        const WIDE_B_CAPS: &[&[Cap]] = &[&[Cap::Key {
            mark: "A",
            code: 42,
            width: 4,
        }]];
        const WIDE_B_KEYS: &[KeySpec] = &[KeySpec {
            code: 42,
            key: "key-a",
            label: "A",
            usage: [0x04, 0],
            hint: Hint::None,
            quick: false,
            modifier: false,
        }];
        static WIDE_B: DeviceKeys = DeviceKeys {
            key: "wide-b",
            size: KeySize::Wide,
            rows: WIDE_B_CAPS,
            keys: WIDE_B_KEYS,
            characters: &[],
            serial: false,
            tap: 1,
        };

        const SERIAL_CAPS: &[&[Cap]] = &[&[
            Cap::Key {
                mark: "A",
                code: 1,
                width: 4,
            },
            Cap::Key {
                mark: "B",
                code: 2,
                width: 4,
            },
        ]];
        const SERIAL_KEYS: &[KeySpec] = &[
            KeySpec {
                code: 1,
                key: "key-a",
                label: "A",
                usage: [0x04, 0],
                hint: Hint::None,
                quick: false,
                modifier: false,
            },
            KeySpec {
                code: 2,
                key: "key-b",
                label: "B",
                usage: [0x05, 0],
                hint: Hint::None,
                quick: false,
                modifier: false,
            },
        ];
        static SERIAL_KB: DeviceKeys = DeviceKeys {
            key: "serial-kb",
            size: KeySize::Wide,
            rows: SERIAL_CAPS,
            keys: SERIAL_KEYS,
            characters: &[],
            serial: true,
            tap: 1,
        };

        /// Shared host provider whose poll/typing queues can be driven field by field.
        #[derive(Default)]
        struct LiveHostState {
            changes: VecDeque<ControlChange>,
            typed: VecDeque<TypedKey>,
            typing: Option<DevicePath>,
        }

        #[derive(Clone, Default)]
        struct LiveHost(Arc<Mutex<LiveHostState>>);

        impl LiveHost {
            fn push(&self, control: Control, pressed: bool) {
                self.0
                    .lock()
                    .unwrap()
                    .changes
                    .push_back(ControlChange { control, pressed });
            }

            fn push_typed(&self, usage: u16, pressed: bool) {
                self.0.lock().unwrap().typed.push_back(TypedKey {
                    control: Control::Key(usage),
                    pressed,
                    character: None,
                });
            }

            fn set_typing(&self, target: Option<DevicePath>) {
                self.0.lock().unwrap().typing = target;
            }
        }

        impl InputProvider for LiveHost {
            fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
                let drained: Vec<_> = self.0.lock().unwrap().changes.drain(..).collect();
                drained.into_iter().for_each(change);
            }

            fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
                self.keyboard_typed(capacity, &mut |key| change(key.edge()));
            }

            fn keyboard_typed(&mut self, capacity: usize, change: &mut dyn FnMut(TypedKey)) {
                let mut state = self.0.lock().unwrap();
                let count = state.typed.len().min(capacity);
                let drained: Vec<_> = state.typed.drain(..count).collect();
                drop(state);
                drained.into_iter().for_each(change);
            }

            fn typing_target(&self) -> Option<DevicePath> {
                self.0.lock().unwrap().typing
            }
        }

        fn declared_input() -> Input {
            Input::for_layout(
                SharedFeed::default(),
                Vec::new(),
                crate::input::Layout::Declared,
            )
        }

        fn declared(
            path: DevicePath,
            controls: Option<&'static DeviceControls>,
            keys: Option<&'static DeviceKeys>,
        ) -> Declared {
            Declared {
                path,
                controls,
                hints: None,
                keys,
                state: controls.map(|_| DeviceInput::default()),
            }
        }

        fn keys_of(events: &[(SeatIndex, HostEvent)], seat: u8) -> Vec<(DevicePath, KeySet)> {
            events
                .iter()
                .filter_map(|(s, ev)| match ev.kind {
                    HostEventKind::Keys { path, down } if s.0 == seat => Some((path, down)),
                    _ => None,
                })
                .collect()
        }

        fn actions_of(events: &[(SeatIndex, HostEvent)], seat: u8) -> Vec<u32> {
            events
                .iter()
                .filter_map(|(s, ev)| match ev.kind {
                    HostEventKind::Device { input, .. } if s.0 == seat => Some(input.actions),
                    _ => None,
                })
                .collect()
        }

        /// ADR-0067 §8 B3: two different keypad machines, two host players, one
        /// host keyboard — number row plays player 1's Coleco keypad, numeric
        /// keypad plays player 2's Intellivision, and keyboard pad controls
        /// stay on player 1 only.
        #[test]
        fn two_keypad_machines_two_players_one_keyboard() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = InputRouter::new(vec![to(0, 0), to(1, 0)]);
            for _ in 0..2 {
                controls.add(Some(Input::new(SharedFeed::default(), default_bindings())));
            }
            let coleco = vec![
                declared(DevicePath::port(0), Some(&PAD_CONTROLS), Some(&HAND_KEYS)),
                declared(DevicePath::port(1), Some(&PAD_CONTROLS), Some(&HAND_KEYS)),
            ];
            let intv = vec![
                declared(DevicePath::port(0), Some(&PAD_CONTROLS), Some(&INTV_KEYS)),
                declared(DevicePath::port(1), Some(&PAD_CONTROLS), Some(&INTV_KEYS)),
            ];

            // Press number-row 1 (0x1e), numeric keypad 1 (0x59), and S (0x16,
            // default keyboard binding for Button::B / Hint::Pad(0) / FIRE).
            host.push(Control::Key(0x1e), true);
            host.push(Control::Key(0x59), true);
            host.push(Control::Key(0x16), true);
            controls.observe(0, view(1, coleco.clone()));
            controls.observe(1, view(1, intv.clone()));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1)]);

            // Seat 0 (ColecoVision, player 1): digit-1 (code 1) on port 0,
            // port 1 empty, FIRE action pressed by keyboard Z.
            assert_eq!(
                keys_of(&events, 0),
                [
                    (DevicePath::port(0), KeySet::EMPTY.with(1)),
                    (DevicePath::port(1), KeySet::EMPTY),
                ]
            );
            assert_eq!(actions_of(&events, 0), [1 << 3, 0]);

            // Seat 1 (Intellivision, player 2): Key::One (code 0) from numeric
            // keypad on port 0, port 1 empty, and NO keyboard FIRE action!
            assert_eq!(
                keys_of(&events, 1),
                [
                    (DevicePath::port(0), KeySet::EMPTY.with(0)),
                    (DevicePath::port(1), KeySet::EMPTY),
                ]
            );
            assert_eq!(actions_of(&events, 1), [0, 0]);
        }

        /// ADR-0067 §8 B3: seats that mirror each other for one player count as
        /// one device in the §4.3 list.
        #[test]
        fn mirrored_seats_for_one_player_count_as_one_keypad_device() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = mirrored();
            for _ in 0..2 {
                controls.add(Some(declared_input()));
            }
            let coleco = vec![declared(DevicePath::port(0), None, Some(&HAND_KEYS))];

            // Alone as one mirrored device: numeric keypad (col 1) also plays both.
            host.push(Control::Key(0x59), true);
            controls.observe(0, view(1, coleco.clone()));
            controls.observe(1, view(1, coleco.clone()));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1)]);
            assert_eq!(
                keys_of(&events, 0),
                [(DevicePath::port(0), KeySet::EMPTY.with(1))]
            );
            assert_eq!(
                keys_of(&events, 1),
                [(DevicePath::port(0), KeySet::EMPTY.with(1))]
            );

            // Add player 2 on seat 2 (Intellivision): mirrored seats 0 & 1 share
            // column 0 (number row) while seat 2 takes column 1 (numeric keypad).
            let intv = vec![declared(DevicePath::port(0), None, Some(&INTV_KEYS))];
            controls.add(Some(declared_input()));
            controls.router = InputRouter::new(vec![
                Route::Mirror {
                    seats: vec![(SeatIndex(0), 0), (SeatIndex(1), 0)],
                },
                to(2, 0),
            ]);
            host.push(Control::Key(0x1e), true);
            controls.observe(0, view(2, coleco.clone()));
            controls.observe(1, view(2, coleco));
            controls.observe(2, view(2, intv));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1), SeatIndex(2)]);
            // Seat 2 takes numeric keypad 1 (code 0); mirrored seats keep digit 1
            // via number row 0x1e (tap hold ended or still held via 0x1e).
            assert_eq!(
                keys_of(&events, 2),
                [(DevicePath::port(0), KeySet::EMPTY.with(0))]
            );
            // Release 0x1e while keeping 0x59 held: mirrored seats release to empty
            // because col 1 now belongs to seat 2!
            host.push(Control::Key(0x1e), false);
            let mut last_zero = None;
            let mut last_one = None;
            for field in 3..=5 {
                controls.observe(
                    0,
                    view(
                        field,
                        vec![declared(DevicePath::port(0), None, Some(&HAND_KEYS))],
                    ),
                );
                controls.observe(
                    1,
                    view(
                        field,
                        vec![declared(DevicePath::port(0), None, Some(&HAND_KEYS))],
                    ),
                );
                controls.observe(
                    2,
                    view(
                        field,
                        vec![declared(DevicePath::port(0), None, Some(&INTV_KEYS))],
                    ),
                );
                let ev = controls.sample(&[SeatIndex(0), SeatIndex(1), SeatIndex(2)]);
                for (_, down) in keys_of(&ev, 0) {
                    last_zero = Some(down);
                }
                for (_, down) in keys_of(&ev, 1) {
                    last_one = Some(down);
                }
                assert!(keys_of(&ev, 2).is_empty(), "seat 2 still holds code 0");
            }
            assert_eq!(last_zero, Some(KeySet::EMPTY));
            assert_eq!(last_one, Some(KeySet::EMPTY));
        }

        /// ADR-0067 §8 B1, B2, B4: typing mode goes to every running keyboard
        /// seat driven by player 1 (each through its own declaration) or only
        /// the chosen seat, while player 2's quick keys stay silent.
        #[test]
        fn typing_mode_routes_to_all_or_chosen_seat_and_silences_player_two() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = InputRouter::new(vec![
                Route::Mirror {
                    seats: vec![(SeatIndex(0), 0), (SeatIndex(1), 0)],
                },
                to(2, 0),
            ]);
            for _ in 0..3 {
                controls.add(Some(declared_input()));
            }
            let kb0 = vec![declared(DevicePath::CONSOLE, None, Some(&WIDE_A))];
            let kb1 = vec![declared(DevicePath::port(0), None, Some(&WIDE_B))];
            let p2 = vec![declared(DevicePath::port(0), None, Some(&INTV_KEYS))];

            host.set_typing(Some(DevicePath::CONSOLE));
            host.push_typed(0x04, true);
            host.push(Control::Key(0x59), true);
            controls.observe(0, view(1, kb0.clone()));
            controls.observe(1, view(1, kb1.clone()));
            controls.observe(2, view(1, p2.clone()));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1), SeatIndex(2)]);
            // Both keyboard seats get A through their own declarations (64 vs 42).
            assert_eq!(
                keys_of(&events, 0),
                [(DevicePath::CONSOLE, KeySet::EMPTY.with(64))]
            );
            assert_eq!(
                keys_of(&events, 1),
                [(DevicePath::port(0), KeySet::EMPTY.with(42))]
            );
            // Player 2's quick key on the host keyboard is silent during typing (B4).
            assert_eq!(keys_of(&events, 2), [(DevicePath::port(0), KeySet::EMPTY)]);

            // Choose seat 1 only (B2): seat 0 releases A, seat 1 keeps it.
            // Meanwhile player 2 opens their key picker on their own controller
            // while their keyboard quick keys remain silent (B4).
            controls.set_typing_seat(Some(SeatIndex(1)));
            host.push(Control::Gamepad(1, Button::R3), true);
            host.push(Control::Gamepad(1, Button::B), true);
            controls.observe(0, view(2, kb0.clone()));
            controls.observe(1, view(2, kb1.clone()));
            controls.observe(2, view(2, p2.clone()));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1), SeatIndex(2)]);
            assert_eq!(keys_of(&events, 0), [(DevicePath::CONSOLE, KeySet::EMPTY)]);
            assert!(keys_of(&events, 1).is_empty(), "seat 1 still holds code 42");
            assert_eq!(
                keys_of(&events, 2),
                [(DevicePath::port(0), KeySet::EMPTY.with(0))],
                "player 2's controller picker still works while typing mode is active"
            );
            let p2_pickers: Vec<_> = controls.key_pickers(2).iter().copied().collect();
            assert_eq!(p2_pickers.len(), 1);
            assert_eq!(p2_pickers[0].player, 1);

            // Close player 2's picker and leave typing mode: held numpad 1 acts again.
            host.push(Control::Gamepad(1, Button::B), false);
            host.push(Control::Gamepad(1, Button::R3), false);
            host.set_typing(None);
            controls.observe(0, view(3, kb0));
            controls.observe(1, view(3, kb1));
            controls.observe(2, view(3, p2));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1), SeatIndex(2)]);
            assert!(
                keys_of(&events, 2).is_empty()
                    || keys_of(&events, 2) == [(DevicePath::port(0), KeySet::EMPTY.with(0))],
                "numpad 1 keeps code 0 active after picker closes"
            );
            assert!(controls.key_pickers(2).is_empty());
        }

        /// ADR-0067 §8 B4: player 2 opens the key picker on their own controller,
        /// stays neutral for their guest controls, and publishes under host
        /// player 2 while player 1 keeps playing.
        #[test]
        fn player_two_opens_key_picker_on_own_controller() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = InputRouter::new(vec![to(0, 0), to(1, 0)]);
            for _ in 0..2 {
                controls.add(Some(Input::new(SharedFeed::default(), Vec::new())));
            }
            let coleco = vec![declared(
                DevicePath::port(0),
                Some(&PAD_CONTROLS),
                Some(&HAND_KEYS),
            )];
            let intv = vec![declared(
                DevicePath::port(0),
                Some(&PAD_CONTROLS),
                Some(&INTV_KEYS),
            )];

            // Player 2 holds R3 (opens picker) and presses B (South confirms
            // cap 0 = Key::One = code 0); Player 1 presses B (fires FIRE).
            host.push(Control::Gamepad(1, Button::R3), true);
            host.push(Control::Gamepad(1, Button::B), true);
            host.push(Control::Gamepad(0, Button::B), true);
            controls.observe(0, view(1, coleco));
            controls.observe(1, view(1, intv));
            let events = controls.sample(&[SeatIndex(0), SeatIndex(1)]);

            assert_eq!(actions_of(&events, 0), [1 << 3]);
            assert_eq!(actions_of(&events, 1), [0]);
            assert_eq!(
                keys_of(&events, 1),
                [(DevicePath::port(0), KeySet::EMPTY.with(0))]
            );
            let pickers: Vec<_> = controls.key_pickers(1).iter().copied().collect();
            assert_eq!(pickers.len(), 1);
            assert_eq!(pickers[0].player, 1);
            assert_eq!(pickers[0].path, DevicePath::port(0));
            assert_eq!(pickers[0].held, Some(0));
            assert!(controls.key_pickers(0).is_empty());

            // Held seat publishes no pickers.
            controls.set_held(1, true);
            assert!(controls.key_pickers(1).is_empty());

            // Console-path quick-key device on a player-2-only seat also maps
            // its picker to host player 1 (not 0).
            let host2 = LiveHost::default();
            let mut console_controls = Controls::new(Some(Box::new(host2.clone())));
            console_controls.router = InputRouter::new(vec![to(0, 0), to(1, 0)]);
            for _ in 0..2 {
                console_controls.add(Some(declared_input()));
            }
            host2.push(Control::Gamepad(1, Button::R3), true);
            console_controls.observe(0, view(1, Vec::new()));
            console_controls.observe(
                1,
                view(
                    1,
                    vec![declared(DevicePath::CONSOLE, None, Some(&INTV_KEYS))],
                ),
            );
            let _ = console_controls.sample(&[SeatIndex(0), SeatIndex(1)]);
            let console_pickers: Vec<_> = console_controls.key_pickers(1).iter().copied().collect();
            assert_eq!(console_pickers.len(), 1);
            assert_eq!(console_pickers[0].player, 1);
            assert_eq!(console_pickers[0].path, DevicePath::CONSOLE);
        }

        /// ADR-0067 §8 B5: a held seat accepts nothing, keeps its held key set,
        /// and gets the present set when it runs again.
        #[test]
        fn held_seat_keeps_keys_and_catches_up_on_release() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = mirrored();
            for _ in 0..2 {
                controls.add(Some(declared_input()));
            }
            let coleco = || vec![declared(DevicePath::port(0), None, Some(&HAND_KEYS))];

            host.push(Control::Key(0x1e), true); // digit 1
            controls.observe(0, view(1, coleco()));
            controls.observe(1, view(1, coleco()));
            let ev = controls.sample(&[SeatIndex(0), SeatIndex(1)]);
            assert_eq!(
                keys_of(&ev, 0),
                [(DevicePath::port(0), KeySet::EMPTY.with(1))]
            );
            assert_eq!(
                keys_of(&ev, 1),
                [(DevicePath::port(0), KeySet::EMPTY.with(1))]
            );

            // Hold seat 0 while host switches from digit 1 to digit 2 (0x1f).
            controls.set_held(0, true);
            host.push(Control::Key(0x1e), false);
            host.push(Control::Key(0x1f), true);
            let mut last_one = None;
            for field in 2..=4 {
                controls.observe(1, view(field, coleco()));
                let ev = controls.sample(&[SeatIndex(1)]);
                assert!(keys_of(&ev, 0).is_empty());
                for (_, down) in keys_of(&ev, 1) {
                    last_one = Some(down);
                }
            }
            assert_eq!(last_one, Some(KeySet::EMPTY.with(2)));

            // Release seat 0: it catches up to digit 2 (after tap hold of digit 1
            // expires, both seats hold only digit 2).
            controls.set_held(0, false);
            let mut last_zero = KeySet::EMPTY;
            for field in 2..=5 {
                controls.observe(0, view(field, coleco()));
                for (_, down) in keys_of(&controls.sample(&[SeatIndex(0)]), 0) {
                    last_zero = down;
                }
            }
            assert_eq!(last_zero, KeySet::EMPTY.with(2));
        }

        /// ADR-0067 §8 B6: each serial seat has its own queue; a slow seat whose
        /// feed backs up past `TYPED` does not delay a fast seat.
        #[test]
        fn slow_serial_seat_does_not_delay_fast_serial_seat() {
            let host = LiveHost::default();
            let mut controls = Controls::new(Some(Box::new(host.clone())));
            controls.router = mirrored();
            for _ in 0..2 {
                controls.add(Some(declared_input()));
            }
            let kb = || vec![declared(DevicePath::CONSOLE, None, Some(&SERIAL_KB))];
            controls.observe(0, view(1, kb()));
            controls.observe(1, view(1, kb()));
            host.set_typing(Some(DevicePath::CONSOLE));

            // Run seat 1 for 20 fields without sampling seat 0 (exceeds TYPED = 16).
            let mut fast_presses = 0;
            for step in 1..=20 {
                let usage = if step % 2 == 1 { 0x04 } else { 0x05 };
                host.push_typed(usage, true);
                host.push_typed(usage, false);
                controls.observe(1, view(step * 2 - 1, kb()));
                let ev1 = controls.sample(&[SeatIndex(1)]);
                controls.observe(1, view(step * 2, kb()));
                let ev2 = controls.sample(&[SeatIndex(1)]);
                let saw_press = keys_of(&ev1, 1)
                    .into_iter()
                    .chain(keys_of(&ev2, 1))
                    .any(|(_, down)| down != KeySet::EMPTY);
                if saw_press {
                    fast_presses += 1;
                }
            }
            assert_eq!(fast_presses, 20, "fast serial seat must never stall");
            assert!(
                controls.seats[0].feed.lock().keys.len() > TYPED,
                "slow seat kept its own independent queue"
            );
        }
    }
}
