// SPDX-License-Identifier: MPL-2.0
//! Controller changes that carry their tick, and encoders that turn at a
//! speed the host gives. Both are part of the saved state.

use top_coleco::controller::{
    ControllerBay, DrivingModule, HandController, PortDevice, Roller, RollerSwitch, Rotation,
    SuperAction,
};
use top_state::{Pod, StateError, pod_enum};

use crate::{ControllerPort, board::Board, run::MAX_CUT};

/// Changes the machine can hold ahead of its cut.
pub const INPUT_CAPACITY: usize = 64;

/// A unit that fits the controller connectors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum ControllerKind {
    Empty = 0,
    #[default]
    Hand = 1,
    SuperAction = 2,
    Driving = 3,
    /// Takes both connectors.
    Roller = 4,
}

pod_enum!(ControllerKind: u8 {
    Empty = 0,
    Hand = 1,
    SuperAction = 2,
    Driving = 3,
    Roller = 4,
});

impl ControllerKind {
    /// The unit on one connector of a bay.
    #[must_use]
    pub const fn of(bay: &ControllerBay, connector: ControllerPort) -> Self {
        match bay {
            ControllerBay::Roller(_) => Self::Roller,
            ControllerBay::Separate(devices) => match devices[connector.index()] {
                PortDevice::Empty => Self::Empty,
                PortDevice::Hand(_) => Self::Hand,
                PortDevice::SuperAction(_) => Self::SuperAction,
                PortDevice::Driving(_) => Self::Driving,
            },
        }
    }
}

/// Contacts held on one connector. A unit takes the contacts it has.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ControllerLevels {
    /// Stick, side buttons and keypad. Yellow and red on a Super Action
    /// Controller are the left and right side button.
    pub hand: HandController,
    pub purple: bool,
    pub blue: bool,
    pub pedal: bool,
}

impl ControllerLevels {
    /// Contacts closed on one connector of a bay.
    fn of(bay: &ControllerBay, connector: ControllerPort) -> Self {
        let hand = |hand| Self {
            hand,
            ..Self::default()
        };
        match bay {
            ControllerBay::Roller(unit) => hand(unit.hands[connector.index()]),
            ControllerBay::Separate(devices) => match devices[connector.index()] {
                PortDevice::Empty => Self::default(),
                PortDevice::Hand(unit) => hand(unit),
                PortDevice::SuperAction(unit) => Self {
                    purple: unit.purple(),
                    blue: unit.blue(),
                    ..hand(unit.hand)
                },
                PortDevice::Driving(unit) => Self {
                    pedal: unit.pedal(),
                    ..Self::default()
                },
            },
        }
    }

    /// The contacts that a unit has.
    fn on(self, kind: ControllerKind) -> Self {
        let blank = Self::default();
        match kind {
            ControllerKind::Empty => blank,
            ControllerKind::Hand | ControllerKind::Roller => Self {
                hand: self.hand,
                ..blank
            },
            ControllerKind::SuperAction => Self {
                pedal: false,
                ..self
            },
            ControllerKind::Driving => Self {
                pedal: self.pedal,
                ..blank
            },
        }
    }
}

/// What happens on one connector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControllerChange {
    /// Plug a unit in, released and at rest. A Roller Controller takes both
    /// connectors; any other unit unplugs it.
    Attach(ControllerKind),
    Levels(ControllerLevels),
    /// Turn the encoder at a constant speed, in quadrature steps per second.
    Speed(i16),
    /// Turn the encoder by one quadrature step.
    Step {
        forward: bool,
    },
    /// Move the mode switch of a Roller Controller.
    Switch(RollerSwitch),
}

/// A change on one connector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerInput {
    pub connector: ControllerPort,
    pub change: ControllerChange,
}

/// Why the machine refused a batch of changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    /// A tick before the cut, beyond the board's range or in another domain.
    Time,
    QueueFull,
    State(StateError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Action {
    Attach = 0,
    Levels = 1,
    Speed = 2,
    Step = 3,
    Switch = 4,
}

pod_enum!(Action: u8 { Attach = 0, Levels = 1, Speed = 2, Step = 3, Switch = 4 });

/// Saved form of one change. Fields an action does not use hold their rest
/// value, so equal queues have equal bytes.
#[allow(clippy::struct_excessive_bools)] // Independent contacts of one unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Stamped {
    #[id(1)]
    tick: u64,
    #[id(2)]
    second: bool,
    #[id(3)]
    action: Action,
    #[id(4)]
    kind: ControllerKind,
    #[id(5)]
    hand: HandController,
    #[id(6)]
    purple: bool,
    #[id(7)]
    blue: bool,
    #[id(8)]
    pedal: bool,
    #[id(9)]
    speed: i16,
    #[id(10)]
    switch: RollerSwitch,
}

