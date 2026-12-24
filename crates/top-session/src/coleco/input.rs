// SPDX-License-Identifier: MPL-2.0
//! Host events to controller changes.
//!
//! Every unit has a declaration ([`devices`](super::devices)) and takes the
//! `Device` event of ADR-0065, not `Pad`. The keypads take `Keys`
//! ([`keys`](super::keys), ADR-0067) and the older `AtariKeypad`; both write
//! the same held keys and the last event wins. Everything acts at the cut.
//!
//! The machine holds the contacts, so this module keeps no copy: a loaded
//! state answers with its own.
//!
//! Encoder steps that arrive together are spread over the field after the
//! event, so that the console sees each pulse. Which way is forward is U-4009.

use alloc::vec::Vec;

use top_core::{
    System,
    coleco::{
        Coleco, ColecoExt, ControllerBay, ControllerChange, ControllerInput, ControllerKind,
        ControllerLevels, ControllerPort, Direction, HandController, InputError, Key, PortDevice,
    },
};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, HostEventKind,
    PortDevice as HostDevice, PortSet, Time,
    controls::admit_device,
    keys::{DeviceKeys, KeySet, admit_keys},
};

use super::{
    ColecoSession,
    devices::{self, bit},
    keys,
};

pub const COLECO_NONE: u32 = ControllerKind::Empty as u32;
pub const COLECO_HAND: u32 = ControllerKind::Hand as u32;
pub const COLECO_SUPER_ACTION: u32 = ControllerKind::SuperAction as u32;
pub const COLECO_DRIVING: u32 = ControllerKind::Driving as u32;
pub const COLECO_ROLLER: u32 = ControllerKind::Roller as u32;

/// Encoder steps one event can ask for. More would not fit the machine's
/// queue for two axes, and the rest of the motion is dropped.
pub const MAX_STEPS_PER_FIELD: u32 = 24;

const PORTS: [ControllerPort; 2] = [ControllerPort::One, ControllerPort::Two];

pub(super) fn device_list() -> Vec<HostDevice> {
    [
        (COLECO_NONE, "Disconnected"),
        (COLECO_HAND, "Hand Controller"),
        (COLECO_SUPER_ACTION, "Super Action Controller"),
        (COLECO_DRIVING, "Expansion Module #2"),
        (COLECO_ROLLER, "Roller Controller"),
    ]
    .map(|(id, label)| HostDevice {
        id,
        label: label.into(),
    })
    .into()
}

const fn kind(device: u32) -> Option<ControllerKind> {
    Some(match device {
        COLECO_NONE => ControllerKind::Empty,
        COLECO_HAND => ControllerKind::Hand,
        COLECO_SUPER_ACTION => ControllerKind::SuperAction,
        COLECO_DRIVING => ControllerKind::Driving,
        COLECO_ROLLER => ControllerKind::Roller,
        _ => return None,
    })
}

/// The units plugged in now, with every contact open.
pub(super) fn released(system: &System<Coleco>) -> ControllerBay {
    use top_core::coleco::{DrivingModule, Roller, SuperAction};
    let device = |port| match system.coleco_controller(port) {
        ControllerKind::Empty | ControllerKind::Roller => PortDevice::Empty,
        ControllerKind::Hand => PortDevice::Hand(HandController::RELEASED),
        ControllerKind::SuperAction => PortDevice::SuperAction(SuperAction::RELEASED),
        ControllerKind::Driving => PortDevice::Driving(DrivingModule::RELEASED),
    };
    if system.coleco_controller(ControllerPort::One) == ControllerKind::Roller {
        ControllerBay::Roller(Roller::RELEASED)
    } else {
        ControllerBay::Separate(PORTS.map(device))
    }
}

/// Every key, at the place of its declared code.
const KEYS: [Key; 12] = [
    Key::Digit0,
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
    Key::Star,
    Key::Hash,
];

/// The rows of `AtariKeypad`, with the left column in bit 0.
const ROWS: [[Key; 3]; 4] = [
    [Key::Digit1, Key::Digit2, Key::Digit3],
    [Key::Digit4, Key::Digit5, Key::Digit6],
    [Key::Digit7, Key::Digit8, Key::Digit9],
    [Key::Star, Key::Digit0, Key::Hash],
];

