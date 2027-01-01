// SPDX-License-Identifier: MPL-2.0
//! Host events to the console's two hand controllers and the optional ECS pair.
//!
//! The disc and the action buttons are the declared device [`HAND`] and take
//! `Device`; `Pad` is refused (ADR-0065). The twelve keys are
//! declared in [`KEYS`](super::KEYS) and take `Keys`, and the older
//! `AtariKeypad` beside it (ADR-0067). Each event sets its own part of the
//! contacts. The machine holds them, so `device_state` and `key_state` answer
//! after a load.
//!
//! | Event | Hand controller |
//! | --- | --- |
//! | `Device` axes 0 and 1 | disc, 16 directions: the nearest one to the position |
//! | `Device` bits 1, 0, 8 | top, bottom left and bottom right action buttons |
//! | `Keys` | keypad, a code for each key |
//! | `AtariKeypad` | keypad, with Clear for `*` and Enter for `#` |
//!
//! Which bottom button is which contact is U-4307. Port 0 is the left hand
//! controller. Ports 2 and 3 repeat that order on the ECS. A keyboard
//! chosen on port 2 takes both sockets. It receives one `Keys` set on
//! port 2. Selecting a hand controller restores the pair.
//!
//! The disc is a ring of contacts and not a stick: the console sees a direction
//! and no distance. Every position away from the centre therefore presses it.
//! The dead zone is the host's, which sends the exact centre inside it.

use top_core::intv::{Action, Contacts, EcsInput, IntellivisionExt, Key};
use top_host_api::{
    ControlError, DeviceControls, DeviceInput, DevicePath, EventError, PortDevice, PortSet, Time,
    controls::{Axis, ControlKind, ControlSpec, Hint, Rest, admit_device},
    keys::{DeviceKeys, KeySet, admit_keys},
};

use super::{COMPUTER_KEYS, IntvSession, KEYS, MUSIC_KEYS, keys::held_set};

/// The hand controller, on either sound chip.
pub const INTV_HAND: u32 = 1;
/// ECS Computer Keyboard.
pub const INTV_COMPUTER: u32 = 3;
/// ECS Music Synthesizer, a keyboard subclass.
pub const INTV_MUSIC: u32 = 0x103;

/// The end of each disc axis. The centre is 0.
const TILT: i32 = 127;

const fn tilt(key: &'static str, label: &'static str, slot: u8, axis: Axis) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Absolute {
            slot,
            low: -TILT,
            high: TILT,
            rest: Rest::Springs(0),
            travel: None,
        },
        hint: Hint::Stick { index: 0, axis },
    }
}

/// The bit is the pad button of the same place.
const fn button(key: &'static str, label: &'static str, bit: u8) -> ControlSpec {
    ControlSpec {
        key,
        label,
        kind: ControlKind::Action {
            bit,
            latching: false,
        },
        hint: Hint::Pad(bit),
    }
}

/// The action bits of [`HAND`].
const ACTIONS: [(Action, u8); 3] = [
    (Action::Top, 1),
    (Action::BottomLeft, 0),
    (Action::BottomRight, 8),
];

/// The disc and the action buttons. The two top buttons are one contact, so
/// they are one control. The twelve keys are in
/// [`KEYS`].
pub const HAND: DeviceControls = DeviceControls {
    key: "intv-hand",
    controls: &[
        tilt("disc-x", "Disc left and right", 0, Axis::X),
        tilt("disc-y", "Disc up and down", 1, Axis::Y),
        button("top", "Top buttons", ACTIONS[0].1),
        button("bottom-left", "Bottom left button", ACTIONS[1].1),
        button("bottom-right", "Bottom right button", ACTIONS[2].1),
    ],
    motors: &[],
};

/// Rows `1 2 3`, `4 5 6`, `7 8 9`, `* 0 #` with the left column in bit 0.
const KEY_ROWS: [[Key; 3]; 4] = [
    [Key::One, Key::Two, Key::Three],
    [Key::Four, Key::Five, Key::Six],
    [Key::Seven, Key::Eight, Key::Nine],
    [Key::Clear, Key::Zero, Key::Enter],
];

pub(super) fn devices() -> [PortDevice; 3] {
    [
        (INTV_HAND, "Hand Controller"),
        (INTV_COMPUTER, "ECS Computer Keyboard"),
        (INTV_MUSIC, "ECS Music Synthesizer"),
    ]
    .map(|(id, label)| PortDevice {
        id,
        label: label.into(),
    })
}

