// SPDX-License-Identifier: MPL-2.0
//! What the mapping page shows and changes of a declared control
//! (ADR-0065 §11).
//!
//! # Rules
//!
//! 1. A control has one row for each way that it moves. A button has one, a
//!    pedal has one, a stick axis and a knob have two. A pointer has none: the
//!    mouse and the finger drive it.
//! 2. A key takes the place of the keys of its row, and a pad button that of
//!    the pad buttons. The rest of the row stays.
//! 3. A stick drives both ways of an axis. The way it is pushed for a row is
//!    the way that row goes, so an axis can be inverted by pushing the other
//!    way. It takes the place of other sticks and triggers, and it keeps
//!    their dead zone, sensitivity and turn.
//! 4. A trigger drives one way, so two triggers can share an axis. For a
//!    button it is the pad button L2 or R2.
//! 5. An adjustment is of the control, not of one source: it goes to all of
//!    them, and their sensitivities keep their ratio. A plain key or button becomes a pair with one half when it needs a
//!    speed or the other direction.

use std::collections::BTreeSet;

use super::{
    Axis, AxisBinding, AxisSource, Binding, Button, Control, ControlKind, Controllers, Declared,
    DeclaredBindings, DeviceControls, DevicePath, Host, HostSource, Probe, Reading, Rest, Side,
    Sticks, Triggers, defaults, first_of_kind, players,
};
use crate::family::DeviceDecl;
use top_host_api::{TrackballInput, controls::ControlSpec};

/// Travel that a stick or a trigger must have to be the answer to a row.
const FAR: i32 = i16::MAX as i32 * 6 / 10;
/// How much of it must be new since the row began to wait.
const MOVED: i32 = i16::MAX as i32 * 4 / 10;

/// The end of its range that a row moves a control towards. A button only has
/// the high one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Way {
    Low,
    High,
}

/// One host control, in the direction that a row uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostMove {
    Control(Control),
    Stick {
        slot: u8,
        stick: Side,
        axis: Axis,
        /// Right or down.
        positive: bool,
    },
    Trigger {
        slot: u8,
        side: Side,
    },
    Mouse {
        axis: Axis,
        positive: bool,
    },
    /// The light under the pointer.
    PointerLight,
    /// The main button of the pointer.
    PointerPress,
}

/// The ways that a control moves.
#[must_use]
pub fn ways(kind: ControlKind) -> &'static [Way] {
    match kind {
        ControlKind::Action { .. } => &[Way::High],
        ControlKind::Absolute {
            low,
            rest: Rest::Springs(rest),
            ..
        } if rest == low => &[Way::High],
        ControlKind::Absolute {
            high,
            rest: Rest::Springs(rest),
            ..
        } if rest == high => &[Way::Low],
        ControlKind::Absolute { .. } | ControlKind::Relative { .. } => &[Way::Low, Way::High],
        ControlKind::Pointer { .. } => &[],
    }
}

/// The page's rows for a device, in declaration order. The number is the place
/// of the control in the declaration.
pub fn rows(
    controls: &'static DeviceControls,
) -> impl Iterator<Item = (usize, &'static ControlSpec, Way)> {
    controls
        .controls
        .iter()
        .enumerate()
        .flat_map(|(place, control)| {
            ways(control.kind)
                .iter()
                .map(move |&way| (place, control, way))
        })
}

/// The devices of `plugged` in the order in which a session's are found.
fn found(plugged: &[(DevicePath, &DeviceDecl)]) -> Vec<Declared> {
    let mut devices: Vec<_> = plugged
        .iter()
        .filter(|(_, device)| device.controls.is_some() || device.keys.is_some())
        .map(|&(path, device)| Declared {
            path,
            controls: device.controls,
            hints: None,
            keys: device.keys,
            state: None,
        })
        .collect();
    devices.sort_by_key(|device| {
        (
            device.path.port != DevicePath::CONSOLE.port,
            device.path.port,
            device.path.sockets,
        )
    });
    devices
}

