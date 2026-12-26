// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use top_runtime::{
    Clock, MonotonicClock,
    gba_sensors::{GbaSensorSample, HostMotion},
    input::{
        Button, Control, ControlChange, DevicePath, InputChange, InputProvider, InputStamp, Sticks,
        TrackballInput, Triggers, TypedKey, TypingTarget,
    },
};

use sdl3::{
    GamepadSubsystem,
    gamepad::{Axis, Button as SdlButton, Gamepad},
    joystick::JoystickId,
    keyboard::{Mod, Scancode},
    sensor::SensorType,
};

mod gun;
use gun::GunState;

#[derive(Default)]
struct TrackballState {
    input: TrackballInput,
    pending_press: u8,
}

/// A trigger is a button from half its travel, and stays one until it is
/// below 40 percent.
const TRIGGER_PRESS: i16 = i16::MAX / 2 + 1;
const TRIGGER_RELEASE: i16 = 13_107;

type Trackball = Arc<Mutex<TrackballState>>;

#[derive(Clone, Default)]
struct Levels {
    held: BTreeSet<Control>,
    pad_presses: BTreeSet<Control>,
    typing: Option<DevicePath>,
    keyboard: Vec<TypedKey>,
    keyboard_held: BTreeSet<Control>,
    keyboard_sent: BTreeSet<Control>,
    suspended: bool,
    sticks: Sticks,
    /// The sticks even while the UI has the pads, for calibration.
    raw_sticks: Sticks,
    triggers: Triggers,
    /// The same for the triggers, for a mapping row that waits.
    raw_triggers: Triggers,
    /// Numbers this publication, for latency measurement only.
    stamp: InputStamp,
    clock: Option<MonotonicClock>,
    /// A tap's press can survive its release until the next sample.
    pending_press: Option<InputChange>,
}

impl Levels {
    fn sync_keyboard(&mut self) {
        let releases = self
            .keyboard_sent
            .difference(&self.keyboard_held)
            .map(|&control| TypedKey {
                control,
                pressed: false,
                character: None,
            });
        let makes = self
            .keyboard_held
            .difference(&self.keyboard_sent)
            .map(|&control| TypedKey {
                control,
                pressed: true,
                character: None,
            });
        let sync: Vec<_> = releases.chain(makes).collect();
        self.keyboard = sync;
    }
}

type Shared = Arc<Mutex<Levels>>;

/// Each field samples the last complete SDL pump. Pad presses since the last
/// sample are held for at least one field. Storage is bounded by the number
/// of controls. The default provider starts with every control released.
#[derive(Clone, Default)]
pub struct SdlInput {
    shared: Shared,
    previous: BTreeSet<Control>,
    /// The publication behind `previous`.
    sampled: Option<InputStamp>,
    gun: Arc<Mutex<GunState>>,
    trackball: Trackball,
    mouse: Trackball,
    gba_sensors: GbaSensors,
}

type GbaSensors = Arc<Mutex<Option<GbaSensorSample>>>;

impl SdlInput {
    /// Read one held control from the last completed event pump (play mode
    /// and controllers).
    #[must_use]
    pub fn is_pressed(&self, control: Control) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held
            .contains(&control)
    }

    /// Read one held physical key from the typing-mode buffer.
    #[must_use]
    pub fn is_typing_pressed(&self, control: Control) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_held
            .contains(&control)
    }

    fn sample_controls(&mut self, change: &mut dyn FnMut(ControlChange)) {
        let next = {
            let mut levels = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let sampled = levels.clock.as_ref().map(Clock::now);
            let mut next = levels.held.clone();
            next.append(&mut levels.pad_presses);
            let mut stamp = InputStamp {
                sampled,
                ..levels.stamp
            };
            // A buffered tap exposes its press now and its release on the
            // next poll. The timing follows the same two samples.
            let press = levels.pending_press.take();
            if sampled.is_some() && self.previous == next {
                // A re-press before the first release poll may leave the
                // sampled level unchanged. Do not invent a fresh edge.
                if stamp.change != self.sampled.and_then(|last| last.change) {
                    stamp.change = None;
                }
            } else if press.is_some() && next != levels.held {
                stamp.change = press;
            }
            self.sampled = sampled.map(|_| stamp);
            next
        };
        for (changes, pressed) in [
            (self.previous.difference(&next), false),
            (next.difference(&self.previous), true),
        ] {
            for &control in changes {
                change(ControlChange { control, pressed });
            }
        }
        self.previous = next;
    }
}

