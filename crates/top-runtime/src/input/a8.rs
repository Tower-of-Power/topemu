// SPDX-License-Identifier: MPL-2.0
//! Host bindings for the hidden Atari XEGS native launch path.

use top_host_api::{HostEvent, HostEventKind, Time, a8};

pub use top_host_api::a8::keyboard::Position;

/// Convert a physical host key to a timestamped XEGS contact.
#[must_use]
pub fn key(position: Position, pressed: bool, at: Option<Time>) -> Option<HostEvent> {
    Some(event(at, a8::keyboard::by_position(position, pressed)?))
}

/// Convert a key label to a timestamped XEGS contact.
#[must_use]
pub fn character(character: char, pressed: bool, at: Option<Time>) -> Option<HostEvent> {
    Some(event(at, a8::keyboard::by_character(character, pressed)?))
}

/// Stamp an already mapped panel, device attachment, or controller report.
#[must_use]
pub const fn event(at: Option<Time>, input: a8::Input) -> HostEvent {
    HostEvent {
        at,
        kind: HostEventKind::Atari8Bit(input),
    }
}