/// The default sources of each key of the device at `path`, as
/// [`default_sources`] has those of its controls.
#[must_use]
pub fn default_key_sources(
    plugged: &[(DevicePath, &DeviceDecl)],
    path: DevicePath,
    older: &[Binding],
) -> Vec<Vec<HostSource>> {
    super::keys::defaults(&found(plugged), path, older)
}

/// The default key-picker button for the device at `path` (ADR-0067 §5.3):
/// `R3` on that player's controller when no control of that player uses `R3`,
/// and otherwise `None`. Always `None` when the device has no quick keys.
#[must_use]
pub fn default_picker(
    plugged: &[(DevicePath, &DeviceDecl)],
    path: DevicePath,
    older: &[Binding],
    bindings: &DeclaredBindings,
) -> Option<Control> {
    let devices = found(plugged);
    let players = super::key_players(&devices, older);
    let (target, &player) = devices
        .iter()
        .zip(&players)
        .find(|(device, _)| device.path == path)?;
    let keys = target.keys?;
    if !keys.keys.iter().any(|key| key.quick) {
        return None;
    }
    let resolved_controls = |device: &Declared, player: u8| -> Vec<Vec<HostSource>> {
        let Some(controls) = device.controls else {
            return Vec::new();
        };
        let defaults = defaults(
            device.path,
            controls,
            device.keys,
            player,
            first_of_kind(&devices, device),
            older,
        );
        controls
            .controls
            .iter()
            .zip(defaults)
            .map(|(control, default)| {
                bindings
                    .row(device.path, controls.key, control.key)
                    .map_or(default, <[HostSource]>::to_vec)
            })
            .collect()
    };
    let resolved_keys = |device: &Declared| -> Vec<Vec<HostSource>> {
        let Some(keys) = device.keys else {
            return Vec::new();
        };
        let key_defaults = super::keys::defaults(&devices, device.path, older);
        keys.keys
            .iter()
            .zip(key_defaults)
            .map(|(key, default)| {
                bindings
                    .row(device.path, keys.key, key.key)
                    .map_or(default, <[HostSource]>::to_vec)
            })
            .collect()
    };
    let slot = resolved_controls(target, player)
        .iter()
        .flatten()
        .find_map(|source| source.slot())
        .or_else(|| {
            resolved_keys(target)
                .iter()
                .flatten()
                .find_map(|source| source.slot())
        })
        .unwrap_or(player);
    let r3 = Control::Gamepad(slot, Button::R3);
    let r3_used = older.iter().any(|binding| binding.control == r3)
        || devices.iter().zip(&players).any(|(device, &p)| {
            resolved_controls(device, p)
                .into_iter()
                .flatten()
                .any(|source| source.uses(r3))
                || resolved_keys(device)
                    .into_iter()
                    .flatten()
                    .any(|source| source.uses(r3))
        });
    (!r3_used).then_some(r3)
}

/// The default sources of each control of the device at `path`, when `plugged`
/// are the devices of the machine and `older` is the family's older binding
/// table. Empty for a path that declares no controls.
#[must_use]
pub fn default_sources(
    plugged: &[(DevicePath, &DeviceDecl)],
    path: DevicePath,
    older: &[Binding],
) -> Vec<Vec<HostSource>> {
    let devices = found(plugged);
    devices
        .iter()
        .zip(players(&devices))
        .find(|(device, _)| device.path == path)
        .and_then(|(device, player)| {
            Some(defaults(
                path,
                device.controls?,
                device.keys,
                player,
                first_of_kind(&devices, device),
                older,
            ))
        })
        .unwrap_or_default()
}

