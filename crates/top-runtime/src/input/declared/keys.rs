// SPDX-License-Identifier: MPL-2.0
//! Host sampling of the devices that declare their keys (ADR-0067 §2 to §4).
//!
//! It runs after the session's other input, whether that is the declared
//! controls or an older layout, and reads the host changes that one polled.
//! Each device keeps the keys that the host's controls hold and the keys that
//! its panel holds. What it sends is a set of guest codes.
//!
//! # Rules
//!
//! 1. A device gets at most one event per field, and only when its set
//!    changes. After a load, a rewind or a movie it always gets one. An event
//!    that is not accepted is sent again in the next field.
//! 2. A press lasts at least the declared number of fields, even when it began
//!    and ended between two of them. A load ends the presses that are over and
//!    keeps the keys that are still held.
//! 3. A serial device gets one key transition per field, in the order the host
//!    gave them. When too many wait, it gets the keys held at the cut instead.
//! 4. In play mode the host's keyboard reaches quick keys only; other keys come
//!    from the panel or from a controller. In typing mode on one path, that
//!    device receives all of its bound host keys while other devices ignore
//!    keyboard keys and keep their controllers (ADR-0067 §4.2, H4–H6).
//! 5. With one device that has quick keys, both columns of default host keys
//!    play it. With two, each has one column. A third has none. A stored
//!    binding replaces every default of its key.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use top_host_api::{
    DeviceKeys, DevicePath, EventError, HostEvent, HostEventKind, KeySet, Time,
    controls::Side,
    keys::{Cap, KeySpec, Stroke},
};

use super::super::{
    Button, Control, ControlChange, HOST_BUTTONS, Input, STICK_DEAD_ZONE, StartKeys, Sticks,
    TypedKey, apply_change,
};
use super::{
    Calibrations, Controllers, Declared, DeclaredBindings, HostSource, KeyLayout, row_key,
};

/// Transitions that wait for one serial device.
const WAITING: usize = 64;
/// Left-stick threshold to engage a picker direction.
const STICK_ENGAGE: f32 = 0.55;
/// Left-stick threshold below which a latched picker direction releases.
const STICK_RELEASE: f32 = 0.35;
/// Fields a held picker direction waits before repeating.
const REPEAT_DELAY: u8 = 24;
/// Fields between subsequent picker direction repeats while held.
const REPEAT_EVERY: u8 = 8;

/// One open in-play key picker (ADR-0067 §5.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyPickerState {
    /// Host player index (0 = left side, 1 = right side, …).
    pub player: u8,
    /// The guest device whose quick keys are shown.
    pub path: DevicePath,
    /// The declared keys of that device.
    pub keys: &'static DeviceKeys,
    /// Selected index into the device's quick caps (row-major order).
    pub selected: u16,
    /// Guest key code currently held down by the picker, if any.
    pub held: Option<u8>,
}

/// Open in-play key pickers published in [`crate::Status`] (ADR-0067 §5.3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KeyPickers(pub [Option<KeyPickerState>; Self::SLOTS]);

impl KeyPickers {
    /// Maximum simultaneous open pickers (matches `HostRumble::SLOTS`).
    pub const SLOTS: usize = 8;

    /// Iterate over currently open pickers.
    pub fn iter(&self) -> impl Iterator<Item = &KeyPickerState> {
        self.0.iter().flatten()
    }

    /// Whether no player currently has a key picker open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

/// Bitmask of host controller slots (`0..8`) whose key picker is open.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct PickingSlots(u8);

impl PickingSlots {
    pub(crate) const fn insert(&mut self, slot: u8) {
        if slot < 8 {
            self.0 |= 1 << slot;
        }
    }

    #[must_use]
    pub(crate) const fn contains(self, slot: u8) -> bool {
        slot < 8 && (self.0 & (1 << slot)) != 0
    }

    #[must_use]
    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PickerDir {
    Up,
    Down,
    Left,
    Right,
}

impl PickerDir {
    const fn from_button(button: Button) -> Option<Self> {
        match button {
            Button::Up => Some(Self::Up),
            Button::Down => Some(Self::Down),
            Button::Left => Some(Self::Left),
            Button::Right => Some(Self::Right),
            _ => None,
        }
    }