impl Stamped {
    const VACANT: Self = Self {
        tick: u64::MAX,
        second: false,
        action: Action::Attach,
        kind: ControllerKind::Empty,
        hand: HandController::RELEASED,
        purple: false,
        blue: false,
        pedal: false,
        speed: 0,
        switch: RollerSwitch::Roller,
    };

    fn new(tick: u64, input: ControllerInput) -> Self {
        let blank = Self {
            tick,
            second: matches!(input.connector, ControllerPort::Two),
            ..Self::VACANT
        };
        match input.change {
            ControllerChange::Attach(kind) => Self { kind, ..blank },
            ControllerChange::Levels(levels) => Self {
                action: Action::Levels,
                hand: levels.hand,
                purple: levels.purple,
                blue: levels.blue,
                pedal: levels.pedal,
                ..blank
            },
            ControllerChange::Speed(speed) => Self {
                action: Action::Speed,
                speed,
                ..blank
            },
            ControllerChange::Step { forward } => Self {
                action: Action::Step,
                speed: if forward { 1 } else { -1 },
                ..blank
            },
            ControllerChange::Switch(switch) => Self {
                action: Action::Switch,
                switch,
                ..blank
            },
        }
    }

    const fn input(self) -> ControllerInput {
        let change = match self.action {
            Action::Attach => ControllerChange::Attach(self.kind),
            Action::Levels => ControllerChange::Levels(ControllerLevels {
                hand: self.hand,
                purple: self.purple,
                blue: self.blue,
                pedal: self.pedal,
            }),
            Action::Speed => ControllerChange::Speed(self.speed),
            Action::Step => ControllerChange::Step {
                forward: self.speed > 0,
            },
            Action::Switch => ControllerChange::Switch(self.switch),
        };
        ControllerInput {
            connector: if self.second {
                ControllerPort::Two
            } else {
                ControllerPort::One
            },
            change,
        }
    }
}

/// An encoder under way: the part of a step already turned at `since`, and
/// the speed from there. One that stands still has `since` zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Turning {
    #[id(1)]
    speed: i16,
    #[id(2)]
    rotation: Rotation,
    #[id(3)]
    since: u64,
}

impl Turning {
    const REST: Self = Self {
        speed: 0,
        rotation: Rotation::REST,
        since: 0,
    };

    /// Tick of the next step, or `u64::MAX` while the encoder stands still.
    fn next(&self) -> u64 {
        self.rotation
            .ticks_to_step(self.speed)
            .map_or(u64::MAX, |ticks| {
                self.since.saturating_add(u64::from(ticks.get()))
            })
    }

    /// Account for the time up to a tick no later than the next step, and
    /// return whether that tick is the step.
    fn turn_to(&mut self, tick: u64) -> bool {
        if self.speed == 0 {
            return false;
        }
        // The next step is at most one second away.
        let ticks = u32::try_from(tick - self.since).expect("within one step");
        self.since = tick;
        self.rotation.advance(self.speed, ticks) != 0
    }

    fn set_speed(&mut self, speed: i16, tick: u64) {
        self.turn_to(tick);
        self.speed = speed;
        self.since = if speed == 0 { 0 } else { tick };
    }
}

/// Everything still to happen on the connectors.
#[derive(Clone, Copy, Pod)]
pub(crate) struct Inputs {
    #[id(1)]
    queue: [Stamped; INPUT_CAPACITY],
    #[id(2)]
    len: u16,
    #[id(3)]
    turning: [Turning; 2],
}

impl Inputs {
    pub(crate) const COLD: Self = Self {
        queue: [Stamped::VACANT; INPUT_CAPACITY],
        len: 0,
        turning: [Turning::REST; 2],
    };