impl InputProvider for SdlInput {
    fn stamp(&self) -> Option<InputStamp> {
        self.sampled
    }
    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
        self.keyboard_typed(capacity, &mut |edge| change(edge.edge()));
    }
    fn keyboard_typed(&mut self, capacity: usize, change: &mut dyn FnMut(TypedKey)) {
        let keys: Vec<_> = {
            let mut levels = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // RunField samples held keys while normal playback is paused.
            if levels.suspended && capacity != 0 {
                levels.sync_keyboard();
            }
            let count = levels.keyboard.len().min(capacity);
            let keys: Vec<_> = levels.keyboard.drain(..count).collect();
            for key in &keys {
                if key.pressed {
                    levels.keyboard_sent.insert(key.control);
                } else {
                    levels.keyboard_sent.remove(&key.control);
                }
            }
            keys
        };
        for key in keys {
            change(key);
        }
    }
    fn set_suspended(&self, suspended: bool) {
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        levels.suspended = suspended;
        levels.pending_press = None;
        levels.stamp.change = None;
        levels.keyboard.clear();
        levels.pad_presses.clear();
        if !suspended {
            levels.sync_keyboard();
        }
        drop(levels);
        self.clear_gun_pulses();
    }
    fn mouse(&mut self) -> TrackballInput {
        let mut state = self
            .mouse
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        TrackballInput {
            delta: std::mem::take(&mut state.input.delta),
            buttons: state.input.buttons | std::mem::take(&mut state.pending_press),
        }
    }
    fn set_mouse(&self, input: Option<TrackballInput>) {
        let mut state = self
            .mouse
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(input) = input {
            for (value, delta) in state.input.delta.iter_mut().zip(input.delta) {
                *value = value.saturating_add(delta);
            }
            state.pending_press |= input.buttons & !state.input.buttons;
            state.input.buttons = input.buttons;
        } else {
            *state = TrackballState::default();
        }
    }

    fn sticks(&mut self) -> Sticks {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sticks
    }

    fn triggers(&mut self) -> Triggers {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .triggers
    }

    fn raw_sticks(&mut self) -> Sticks {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .raw_sticks
    }

    fn raw_triggers(&mut self) -> Triggers {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .raw_triggers
    }

    fn gun(&mut self) -> Option<top_runtime::input::GunInput> {
        self.gun
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sample()
    }
    fn gba_sensors(&mut self) -> Option<GbaSensorSample> {
        *self
            .gba_sensors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn set_gba_sensors(&self, sample: Option<GbaSensorSample>) {
        *self
            .gba_sensors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sample;
    }
    fn set_gun(&self, input: Option<top_runtime::input::GunInput>) {
        self.gun
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .publish(input);
    }
    fn set_contact_pointer(&self, contact: bool) {
        self.gun
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_contact(contact);
    }
    fn trackball(&mut self) -> TrackballInput {
        let mut state = self
            .trackball
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        TrackballInput {
            delta: std::mem::take(&mut state.input.delta),
            buttons: state.input.buttons | std::mem::take(&mut state.pending_press),
        }
    }
    fn set_trackball(&self, input: Option<TrackballInput>) {
        let mut state = self
            .trackball
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(input) = input {
            for (value, delta) in state.input.delta.iter_mut().zip(input.delta) {
                *value = value.saturating_add(delta);
            }
            state.pending_press |= input.buttons & !state.input.buttons;
            state.input.buttons = input.buttons;
        } else {
            *state = TrackballState::default();
        }
    }
    fn clear_gun_pulses(&self) {
        for state in [&self.trackball, &self.mouse] {
            let mut state = state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.input.delta = [0; 2];
            state.pending_press = 0;
        }
        self.gun
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear_pulses();
    }
    fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
        self.sample_controls(change);
    }

    fn typing_target(&self) -> Option<DevicePath> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .typing
    }

    fn release_typing(&self) {
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if levels.typing.take().is_some() {
            for control in std::mem::take(&mut levels.keyboard_held) {
                levels.keyboard.push(TypedKey {
                    control,
                    pressed: false,
                    character: None,
                });
            }
            levels.held.retain(|control| !control.is_key());
            levels.pad_presses.retain(|control| !control.is_key());
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureKey {
    Host,
    Guest,
    Exit,
}

#[derive(Default)]
pub(crate) struct Controls {
    slots: Vec<Option<(JoystickId, Gamepad)>>,
    held: BTreeSet<Control>,
    pad_presses: BTreeSet<Control>,
    typing: Option<TypingTarget>,
    keyboard_held: BTreeSet<Control>,
    ui_captures_keyboard: bool,
    shared: Shared,
    gun: Arc<Mutex<GunState>>,
    trackball: Trackball,
    mouse: Trackball,
    /// The sticks as the controllers report them, and whether the UI has them.
    sticks: Sticks,
    triggers: Triggers,
    /// The triggers past their press point, whether or not a game sees them.
    triggers_down: BTreeSet<Control>,
    sticks_blocked: bool,
    gba_sensors: GbaSensors,
    /// The runtime's host clock. Without one, changes are not numbered.
    clock: Option<MonotonicClock>,
    /// Chord resolution may deliver a press from before tracing began.
    trace_started: Option<Duration>,
    /// The number of changes read so far, and when the newest one was.
    changes: u64,
    pub(crate) dequeued: Option<Duration>,
    unpublished: Option<Duration>,
    press: Option<(u64, Duration)>,
}

impl Controls {
    pub fn provider(&self) -> SdlInput {
        SdlInput {
            shared: self.shared.clone(),
            previous: BTreeSet::new(),
            sampled: None,
            gun: self.gun.clone(),
            trackball: self.trackball.clone(),
            mouse: self.mouse.clone(),
            gba_sensors: self.gba_sensors.clone(),
        }
    }

    pub fn set_clock(&mut self, clock: Option<MonotonicClock>) {
        if self.clock.is_some() != clock.is_some() {
            self.trace_started = clock.as_ref().map(Clock::now);
            self.clock = clock;
            self.unpublished = None;
            self.press = None;
            let mut levels = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            levels.clock.clone_from(&self.clock);
            levels.stamp.change = None;
            levels.stamp.published = None;
            levels.pending_press = None;
        }
    }

    /// The timestamp applies only to transitions routed from this SDL event.
    pub fn begin_event(&mut self) {
        self.dequeued = self.clock.as_ref().map(Clock::now);
    }

    pub const fn end_event(&mut self) {
        self.dequeued = None;
    }

    fn changed(&mut self, pressed: bool, dequeued: Option<Duration>) {
        if let Some(dequeued) = dequeued
            && self.trace_started.is_some_and(|start| dequeued >= start)
        {
            self.changes = self.changes.wrapping_add(1);
            self.unpublished = Some(dequeued);
            if pressed {
                self.press = Some((self.changes, dequeued));
            }
        }
    }

    pub fn publish(&mut self) {
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        levels.held.clone_from(&self.held);
        (levels.sticks, levels.triggers) = if self.sticks_blocked {
            (Sticks::default(), Triggers::default())
        } else {
            (self.sticks, self.triggers)
        };
        levels.raw_sticks = self.sticks;
        levels.raw_triggers = self.triggers;
        levels.typing = self
            .typing_active()
            .then_some(self.typing)
            .flatten()
            .map(|t| t.path);
        if levels.suspended {
            self.pad_presses.clear();
        } else {
            levels.pad_presses.append(&mut self.pad_presses);
        }
        levels.stamp.publication = levels.stamp.publication.wrapping_add(1);
        levels.stamp.published = self.clock.as_ref().map(Clock::now);
        if let Some(published) = levels.stamp.published {
            let change = |sequence, dequeued| InputChange {
                sequence,
                dequeued,
                published,
            };
            if let Some(dequeued) = self.unpublished.take() {
                levels.stamp.change = Some(change(self.changes, dequeued));
            }
            if let Some((sequence, dequeued)) = self.press.take() {
                levels.pending_press = Some(change(sequence, dequeued));
            }
        }
    }

    pub const fn typing_active(&self) -> bool {
        self.typing.is_some() && !self.ui_captures_keyboard
    }

    pub fn set_typing(&mut self, target: Option<TypingTarget>) {
        if self.typing != target {
            if let (Some(prev), Some(next)) = (self.typing, target)
                && prev.path != next.path
            {
                self.drop_unconsumed_keys();
            } else {
                self.release_keys();
            }
            self.typing = target;
        }
    }

    pub fn focus_lost(&mut self) -> bool {
        let active = self.typing.is_some();
        self.set_typing(None);
        self.release_keys();
        active
    }

    pub fn set_ui_captures_keyboard(&mut self, captures: bool) {
        if captures && !self.ui_captures_keyboard {
            self.release_keys();
        }
        self.ui_captures_keyboard = captures;
    }

    /// One host-keyboard rule for every guest keyboard (ADR-0067 §4.2, H6–H8).
    #[cfg(test)]
    pub fn capture_key(
        &mut self,
        scan: Scancode,
        modifiers: Mod,
        pressed: bool,
        repeat: bool,
    ) -> CaptureKey {
        self.capture_key_char(scan, modifiers, pressed, repeat, None)
    }

    /// One host-keyboard rule for every guest keyboard, carrying the printable
    /// host character on press for layout by character (ADR-0067 §4.2, §4.4).
    pub fn capture_key_char(
        &mut self,
        scan: Scancode,
        modifiers: Mod,
        pressed: bool,
        repeat: bool,
        character: Option<char>,
    ) -> CaptureKey {
        if self.ui_captures_keyboard {
            return CaptureKey::Host;
        }
        let Some(target) = self.typing else {
            return CaptureKey::Host;
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let usage = scan as u16;
        let ctrl = modifiers.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let alt = modifiers.intersects(Mod::LALTMOD | Mod::RALTMOD);
        let gui = modifiers.intersects(Mod::LGUIMOD | Mod::RGUIMOD);

        if target.keys.exits(usage, ctrl, alt, gui) {
            if pressed && !repeat {
                self.set_typing(None);
                return CaptureKey::Exit;
            }
            if pressed {
                return CaptureKey::Exit;
            }
        }
        let control = Control::Key(usage);
        if !pressed {
            // Always release a key that was previously pressed into the guest,
            // even if a modifier changed before release. A release for a key
            // not held by the guest belongs to the host (e.g. a hotkey held
            // before typing mode started).
            if self.keyboard_held.remove(&control) {
                self.queue_key(TypedKey {
                    control,
                    pressed: false,
                    character: None,
                });
                return CaptureKey::Guest;
            }
            return CaptureKey::Host;
        }
        if !target.takes(usage, ctrl, alt, gui, character) {
            return CaptureKey::Host;
        }
        if !repeat && self.keyboard_held.insert(control) {
            self.queue_key(TypedKey {
                control,
                pressed: true,
                character,
            });
        }
        CaptureKey::Guest
    }

    pub fn held(&self, control: Control) -> bool {
        self.held.contains(&control)
    }

    pub fn set(&mut self, control: Control, pressed: bool) {
        self.set_at(control, pressed, self.dequeued);
    }

    fn set_at(&mut self, control: Control, pressed: bool, dequeued: Option<Duration>) {
        if pressed {
            if self.held.insert(control) {
                self.pad_presses.insert(control);
                self.changed(pressed, dequeued);
            }
        } else if self.held.remove(&control) {
            self.changed(pressed, dequeued);
        }
    }

    fn release_controls(&mut self, keep: impl Fn(&Control) -> bool) {
        let pending_local = self.pad_presses.len();
        self.held.retain(&keep);
        self.pad_presses.retain(&keep);
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pending = levels.pad_presses.len();
        levels.pad_presses.retain(keep);
        if levels.pad_presses.len() != pending {
            levels.pending_press = None;
            levels.stamp.change = None;
        }
        if self.pad_presses.len() != pending_local {
            self.press = None;
            self.unpublished = None;
        }
    }

    fn queue_key(&self, change: TypedKey) {
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if change.pressed {
            levels.keyboard_held.insert(change.control);
        } else {
            levels.keyboard_held.remove(&change.control);
        }
        if levels.suspended {
            return;
        }
        levels.keyboard.push(change);
        if levels.keyboard.len() > 256 {
            // Only discard an entire, not-yet-consumed tap. Never lose a release
            // for a make the guest may already have received.
            if let Some((make, release)) =
                levels.keyboard.iter().enumerate().find_map(|(i, event)| {
                    if !event.pressed {
                        return None;
                    }
                    levels.keyboard[i + 1..]
                        .iter()
                        .position(|next| next.control == event.control && !next.pressed)
                        .map(|j| (i, i + 1 + j))
                })
            {
                levels.keyboard.remove(release);
                levels.keyboard.remove(make);
            }
        }
    }

    pub fn release_keys(&mut self) {
        for control in std::mem::take(&mut self.keyboard_held) {
            self.queue_key(TypedKey {
                control,
                pressed: false,
                character: None,
            });
        }
        self.release_controls(|control| !control.is_key());
    }

    fn drop_unconsumed_keys(&mut self) {
        self.keyboard_held.clear();
        let mut levels = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        levels.keyboard_held.clear();
        if !levels.suspended {
            levels.sync_keyboard();
        }
        drop(levels);
        self.release_controls(|control| !control.is_key());
    }

    pub fn add_pad(
        &mut self,
        id: JoystickId,
        gamepads: &GamepadSubsystem,
    ) -> Result<(), sdl3::Error> {
        if self.slot(id).is_some() {
            return Ok(());
        }
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((id, gamepads.open(id)?));
        } else if u8::try_from(self.slots.len()).is_ok() {
            self.slots.push(Some((id, gamepads.open(id)?)));
        }
        Ok(())
    }

    fn slot(&self, id: JoystickId) -> Option<u8> {
        let slot = self
            .slots
            .iter()
            .position(|pad| pad.as_ref().is_some_and(|(key, _)| *key == id))?;
        u8::try_from(slot).ok()
    }

    /// Record one stick axis or trigger of an open pad. Only the first four
    /// controller numbers have analog values a game can use; the triggers of
    /// the others are still buttons.
    pub fn pad_axis(&mut self, id: JoystickId, axis: Axis, value: i16) {
        let index = match axis {
            Axis::LeftX => 0,
            Axis::LeftY => 1,
            Axis::RightX => 2,
            Axis::RightY => 3,
            Axis::TriggerLeft | Axis::TriggerRight => {
                if let Some(slot) = self.slot(id) {
                    self.trigger(slot, axis == Axis::TriggerRight, value);
                }
                return;
            }
        };
        if let Some(stick) = self
            .slot(id)
            .and_then(|slot| self.sticks.get_mut(usize::from(slot)))
        {
            stick[index] = value;
        }
    }

    fn trigger(&mut self, slot: u8, right: bool, value: i16) {
        if let Some(triggers) = self.triggers.get_mut(usize::from(slot)) {
            triggers[usize::from(right)] = value.max(0);
        }
        let control = Control::Gamepad(slot, if right { Button::R2 } else { Button::L2 });
        if value < TRIGGER_RELEASE {
            self.triggers_down.remove(&control);
            self.set(control, false);
        } else if value >= TRIGGER_PRESS
            && self.triggers_down.insert(control)
            && !self.sticks_blocked
        {
            self.set(control, true);
        }
    }

    /// Release the trigger buttons. One that is still held presses again only
    /// after it was let go.
    pub fn release_triggers(&mut self) {
        self.release_controls(|control| {
            !matches!(control, Control::Gamepad(_, Button::L2 | Button::R2))
        });
    }

    /// While the UI has the pads, the game sees centred sticks and triggers at
    /// rest.
    pub fn set_sticks_blocked(&mut self, blocked: bool) {
        self.sticks_blocked = blocked;
    }

    pub fn remove_pad(&mut self, id: JoystickId) {
        if let Some(slot) = self.slot(id) {
            if let Some(stick) = self.sticks.get_mut(usize::from(slot)) {
                *stick = [0; 4];
            }
            if let Some(triggers) = self.triggers.get_mut(usize::from(slot)) {
                *triggers = [0; 2];
            }
            self.triggers_down
                .retain(|control| !matches!(control, Control::Gamepad(s, _) if *s == slot));
            self.slots[usize::from(slot)] = None;
            self.release_controls(
                |control| !matches!(control, Control::Gamepad(s, _) if *s == slot),
            );
        }
    }

    /// Returns the control, so a binding page can capture it.
    pub fn pad_button(
        &mut self,
        id: JoystickId,
        button: SdlButton,
        pressed: bool,
        dequeued: Option<Duration>,
    ) -> Option<Control> {
        let control = self.pad_control(id, button)?;
        self.set_at(control, pressed, dequeued);
        Some(control)
    }

    /// Whether the open pad has a Guide button; pads without one use the
    /// Select+Start chord (ADR-0024 §5.1).
    pub fn has_guide(&self, id: JoystickId) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|(key, pad)| *key == id && pad.has_button(SdlButton::Guide))
    }

    /// The open pads: each one's controller number (the slot its
    /// bindings name), SDL instance id and reported name, in slot order.
    pub fn pads(&self) -> Vec<(u8, JoystickId, String)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, pad)| {
                let (id, pad) = pad.as_ref()?;
                Some((
                    u8::try_from(slot).ok()?,
                    *id,
                    pad.name().unwrap_or_default(),
                ))
            })
            .collect()
    }

    /// Lift every controller button, as when the UI takes the pad.
    pub fn release_pads(&mut self) {
        self.release_controls(|control| !matches!(control, Control::Gamepad(..)));
    }

    /// Drive the rumble motors on the gamepad at logical `slot`, if open.
    pub fn set_rumble(&mut self, slot: u8, low: u16, high: u16, duration_ms: u32) {
        if let Some(Some((_, pad))) = self.slots.get_mut(usize::from(slot)) {
            let _ = pad.set_rumble(low, high, duration_ms);
        }
    }

    /// Right stick and motion sensors of the gamepad at logical `slot`. The
    /// sensors are switched on at the first read and stay absent on pads
    /// without them.
    pub fn pad_motion(&mut self, slot: u8) -> HostMotion {
        let Some(Some((_, pad))) = self.slots.get_mut(usize::from(slot)) else {
            return HostMotion::default();
        };
        let axis = |axis| (f32::from(pad.axis(axis)) / f32::from(i16::MAX)).max(-1.0);
        let sensor = |kind: SensorType| {
            if !pad.sensor_enabled(kind) {
                pad.sensor_set_enabled(kind, true).ok()?;
            }
            let mut data = [0.0; 3];
            pad.sensor_get_data(kind, &mut data).ok()?;
            Some(data)
        };
        HostMotion {
            stick: [axis(Axis::RightX), axis(Axis::RightY)],
            pointer: None,
            accel: sensor(SensorType::Accelerometer),
            gyro: sensor(SensorType::Gyroscope),
        }
    }

    /// Silence rumble motors on every open gamepad.
    pub fn stop_all_rumble(&mut self) {
        for (_, pad) in self.slots.iter_mut().flatten() {
            let _ = pad.set_rumble(0, 0, 0);
        }
    }

    /// The control a pad button is, without pressing it for the game.
    pub fn pad_control(&self, id: JoystickId, button: SdlButton) -> Option<Control> {
        let slot = self.slot(id)?;
        let button = match button {
            SdlButton::South => Button::B,
            SdlButton::West => Button::Y,
            SdlButton::East => Button::A,
            SdlButton::North => Button::X,
            SdlButton::Back => Button::Select,
            SdlButton::Start => Button::Start,
            SdlButton::DPadUp => Button::Up,
            SdlButton::DPadDown => Button::Down,
            SdlButton::DPadLeft => Button::Left,
            SdlButton::DPadRight => Button::Right,
            SdlButton::LeftShoulder => Button::L,
            SdlButton::RightShoulder => Button::R,
            SdlButton::LeftStick => Button::L3,
            SdlButton::RightStick => Button::R3,
            _ => return None,
        };
        Some(Control::Gamepad(slot, button))
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::*;

    const L2: Control = Control::Gamepad(0, Button::L2);

    #[test]
    fn a_trigger_is_an_axis_and_a_button_with_hysteresis() {
        let mut controls = Controls::default();
        let mut input = controls.provider();
        for (value, held) in [
            (0, false),
            (16_383, false),
            (16_384, true),
            (13_107, true),
            (13_106, false),
            (16_383, false),
            (i16::MAX, true),
        ] {
            controls.trigger(0, false, value);
            controls.publish();
            assert_eq!(input.triggers()[0], [value, 0]);
            assert_eq!(controls.held(L2), held, "{value}");
        }
        controls.trigger(1, true, i16::MAX);
        controls.publish();
        assert_eq!(input.triggers()[1], [0, i16::MAX]);
        assert!(controls.held(Control::Gamepad(1, Button::R2)));
        // A fifth controller has no analog values but still has the button.
        controls.trigger(4, true, i16::MAX);
        assert!(controls.held(Control::Gamepad(4, Button::R2)));
    }

    #[test]
    fn a_trigger_held_across_the_interface_waits_for_its_release() {
        let mut controls = Controls::default();
        let mut input = controls.provider();
        controls.trigger(0, false, i16::MAX);
        controls.release_pads();
        controls.set_sticks_blocked(true);
        controls.publish();
        assert!(!controls.held(L2));
        assert_eq!(input.triggers(), Triggers::default());
        // Pressed or still held while the interface has the pads.
        controls.trigger(0, true, i16::MAX);
        controls.set_sticks_blocked(false);
        controls.trigger(0, false, 30_000);
        controls.trigger(0, true, 30_000);
        assert!(!controls.held(L2));
        assert!(!controls.held(Control::Gamepad(0, Button::R2)));
        controls.trigger(0, false, 0);
        controls.trigger(0, false, 30_000);
        assert!(controls.held(L2));

        controls.release_triggers();
        controls.trigger(0, false, 31_000);
        assert!(!controls.held(L2));
    }
}