    const fn button(self) -> Button {
        match self {
            Self::Up => Button::Up,
            Self::Down => Button::Down,
            Self::Left => Button::Left,
            Self::Right => Button::Right,
        }
    }
}

/// One quick cap of a [`DeviceKeys`] in row-major order, matching the spatial
/// layout of `top-ui`'s keypad grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct QuickCap {
    row: usize,
    column: usize,
    left: u16,
    width: u16,
    code: u8,
}

impl QuickCap {
    const fn middle(self) -> u16 {
        2 * self.left + self.width
    }
}

/// Quick caps of `keys` in row-major order (only caps whose `KeySpec::quick` is true).
fn quick_caps(keys: &DeviceKeys) -> Vec<QuickCap> {
    let mut caps = Vec::new();
    for (row, row_caps) in keys.rows.iter().enumerate() {
        let mut left = 0u16;
        let mut column = 0usize;
        for cap in *row_caps {
            let (Cap::Key { width, .. } | Cap::Gap { width }) = *cap;
            let start = left;
            left += u16::from(width);
            let Cap::Key { code, width, .. } = *cap else {
                continue;
            };
            if keys.keys.iter().any(|spec| spec.code == code && spec.quick) {
                caps.push(QuickCap {
                    row,
                    column,
                    left: start,
                    width: u16::from(width),
                    code,
                });
                column += 1;
            }
        }
    }
    caps
}

/// Move picker selection in `dir`, matching `keypad.rs`'s `beside` rule.
fn move_selection(caps: &[QuickCap], index: usize, dir: PickerDir) -> usize {
    let Some(&from) = caps.get(index) else {
        return 0;
    };
    let next = match dir {
        PickerDir::Left => caps
            .iter()
            .enumerate()
            .rfind(|(_, cap)| cap.row == from.row && cap.column < from.column)
            .map(|(i, _)| i),
        PickerDir::Right => caps
            .iter()
            .enumerate()
            .find(|(_, cap)| cap.row == from.row && cap.column > from.column)
            .map(|(i, _)| i),
        PickerDir::Up => caps
            .iter()
            .rfind(|cap| cap.row < from.row)
            .map(|cap| cap.row)
            .and_then(|target_row| {
                caps.iter()
                    .enumerate()
                    .filter(|(_, cap)| cap.row == target_row)
                    .min_by_key(|(_, cap)| cap.middle().abs_diff(from.middle()))
                    .map(|(i, _)| i)
            }),
        PickerDir::Down => caps
            .iter()
            .find(|cap| cap.row > from.row)
            .map(|cap| cap.row)
            .and_then(|target_row| {
                caps.iter()
                    .enumerate()
                    .filter(|(_, cap)| cap.row == target_row)
                    .min_by_key(|(_, cap)| cap.middle().abs_diff(from.middle()))
                    .map(|(i, _)| i)
            }),
    };
    next.unwrap_or(index)
}

/// Hysteretic 4-way direction from a shaped left-stick reading.
fn stick_direction(previous: Option<PickerDir>, [x, y]: [f32; 2]) -> Option<PickerDir> {
    if let Some(prev) = previous {
        let along = match prev {
            PickerDir::Left => -x,
            PickerDir::Right => x,
            PickerDir::Up => -y,
            PickerDir::Down => y,
        };
        let cross = match prev {
            PickerDir::Left | PickerDir::Right => y.abs(),
            PickerDir::Up | PickerDir::Down => x.abs(),
        };
        if along >= STICK_RELEASE && cross < STICK_ENGAGE {
            return Some(prev);
        }
    }
    if x.abs() >= y.abs() {
        if x >= STICK_ENGAGE {
            Some(PickerDir::Right)
        } else if x <= -STICK_ENGAGE {
            Some(PickerDir::Left)
        } else {
            None
        }
    } else if y >= STICK_ENGAGE {
        Some(PickerDir::Down)
    } else if y <= -STICK_ENGAGE {
        Some(PickerDir::Up)
    } else {
        None
    }
}

fn picker_down(held: &BTreeSet<Control>, control: Control, typing_active: bool) -> bool {
    !(typing_active && control.is_key()) && held.contains(&control)
}

/// Live in-play key-picker state for one declared device (ADR-0067 §5.3).
#[derive(Clone, Debug, Default)]
struct Picker {
    open: bool,
    selected: u16,
    held_code: Option<u8>,
    south_armed: bool,
    dir_held: Option<(PickerDir, u8)>,
    stick_dir: Option<PickerDir>,
    moved_this_field: bool,
}

impl Picker {
    fn close(&mut self) {
        self.open = false;
        self.held_code = None;
        self.south_armed = false;
        self.dir_held = None;
        self.stick_dir = None;
        self.moved_this_field = false;
    }