/// What moves a control this way.
#[must_use]
pub fn moves(sources: &[HostSource], way: Way) -> Vec<HostMove> {
    let high = way == Way::High;
    sources
        .iter()
        .filter_map(|source| {
            let binding = match *source {
                HostSource::Control(control) => {
                    return high.then_some(HostMove::Control(control));
                }
                HostSource::Axis(binding) => binding,
            };
            let positive = high != binding.invert;
            match binding.source {
                AxisSource::None | AxisSource::MouseButton(_) => None,
                AxisSource::Stick { slot, stick, axis } => Some(HostMove::Stick {
                    slot,
                    stick,
                    axis,
                    positive,
                }),
                AxisSource::Trigger { slot, side } => {
                    positive.then_some(HostMove::Trigger { slot, side })
                }
                AxisSource::Mouse(axis) => Some(HostMove::Mouse { axis, positive }),
                AxisSource::PointerLight => positive.then_some(HostMove::PointerLight),
                AxisSource::PointerPress => positive.then_some(HostMove::PointerPress),
                AxisSource::Controls { low, high } => {
                    if positive { high } else { low }.map(HostMove::Control)
                }
            }
        })
        .collect()
}

/// Take from a row the controls that `gone` names, and pairs left empty.
fn drop_controls(row: &mut Vec<HostSource>, way: Way, gone: impl Fn(Control) -> bool) {
    row.retain_mut(|source| match source {
        HostSource::Control(control) => way == Way::Low || !gone(*control),
        HostSource::Axis(AxisBinding {
            source: AxisSource::Controls { low, high },
            invert,
            ..
        }) => {
            let half = if (way == Way::High) == *invert {
                &mut *low
            } else {
                &mut *high
            };
            if half.is_some_and(&gone) {
                *half = None;
            }
            low.is_some() || high.is_some()
        }
        HostSource::Axis(_) => true,
    });
}

/// Leave one way of a control without a source. A stick or a mouse drives both
/// ways, so it goes from both.
pub fn clear(row: &mut Vec<HostSource>, way: Way) {
    drop_controls(row, way, |_| true);
    row.retain(|source| match source {
        HostSource::Axis(binding) => match binding.source {
            AxisSource::Controls { .. } => true,
            AxisSource::Trigger { .. } | AxisSource::PointerLight | AxisSource::PointerPress => {
                (way == Way::High) == binding.invert
            }
            AxisSource::None
            | AxisSource::Stick { .. }
            | AxisSource::Mouse(_)
            | AxisSource::MouseButton(_) => false,
        },
        HostSource::Control(_) => true,
    });
}

/// Give a host control to one way of a control.
pub fn assign(row: &mut Vec<HostSource>, kind: ControlKind, way: Way, by: HostMove) {
    let action = matches!(kind, ControlKind::Action { .. });
    let high = way == Way::High;
    let analog = |source: &HostSource| has_analog(std::slice::from_ref(source));
    let (source, positive) = match by {
        HostMove::Trigger { slot, side } if action => {
            let button = match side {
                Side::Left => Button::L2,
                Side::Right => Button::R2,
            };
            assign(
                row,
                kind,
                way,
                HostMove::Control(Control::Gamepad(slot, button)),
            );
            return;
        }
        HostMove::Control(control) => {
            drop_controls(row, way, |old| old.is_key() == control.is_key());
            if action {
                if !control.is_key() {
                    row.retain(|source| !analog(source));
                }
                row.push(HostSource::Control(control));
            } else {
                pair(row, high, control);
            }
            return;
        }
        HostMove::Stick {
            slot,
            stick,
            axis,
            positive,
        } => (AxisSource::Stick { slot, stick, axis }, positive),
        HostMove::Trigger { slot, side } => (AxisSource::Trigger { slot, side }, true),
        HostMove::Mouse { axis, positive } => (AxisSource::Mouse(axis), positive),
        HostMove::PointerLight => (AxisSource::PointerLight, true),
        HostMove::PointerPress => (AxisSource::PointerPress, true),
    };
    if action {
        drop_controls(row, way, |old| !old.is_key());
    }
    let mut old = None;
    row.retain(|other| {
        let HostSource::Axis(binding) = other else {
            return true;
        };
        let replaced = match by {
            HostMove::Mouse { .. } => matches!(binding.source, AxisSource::Mouse(_)),
            HostMove::PointerLight | HostMove::PointerPress => binding.source == source,
            // The trigger of the other way stays.
            HostMove::Trigger { .. } if matches!(binding.source, AxisSource::Trigger { .. }) => {
                binding.invert != high
            }
            _ => analog(other),
        };
        if replaced {
            old.get_or_insert(*binding);
        }
        !replaced
    });
    row.push(HostSource::Axis(AxisBinding {
        source,
        invert: positive != high,
        ..old.unwrap_or_default()
    }));
}