    /// Queue one change. Equal ticks keep the order they came in.
    pub(crate) fn insert(&mut self, tick: u64, input: ControllerInput) -> Result<(), InputError> {
        let len = usize::from(self.len);
        if len == INPUT_CAPACITY {
            return Err(InputError::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = Stamped::new(tick, input);
        self.len += 1;
        Ok(())
    }

    /// Tick of the next change or encoder step. Vacant slots hold the last
    /// tick there is, which no run reaches.
    pub(crate) fn next(&self) -> u64 {
        self.turning
            .iter()
            .fold(self.queue[0].tick, |next, turning| next.min(turning.next()))
    }

    /// Unit on a connector once every queued change has been made.
    pub(crate) fn kind_after(
        &self,
        bay: &ControllerBay,
        connector: ControllerPort,
    ) -> ControllerKind {
        let mut kinds = [ControllerPort::One, ControllerPort::Two]
            .map(|connector| ControllerKind::of(bay, connector));
        for item in &self.queue[..usize::from(self.len)] {
            let input = item.input();
            if let ControllerChange::Attach(kind) = input.change {
                if kind == ControllerKind::Roller {
                    kinds = [kind; 2];
                } else {
                    if kinds[0] == ControllerKind::Roller {
                        kinds = [ControllerKind::Empty; 2];
                    }
                    kinds[input.connector.index()] = kind;
                }
            }
        }
        kinds[connector.index()]
    }

    /// Contacts closed on a connector once every queued change has been made.
    pub(crate) fn levels_after(
        &self,
        bay: &ControllerBay,
        connector: ControllerPort,
    ) -> ControllerLevels {
        let mut kind = ControllerKind::of(bay, connector);
        let mut levels = ControllerLevels::of(bay, connector);
        for item in &self.queue[..usize::from(self.len)] {
            let input = item.input();
            let here = input.connector == connector;
            match input.change {
                // A Roller Controller comes and goes on both connectors.
                ControllerChange::Attach(next)
                    if here || [kind, next].contains(&ControllerKind::Roller) =>
                {
                    kind = if here || next == ControllerKind::Roller {
                        next
                    } else {
                        ControllerKind::Empty
                    };
                    levels = ControllerLevels::default();
                }
                ControllerChange::Levels(next) if here => levels = next.on(kind),
                _ => {}
            }
        }
        levels
    }

    /// Make every change due at a tick: encoder steps first, then the queue.
    pub(crate) fn apply(&mut self, board: &mut Board, tick: u64) {
        for (turning, connector) in self
            .turning
            .iter_mut()
            .zip([ControllerPort::One, ControllerPort::Two])
        {
            if turning.next() == tick {
                turning.turn_to(tick);
                board.turn(connector, turning.speed > 0, tick);
            }
        }
        while self.queue[0].tick == tick {
            let input = self.queue[0].input();
            let len = usize::from(self.len);
            self.queue.copy_within(1..len, 0);
            self.queue[len - 1] = Stamped::VACANT;
            self.len -= 1;
            self.change(board, input, tick);
        }
    }

    fn change(&mut self, board: &mut Board, input: ControllerInput, tick: u64) {
        let index = input.connector.index();
        match input.change {
            ControllerChange::Attach(kind) => {
                let bay = board.controllers_mut();
                if kind == ControllerKind::Roller {
                    *bay = ControllerBay::Roller(Roller::RELEASED);
                    self.turning = [Turning::REST; 2];
                    return;
                }
                if matches!(bay, ControllerBay::Roller(_)) {
                    *bay = ControllerBay::Separate([PortDevice::Empty; 2]);
                    self.turning = [Turning::REST; 2];
                }
                if let ControllerBay::Separate(devices) = bay {
                    devices[index] = match kind {
                        ControllerKind::Empty | ControllerKind::Roller => PortDevice::Empty,
                        ControllerKind::Hand => PortDevice::Hand(HandController::RELEASED),
                        ControllerKind::SuperAction => {
                            PortDevice::SuperAction(SuperAction::RELEASED)
                        }
                        ControllerKind::Driving => PortDevice::Driving(DrivingModule::RELEASED),
                    };
                }
                self.turning[index] = Turning::REST;
            }
            ControllerChange::Levels(levels) => match board.controllers_mut() {
                ControllerBay::Roller(unit) => unit.hands[index] = levels.hand,
                ControllerBay::Separate(devices) => match &mut devices[index] {
                    PortDevice::Empty => {}
                    PortDevice::Hand(unit) => *unit = levels.hand,
                    PortDevice::SuperAction(unit) => {
                        unit.hand = levels.hand;
                        unit.set_purple(levels.purple);
                        unit.set_blue(levels.blue);
                    }
                    PortDevice::Driving(unit) => unit.set_pedal(levels.pedal),
                },
            },
            ControllerChange::Speed(speed) => {
                if board
                    .controllers_mut()
                    .encoder_mut(input.connector)
                    .is_some()
                {
                    self.turning[index].set_speed(speed, tick);
                }
            }
            ControllerChange::Step { forward } => board.turn(input.connector, forward, tick),
            ControllerChange::Switch(switch) => {
                if let ControllerBay::Roller(unit) = board.controllers_mut() {
                    unit.switch = switch;
                }
            }
        }
    }

    /// Whether everything here is still ahead of an exclusive cut and only
    /// a connector with an encoder turns.
    pub(crate) fn valid_at(&self, mut bay: ControllerBay, cut: u64) -> bool {
        let Some((used, vacant)) = self.queue.split_at_checked(usize::from(self.len)) else {
            return false;
        };
        let turning = self
            .turning
            .iter()
            .zip([ControllerPort::One, ControllerPort::Two])
            .all(|(turning, connector)| {
                if turning.speed == 0 {
                    turning.since == 0
                } else {
                    bay.encoder_mut(connector).is_some()
                        && turning.since <= cut
                        && turning.next() >= cut
                }
            });
        turning
            && used.iter().all(|item| {
                (cut..=MAX_CUT).contains(&item.tick)
                    && *item == Stamped::new(item.tick, item.input())
            })
            && used.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
            && vacant.iter().all(|item| *item == Stamped::VACANT)
    }
}