    const fn held_set(&self) -> KeySet {
        match self.held_code {
            Some(code) => KeySet::EMPTY.with(code),
            None => KeySet::EMPTY,
        }
    }
}

#[derive(Clone, Debug)]
struct Device {
    path: DevicePath,
    keys: &'static DeviceKeys,
    player: u8,
    /// True when this device has no declared `DeviceControls` and lives on a
    /// non-console port/socket whose pad slot comes from `older` bindings.
    follows_older: bool,
    /// The columns of default host keys that play it.
    columns: [bool; 2],
    /// The host controls of each key, in declaration order.
    lines: Vec<Vec<Control>>,
    /// Layout mode (`Position` or `Character`, ADR-0067 §4.4 H12–H15).
    layout: KeyLayout,
    /// Active character strokes held in `KeyLayout::Character` mode, in press
    /// order so the last stroke owns the guest's modifiers (H13, H14).
    strokes: Vec<(u16, Stroke)>,
    /// Effective picker button (`None` if no quick keys or unbound).
    picker_control: Option<Control>,
    /// Controller slot that navigates and presses inside this picker.
    picker_slot: u8,
    /// In-play key picker state (ADR-0067 §5.3).
    picker: Picker,
    /// Key currently held by the open key picker.
    picker_keys: KeySet,
    host: KeySet,
    panel: KeySet,
    /// The keys held by either.
    level: KeySet,
    /// Fields that a press still has to last, by code.
    left: BTreeMap<u8, u8>,
    /// What a serial device still has to get.
    waiting: VecDeque<(u8, bool)>,
    /// The set of the last event.
    out: KeySet,
    /// The session has `out`.
    accepted: bool,
}

impl Device {
    fn new(path: DevicePath, keys: &'static DeviceKeys) -> Self {
        Self {
            path,
            keys,
            player: 0,
            follows_older: false,
            columns: [false; 2],
            lines: Vec::new(),
            layout: KeyLayout::Position,
            strokes: Vec::new(),
            picker_control: None,
            picker_slot: 0,
            picker: Picker::default(),
            picker_keys: KeySet::EMPTY,
            host: KeySet::EMPTY,
            panel: KeySet::EMPTY,
            level: KeySet::EMPTY,
            left: BTreeMap::new(),
            waiting: VecDeque::new(),
            out: KeySet::EMPTY,
            accepted: false,
        }
    }

    /// Apply stored bindings and layout. Returns `true` if `layout` changed
    /// (H16), in which case held keys are released before the next field.
    fn bind(&mut self, bindings: &DeclaredBindings) -> bool {
        let next_layout = if self.keys.characters.is_empty() {
            KeyLayout::Position
        } else {
            bindings.key_layout(self.path, self.keys.key)
        };
        let layout_changed = self.layout != next_layout;
        self.layout = next_layout;
        self.lines = self
            .keys
            .keys
            .iter()
            .map(|key| {
                let stored = bindings.get_row(&row_key(self.path, self.keys.key, key.key));
                if let Some(row) = stored {
                    row.iter()
                        .filter_map(|source| match source {
                            HostSource::Control(control) => Some(*control),
                            HostSource::Axis(_) => None,
                        })
                        .collect()
                } else {
                    let key_columns = if key.quick {
                        self.columns
                    } else {
                        [true, true]
                    };
                    default_controls(key, self.player, key_columns)
                }
            })
            .collect();
        if layout_changed {
            self.strokes.clear();
            self.left.clear();
            self.waiting.clear();
            self.host = KeySet::EMPTY;
            self.settle();
        }
        layout_changed
    }

    fn has_quick(&self) -> bool {
        self.keys.keys.iter().any(|key| key.quick)
    }

    /// Resolve this device's picker button: stored setting if present, else
    /// `R3` on `slot` when no control of that player uses `R3` (ADR-0067 §5.3).
    /// South (`Button::B`) is rejected because it confirms the selected key.
    fn bind_picker(&mut self, bindings: &DeclaredBindings, slot: u8, r3_used: bool) {
        let next = if self.has_quick() {
            let default = (!r3_used).then_some(Control::Gamepad(slot, Button::R3));
            bindings
                .picker(self.path, self.keys.key)
                .unwrap_or(default)
                .filter(|control| !matches!(control, Control::Gamepad(_, Button::B)))
        } else {
            None
        };
        if self.picker_control != next {
            self.picker.close();
            self.picker_keys = KeySet::EMPTY;
            self.settle();
        }
        self.picker_control = next;
        self.picker_slot = next.and_then(Control::slot).unwrap_or(slot);
    }

    fn picker_active(&self, held: &BTreeSet<Control>, typing_active: bool) -> Option<u8> {
        let control = self.picker_control?;
        picker_down(held, control, typing_active).then_some(self.picker_slot)
    }