/// Put a control in the empty half of a pair of its own kind, or in a new pair.
fn pair(row: &mut Vec<HostSource>, high_way: bool, control: Control) {
    for source in row.iter_mut() {
        if let HostSource::Axis(AxisBinding {
            source: AxisSource::Controls { low, high },
            invert,
            ..
        }) = source
        {
            let (half, other) = if high_way == *invert {
                (low, high)
            } else {
                (high, low)
            };
            if half.is_none() && other.is_some_and(|other| other.is_key() == control.is_key()) {
                *half = Some(control);
                return;
            }
        }
    }
    let (low, high) = if high_way {
        (None, Some(control))
    } else {
        (Some(control), None)
    };
    row.push(HostSource::Axis(AxisSource::Controls { low, high }.into()));
}

/// How the sources of a control move it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Adjustment {
    /// Percent of travel.
    pub dead_zone: u8,
    /// Percent; 100 is the declared scale.
    pub sensitivity: u16,
    /// A stick turns the control instead of placing it.
    pub turn: bool,
}

/// The adjustment of a row: that of its first stick or trigger, else of its
/// first pair or mouse.
#[must_use]
pub fn adjustment(row: &[HostSource]) -> Adjustment {
    let axes = || {
        row.iter().filter_map(|source| match source {
            HostSource::Axis(binding) => Some(binding),
            HostSource::Control(_) => None,
        })
    };
    let binding = axes()
        .find(|binding| analog(binding))
        .or_else(|| axes().next())
        .copied()
        .unwrap_or_default();
    Adjustment {
        dead_zone: binding.dead_zone,
        sensitivity: binding.sensitivity,
        turn: binding.turn,
    }
}

const fn analog(binding: &AxisBinding) -> bool {
    matches!(
        binding.source,
        AxisSource::Stick { .. } | AxisSource::Trigger { .. }
    )
}

/// Whether a stick or a trigger drives the row, so that a dead zone matters.
#[must_use]
pub fn has_analog(row: &[HostSource]) -> bool {
    row.iter()
        .any(|source| matches!(source, HostSource::Axis(binding) if analog(binding)))
}

/// The first stick of a row, by controller and side.
#[must_use]
pub fn stick(row: &[HostSource]) -> Option<(u8, Side)> {
    row.iter().find_map(|source| match source {
        HostSource::Axis(AxisBinding {
            source: AxisSource::Stick { slot, stick, .. },
            ..
        }) => Some((*slot, *stick)),
        _ => None,
    })
}

/// A plain key or button of an axis as a pair, which can be adjusted.
fn pairs(row: &mut [HostSource]) {
    for source in row {
        if let HostSource::Control(control) = *source {
            let high = Some(control);
            *source = HostSource::Axis(AxisSource::Controls { low: None, high }.into());
        }
    }
}

/// Give an axis this adjustment. The dead zone and the turn are the same for
/// every source. The sensitivity is that of [`adjustment`], and the other
/// sources keep their ratio to it.
pub fn adjust(row: &mut [HostSource], to: Adjustment) {
    let from = u32::from(adjustment(row).sensitivity);
    if to.sensitivity != 100 {
        pairs(row);
    }
    for source in row {
        if let HostSource::Axis(binding) = source {
            binding.dead_zone = to.dead_zone;
            let old = u32::from(binding.sensitivity);
            binding.sensitivity = if from == 0 || old == from {
                to.sensitivity
            } else {
                let kept = (old * u32::from(to.sensitivity) + from / 2) / from;
                u16::try_from(kept).unwrap_or(u16::MAX).max(1)
            };
            binding.turn = to.turn;
        }
    }
}

