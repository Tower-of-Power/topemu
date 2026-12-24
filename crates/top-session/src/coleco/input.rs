// SPDX-License-Identifier: MPL-2.0
//! Host events to controller changes.
//!
//! No event of its own: the pad, the twelve-key keypad, the wheel and the
//! ball are events other families already use. When the shared keypad (#3341)
//! and named-control (#3334) contracts exist, [`ColecoSession::controller_event`]
//! is the only function that changes.
//!
//! | Event | Hand Controller | Super Action Controller | Expansion Module #2 | Roller Controller |
//! | --- | --- | --- | --- | --- |
//! | `Pad` directions | stick | stick | | stick of that connector |
//! | `Pad` B, A | left, right button | yellow, red | pedal (B) | left, right button |
//! | `Pad` Y, X | | purple, blue | | |
//! | `AtariKeypad` | keypad | keypad | | keypad |
//! | `AtariDriving` | | roller | wheel, pedal | |
//! | `Trackball` | | roller (horizontal) | wheel (horizontal) | ball |
//!
//! Steps that arrive together are spread over the field after the event, so
//! that the console sees each pulse. Which way is forward is U-4009.

use alloc::vec::Vec;

use top_core::{
    System,
    coleco::{
        Coleco, ColecoExt, ControllerBay, ControllerChange, ControllerInput, ControllerKind,
        ControllerLevels, ControllerPort, Direction, HandController, InputError, Key, PortDevice,
    },
};
use top_host_api::{
    ControlError, EventError, HostEventKind, PortDevice as HostDevice, PortSet, Time,
};

use super::ColecoSession;

pub const COLECO_NONE: u32 = ControllerKind::Empty as u32;
pub const COLECO_HAND: u32 = ControllerKind::Hand as u32;
pub const COLECO_SUPER_ACTION: u32 = ControllerKind::SuperAction as u32;
pub const COLECO_DRIVING: u32 = ControllerKind::Driving as u32;
pub const COLECO_ROLLER: u32 = ControllerKind::Roller as u32;

/// Encoder steps one event can ask for. More would not fit the machine's
/// queue for two axes, and the rest of the motion is dropped.
pub const MAX_STEPS_PER_FIELD: u16 = 24;

const PORTS: [ControllerPort; 2] = [ControllerPort::One, ControllerPort::Two];

/// Bits of `HostEventKind::Pad`.
mod pad {
    pub const B: u16 = 1 << 0;
    pub const Y: u16 = 1 << 1;
    pub const UP: u16 = 1 << 4;
    pub const DOWN: u16 = 1 << 5;
    pub const LEFT: u16 = 1 << 6;
    pub const RIGHT: u16 = 1 << 7;
    pub const A: u16 = 1 << 8;
    pub const X: u16 = 1 << 9;
}

/// Contacts the host holds on each connector. The pad and the keypad arrive
/// as separate events and share one unit.
#[derive(Clone, Copy, Default)]
pub(super) struct Held([ControllerLevels; 2]);

pub(super) fn devices() -> Vec<HostDevice> {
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

/// Rows `1 2 3`, `4 5 6`, `7 8 9`, `* 0 #` with the left column in bit 0.
const KEYS: [[Key; 3]; 4] = [
    [Key::Digit1, Key::Digit2, Key::Digit3],
    [Key::Digit4, Key::Digit5, Key::Digit6],
    [Key::Digit7, Key::Digit8, Key::Digit9],
    [Key::Star, Key::Digit0, Key::Hash],
];

fn hold_pad(levels: &mut ControllerLevels, buttons: u16) {
    let down = |mask| buttons & mask != 0;
    for (direction, mask) in [
        (Direction::Up, pad::UP),
        (Direction::Down, pad::DOWN),
        (Direction::Left, pad::LEFT),
        (Direction::Right, pad::RIGHT),
    ] {
        levels.hand.set_direction(direction, down(mask));
    }
    levels.hand.set_left_fire(down(pad::B));
    levels.hand.set_right_fire(down(pad::A));
    levels.purple = down(pad::Y);
    levels.blue = down(pad::X);
    levels.pedal = down(pad::B);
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
        let at = at.unwrap_or(self.cut());
        let mut held = self.input;
        let mut changes = Vec::new();
        match *kind {
            HostEventKind::Pad {
                port: index,
                buttons,
            } => {
                let connector = port(index)?;
                let levels = &mut held.0[connector.index()];
                hold_pad(levels, buttons);
                changes.push((at, connector, ControllerChange::Levels(*levels)));
            }
            HostEventKind::AtariKeypad { port: index, rows } => {
                let connector = port(index)?;
                let levels = &mut held.0[connector.index()];
                for (row, keys) in rows.into_iter().zip(KEYS) {
                    for (column, key) in keys.into_iter().enumerate() {
                        levels.hand.set_key(key, row & (1 << column) != 0);
                    }
                }
                changes.push((at, connector, ControllerChange::Levels(*levels)));
            }
            HostEventKind::AtariDriving {
                port: index,
                steps,
                fire,
            } => {
                let connector = port(index)?;
                let levels = &mut held.0[connector.index()];
                levels.pedal = fire;
                changes.push((at, connector, ControllerChange::Levels(*levels)));
                self.spread(&mut changes, at, connector, steps);
            }
            HostEventKind::Trackball { port: index, input } => {
                let connector = port(index)?;
                let [x, y] = input.delta;
                if self.system.coleco_controller(connector) == ControllerKind::Roller {
                    self.spread(&mut changes, at, ControllerPort::One, x);
                    self.spread(&mut changes, at, ControllerPort::Two, y);
                } else {
                    self.spread(&mut changes, at, connector, x);
                }
            }
            _ => return Err(EventError::Unsupported),
        }
        self.push(at, &changes)?;
        self.input = held;
        Ok(())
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
        steps: i16,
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
            let held = self.input.0[port.index()];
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
}