#[cfg(test)]
mod trackball_tests {
    use super::*;

    #[test]
    fn pause_and_resume_discard_relative_motion() {
        let mut input = SdlInput::default();
        input.set_mouse(Some(TrackballInput {
            delta: [12, -4],
            buttons: 1,
        }));
        input.set_suspended(true);
        assert_eq!(input.mouse().delta, [0; 2]);
        input.set_mouse(Some(TrackballInput {
            delta: [5, 9],
            buttons: 1,
        }));
        input.set_suspended(false);
        assert_eq!(input.mouse().delta, [0; 2]);
    }

    #[test]
    fn trackball_motion_and_quick_press_are_consumed_once() {
        let mut input = SdlInput::default();
        input.set_trackball(Some(TrackballInput {
            delta: [5, -4],
            buttons: 2,
        }));
        input.set_trackball(Some(TrackballInput {
            delta: [7, 3],
            buttons: 0,
        }));
        assert_eq!(
            input.trackball(),
            TrackballInput {
                delta: [12, -1],
                buttons: 2
            }
        );
        assert_eq!(input.trackball(), TrackballInput::default());
        input.set_trackball(Some(TrackballInput {
            delta: [8, 8],
            buttons: 1,
        }));
        input.set_trackball(None);
        assert_eq!(input.trackball(), TrackballInput::default());
    }
}