/// The disc direction nearest to a position, `y` downwards.
///
/// The borders lie halfway between two directions, at 11.25 and 33.75 degrees
/// from an axis, whose tangents are 0.1989 and 0.6682.
const fn nearest(x: i32, y: i32) -> Option<u8> {
    if x == 0 && y == 0 {
        return None;
    }
    let (across, along) = (x.abs(), y.abs());
    // Steps of 22.5 degrees from the vertical.
    let steps = if across * 10_000 < along * 1_989 {
        0
    } else if across * 10_000 < along * 6_682 {
        1
    } else if along * 10_000 > across * 6_682 {
        2
    } else if along * 10_000 > across * 1_989 {
        3
    } else {
        4
    };
    Some(match (x >= 0, y <= 0) {
        (true, true) => steps,
        (true, false) => 8 - steps,
        (false, false) => 8 + steps,
        (false, true) => (16 - steps) % 16,
    })
}

/// A position at the edge of the disc in each direction, clockwise from north.
pub const DISC_POSITIONS: [[i32; 2]; 16] = {
    /// `TILT` times the sine of 0 to 4 steps of 22.5 degrees.
    const SINE: [i32; 5] = [0, 49, 90, 117, TILT];
    let mut edge = [[0; 2]; 16];
    let mut step = 0;
    while step <= 4 {
        let (across, along) = (SINE[step], SINE[4 - step]);
        edge[step] = [across, -along];
        edge[8 - step] = [across, along];
        edge[8 + step] = [-across, along];
        edge[(16 - step) % 16] = [-across, -along];
        step += 1;
    }
    edge
};

fn hold_device(contacts: &mut Contacts, input: &DeviceInput) {
    contacts.set_disc(nearest(input.axes[0], input.axes[1]));
    for (action, bit) in ACTIONS {
        contacts.set_action(action, input.actions & (1 << bit) != 0);
    }
}

/// A sample that gives these contacts. The machine keeps the direction of the
/// disc and not the position it came from.
fn sample(contacts: Contacts) -> DeviceInput {
    let mut input = DeviceInput::default();
    if let Some([x, y]) = contacts
        .disc
        .checked_sub(1)
        .and_then(|direction| DISC_POSITIONS.get(usize::from(direction)))
    {
        input.axes[..2].copy_from_slice(&[*x, *y]);
    }
    for (action, bit) in ACTIONS {
        if contacts.actions & (1 << action as u8) != 0 {
            input.actions |= 1 << bit;
        }
    }
    input
}

fn hold_keypad(contacts: &mut Contacts, rows: [u8; 4]) {
    for (row, keys) in rows.into_iter().zip(KEY_ROWS) {
        for (column, key) in keys.into_iter().enumerate() {
            contacts.set_key(key, row & (1 << column) != 0);
        }
    }
}

/// The controller at a path.
fn hand(path: DevicePath) -> Option<usize> {
    (path == DevicePath::port(path.port)).then_some(path.port as usize)
}

impl IntvSession {
    pub(super) fn keys_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        down: &KeySet,
    ) -> Result<(), EventError> {
        admit_keys(self, self.cut(), at, path, down)?;
        if matches!(self.device(path.port), Some(INTV_COMPUTER | INTV_MUSIC)) {
            return self
                .system
                .intv_set_ecs_keys(down.0[0])
                .map_err(|_| EventError::Refused);
        }
        let index = hand(path).ok_or(EventError::Unsupported)?;
        let mut contacts = self.held(index).ok_or(EventError::Unsupported)?;
        for key in KEY_ROWS.into_iter().flatten() {
            contacts.set_key(key, down.contains(key as u8));
        }
        self.hold(index, contacts)
    }

    /// The older event of the keypad.
    pub(super) fn keypad_event(&mut self, port: u32, rows: [u8; 4]) -> Result<(), EventError> {
        let index = hand(DevicePath::port(port)).ok_or(EventError::Unsupported)?;
        let mut contacts = self.held(index).ok_or(EventError::Unsupported)?;
        hold_keypad(&mut contacts, rows);
        self.hold(index, contacts)
    }

    pub(super) fn device_event(
        &mut self,
        at: Option<Time>,
        path: DevicePath,
        input: &DeviceInput,
    ) -> Result<(), EventError> {
        admit_device(self, self.cut(), at, path, input)?;
        let index = hand(path).ok_or(EventError::Unsupported)?;
        let mut contacts = self.held(index).ok_or(EventError::Unsupported)?;
        hold_device(&mut contacts, input);
        self.hold(index, contacts)
    }

    /// The contacts the machine holds closed now.
    fn held(&self, index: usize) -> Option<Contacts> {
        self.system.machine().board().controller(index)
    }

    fn hold(&mut self, index: usize, contacts: Contacts) -> Result<(), EventError> {
        self.system
            .intv_set_controller(index, contacts)
            .map_err(|_| EventError::Refused)
    }
}