const DIRECTIONS: [(Direction, u8); 4] = [
    (Direction::Up, bit::UP),
    (Direction::Down, bit::DOWN),
    (Direction::Left, bit::LEFT),
    (Direction::Right, bit::RIGHT),
];

/// Set the declared contacts and leave the keypad alone.
fn hold(levels: &mut ControllerLevels, actions: u32) {
    let closed = |bit: u8| actions & (1 << bit) != 0;
    for (direction, bit) in DIRECTIONS {
        levels.hand.set_direction(direction, closed(bit));
    }
    levels.hand.set_left_fire(closed(bit::LEFT_FIRE));
    levels.hand.set_right_fire(closed(bit::RIGHT_FIRE));
    levels.purple = closed(bit::PURPLE);
    levels.blue = closed(bit::BLUE);
    levels.pedal = closed(bit::LEFT_FIRE);
}

/// The reverse of [`hold`]. A contact the unit lacks is never closed.
fn actions(levels: &ControllerLevels) -> u32 {
    let hand = levels.hand;
    DIRECTIONS
        .map(|(direction, bit)| (hand.direction(direction), bit))
        .into_iter()
        .chain([
            (hand.left_fire() || levels.pedal, bit::LEFT_FIRE),
            (hand.right_fire(), bit::RIGHT_FIRE),
            (levels.purple, bit::PURPLE),
            (levels.blue, bit::BLUE),
        ])
        .fold(0, |bits, (closed, bit)| bits | u32::from(closed) << bit)
}

fn port(port: u32) -> Result<ControllerPort, EventError> {
    PORTS
        .get(usize::try_from(port).unwrap_or(usize::MAX))
        .copied()
        .ok_or(EventError::Unsupported)
}

impl ColecoSession {
    pub(super) fn controller_event(
        &mut self,
        at: Option<Time>,
        kind: &HostEventKind,
    ) -> Result<(), EventError> {
        match *kind {
            HostEventKind::Device { path, input } => {
                admit_device(&*self, self.cut(), at, path, &input)?;
                self.sample(port(path.port)?, &input)
            }
            HostEventKind::Keys { path, down } => {
                admit_keys(&*self, self.cut(), at, path, &down)?;
                self.hold_keys(port(path.port)?, down)
            }
            HostEventKind::AtariKeypad { port: index, rows } => {
                let mut down = KeySet::EMPTY;
                for (row, keys) in rows.into_iter().zip(ROWS) {
                    for (column, key) in keys.into_iter().enumerate() {
                        if row & (1 << column) != 0 {
                            down = down.with(key as u8);
                        }
                    }
                }
                let path = DevicePath::port(index);
                admit_keys(&*self, self.cut(), at, path, &down)?;
                self.hold_keys(port(index)?, down)
            }
            _ => Err(EventError::Unsupported),
        }
    }

    /// Take one sample of a whole unit. All of it is queued, or none.
    fn sample(&mut self, connector: ControllerPort, input: &DeviceInput) -> Result<(), EventError> {
        let at = self.cut();
        let mut levels = self.system.coleco_contacts(connector);
        hold(&mut levels, input.actions);
        let mut changes = Vec::from([(at, connector, ControllerChange::Levels(levels))]);
        self.spread(&mut changes, at, connector, input.axes[0]);
        // Only the ball has a second axis, on the other connector (U-4011).
        self.spread(&mut changes, at, ControllerPort::Two, input.axes[1]);
        self.push(at, &changes)
    }

    /// Hold exactly these keys. The unit makes their code (ADR-0067 §3).
    fn hold_keys(&mut self, connector: ControllerPort, down: KeySet) -> Result<(), EventError> {
        let at = self.cut();
        let mut levels = self.system.coleco_contacts(connector);
        for key in KEYS {
            levels.hand.set_key(key, down.contains(key as u8));
        }
        self.push(at, &[(at, connector, ControllerChange::Levels(levels))])
    }

    /// Press the reset button at a tick and hold it for one field: the host
    /// reports a press, not how long it lasts.
    pub(super) fn press_reset(&mut self, at: Option<Time>) -> Result<(), EventError> {
        let at = at.unwrap_or(self.cut());
        let mut up = at;
        up.edge = up.edge.saturating_add(self.video().field_ticks());
        let result = self.system.coleco_push_reset(&[(at, true), (up, false)]);
        self.refusal(at, result)
    }