#[cfg(test)]
mod pad_tests {
    use super::*;

    #[test]
    fn pad_taps_survive_one_field_sample() {
        let mut controls = Controls::default();
        let mut input = controls.provider();
        let key = Control::Key(0x51); // Down
        let button = Control::Gamepad(0, Button::Start);

        // The key changes across pumps and the gamepad tap fits within one.
        // The core is still running the preceding field throughout.
        controls.set(key, true);
        controls.publish();
        controls.set(key, false);
        controls.set(button, true);
        controls.set(button, false);
        controls.publish();

        let mut sample = |field| {
            let mut changes = Vec::new();
            input.poll(field, &mut |event| {
                changes.push((event.control, event.pressed));
            });
            changes
        };
        assert_eq!(sample(0), [(key, true), (button, true)]);
        assert_eq!(sample(1), [(key, false), (button, false)]);
        assert!(sample(2).is_empty());
    }

    #[test]
    fn a_poll_reports_the_publication_and_the_newest_change_it_sampled() {
        let clock = MonotonicClock::default();
        let mut controls = Controls::default();
        let mut input = controls.provider();
        assert_eq!(input.stamp(), None, "nothing polled yet");
        let key = Control::Key(0x51);

        // The sequence advances without a clock, but no trace is emitted.
        controls.set(key, true);
        controls.publish();
        input.poll(0, &mut |_| {});
        assert_eq!(input.stamp(), None);

        controls.set_clock(Some(clock.clone()));
        let before = clock.now();
        controls.begin_event();
        controls.set(key, false);
        controls.end_event();
        controls.begin_event();
        controls.set(Control::Key(0x52), true);
        controls.end_event();
        controls.publish();
        // Published, but not sampled yet.
        assert_eq!(input.stamp(), None);
        input.poll(1, &mut |_| {});
        let stamp = input.stamp().unwrap();
        let change = stamp.change.unwrap();
        assert_eq!((stamp.publication, change.sequence), (2, 2));
        assert!(before <= change.dequeued && change.dequeued <= change.published);
        assert!(change.published <= clock.now());

        // A repeat of a held level is no change, and an idle publication
        // keeps the last one with its times.
        controls.set(Control::Key(0x52), true);
        controls.publish();
        input.poll(2, &mut |_| {});
        let idle = input.stamp().unwrap();
        assert_eq!((idle.publication, idle.change), (3, Some(change)));
    }