    /// Open or close the picker to match `held`.
    fn sync_picker(&mut self, held: &BTreeSet<Control>, typing_active: bool) {
        let active = self.picker_active(held, typing_active).is_some();
        let south = Control::Gamepad(self.picker_slot, Button::B);
        if active && !self.picker.open {
            self.picker.open = true;
            self.picker.selected = 0;
            self.picker.held_code = None;
            self.picker.south_armed = !held.contains(&south);
            self.picker.dir_held = None;
            self.picker.stick_dir = None;
            self.picker.moved_this_field = false;
        } else if !active && self.picker.open {
            self.picker.close();
            self.picker_keys = KeySet::EMPTY;
            self.settle();
        }
    }

    /// Apply one host button transition to the key picker (ADR-0067 §5.3).
    fn step_picker_edge(
        &mut self,
        held: &BTreeSet<Control>,
        change: ControlChange,
        typing_active: bool,
    ) {
        self.sync_picker(held, typing_active);
        if !self.picker.open {
            return;
        }
        let Control::Gamepad(slot, button) = change.control else {
            return;
        };
        if slot != self.picker_slot {
            return;
        }
        if let Some(dir) = PickerDir::from_button(button) {
            if change.pressed {
                let caps = quick_caps(self.keys);
                let next = move_selection(&caps, usize::from(self.picker.selected), dir);
                self.picker.selected = u16::try_from(next).unwrap_or(0);
                self.picker.dir_held = Some((dir, 0));
                self.picker.moved_this_field = true;
            }
            return;
        }
        if button == Button::B {
            if change.pressed {
                if self.picker.south_armed {
                    let caps = quick_caps(self.keys);
                    self.picker.held_code = caps
                        .get(usize::from(self.picker.selected))
                        .map(|cap| cap.code);
                }
            } else {
                self.picker.south_armed = true;
                self.picker.held_code = None;
            }
            self.picker_keys = self.picker.held_set();
            self.settle();
        }
    }

    /// Once per field at the cut: sample left stick, apply directional repeat,
    /// and sync the picker's held key set.
    fn step_picker_field(
        &mut self,
        held: &BTreeSet<Control>,
        sticks: &Sticks,
        calibrations: &Calibrations,
        controllers: Controllers,
    ) {
        if !self.picker.open {
            return;
        }
        let slot = self.picker_slot;
        let south = Control::Gamepad(slot, Button::B);
        if !held.contains(&south) {
            self.picker.south_armed = true;
            self.picker.held_code = None;
        }
        let [lx, ly, _, _] = sticks.get(usize::from(slot)).copied().unwrap_or_default();
        let shaped = calibrations
            .of(controllers.of(slot), Side::Left)
            .shape([lx, ly], STICK_DEAD_ZONE);
        let prev_stick = self.picker.stick_dir;
        let next_stick = stick_direction(prev_stick, shaped);
        self.picker.stick_dir = next_stick;

        let caps = quick_caps(self.keys);
        if let Some(dir) = next_stick
            && prev_stick != Some(dir)
            && !self.picker.moved_this_field
        {
            let next = move_selection(&caps, usize::from(self.picker.selected), dir);
            self.picker.selected = u16::try_from(next).unwrap_or(0);
            self.picker.dir_held = Some((dir, 0));
            self.picker.moved_this_field = true;
        }

        let dpad_dir = [
            PickerDir::Up,
            PickerDir::Down,
            PickerDir::Left,
            PickerDir::Right,
        ]
        .into_iter()
        .find(|dir| held.contains(&Control::Gamepad(slot, dir.button())));
        let current_dir = dpad_dir.or(next_stick);
        match (current_dir, self.picker.dir_held) {
            (None, _) => self.picker.dir_held = None,
            (Some(dir), Some((held_dir, count))) if dir == held_dir => {
                if !self.picker.moved_this_field {
                    let next_count = count.saturating_add(1);
                    if next_count >= REPEAT_DELAY {
                        let next = move_selection(&caps, usize::from(self.picker.selected), dir);
                        self.picker.selected = u16::try_from(next).unwrap_or(0);
                        self.picker.dir_held = Some((dir, REPEAT_DELAY - REPEAT_EVERY));
                    } else {
                        self.picker.dir_held = Some((dir, next_count));
                    }
                }
            }
            (Some(dir), _) => {
                self.picker.dir_held = Some((dir, 0));
            }
        }
        self.picker.moved_this_field = false;
        self.picker_keys = self.picker.held_set();
        self.settle();
    }

    fn picker_state(&self) -> Option<KeyPickerState> {
        self.picker.open.then_some(KeyPickerState {
            player: self.player,
            path: self.path,
            keys: self.keys,
            selected: self.picker.selected,
            held: self.picker.held_code,
        })
    }