/// Exchange the two ways of an axis.
pub fn reverse(row: &mut [HostSource]) {
    pairs(row);
    for source in row {
        if let HostSource::Axis(binding) = source {
            binding.invert = !binding.invert;
        }
    }
}

/// Where the sticks and the triggers of a row put its control now, from -1 to
/// 1. Keys, buttons, the mouse and the light at the pointer are not looked at.
#[must_use]
pub fn reading(
    row: &[HostSource],
    kind: ControlKind,
    sticks: Sticks,
    triggers: Triggers,
    bindings: &DeclaredBindings,
) -> f64 {
    let none = BTreeSet::new();
    let host = Host {
        pressed: &none,
        edges: &none,
        sticks,
        triggers,
        mouse: TrackballInput::default(),
        probe: Probe::default(),
        calibrations: &bindings.calibrations,
        controllers: Controllers::default(),
        picking: super::PickingSlots::default(),
    };
    let mut furthest = 0.0_f64;
    for source in row {
        let HostSource::Axis(binding) = source else {
            continue;
        };
        let value = match host.read(*source) {
            // As the control takes it: released is one end.
            Reading::Pull(value) if super::stays(kind) => {
                value * 2.0 + if binding.invert { 1.0 } else { -1.0 }
            }
            Reading::Lean(value) | Reading::Pull(value) => value,
            Reading::Held { .. } | Reading::Motion(_) => continue,
        };
        if value.abs() > furthest.abs() {
            furthest = value;
        }
    }
    furthest.clamp(-1.0, 1.0)
}

/// The middle of a control that stays, as its sources reach it.
#[must_use]
pub fn middle(low: i32, high: i32) -> i32 {
    super::quantise(0.0, low, high, Rest::Stays)
}

/// The sticks and triggers past half their travel, for test mode.
#[must_use]
pub fn held(sticks: Sticks, triggers: Triggers) -> Vec<HostMove> {
    const HALF: i32 = i16::MAX as i32 / 2;
    let far = |value: i16| i32::from(value).abs() > HALF;
    let sides = [Side::Left, Side::Right];
    let mut found = Vec::new();
    for (slot, pad) in (0..).zip(sticks) {
        for (stick, pair) in sides.into_iter().zip(pad.chunks_exact(2)) {
            for (axis, &value) in [Axis::X, Axis::Y].into_iter().zip(pair) {
                if far(value) {
                    found.push(HostMove::Stick {
                        slot,
                        stick,
                        axis,
                        positive: value > 0,
                    });
                }
            }
        }
    }
    for (slot, pad) in (0..).zip(triggers) {
        for (side, value) in sides.into_iter().zip(pad) {
            if far(value) {
                found.push(HostMove::Trigger { slot, side });
            }
        }
    }
    found
}

impl HostSource {
    /// The controller it reads.
    #[must_use]
    pub fn pad(&self) -> Option<u8> {
        let of = |control: Control| match control {
            Control::Gamepad(slot, _) => Some(slot),
            Control::Key(_) => None,
        };
        match self {
            Self::Control(control) => of(*control),
            Self::Axis(binding) => match binding.source {
                AxisSource::Stick { slot, .. } | AxisSource::Trigger { slot, .. } => Some(slot),
                AxisSource::Controls { low, high } => {
                    low.and_then(of).or_else(|| high.and_then(of))
                }
                AxisSource::None
                | AxisSource::Mouse(_)
                | AxisSource::MouseButton(_)
                | AxisSource::PointerLight
                | AxisSource::PointerPress => None,
            },
        }
    }

    /// Read controller `to` where it read `from`.
    pub fn move_pad(&mut self, from: u8, to: u8) {
        let one = |control: &mut Control| {
            if let Control::Gamepad(slot, _) = control
                && *slot == from
            {
                *slot = to;
            }
        };
        match self {
            Self::Control(control) => one(control),
            Self::Axis(binding) => match &mut binding.source {
                AxisSource::Stick { slot, .. } | AxisSource::Trigger { slot, .. } => {
                    if *slot == from {
                        *slot = to;
                    }
                }
                AxisSource::Controls { low, high } => {
                    [low, high].into_iter().flatten().for_each(one);
                }
                AxisSource::None
                | AxisSource::Mouse(_)
                | AxisSource::MouseButton(_)
                | AxisSource::PointerLight
                | AxisSource::PointerPress => {}
            },
        }
    }
}