impl PortSet for IntvSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        match port {
            0 | 1 => &self.devices[..1],
            2 if self.system.machine().board().profile().ecs => &self.devices,
            3 if self.system.machine().board().profile().ecs => &self.devices[..1],
            _ => &[],
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        if port == 2 {
            return Some(match self.system.machine().board().ecs_input()?.0 {
                EcsInput::Controllers => INTV_HAND,
                EcsInput::Computer => INTV_COMPUTER,
                EcsInput::Music => INTV_MUSIC,
            });
        }
        self.held(port as usize).map(|_| INTV_HAND)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            return Ok(());
        }
        let input = match (port, device) {
            (2 | 3, INTV_HAND) => EcsInput::Controllers,
            (2, INTV_COMPUTER) => EcsInput::Computer,
            (2, INTV_MUSIC) => EcsInput::Music,
            _ => return Err(ControlError::Invalid),
        };
        self.system
            .intv_connect_ecs(input)
            .map_err(|_| ControlError::Invalid)
    }

    fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
        self.held(hand(path)?).map(|_| &HAND)
    }

    fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
        self.held(hand(path)?).map(sample)
    }

    fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
        if path != DevicePath::port(path.port) {
            return None;
        }
        match self.device(path.port)? {
            INTV_HAND => Some(&KEYS),
            INTV_COMPUTER => Some(&COMPUTER_KEYS),
            INTV_MUSIC => Some(&MUSIC_KEYS),
            _ => None,
        }
    }

    fn key_state(&self, path: DevicePath) -> Option<KeySet> {
        if path == DevicePath::port(2) {
            let (input, keys) = self.system.machine().board().ecs_input()?;
            if input != EcsInput::Controllers {
                return Some(KeySet([keys, 0, 0, 0]));
            }
        }
        Some(held_set(self.held(hand(path)?)?.keys))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_of_sixteen_directions_wins() {
        assert_eq!(HAND.validate(), Ok(()));
        assert_eq!(nearest(0, 0), None);
        for (direction, [x, y]) in (0..).zip(DISC_POSITIONS) {
            assert_eq!(nearest(x, y), Some(direction));
            // The distance from the centre does not matter.
            assert_eq!(nearest(x * 2, y * 2), Some(direction));
        }
        // Both ends of two switches: a direction pad reaches the diagonals.
        let ends = [
            (0, [0, -TILT]),
            (2, [TILT, -TILT]),
            (4, [TILT, 0]),
            (6, [TILT, TILT]),
            (8, [0, TILT]),
            (10, [-TILT, TILT]),
            (12, [-TILT, 0]),
            (14, [-TILT, -TILT]),
        ];
        for (direction, [x, y]) in ends {
            assert_eq!(nearest(x, y), Some(direction));
        }
        // Either side of the borders at 11.25, 33.75, 56.25 and 78.75 degrees.
        for (degrees, x, direction) in [(11, 24, 0), (12, 27, 1), (33, 82, 1), (34, 86, 2)] {
            assert_eq!(nearest(x, -TILT), Some(direction), "{degrees}");
            assert_eq!(nearest(TILT, -x), Some(4 - direction), "{degrees}");
        }
    }

    #[test]
    fn a_sample_of_the_held_contacts_gives_them_again() {
        for disc in 0..=16 {
            for actions in 0..8 {
                let held = Contacts {
                    keys: 0,
                    actions,
                    disc,
                };
                let input = sample(held);
                assert_eq!(HAND.check(&input), Ok(()));
                let mut again = Contacts::RELEASED;
                hold_device(&mut again, &input);
                assert_eq!(again, held);
            }
        }
    }
}