    /// Take the host controls that are held, plus one optional typed key event
    /// for layout-by-character stroke latching (ADR-0067 §4.4, H13–H15).
    /// When `keyboard_quick_only` is set (a bench seat driven only by host
    /// player 2, ADR-0067 §8 B3), host keyboard keys act only on quick keys of
    /// devices that received a bench column.
    fn hear(
        &mut self,
        held: &BTreeSet<Control>,
        typing_held: &BTreeSet<Control>,
        typing: Option<DevicePath>,
        typed: Option<TypedKey>,
        picking: PickingSlots,
        keyboard_quick_only: bool,
    ) {
        let is_target = typing == Some(self.path);
        let any_typing = typing.is_some();
        let character_mode =
            is_target && self.layout == KeyLayout::Character && !self.keys.characters.is_empty();
        if character_mode {
            if let Some(TypedKey {
                control: Control::Key(usage),
                pressed,
                character,
            }) = typed
            {
                self.strokes.retain(|&(held_usage, _)| held_usage != usage);
                if pressed
                    && let Some(stroke) = character.and_then(|ch| {
                        self.keys
                            .characters
                            .iter()
                            .find(|stroke| stroke.character == ch)
                            .copied()
                    })
                {
                    self.strokes.push((usage, stroke));
                    // A new stroke owns the guest's modifiers (H14): drop any
                    // expiring tap hold on another modifier so it cannot leak.
                    for key in self.keys.keys {
                        if key.modifier && Some(key.code) != stroke.with {
                            self.left.remove(&key.code);
                        }
                    }
                }
            }
        } else {
            self.strokes.clear();
        }

        let has_strokes = character_mode && !self.strokes.is_empty();
        let mut host = self
            .keys
            .keys
            .iter()
            .zip(&self.lines)
            .filter(|(key, line)| {
                line.iter().any(|control| {
                    if let Control::Key(usage) = *control {
                        if is_target {
                            // In character mode the host's Shift is never passed
                            // along, and active strokes own their physical keys
                            // and guest modifiers (ADR-0067 §4.4, H13–H14).
                            if (character_mode && matches!(usage, 0xe1 | 0xe5))
                                || (has_strokes
                                    && (key.modifier
                                        || self.strokes.iter().any(|&(u, _)| u == usage)))
                            {
                                false
                            } else {
                                typing_held.contains(control)
                            }
                        } else if !any_typing
                            && key.quick
                            && (!keyboard_quick_only || self.columns != [false, false])
                        {
                            held.contains(control)
                        } else {
                            false
                        }
                    } else if control.slot().is_some_and(|slot| picking.contains(slot)) {
                        false
                    } else {
                        held.contains(control)
                    }
                })
            })
            .fold(KeySet::EMPTY, |set, (key, _)| set.with(key.code));
        if has_strokes {
            for &(_, stroke) in &self.strokes {
                host = host.with(stroke.code);
            }
            if let Some(&(_, last)) = self.strokes.last()
                && let Some(modifier) = last.with
            {
                host = host.with(modifier);
            }
        }
        self.host = host;
        self.settle();
    }

    /// Note what went up and down since the last call.
    fn settle(&mut self) {
        let level = union(union(self.host, self.panel), self.picker_keys);
        // Releases first, then presses, both in declaration order.
        for down in [false, true] {
            for key in self.keys.keys {
                if level.contains(key.code) != down || self.level.contains(key.code) == down {
                    continue;
                }
                if self.keys.serial {
                    self.waiting.push_back((key.code, down));
                } else if down {
                    self.left.insert(key.code, self.keys.tap);
                }
            }
        }
        self.level = level;
    }

    /// Send the keys that are held now, and forget what is over.
    fn restart(&mut self) {
        self.picker.close();
        self.picker_keys = KeySet::EMPTY;
        self.level = union(self.host, self.panel);
        self.accepted = false;
        self.left.clear();
        self.waiting.clear();
        self.out = self.level;
    }

    /// The bench released this device's keys directly on a change of route
    /// (ADR-0067 §8 B5). Match the machine's empty key set while keeping any
    /// panel keys pending until the next turn.
    fn route_released(&mut self) {
        self.strokes.clear();
        self.left.clear();
        self.waiting.clear();
        self.picker.close();
        self.picker_keys = KeySet::EMPTY;
        self.host = KeySet::EMPTY;
        self.level = self.panel;
        self.out = KeySet::EMPTY;
        self.accepted = self.panel == KeySet::EMPTY;
    }