/// Waits for a stick or a trigger to be moved on purpose. One that is held or
/// drifts when the wait begins is no answer until it comes back.
#[derive(Clone, Copy, Debug)]
pub struct MoveWatch {
    sticks: Sticks,
    triggers: Triggers,
}

impl MoveWatch {
    #[must_use]
    pub const fn new(sticks: Sticks, triggers: Triggers) -> Self {
        Self { sticks, triggers }
    }

    /// The movement that reached furthest since the wait began. After an
    /// answer the wait begins again.
    pub fn moved(&mut self, sticks: Sticks, triggers: Triggers) -> Option<HostMove> {
        fn far(rest: &mut i16, value: i16) -> Option<i32> {
            let (now, before) = (i32::from(value), i32::from(*rest));
            if now.signum() != before.signum() {
                *rest = 0;
            } else if now.abs() < before.abs() {
                *rest = value;
            }
            (now.abs() >= FAR && (now - i32::from(*rest)).abs() >= MOVED).then_some(now.abs())
        }
        let mut best: Option<(i32, HostMove)> = None;
        let mut offer = |reach: Option<i32>, by: HostMove| {
            if let Some(reach) = reach
                && best.is_none_or(|(most, _)| reach > most)
            {
                best = Some((reach, by));
            }
        };
        for (slot, (rest, now)) in (0..).zip(self.sticks.iter_mut().zip(&sticks)) {
            let places = [
                (Side::Left, Axis::X),
                (Side::Left, Axis::Y),
                (Side::Right, Axis::X),
                (Side::Right, Axis::Y),
            ];
            for ((stick, axis), (rest, &now)) in places.into_iter().zip(rest.iter_mut().zip(now)) {
                offer(
                    far(rest, now),
                    HostMove::Stick {
                        slot,
                        stick,
                        axis,
                        positive: now > 0,
                    },
                );
            }
        }
        for (slot, (rest, now)) in (0..).zip(self.triggers.iter_mut().zip(&triggers)) {
            let sides = [Side::Left, Side::Right];
            for (side, (rest, &now)) in sides.into_iter().zip(rest.iter_mut().zip(now)) {
                offer(far(rest, now), HostMove::Trigger { slot, side });
            }
        }
        let (_, by) = best?;
        *self = Self::new(sticks, triggers);
        Some(by)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTION: ControlKind = ControlKind::Action {
        bit: 0,
        latching: false,
    };
    const STICK: ControlKind = ControlKind::Absolute {
        slot: 0,
        low: 0,
        high: 255,
        rest: Rest::Springs(128),
        travel: None,
    };
    const PEDAL: ControlKind = ControlKind::Absolute {
        slot: 1,
        low: 255,
        high: 0,
        rest: Rest::Springs(255),
        travel: None,
    };
    const PAD: Control = Control::Gamepad(0, Button::A);
    const L3: Control = Control::Gamepad(0, Button::L3);

    const fn key(usage: u16) -> HostMove {
        HostMove::Control(Control::Key(usage))
    }

    const fn push(axis: Axis, positive: bool) -> HostMove {
        HostMove::Stick {
            slot: 0,
            stick: Side::Left,
            axis,
            positive,
        }
    }

    const fn pull(side: Side) -> HostMove {
        HostMove::Trigger { slot: 0, side }
    }

    #[test]
    fn a_control_has_a_row_for_each_way_it_moves() {
        assert_eq!(ways(ACTION), [Way::High]);
        assert_eq!(ways(STICK), [Way::Low, Way::High]);
        assert_eq!(ways(PEDAL), [Way::High]);
    }

    #[test]
    fn a_button_takes_the_place_of_its_own_kind() {
        let mut row = vec![
            HostSource::Control(PAD),
            HostSource::Control(Control::Key(4)),
        ];
        assign(&mut row, ACTION, Way::High, key(5));
        assert_eq!(moves(&row, Way::High), [HostMove::Control(PAD), key(5)]);
        assign(&mut row, ACTION, Way::High, HostMove::Control(L3));
        assert_eq!(moves(&row, Way::High), [key(5), HostMove::Control(L3)]);
        // A stick is a controller's too; a trigger is its button.
        assign(&mut row, ACTION, Way::High, push(Axis::Y, false));
        assert_eq!(moves(&row, Way::High), [key(5), push(Axis::Y, false)]);
        assign(&mut row, ACTION, Way::High, pull(Side::Right));
        let r2 = HostMove::Control(Control::Gamepad(0, Button::R2));
        assert_eq!(moves(&row, Way::High), [key(5), r2]);
        clear(&mut row, Way::High);
        assert!(row.is_empty());
    }

    #[test]
    fn two_keys_make_one_axis_and_each_goes_alone() {
        let mut row = Vec::new();
        assign(&mut row, STICK, Way::Low, key(4));
        assert_eq!(moves(&row, Way::High), []);
        assign(&mut row, STICK, Way::High, key(7));
        assert_eq!(row.len(), 1);
        assign(&mut row, STICK, Way::High, HostMove::Control(PAD));
        assert_eq!(moves(&row, Way::Low), [key(4)]);
        assert_eq!(moves(&row, Way::High), [key(7), HostMove::Control(PAD)]);
        clear(&mut row, Way::High);
        assert_eq!(moves(&row, Way::Low), [key(4)]);
        assert_eq!(moves(&row, Way::High), []);
        // Half a pair is stored and read back.
        let json = serde_json::to_string(&row).unwrap();
        assert_eq!(serde_json::from_str::<Vec<HostSource>>(&json).unwrap(), row);
    }

    #[test]
    fn the_push_of_a_stick_sets_the_direction_and_keeps_its_settings() {
        let mut row = vec![HostSource::Axis(AxisBinding {
            source: AxisSource::Stick {
                slot: 1,
                stick: Side::Right,
                axis: Axis::Y,
            },
            dead_zone: 30,
            turn: true,
            ..AxisBinding::default()
        })];
        assign(&mut row, STICK, Way::Low, push(Axis::X, true));
        assert_eq!(moves(&row, Way::Low), [push(Axis::X, true)]);
        assert_eq!(moves(&row, Way::High), [push(Axis::X, false)]);
        let [HostSource::Axis(binding)] = row[..] else {
            panic!("one source");
        };
        assert!(binding.invert && binding.turn && binding.dead_zone == 30);
    }

    #[test]
    fn two_triggers_share_an_axis() {
        let mut row = Vec::new();
        assign(&mut row, STICK, Way::Low, push(Axis::X, false));
        assign(&mut row, STICK, Way::Low, pull(Side::Left));
        assign(&mut row, STICK, Way::High, pull(Side::Right));
        assert_eq!(moves(&row, Way::Low), [pull(Side::Left)]);
        assert_eq!(moves(&row, Way::High), [pull(Side::Right)]);
        clear(&mut row, Way::Low);
        assert_eq!(moves(&row, Way::High), [pull(Side::Right)]);
        assert_eq!(moves(&row, Way::Low), []);
    }

    #[test]
    fn a_player_moves_to_another_controller() {
        let mut row = Vec::new();
        assign(&mut row, STICK, Way::Low, HostMove::Control(PAD));
        assign(&mut row, STICK, Way::Low, push(Axis::X, false));
        assign(&mut row, STICK, Way::Low, key(4));
        for source in &mut row {
            source.move_pad(0, 3);
            source.move_pad(1, 2);
        }
        let pads: Vec<_> = row.iter().map(HostSource::pad).collect();
        assert_eq!(pads, [Some(3), Some(3), None]);
    }

    #[test]
    fn a_held_or_drifting_stick_is_no_answer() {
        let mut sticks = Sticks::default();
        let mut triggers = Triggers::default();
        sticks[1][0] = -30_000;
        triggers[0][0] = 21_000;
        let mut watch = MoveWatch::new(sticks, triggers);
        assert_eq!(watch.moved(sticks, triggers), None);
        // Let go: nothing. Pushed again: that is the answer, once.
        sticks[1][0] = 200;
        assert_eq!(watch.moved(sticks, triggers), None);
        sticks[1][0] = i16::MIN;
        let left = HostMove::Stick {
            slot: 1,
            stick: Side::Left,
            axis: Axis::X,
            positive: false,
        };
        assert_eq!(watch.moved(sticks, triggers), Some(left));
        assert_eq!(watch.moved(sticks, triggers), None);
        sticks[1][0] = 0;
        assert_eq!(watch.moved(sticks, triggers), None);
        triggers[0][1] = i16::MAX;
        assert_eq!(
            watch.moved(sticks, triggers),
            Some(pull(Side::Right)),
            "the trigger, not the one that rests half pulled"
        );
    }

    #[test]
    fn an_adjustment_goes_to_every_source() {
        let mut row = vec![HostSource::Control(PAD)];
        assign(&mut row, STICK, Way::High, push(Axis::X, true));
        let to = Adjustment {
            dead_zone: 30,
            sensitivity: 50,
            turn: true,
        };
        adjust(&mut row, to);
        assert_eq!(adjustment(&row), to);
        assert_eq!(adjustment(&row[..1]), to, "the button too");
        assert_eq!(moves(&row, Way::High).len(), 2, "both still drive it");
        // Sources that were set apart keep their ratio.
        let HostSource::Axis(button) = &mut row[0] else {
            panic!("a pair");
        };
        button.sensitivity = 100;
        let to = Adjustment {
            sensitivity: 80,
            ..to
        };
        adjust(&mut row, to);
        assert_eq!(adjustment(&row), to);
        assert_eq!(adjustment(&row[..1]).sensitivity, 160);
        assert_eq!(stick(&row), Some((0, Side::Left)));
    }

    #[test]
    fn a_reversed_control_goes_the_other_way_with_every_source() {
        let mut row = vec![HostSource::Control(PAD)];
        assign(&mut row, STICK, Way::High, push(Axis::X, true));
        let (low, high) = (moves(&row, Way::Low), moves(&row, Way::High));
        reverse(&mut row);
        assert_eq!(moves(&row, Way::Low), [high[0], push(Axis::X, true)]);
        assert_eq!(
            moves(&row, Way::High),
            low.iter().map(|_| push(Axis::X, false)).collect::<Vec<_>>()
        );
        reverse(&mut row);
        assert_eq!(moves(&row, Way::High), high);
    }

    #[test]
    fn the_reading_is_the_place_that_the_control_takes() {
        const KNOB: ControlKind = ControlKind::Absolute {
            slot: 0,
            low: 0,
            high: 255,
            rest: Rest::Stays,
            travel: None,
        };
        let (mut stick, mut pedal) = (Vec::new(), Vec::new());
        assign(&mut stick, STICK, Way::High, push(Axis::X, true));
        assign(&mut pedal, PEDAL, Way::High, pull(Side::Right));
        let none = DeclaredBindings::default();
        let mut sticks = Sticks::default();
        let mut triggers = Triggers::default();
        let read = |row: &[HostSource], kind, sticks, triggers| {
            reading(row, kind, sticks, triggers, &none)
        };
        let near = |value: f64, to: f64| assert!((value - to).abs() < 1e-4, "{value} {to}");
        near(read(&stick, STICK, sticks, triggers), 0.0);
        near(read(&pedal, KNOB, sticks, triggers), -1.0);
        sticks[0][0] = i16::MAX;
        triggers[0][1] = i16::MAX;
        near(read(&stick, STICK, sticks, triggers), 1.0);
        near(read(&pedal, PEDAL, sticks, triggers), 1.0);
        assert_eq!(
            held(sticks, triggers),
            [push(Axis::X, true), pull(Side::Right)]
        );
    }
}