    /// Ask for encoder steps at even distances over one field.
    fn spread(
        &self,
        changes: &mut Vec<(Time, ControllerPort, ControllerChange)>,
        at: Time,
        connector: ControllerPort,
        steps: i32,
    ) {
        let count = steps.unsigned_abs().min(MAX_STEPS_PER_FIELD);
        let field = self.video().field_ticks();
        for index in 0..count {
            let mut when = at;
            when.edge = when
                .edge
                .saturating_add(field * u64::from(index) / u64::from(count));
            let forward = steps > 0;
            changes.push((when, connector, ControllerChange::Step { forward }));
        }
    }

    fn push(
        &mut self,
        at: Time,
        changes: &[(Time, ControllerPort, ControllerChange)],
    ) -> Result<(), EventError> {
        let inputs: Vec<_> = changes
            .iter()
            .map(|&(at, connector, change)| (at, ControllerInput { connector, change }))
            .collect();
        let result = self.system.coleco_push_inputs(&inputs);
        self.refusal(at, result)
    }

    /// The host's error for changes the machine refused.
    fn refusal(&self, at: Time, result: Result<(), InputError>) -> Result<(), EventError> {
        let cut = self.cut();
        result.map_err(|error| match error {
            InputError::QueueFull => EventError::Full,
            InputError::Time if at.domain == cut.domain && at.edge < cut.edge => EventError::Past,
            InputError::Time | InputError::State(_) => EventError::Unsupported,
        })
    }
}

impl PortSet for ColecoSession {
    fn devices(&self, port: u32) -> &[HostDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, index: u32) -> Option<u32> {
        let connector = port(index).ok()?;
        Some(self.system.coleco_controller(connector) as u32)
    }

    /// Plug a unit in while the console runs. The Roller Controller takes
    /// both connectors, and leaves both empty when another unit replaces it.
    fn set_device(&mut self, index: u32, device: u32) -> Result<(), ControlError> {
        let connector = port(index).map_err(|_| ControlError::Invalid)?;
        let kind = kind(device).ok_or(ControlError::Invalid)?;
        if self.system.coleco_controller(connector) == kind {
            return Ok(());
        }
        let at = self.cut();
        let levels = |port: ControllerPort| {
            let held = self.system.coleco_contacts(port);
            (at, port, ControllerChange::Levels(held))
        };
        let mut changes = Vec::from([(at, connector, ControllerChange::Attach(kind))]);
        // The player may be holding something on the new unit.
        if kind == ControllerKind::Roller {
            changes.extend(PORTS.map(levels));
        } else {
            changes.push(levels(connector));
        }
        self.push(at, &changes).map_err(|_| ControlError::Refused)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        let connector = port(path.port).ok().filter(|_| path.sockets == [0; 3])?;
        match (self.system.coleco_controller(connector), connector) {
            (ControllerKind::Empty, _) => None,
            (ControllerKind::SuperAction, _) => Some(&devices::SUPER_ACTION),
            (ControllerKind::Driving, _) => Some(&devices::DRIVING),
            (ControllerKind::Roller, ControllerPort::One) => Some(&devices::ROLLER),
            // The second hand controller in the Roller Controller.
            (ControllerKind::Hand, _) | (ControllerKind::Roller, ControllerPort::Two) => {
                Some(&devices::HAND)
            }
        }
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.controls(path)?;
        let connector = port(path.port).ok()?;
        Some(DeviceInput {
            actions: actions(&self.system.coleco_contacts(connector)),
            ..DeviceInput::default()
        })
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        let unit = self.controls(path)?;
        [
            &keys::HAND_KEYS,
            &keys::SUPER_ACTION_KEYS,
            &keys::ROLLER_KEYS,
        ]
        .into_iter()
        .find(|keys| keys.key == unit.key)
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        self.keys(path)?;
        let hand = self.system.coleco_contacts(port(path.port).ok()?).hand;
        Some(
            KEYS.into_iter()
                .filter(|&key| hand.key(key))
                .fold(KeySet::EMPTY, |down, key| down.with(key as u8)),
        )
    }
}