    #[test]
    fn latency_follows_a_buffered_press_then_release_without_retiming_either() {
        let mut controls = Controls::default();
        let clock = MonotonicClock::default();
        controls.set_clock(Some(clock.clone()));
        let mut input = controls.provider();
        let button = Control::Gamepad(0, Button::Start);
        let mut times = Vec::new();
        for pressed in [true, false] {
            controls.begin_event();
            times.push(controls.dequeued.unwrap());
            controls.set(button, pressed);
            controls.end_event();
            controls.publish();
        }
        controls.publish();
        let mut edges = Vec::new();
        for (field, dequeued) in (0..).zip(times) {
            input.poll(field, &mut |edge| edges.push(edge.pressed));
            let stamp = input.stamp().unwrap();
            let change = stamp.change.unwrap();
            assert_eq!(stamp.publication, 3);
            assert_eq!(change.sequence, field + 1);
            assert_eq!(change.dequeued, dequeued);
            assert!(change.published <= stamp.published.unwrap());
            assert!(stamp.published <= stamp.sampled);
            assert!(stamp.sampled.unwrap() <= clock.now());
        }
        assert_eq!(edges, [true, false]);
        controls.set_clock(None);
        input.poll(2, &mut |_| panic!("no repeated tap"));
        assert_eq!(input.stamp(), None);
        controls.set_clock(Some(clock));
        controls.publish();
        input.poll(3, &mut |_| panic!("no repeated tap"));
        assert_eq!(input.stamp().unwrap().change, None);
    }

    #[test]
    fn latency_ignores_canceled_taps_and_synthetic_transitions() {
        let mut controls = Controls::default();
        controls.set_clock(Some(MonotonicClock::default()));
        let mut input = controls.provider();
        let key = Control::Key(0x51);
        controls.begin_event();
        controls.set(key, true);
        controls.end_event();
        controls.publish();
        controls.set_ui_captures_keyboard(true);
        controls.publish();
        input.poll(0, &mut |_| panic!("captured tap"));
        assert_eq!(input.stamp().unwrap().change, None);
        controls.set(Control::Gamepad(0, Button::Start), true);
        controls.publish();
        input.poll(1, &mut |_| {});
        assert_eq!(input.stamp().unwrap().change, None);
    }

    #[test]
    fn latency_drops_partial_cancellation_and_preserves_a_tap_across_a_toggle() {
        let mut controls = Controls::default();
        let clock = MonotonicClock::default();
        controls.set_clock(Some(clock.clone()));
        let mut input = controls.provider();
        let button = Control::Gamepad(0, Button::Start);
        for control in [button, Control::Key(0x51)] {
            controls.begin_event();
            controls.set(control, true);
            controls.end_event();
        }
        controls.release_keys();
        controls.publish();
        let mut edges = Vec::new();
        input.poll(0, &mut |edge| edges.push((edge.control, edge.pressed)));
        assert_eq!(edges, [(button, true)]);
        assert_eq!(input.stamp().unwrap().change, None);

        let key = Control::Key(0x52);
        for pressed in [true, false] {
            controls.begin_event();
            controls.set(key, pressed);
            controls.end_event();
        }
        controls.set_clock(None);
        controls.publish();
        controls.set_clock(Some(clock));
        controls.publish();
        for field in 1..=2 {
            input.poll(field, &mut |edge| edges.push((edge.control, edge.pressed)));
            assert_eq!(input.stamp().unwrap().change, None);
        }
        assert_eq!(edges, [(button, true), (key, true), (key, false)]);
    }

    #[test]
    fn pending_pad_taps_are_canceled_by_ui_capture_and_pause() {
        let mut controls = Controls::default();
        let mut input = controls.provider();
        let key = Control::Key(0x51);
        let button = Control::Gamepad(0, Button::Start);
        for control in [key, button] {
            controls.set(control, true);
            controls.set(control, false);
        }
        controls.publish();
        controls.set_ui_captures_keyboard(true);
        controls.release_pads();
        controls.publish();
        input.poll(0, &mut |_| panic!("UI capture must discard pending taps"));

        input.set_suspended(true);
        controls.set_ui_captures_keyboard(false);
        controls.set(key, true);
        controls.set(key, false);
        controls.publish();
        input.set_suspended(false);
        input.poll(1, &mut |_| panic!("resume must discard taps from pause"));
    }
}

#[cfg(test)]
mod sc_tests {
    use super::*;
    use top_runtime::{
        family::DeviceDecl,
        input::{DeclaredBindings, Declares, Profile, ProfileBindings, TypingKeys},
    };

    fn sc_target() -> TypingTarget {
        let decl = DeviceDecl {
            id: 0,
            label: "SC-3000 keyboard",
            controls: None,
            keys: Some(&top_session::SC_KEYBOARD),
        };
        TypingTarget {
            path: DevicePath::CONSOLE,
            keys: TypingKeys::for_declared(
                &[(DevicePath::CONSOLE, &decl)],
                DevicePath::CONSOLE,
                &top_session::SC_KEYBOARD,
                &DeclaredBindings::default(),
            ),
            characters: &[],
        }
    }

