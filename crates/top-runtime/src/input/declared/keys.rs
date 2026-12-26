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

use top_host_api::{DeviceKeys, DevicePath, EventError, HostEvent, HostEventKind, KeySet, Time};
use top_host_api::{controls::Hint, keys::KeySpec};

use super::super::{Control, ControlChange, HOST_BUTTONS, Input, apply_change};
use super::{Declared, DeclaredBindings, HostSource, players, row_key};

/// Transitions that wait for one serial device.
const WAITING: usize = 64;

#[derive(Clone, Debug)]
struct Device {
    path: DevicePath,
    keys: &'static DeviceKeys,
    player: u8,
    /// The columns of default host keys that play it.
    columns: [bool; 2],
    /// The host controls of each key, in declaration order.
    lines: Vec<Vec<Control>>,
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
            columns: [false; 2],
            lines: Vec::new(),
            host: KeySet::EMPTY,
            panel: KeySet::EMPTY,
            level: KeySet::EMPTY,
            left: BTreeMap::new(),
            waiting: VecDeque::new(),
            out: KeySet::EMPTY,
            accepted: false,
        }
    }

    fn bind(&mut self, bindings: &DeclaredBindings) {
        self.lines = self
            .keys
            .keys
            .iter()
            .map(|key| {
                let stored = bindings
                    .rows
                    .get(&row_key(self.path, self.keys.key, key.key));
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
                        [true, false]
                    };
                    default_controls(key, self.player, key_columns)
                }
            })
            .collect();
    }

    /// Take the host controls that are held.
    fn hear(
        &mut self,
        held: &BTreeSet<Control>,
        typing_held: &BTreeSet<Control>,
        typing: Option<DevicePath>,
    ) {
        let is_target = typing == Some(self.path);
        let any_typing = typing.is_some();
        self.host = self
            .keys
            .keys
            .iter()
            .zip(&self.lines)
            .filter(|(key, line)| {
                line.iter().any(|control| {
                    if control.is_key() {
                        if is_target {
                            typing_held.contains(control)
                        } else if !any_typing && key.quick {
                            held.contains(control)
                        } else {
                            false
                        }
                    } else {
                        held.contains(control)
                    }
                })
            })
            .fold(KeySet::EMPTY, |set, (key, _)| set.with(key.code));
        self.settle();
    }

    /// Note what went up and down since the last call.
    fn settle(&mut self) {
        let level = union(self.host, self.panel);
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
        self.accepted = false;
        self.left.clear();
        self.waiting.clear();
        self.out = self.level;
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
    let button = match key.hint {
        Hint::Pad(id) => HOST_BUTTONS.get(usize::from(id)),
        _ => None,
    };
    columns
        .into_iter()
        .zip(key.usage)
        .filter(|&(plays, usage)| plays && usage != 0)
        .map(|(_, usage)| Control::Key(usage))
        .chain(button.map(|&button| Control::Gamepad(player, button)))
        .collect()
}

/// The default sources of the keys of the device at `path`, in declaration
/// order. Non-quick keys keep their first host key so a keyboard's mapping page
/// shows its default layout (ADR-0067 §7).
pub(super) fn defaults(seen: &[Declared], path: DevicePath) -> Vec<Vec<HostSource>> {
    let keyed: Vec<_> = seen
        .iter()
        .zip(players(seen))
        .filter_map(|(seen, player)| Some((seen.path, (seen.keys?, player))))
        .collect();
    let devices: Vec<_> = keyed.iter().map(|&(_, device)| device).collect();
    let Some((&(_, (keys, player)), columns)) = keyed
        .iter()
        .zip(columns(&devices))
        .find(|((at, _), _)| *at == path)
    else {
        return Vec::new();
    };
    keys.keys
        .iter()
        .map(|key| {
            let key_columns = if key.quick { columns } else { [true, false] };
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
}

impl State {
    pub(super) fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    pub(super) fn bind(&mut self, bindings: &DeclaredBindings) {
        for device in &mut self.devices {
            device.bind(bindings);
        }
    }

    pub(super) fn loaded(&mut self) {
        for device in &mut self.devices {
            device.restart();
        }
    }

    pub(super) fn observe(
        &mut self,
        seen: &[Declared],
        players: &[u8],
        bindings: &DeclaredBindings,
    ) {
        let (paths, seen): (Vec<_>, Vec<_>) = seen
            .iter()
            .zip(players)
            .filter_map(|(seen, &player)| Some((seen.path, (seen.keys?, player))))
            .unzip();
        let columns = columns(&seen);
        let same = self.devices.len() == seen.len()
            && self
                .devices
                .iter()
                .zip(&paths)
                .zip(&seen)
                .zip(&columns)
                .all(|(((device, path), &(keys, player)), columns)| {
                    device.path == *path
                        && device.keys == keys
                        && device.player == player
                        && device.columns == *columns
                });
        if same {
            return;
        }
        let mut old = std::mem::take(&mut self.devices);
        for ((path, (keys, player)), columns) in paths.into_iter().zip(seen).zip(columns) {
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
            if typing.is_none() {
                self.provider.keyboard(256, &mut |_| {});
            }
            self.typing_path = typing;
        }
        let mut typing_changes = Vec::new();
        if typing.is_some() {
            self.provider
                .keyboard(256, &mut |change| typing_changes.push(change));
        }
        let mut result = Ok(());
        // Sample the pre-change held level under `previous_typing` so a key
        // silenced during typing mode and released on the exit field never
        // registers a phantom press on another device.
        for device in &mut self.declared.keys.devices {
            device.hear(&held, &self.typing_pressed, previous_typing);
        }
        for &change in changes {
            apply_change(&mut held, change);
            for device in &mut self.declared.keys.devices {
                device.hear(&held, &self.typing_pressed, typing);
            }
        }
        if previous_typing != typing && changes.is_empty() {
            for device in &mut self.declared.keys.devices {
                device.hear(&held, &self.typing_pressed, typing);
            }
        }
        for &change in &typing_changes {
            apply_change(&mut self.typing_pressed, change);
            for device in &mut self.declared.keys.devices {
                device.hear(&held, &self.typing_pressed, typing);
            }
        }
        for device in &mut self.declared.keys.devices {
            result = result.and(device.send(cut, &mut push));
        }
        result
    }
}

#[cfg(test)]
mod tests;