    /// The transition a serial device gets next. A release waits for the end
    /// of its press.
    fn next(&self) -> Option<(u8, bool)> {
        self.waiting
            .front()
            .copied()
            .filter(|(code, down)| *down || !self.left.contains_key(code))
    }

    fn send(
        &mut self,
        cut: Time,
        start: &mut StartKeys,
        push: &mut impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if self.waiting.len() > WAITING {
            self.restart();
        }
        let step = if self.accepted { self.next() } else { None };
        let down = if self.keys.serial {
            match step {
                Some((code, true)) => self.out.with(code),
                Some((code, false)) => self.out.without(code),
                None => self.out,
            }
        } else {
            self.left
                .keys()
                .fold(self.level, |set, &code| set.with(code))
        };
        if !self.accepted || down != self.out {
            push(HostEvent {
                at: Some(cut),
                kind: HostEventKind::Keys {
                    path: self.path,
                    down,
                },
            })?;
            if *start == StartKeys::Waiting
                && down != KeySet::EMPTY
                && self
                    .keys
                    .keys
                    .iter()
                    .any(|key| key.hint.starts() && down.contains(key.code))
            {
                *start = StartKeys::Pressed;
            }
        }
        self.accepted = true;
        self.out = down;
        if let Some((code, pressed)) = step {
            self.waiting.pop_front();
            if pressed {
                self.left.insert(code, self.keys.tap);
            }
        }
        self.left.retain(|_, fields| {
            *fields = fields.saturating_sub(1);
            *fields != 0
        });
        Ok(())
    }
}

fn union(a: KeySet, b: KeySet) -> KeySet {
    KeySet(std::array::from_fn(|word| a.0[word] | b.0[word]))
}

/// The host controls of a key that the player did not bind.
fn default_controls(key: &KeySpec, player: u8, columns: [bool; 2]) -> Vec<Control> {
    let button = key
        .hint
        .pad()
        .and_then(|id| HOST_BUTTONS.get(usize::from(id)));
    columns
        .into_iter()
        .zip(key.usage)
        .filter(|&(plays, usage)| plays && usage != 0)
        .map(|(_, usage)| Control::Key(usage))
        .chain(button.map(|&button| Control::Gamepad(player, button)))
        .collect()
}

/// The default sources of the keys of the device at `path`, in declaration
/// order. Non-quick keys keep both of their host keys so a keyboard's mapping
/// page shows its default layout (ADR-0067 §7).
pub(super) fn defaults(
    seen: &[Declared],
    path: DevicePath,
    older: &[super::Binding],
) -> Vec<Vec<HostSource>> {
    let players = super::key_players(seen, older);
    let ranks = super::key_column_ranks(seen, older);
    let keyed: Vec<_> = seen
        .iter()
        .zip(players)
        .zip(ranks)
        .filter_map(|((seen, player), rank)| Some((seen.path, (seen.keys?, player, rank))))
        .collect();
    let devices: Vec<_> = keyed
        .iter()
        .map(|&(_, (keys, _, rank))| (keys, rank))
        .collect();
    let Some((&(_, (keys, player, _)), columns)) = keyed
        .iter()
        .zip(columns(&devices))
        .find(|((at, _), _)| *at == path)
    else {
        return Vec::new();
    };
    keys.keys
        .iter()
        .map(|key| {
            let key_columns = if key.quick { columns } else { [true, true] };
            default_controls(key, player, key_columns)
                .into_iter()
                .map(HostSource::Control)
                .collect()
        })
        .collect()
}

/// The columns of default host keys that play each device.
fn columns(devices: &[(&'static DeviceKeys, u8)]) -> Vec<[bool; 2]> {
    let mut quick: Vec<_> = (0..devices.len())
        .filter(|&index| devices[index].0.keys.iter().any(|key| key.quick))
        .collect();
    quick.sort_by_key(|&index| devices[index].1);
    (0..devices.len())
        .map(|index| {
            if quick == [index] {
                [true; 2]
            } else {
                [0, 1].map(|column| quick.get(column) == Some(&index))
            }
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub(super) struct State {
    devices: Vec<Device>,
    /// Per-device §4.3 column overrides supplied by the bench (ADR-0067 §8 B3).
    columns_override: Option<BTreeMap<DevicePath, [bool; 2]>>,
}

impl State {
    pub(super) fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// Whether any observed declared device has a non-quick key (a keyboard,
    /// ADR-0067 §4.2 H4 / §8 B1).
    pub(super) fn has_keyboard(&self) -> bool {
        self.devices
            .iter()
            .any(|device| device.keys.keys.iter().any(|key| !key.quick))
    }

    /// Resolve a host typing target to a declared keyboard path on this seat.
    pub(super) fn typing_path(&self, requested: DevicePath) -> Option<DevicePath> {
        let mut keyboards = self
            .devices
            .iter()
            .filter(|device| device.keys.keys.iter().any(|key| !key.quick))
            .map(|device| device.path);
        let first = keyboards.next()?;
        if first == requested || keyboards.any(|path| path == requested) {
            Some(requested)
        } else {
            Some(first)
        }
    }

    /// Apply bench-wide §4.3 default-key columns (ADR-0067 §8 B3).
    pub(super) fn set_columns_override(
        &mut self,
        overrides: BTreeMap<DevicePath, [bool; 2]>,
        bindings: &DeclaredBindings,
    ) {
        if self.columns_override.as_ref() == Some(&overrides) {
            return;
        }
        for device in &mut self.devices {
            let next = overrides.get(&device.path).copied().unwrap_or([false; 2]);
            if device.columns != next {
                device.columns = next;
                device.bind(bindings);
            }
        }
        self.columns_override = Some(overrides);
    }

    pub(super) fn route_released_port(&mut self, port: u8) {
        let target = u32::from(port);
        for device in &mut self.devices {
            if device.path.port == target && device.path.port != DevicePath::CONSOLE.port {
                device.route_released();
            }
        }
    }

    pub(super) fn route_released_console(&mut self) {
        for device in &mut self.devices {
            if device.path.port == DevicePath::CONSOLE.port {
                device.route_released();
            }
        }
    }

    pub(super) fn picking_slots(
        &self,
        held: &BTreeSet<Control>,
        typing_active: bool,
    ) -> PickingSlots {
        let mut slots = PickingSlots::default();
        for device in &self.devices {
            if let Some(slot) = device.picker_active(held, typing_active) {
                slots.insert(slot);
            }
        }
        slots
    }

    pub(super) fn key_pickers(&self) -> KeyPickers {
        let mut out = KeyPickers::default();
        let mut next = 0;
        for device in &self.devices {
            if let Some(state) = device.picker_state()
                && next < KeyPickers::SLOTS
            {
                out.0[next] = Some(state);
                next += 1;
            }
        }
        out
    }

    pub(super) fn bind_pickers(&mut self, bindings: &DeclaredBindings, slots: &[(u8, bool)]) {
        for (device, &(slot, r3_used)) in self.devices.iter_mut().zip(slots) {
            device.bind_picker(bindings, slot, r3_used);
        }
    }

    pub(super) fn uses_control(&self, target: Control) -> bool {
        self.devices
            .iter()
            .flat_map(|device| device.lines.iter().flatten())
            .any(|&control| control == target)
    }

    /// First host controller slot referenced by resolved key bindings at `path`.
    pub(super) fn controller(&self, path: DevicePath) -> Option<u8> {
        self.devices
            .iter()
            .find(|device| device.path == path)
            .and_then(|device| device.lines.iter().flatten().find_map(|c| c.slot()))
    }

    pub(super) fn device_players(&self) -> Vec<(DevicePath, u8)> {
        self.devices
            .iter()
            .map(|device| (device.path, device.player))
            .collect()
    }

    pub(super) fn bind(&mut self, bindings: &DeclaredBindings) -> bool {
        let mut layout_changed = false;
        for device in &mut self.devices {
            layout_changed |= device.bind(bindings);
        }
        layout_changed
    }

    pub(super) fn loaded(&mut self) {
        for device in &mut self.devices {
            device.restart();
        }
    }

    pub(super) fn follow_older(&mut self, older: &[super::Binding], bindings: &DeclaredBindings) {
        if older.is_empty() {
            return;
        }
        for device in &mut self.devices {
            if !device.follows_older {
                continue;
            }
            let next = super::older_key_slot(device.path, older);
            if device.player != next {
                device.player = next;
                device.bind(bindings);
            }
        }
    }

    pub(super) fn observe(
        &mut self,
        seen: &[Declared],
        players: &[u8],
        ranks: &[u8],
        bindings: &DeclaredBindings,
    ) {
        let mut keyed = Vec::new();
        for ((seen, &player), &rank) in seen.iter().zip(players).zip(ranks) {
            if let Some(keys) = seen.keys {
                let follows_older = seen.controls.is_none() && seen.path != DevicePath::CONSOLE;
                keyed.push((seen.path, keys, player, rank, follows_older));
            }
        }
        let col_input: Vec<_> = keyed
            .iter()
            .map(|&(_, keys, _, rank, _)| (keys, rank))
            .collect();
        let columns = match &self.columns_override {
            Some(map) => keyed
                .iter()
                .map(|(path, ..)| map.get(path).copied().unwrap_or([false; 2]))
                .collect(),
            None => columns(&col_input),
        };
        let same = self.devices.len() == keyed.len()
            && self.devices.iter().zip(&keyed).zip(&columns).all(
                |((device, &(path, keys, player, _, follows_older)), columns)| {
                    device.path == path
                        && device.keys == keys
                        && device.player == player
                        && device.follows_older == follows_older
                        && device.columns == *columns
                },
            );
        if same {
            return;
        }
        let mut old = std::mem::take(&mut self.devices);
        for ((path, keys, player, _, follows_older), columns) in keyed.into_iter().zip(columns) {
            let mut device = old
                .iter()
                .position(|device| device.path == path && device.keys == keys)
                .map_or_else(|| Device::new(path, keys), |index| old.swap_remove(index));
            if device.player != player {
                // What the other player held or typed is not this player's.
                device = Device {
                    panel: device.panel,
                    ..Device::new(path, keys)
                };
            }
            device.player = player;
            device.follows_older = follows_older;
            device.columns = columns;
            device.bind(bindings);
            self.devices.push(device);
        }
    }
}

impl Input {
    /// The keys that the panel of one device holds, until the next call for
    /// it. A path without keys and an undeclared code do nothing.
    pub(crate) fn set_panel_keys(&mut self, path: DevicePath, down: KeySet) {
        let mut devices = self.declared.keys.devices.iter_mut();
        if let Some(device) = devices.find(|device| device.path == path) {
            device.panel = device
                .keys
                .keys
                .iter()
                .filter(|key| down.contains(key.code))
                .fold(KeySet::EMPTY, |set, key| set.with(key.code));
            device.settle();
        }
    }

    /// Send the keys of a field. `held` is what the host held before it, and
    /// `changes` is what the field's poll gave.
    pub(in super::super) fn latch_keys(
        &mut self,
        mut held: BTreeSet<Control>,
        changes: &[ControlChange],
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        let previous_typing = self.typing_path;
        let typing = self.provider.typing_target();
        if self.typing_path != typing {
            self.typing_pressed.clear();
            for device in &mut self.declared.keys.devices {
                device.strokes.clear();
            }
            if typing.is_none() {
                self.provider.keyboard_typed(256, &mut |_| {});
            }
            self.typing_path = typing;
        }
        let mut typing_changes = Vec::new();
        if typing.is_some() {
            self.provider
                .keyboard_typed(256, &mut |change| typing_changes.push(change));
        }
        let typing_active = typing.is_some();
        let prev_typing_active = previous_typing.is_some();
        let quick_only = self.keyboard_quick_only;
        let pre_picking = self
            .declared
            .keys
            .picking_slots(&held, prev_typing_active || quick_only);
        let sticks = self.provider.sticks();
        let mut result = Ok(());
        // Sample the pre-change held level under `previous_typing` so a key
        // silenced during typing mode and released on the exit field never
        // registers a phantom press on another device.
        for device in &mut self.declared.keys.devices {
            device.hear(
                &held,
                &self.typing_pressed,
                previous_typing,
                None,
                pre_picking,
                quick_only,
            );
        }
        for &change in changes {
            apply_change(&mut held, change);
            let picking = self
                .declared
                .keys
                .picking_slots(&held, typing_active || quick_only);
            for device in &mut self.declared.keys.devices {
                device.step_picker_edge(&held, change, typing_active || quick_only);
                device.hear(
                    &held,
                    &self.typing_pressed,
                    typing,
                    None,
                    picking,
                    quick_only,
                );
            }
        }
        let picking = self
            .declared
            .keys
            .picking_slots(&held, typing_active || quick_only);
        if changes.is_empty() {
            for device in &mut self.declared.keys.devices {
                device.sync_picker(&held, typing_active || quick_only);
                if previous_typing != typing || device.picker.open {
                    device.hear(
                        &held,
                        &self.typing_pressed,
                        typing,
                        None,
                        picking,
                        quick_only,
                    );
                }
            }
        }
        for device in &mut self.declared.keys.devices {
            device.step_picker_field(
                &held,
                &sticks,
                &self.declared.bindings.calibrations,
                self.declared.controllers,
            );
        }
        for &change in &typing_changes {
            apply_change(&mut self.typing_pressed, change.edge());
            for device in &mut self.declared.keys.devices {
                device.hear(
                    &held,
                    &self.typing_pressed,
                    typing,
                    Some(change),
                    picking,
                    quick_only,
                );
            }
        }
        for device in &mut self.declared.keys.devices {
            result = result.and(device.send(cut, &mut self.start_keys, &mut push));
        }
        result
    }
}

#[cfg(test)]
mod tests;