    #[test]
    fn sc_sdl_keys_reach_the_ppi_at_runtime_boundaries() {
        use std::{io, num::NonZeroU64};
        use top_runtime::{
            Command, Event, MonotonicClock, Reply, Runtime, RuntimeOptions,
            input::{Input, Layout},
        };
        use top_session::{SmsBoard, SmsSettings};
        use top_test_pattern::sc::{self, STEPS};

        let mut controls = Controls::default();
        controls.set_typing(Some(sc_target()));
        let layout = Layout::MasterSystem;
        let mut input = Input::for_layout(controls.provider(), layout.defaults(), layout)
            .declares(Declares::Mixed);
        input.set_discrete_board(true);
        let build = || {
            SmsSettings::new(SmsBoard::Sc3000Ntsc)
                .load(sc::probe(), None, None, NonZeroU64::MIN)
                .map_err(|error| io::Error::other(format!("{error:?}")))
        };
        let (runtime, _frames) = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                input: Some(input),
                ..Default::default()
            },
            move |_| build(),
        )
        .unwrap();
        let reply = |tag, command| {
            runtime.send(tag, command).unwrap();
            loop {
                if let Event::Command {
                    tag: received,
                    result,
                } = runtime.events().recv().unwrap()
                {
                    assert_eq!(received, tag);
                    break result.unwrap();
                }
            }
        };
        let mut readback = build().unwrap();
        let mut previous = [false; 4];
        for (field, step) in STEPS.iter().enumerate() {
            if field == STEPS.len() - 1 {
                // Both S and RESET were still held when Escape returned to the menu.
                assert_eq!(
                    controls.capture_key(Scancode::Escape, Mod::NOMOD, true, false),
                    CaptureKey::Exit,
                );
            } else {
                for (index, (scan, held)) in [
                    (Scancode::A, step.a),
                    (Scancode::S, step.s),
                    (Scancode::RShift, step.shift),
                    (Scancode::Delete, step.reset),
                ]
                .into_iter()
                .enumerate()
                {
                    if held != previous[index] {
                        assert_eq!(
                            controls.capture_key(scan, Mod::NOMOD, held, false),
                            CaptureKey::Guest
                        );
                        previous[index] = held;
                    }
                }
            }
            controls.set(Control::Gamepad(1, Button::Left), step.p2_left);
            controls.publish();
            let tag = 2 * field as u64;
            assert!(matches!(reply(tag, Command::RunField), Reply::Done));
            let Reply::State(bytes) = reply(
                tag + 1,
                Command::Save {
                    label: "SC keyboard".into(),
                },
            ) else {
                panic!("expected SC state")
            };
            readback.load_named_slot(&bytes).unwrap();
            assert_eq!(&readback.work_ram()[..9], &step.bytes);
        }
        runtime.shutdown().unwrap();
    }

    #[test]
    fn sc_sdl_capture_reserves_host_keys_and_releases_old_levels() {
        let mut controls = Controls::default();
        let pad = Control::Gamepad(1, Button::Left);
        controls.set(Control::Key(0x04), true);
        controls.set(pad, true);
        controls.set_typing(Some(sc_target()));
        controls.publish();
        let mut input = controls.provider();
        assert!(!input.is_pressed(Control::Key(0x04)));
        assert!(input.is_pressed(pad));
        let none = Mod::NOMOD;
        for (scan, mods) in [
            (Scancode::F1, none),
            (Scancode::F11, none),
            (Scancode::F24, none),
            (Scancode::A, Mod::LCTRLMOD),
            (Scancode::A, Mod::RGUIMOD),
            (Scancode::A, Mod::LALTMOD),
            (Scancode::Escape, Mod::RGUIMOD),
        ] {
            assert_eq!(
                controls.capture_key(scan, mods, true, false),
                CaptureKey::Host
            );
        }
        assert_eq!(
            controls.capture_key(Scancode::A, none, true, true),
            CaptureKey::Guest
        );
        controls.publish();
        assert!(!input.is_typing_pressed(Control::Key(0x04)));
        for scan in [Scancode::A, Scancode::LShift, Scancode::Delete] {
            assert_eq!(
                controls.capture_key(scan, none, true, false),
                CaptureKey::Guest
            );
        }
        controls.publish();
        assert_eq!(input.typing_target(), Some(DevicePath::CONSOLE));
        let mut edges = Vec::new();
        input.keyboard(16, &mut |edge| edges.push(edge));
        assert_eq!(edges.len(), 3);
        for usage in [0x04, 0x4c, 0xe1] {
            assert!(input.is_typing_pressed(Control::Key(usage)));
        }
        controls.release_keys(); // FocusLost path.
        controls.publish();
        edges.clear();
        input.keyboard(16, &mut |edge| edges.push(edge));
        assert_eq!(edges.len(), 3);
        assert!(
            edges
                .iter()
                .all(|edge| !edge.pressed && edge.control.is_key())
        );
        assert!(input.is_pressed(pad));
        // Plain Escape and Ctrl+Alt+Escape both leave SC-3000 typing mode (H8).
        for mods in [none, Mod::LCTRLMOD | Mod::LALTMOD] {
            controls.set_typing(Some(sc_target()));
            controls.capture_key(Scancode::A, none, true, false);
            assert_eq!(
                controls.capture_key(Scancode::Escape, mods, true, false),
                CaptureKey::Exit
            );
            controls.publish();
            assert_eq!(input.typing_target(), None);
            assert!(!input.is_typing_pressed(Control::Key(0x04)));
        }

        controls.set_typing(Some(sc_target()));
        controls.capture_key(Scancode::A, none, true, false);
        controls.publish();
        assert!(input.is_typing_pressed(Control::Key(0x04)));
        input.release_typing(); // Desktop::close path.
        assert_eq!(input.typing_target(), None);
        assert!(!input.is_typing_pressed(Control::Key(0x04)));
    }

    #[test]
    fn compumate_keeps_function_keys_for_desktop_and_lets_plain_escape_leave() {
        let mut controls = Controls::default();
        let target = TypingTarget {
            path: DevicePath::CONSOLE,
            keys: TypingKeys::for_compumate(),
            characters: &[],
        };
        controls.set_typing(Some(target));
        // F11 (Fullscreen) and Alt+F4 stay with the desktop (H6, H7).
        assert_eq!(
            controls.capture_key(Scancode::F11, Mod::NOMOD, true, false),
            CaptureKey::Host
        );
        assert_eq!(
            controls.capture_key(Scancode::F4, Mod::LALTMOD, true, false),
            CaptureKey::Host
        );
        // Ctrl+A goes to CompuMate (Ctrl is Function).
        assert_eq!(
            controls.capture_key(Scancode::A, Mod::LCTRLMOD, true, false),
            CaptureKey::Guest
        );
        // Plain Escape leaves (CompuMate has no Escape key).
        assert_eq!(
            controls.capture_key(Scancode::Escape, Mod::NOMOD, true, false),
            CaptureKey::Exit
        );
    }

    #[test]
    fn saturn_keeps_system_keys_and_alt_f4_for_desktop_and_needs_chord_to_leave() {
        let mut controls = Controls::default();
        let target = TypingTarget {
            path: DevicePath::port(0),
            keys: TypingKeys::for_md_keyboard(
                0,
                Profile::SaturnKeyboard,
                &ProfileBindings::default(),
            ),
            characters: &[],
        };
        controls.set_typing(Some(target));
        // System keys and Cmd+Q / Alt+F4 stay with the desktop (H7, Q4).
        for (scan, mods) in [
            (Scancode::LGui, Mod::LGUIMOD),
            (Scancode::RGui, Mod::RGUIMOD),
            (Scancode::Q, Mod::LGUIMOD),
            (Scancode::F4, Mod::LALTMOD),
            (Scancode::Escape, Mod::LGUIMOD | Mod::LALTMOD),
        ] {
            assert_eq!(
                controls.capture_key(scan, mods, true, false),
                CaptureKey::Host,
                "{scan:?} {mods:?}"
            );
        }
        // Plain Escape goes to the Saturn keyboard; Control+Option/Alt+Escape exits (H8).
        assert_eq!(
            controls.capture_key(Scancode::Escape, Mod::NOMOD, true, false),
            CaptureKey::Guest
        );
        assert_eq!(
            controls.capture_key(Scancode::Escape, Mod::LCTRLMOD | Mod::LALTMOD, true, false),
            CaptureKey::Exit
        );
    }

    #[test]
    fn host_held_key_releases_to_host_and_target_switch_drops_unconsumed_press() {
        let mut controls = Controls::default();
        let mut provider = controls.provider();
        let port0 = TypingTarget {
            path: DevicePath::port(0),
            keys: TypingKeys::for_md_keyboard(
                0,
                Profile::SaturnKeyboard,
                &ProfileBindings::default(),
            ),
            characters: &[],
        };
        let port1 = TypingTarget {
            path: DevicePath::port(1),
            keys: port0.keys,
            characters: &[],
        };
        controls.set_typing(Some(port0));
        // Space was pressed before typing started, so its release returns to the host.
        assert_eq!(
            controls.capture_key(Scancode::Space, Mod::NOMOD, false, false),
            CaptureKey::Host
        );
        // Queue a press on port 0, then switch to port 1 before the runtime drains it.
        assert_eq!(
            controls.capture_key(Scancode::A, Mod::NOMOD, true, false),
            CaptureKey::Guest
        );
        controls.set_typing(Some(port1));
        let mut events = Vec::new();
        provider.keyboard(16, &mut |change| events.push(change));
        assert!(events.is_empty());
    }

    #[test]
    fn character_layout_captures_iso_key_and_delivers_character_via_keyboard_typed() {
        const STROKES: &[top_host_api::keys::Stroke] = &[top_host_api::keys::Stroke {
            character: '<',
            code: 54,
            with: Some(9),
        }];
        let mut controls = Controls::default();
        let mut provider = controls.provider();
        controls.set_typing(Some(TypingTarget {
            path: DevicePath::CONSOLE,
            keys: TypingKeys::EMPTY,
            characters: STROKES,
        }));
        assert_eq!(
            controls.capture_key_char(Scancode::NonUsBackslash, Mod::NOMOD, true, false, Some('<')),
            CaptureKey::Guest
        );
        assert_eq!(
            controls.capture_key_char(Scancode::NonUsBackslash, Mod::NOMOD, false, false, None),
            CaptureKey::Guest
        );
        // A key whose character is not in the table and whose usage is unbound stays with desktop.
        assert_eq!(
            controls.capture_key_char(Scancode::F11, Mod::NOMOD, true, false, None),
            CaptureKey::Host
        );
        let mut typed = Vec::new();
        provider.keyboard_typed(16, &mut |edge| typed.push(edge));
        assert_eq!(
            typed,
            [
                TypedKey {
                    control: Control::Key(0x64),
                    pressed: true,
                    character: Some('<'),
                },
                TypedKey {
                    control: Control::Key(0x64),
                    pressed: false,
                    character: None,
                },
            ]
        );
    }
}

