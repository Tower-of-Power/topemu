// SPDX-License-Identifier: MPL-2.0
//! Controller socket and the devices behind it, board specification notes
//! 10–13 in `crates/top-core/src/pce/board.rs`.
//!
//! The one socket holds either the CORE1 switchless pad ([`PadState`], `PCIO`
//! version 1) or a [`port::PortState`] topology (`PCIO` version 2): a single
//! device or a `TurboTap` with five children. A serial memory accessory
//! (Memory Base 128, note 15) sits between the console and that downstream
//! device, so it belongs around [`Input::write`], which carries SEL/CLR
//! toward the device, and [`Input::read`], which carries D3–D0 back.

mod mouse;
mod pad;
pub mod port;
mod topology;
pub mod view;

#[cfg(test)]
mod tests;

use alloc::boxed::Box;

pub mod memory_base;

use top_state::Pod;

pub use topology::{
    PceController, PceDevice, PceDeviceInput, PcePad3Switch, PcePad6Mode, PceTurbo,
};

use port::PortState;

/// Host events the board, the tray and the port hold together.
pub const QUEUE: u16 = 64;

pub const PATH: [u8; 4] = *b"INPT";
pub const CHUNK: [u8; 4] = *b"PCIO";

/// Pressed buttons. The low byte is the two-button pad's pair of four-bit
/// groups in physical D0–D3 order. Bits 8–11 are the Avenue extra buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceButtons(pub u16);

impl PceButtons {
    pub const I: u16 = 0x0001;
    pub const II: u16 = 0x0002;
    pub const SELECT: u16 = 0x0004;
    pub const RUN: u16 = 0x0008;
    pub const UP: u16 = 0x0010;
    pub const RIGHT: u16 = 0x0020;
    pub const DOWN: u16 = 0x0040;
    pub const LEFT: u16 = 0x0080;
    pub const III: u16 = 0x0100;
    pub const IV: u16 = 0x0200;
    pub const V: u16 = 0x0400;
    pub const VI: u16 = 0x0800;
    pub const ALL: u16 = 0x0fff;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct PadState {
    #[id(1)]
    pub pins: u8,
    #[id(2)]
    pub pressed: u8,
}

impl PadState {
    /// SEL and CLR start low (board note 16). The host has pressed nothing.
    const POWER_ON: Self = Self {
        pins: 0,
        pressed: 0,
    };
}

impl Default for PadState {
    fn default() -> Self {
        Self::POWER_ON
    }
}

pub enum Input {
    Pad(PadState),
    Port(Box<PortState>),
}

impl Input {
    pub fn new(controller: PceController) -> Self {
        if controller.is_digital() {
            Self::Pad(PadState::default())
        } else {
            Self::Port(Box::new(PortState::new(controller)))
        }
    }

    pub fn read(&self, japanese: bool, expansion_present: bool) -> u8 {
        let data = match self {
            Self::Pad(pad) => match pad.pins {
                0 => !pad.pressed & 15,
                1 => !(pad.pressed >> 4) & 15,
                _ => 0,
            },
            Self::Port(port) => port.nibble(),
        };
        data | 0x30 | (u8::from(japanese) << 6) | (u8::from(!expansion_present) << 7)
    }

    /// The new line levels, only when either pin changed. `at` is the grid
    /// tick of the write, which times the mouse packet.
    pub fn write(&mut self, data: u8, at: u64) -> Option<u8> {
        let pins = data & 3;
        let changed = match self {
            Self::Pad(pad) => core::mem::replace(&mut pad.pins, pins) != pins,
            Self::Port(port) => port.write(pins, at),
        };
        changed.then_some(pins)
    }

    /// Levels for the CORE1 pad. Port topologies take [`port::PortState`]
    /// events instead.
    pub fn press(&mut self, pressed: PceButtons) {
        if let Self::Pad(pad) = self {
            pad.pressed = pressed.0.to_le_bytes()[0];
        }
    }

    /// Board reset: lines low and every protocol position cleared. Held
    /// buttons and physical switches survive.
    pub fn reset(&mut self) -> Option<u8> {
        let changed = match self {
            Self::Pad(pad) => core::mem::replace(&mut pad.pins, 0) != 0,
            Self::Port(port) => port.reset(),
        };
        changed.then_some(0)
    }

    pub const fn port(&self) -> Option<&PortState> {
        match self {
            Self::Pad(_) => None,
            Self::Port(port) => Some(port),
        }
    }

    pub fn port_mut(&mut self) -> Option<&mut PortState> {
        match self {
            Self::Pad(_) => None,
            Self::Port(port) => Some(port),
        }
    }

    /// Both scalar forms. The one the topology does not use stays default.
    pub fn save(&self) -> (PadState, PortState) {
        match self {
            Self::Pad(pad) => (*pad, PortState::default()),
            Self::Port(port) => (PadState::default(), **port),
        }
    }

    pub fn load(&mut self, pad: PadState, saved: &PortState) {
        match self {
            Self::Pad(live) => *live = pad,
            Self::Port(live) => **live = *saved,
        }
    }
}
