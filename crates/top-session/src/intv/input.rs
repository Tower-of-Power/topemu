// SPDX-License-Identifier: MPL-2.0
//! Host events to the contacts of the two hand controllers.
//!
//! No event of its own: the pad and the twelve-key keypad are events other
//! families already use. When the shared keypad (#3341) and analogue (#3334)
//! contracts exist, [`IntvSession::controller_event`] is the only function
//! that changes. Until then the disc takes 8 of its 16 directions.
//!
//! | Event | Hand controller |
//! | --- | --- |
//! | `Pad` directions | disc, 8 directions |
//! | `Pad` Y or X | top action buttons (one contact) |
//! | `Pad` B | bottom left action button |
//! | `Pad` A | bottom right action button |
//! | `AtariKeypad` | keypad, with Clear for `*` and Enter for `#` |
//!
//! Which bottom button is which contact is U-4307. Port 0 is the left hand
//! controller.

use alloc::vec::Vec;

use top_core::intv::{Action, Contacts, IntellivisionExt, Key};
use top_host_api::{ControlError, EventError, HostEventKind, PortDevice, PortSet};

use super::IntvSession;

/// The only unit: the hand controllers are wired to the console.
pub const INTV_HAND: u32 = 1;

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

/// Rows `1 2 3`, `4 5 6`, `7 8 9`, `* 0 #` with the left column in bit 0.
const KEYS: [[Key; 3]; 4] = [
    [Key::One, Key::Two, Key::Three],
    [Key::Four, Key::Five, Key::Six],
    [Key::Seven, Key::Eight, Key::Nine],
    [Key::Clear, Key::Zero, Key::Enter],
];

pub(super) fn devices() -> Vec<PortDevice> {
    [PortDevice {
        id: INTV_HAND,
        label: "Hand Controller".into(),
    }]
    .into()
}

/// Disc direction, clockwise from north in 16 steps. Opposite directions
/// cancel, because the disc tilts to one side only.
const fn disc(buttons: u16) -> Option<u8> {
    let down = buttons & pad::DOWN != 0;
    let up = buttons & pad::UP != 0;
    let left = buttons & pad::LEFT != 0;
    let right = buttons & pad::RIGHT != 0;
    match (up != down, left != right) {
        (false, false) => None,
        (true, false) => Some(if up { 0 } else { 8 }),
        (false, true) => Some(if right { 4 } else { 12 }),
        (true, true) => Some(match (up, right) {
            (true, true) => 2,
            (false, true) => 6,
            (false, false) => 10,
            (true, false) => 14,
        }),
    }
}

/// The one place where a pad becomes contacts.
fn hold_pad(contacts: &mut Contacts, buttons: u16) {
    let down = |mask| buttons & mask != 0;
    contacts.set_disc(disc(buttons));
    contacts.set_action(Action::Top, down(pad::Y | pad::X));
    contacts.set_action(Action::BottomLeft, down(pad::B));
    contacts.set_action(Action::BottomRight, down(pad::A));
}

fn hold_keypad(contacts: &mut Contacts, rows: [u8; 4]) {
    for (row, keys) in rows.into_iter().zip(KEYS) {
        for (column, key) in keys.into_iter().enumerate() {
            contacts.set_key(key, row & (1 << column) != 0);
        }
    }
}

impl IntvSession {
    pub(super) fn controller_event(&mut self, kind: &HostEventKind) -> Result<(), EventError> {
        let (HostEventKind::Pad { port, .. } | HostEventKind::AtariKeypad { port, .. }) = *kind
        else {
            return Err(EventError::Unsupported);
        };
        let index = usize::try_from(port).unwrap_or(usize::MAX);
        let held = self.input.get_mut(index).ok_or(EventError::Unsupported)?;
        let mut contacts = *held;
        match *kind {
            HostEventKind::Pad { buttons, .. } => hold_pad(&mut contacts, buttons),
            HostEventKind::AtariKeypad { rows, .. } => hold_keypad(&mut contacts, rows),
            _ => return Err(EventError::Unsupported),
        }
        self.system
            .intv_set_controller(index, contacts)
            .map_err(|_| EventError::Refused)?;
        *held = contacts;
        Ok(())
    }
}

impl PortSet for IntvSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.devices } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(INTV_HAND)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if port < 2 && device == INTV_HAND {
            Ok(())
        } else {
            Err(ControlError::Invalid)
        }
    }
}