#[cfg(test)]
mod md_keyboard_tests {
    use super::*;
    use top_runtime::input::{Profile, ProfileBindings, TypingKeys};

    fn saturn_target() -> TypingTarget {
        TypingTarget {
            path: DevicePath::port(0),
            keys: TypingKeys::for_md_keyboard(
                0,
                Profile::SaturnKeyboard,
                &ProfileBindings::default(),
            ),
            characters: &[],
        }
    }

    #[test]
    fn keyboard_burst_is_paced_and_pause_drops_typing_with_held_sync() {
        let mut controls = Controls::default();
        let mut provider = controls.provider();
        controls.set_typing(Some(saturn_target()));
        for _ in 0..40 {
            controls.capture_key(Scancode::A, Mod::NOMOD, true, false);
            controls.capture_key(Scancode::A, Mod::NOMOD, false, false);
        }
        let mut events = vec![];
        provider.keyboard(0, &mut |event| events.push(event));
        assert!(events.is_empty());
        for _ in 0..80 {
            let before = events.len();
            provider.keyboard(1, &mut |event| events.push(event));
            assert_eq!(events.len(), before + 1);
        }
        for pair in events.as_chunks::<2>().0 {
            assert!(pair[0].pressed);
            assert!(!pair[1].pressed);
        }
        assert!(controls.shared.lock().unwrap().keyboard_sent.is_empty());
        controls.capture_key(Scancode::A, Mod::NOMOD, true, false);
        provider.keyboard(1, &mut |_| {});
        provider.set_suspended(true);
        controls.capture_key(Scancode::A, Mod::NOMOD, false, false);
        for _ in 0..40 {
            controls.capture_key(Scancode::B, Mod::NOMOD, true, false);
            controls.capture_key(Scancode::B, Mod::NOMOD, false, false);
        }
        controls.capture_key(Scancode::C, Mod::NOMOD, true, false);
        assert!(controls.shared.lock().unwrap().keyboard.is_empty());
        provider.set_suspended(false);
        events.clear();
        provider.keyboard(16, &mut |event| events.push(event));
        assert_eq!(
            events
                .iter()
                .map(|event| (event.control, event.pressed))
                .collect::<Vec<_>>(),
            [(Control::Key(4), false), (Control::Key(6), true)]
        );
        assert!(controls.focus_lost());
        assert!(controls.typing.is_none());
        provider.keyboard(16, &mut |event| events.push(event));
        assert!(!events.last().unwrap().pressed);
    }

    #[test]
    fn relative_mouse_samples_accumulate_keep_short_clicks_and_clear_on_release() {
        let mut provider = SdlInput::default();
        let writer = provider.clone();
        writer.set_mouse(Some(TrackballInput {
            delta: [8, -5],
            buttons: 1,
        }));
        writer.set_mouse(Some(TrackballInput {
            delta: [-2, 1],
            buttons: 0,
        }));
        assert_eq!(
            provider.mouse(),
            TrackballInput {
                delta: [6, -4],
                buttons: 1
            }
        );
        assert_eq!(provider.mouse(), TrackballInput::default());
        writer.set_mouse(Some(TrackballInput {
            delta: [50, 50],
            buttons: 15,
        }));
        writer.set_mouse(None);
        assert_eq!(provider.mouse(), TrackballInput::default());
    }

    #[test]
    fn paused_keyboard_queue_is_bounded_and_keeps_a_release_for_consumed_make() {
        let mut controls = Controls::default();
        let mut provider = controls.provider();
        controls.set_typing(Some(saturn_target()));
        controls.capture_key(Scancode::A, Mod::NOMOD, true, false);
        provider.keyboard(16, &mut |_| {});
        controls.capture_key(Scancode::A, Mod::NOMOD, false, false);
        for _ in 0..200 {
            controls.capture_key(Scancode::B, Mod::NOMOD, true, false);
            controls.capture_key(Scancode::B, Mod::NOMOD, false, false);
        }
        let mut keys = vec![];
        assert!(controls.shared.lock().unwrap().keyboard.len() <= 256);
        for _ in 0..32 {
            provider.keyboard(16, &mut |key| keys.push(key));
        }
        assert!(keys.len() <= 256);
        assert_eq!(keys[0].control, Control::Key(4));
        assert!(!keys[0].pressed);
        assert!(!keys.last().unwrap().pressed);
    }

    #[test]
    fn capture_keeps_short_taps_modifiers_function_keys_and_escape() {
        let mut controls = Controls::default();
        let mut provider = controls.provider();
        controls.set_typing(Some(saturn_target()));
        for scan in [
            Scancode::A,
            Scancode::Escape,
            Scancode::F1,
            Scancode::LCtrl,
            Scancode::CapsLock,
        ] {
            for pressed in [true, false] {
                assert_eq!(
                    controls.capture_key(scan, Mod::NOMOD, pressed, false),
                    CaptureKey::Guest
                );
            }
        }
        controls.publish();
        let mut events = vec![];
        provider.keyboard(16, &mut |event| events.push((event.control, event.pressed)));
        provider.keyboard(16, &mut |event| events.push((event.control, event.pressed)));
        assert_eq!(events.len(), 10);
        assert_eq!(
            events[..2],
            [(Control::Key(4), true), (Control::Key(4), false)]
        );
        assert_eq!(
            controls.capture_key(Scancode::A, Mod::NOMOD, true, true),
            CaptureKey::Guest
        );
        controls.capture_key(Scancode::B, Mod::NOMOD, true, false);
        assert_eq!(
            controls.capture_key(Scancode::Escape, Mod::LCTRLMOD | Mod::LALTMOD, true, false),
            CaptureKey::Exit
        );
        let mut released = vec![];
        provider.keyboard(16, &mut |event| {
            released.push((event.control, event.pressed));
        });
        assert_eq!(
            released,
            [(Control::Key(5), true), (Control::Key(5), false)]
        );
        assert!(!controls.typing_active());
    }
}

#[cfg(test)]
mod adapter_test {
    use super::*;
    use std::{io, num::NonZeroU64};
    use top_runtime::{
        Command, Event, MonotonicClock, Reply, Runtime, RuntimeOptions,
        input::{Input, Profile, ProfileBindings, TypingKeys},
    };
    use top_session::{Format, MdSettings};

    // Poll all thirteen nibbles of the adapter on port 1. Save the two scan-code
    // nibbles at RAM[status] and RAM[16+status] so idle polls preserve both edges.
    fn cartridge() -> Vec<u8> {
        let mut rom = vec![0; 0x200];
        rom[..4].copy_from_slice(&0x00ff_f000_u32.to_be_bytes());
        rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
        let mut words = vec![
            0x207c_u16, 0x00a1, 0x0003, // movea.l #port,a0
            0x227c, 0x00ff, 0, // movea.l #workram,a1
            0x7200,
        ]; // moveq #0,d1
        let poll = words.len();
        words.extend([0x10bc, 0x60, 0x117c, 0x60, 6]); // TH/TR outputs, idle high
        for phase in 0..13 {
            let tr = if phase % 2 == 0 { 0x20 } else { 0 };
            words.extend([0x10bc, tr, 0x4e71, 0x4e71, 0x4e71, 0x1010, 0x0200, 15]);
            words.extend([0x1340, 32 + phase]); // Protocol trace in guest RAM.
            match phase {
                8 => words.push(0x1200),              // move.b d0,d1 (status)
                9 => words.extend([0x1380, 0x1000]),  // move.b d0,(0,a1,d1.w)
                10 => words.extend([0x1380, 0x1010]), // move.b d0,(16,a1,d1.w)
                _ => {}
            }
        }
        let distance = i16::try_from((words.len() + 1 - poll) * 2).unwrap();
        words.extend([0x6000, (-distance).cast_unsigned()]);
        rom.extend(words.into_iter().flat_map(u16::to_be_bytes));
        rom
    }

    #[test]
    fn sdl_adapter_make_and_break_reach_guest_ram() {
        let build = || {
            let mut settings = MdSettings::default();
            settings.select("md_pad_1", "saturn-keyboard").unwrap();
            settings
                .load(
                    &cartridge(),
                    Format::Raw,
                    Box::default(),
                    &[],
                    NonZeroU64::MIN,
                )
                .map_err(|error| io::Error::other(format!("{error:?}")))
        };
        let mut controls = Controls::default();
        controls.set_typing(Some(TypingTarget {
            path: DevicePath::port(0),
            keys: TypingKeys::for_md_keyboard(
                0,
                Profile::SaturnKeyboard,
                &ProfileBindings::default(),
            ),
            characters: &[],
        }));
        let (runtime, _frames) = Runtime::spawn_with(
            MonotonicClock::default(),
            None,
            RuntimeOptions {
                input: Some(Input::new(controls.provider(), vec![])),
                ..Default::default()
            },
            move |_| build(),
        )
        .unwrap();
        let reply = |tag, command| {
            runtime.send(tag, command).unwrap();
            loop {
                if let Event::Command {
                    tag: received,
                    result,
                } = runtime.events().recv().unwrap()
                {
                    assert_eq!(received, tag);
                    break result.unwrap();
                }
            }
        };
        for (tag, pressed) in [(0, true), (1, false)] {
            assert_eq!(
                controls.capture_key(Scancode::A, Mod::NOMOD, pressed, false),
                CaptureKey::Guest
            );
            controls.publish();
            assert!(matches!(reply(tag, Command::RunField), Reply::Done));
        }
        let Reply::State(bytes) = reply(
            2,
            Command::Save {
                label: "adapter".into(),
            },
        ) else {
            panic!("expected state")
        };
        let mut reader = build().unwrap();
        reader.load_slot(&bytes).unwrap();
        let ram = reader
            .memory_region(top_core::MdMemoryRegion::WorkRam)
            .unwrap();
        for status in [14, 7] {
            assert_eq!(
                (ram[status] << 4) | ram[16 + status],
                0x1c,
                "status {status}, trace {:x?}, codes {:x?}",
                &ram[32..45],
                &ram[..32]
            );
        }
        runtime.shutdown().unwrap();
    }
}
