// SPDX-License-Identifier: MPL-2.0
//! Controller I/O ports (`$4016` / `$4017`) and `OUT0–OUT2` strobe latch
//! (`S-NES-SYS` §2, ADR-0029 §1.2).

use top_state::{Pod, StateError};

use super::profile::NesConsoleProfile;

/// Standard 8-button NES / Famicom controller bit assignments in serial read order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JoyButton {
    A = 0x01,
    B = 0x02,
    Select = 0x04,
    Start = 0x08,
    Up = 0x10,
    Down = 0x20,
    Left = 0x40,
    Right = 0x80,
}

/// Serializable scalar state of the two standard controller ports.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct JoyPortsState {
    #[id(1)]
    pub pad_live: [u8; 2],
    #[id(2)]
    pub mic_live: bool,
    #[id(3)]
    pub out_pending: u8,
    #[id(4)]
    pub out_latched: u8,
    #[id(5)]
    pub shift: [u8; 2],
    #[id(6)]
    pub shifts_done: [u8; 2],
}

impl JoyPortsState {
    /// Deterministic cold power-on controller state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            pad_live: [0; 2],
            mic_live: false,
            out_pending: 0,
            out_latched: 0,
            shift: [0; 2],
            shifts_done: [0; 2],
        }
    }

    /// Warm reset clears pending/latched `OUT` pins while preserving host pad levels.
    pub fn reset_warm(&mut self) {
        self.out_pending = 0;
        self.out_latched = 0;
        self.shift = [0; 2];
        self.shifts_done = [0; 2];
    }

    /// Validate scalar invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `OUT` latches carry invalid upper bits.
    pub fn validate(&self) -> Result<(), StateError> {
        if (self.out_pending & !0x07) != 0 || (self.out_latched & !0x07) != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Update the live button mask for controller port `0` or `1`.
    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        if let Some(slot) = self.pad_live.get_mut(port) {
            *slot = buttons;
        }
    }

    /// Update the live controller-2 microphone level (`FamicomRf`).
    pub fn set_mic(&mut self, active: bool) {
        self.mic_live = active;
    }

    /// Latch a CPU write to `$4016` (`D2..D0 -> OUT2..OUT0`).
    ///
    /// Pending `OUT` levels reach the pins at the next GET-to-PUT boundary (`S-NES-SYS` §2).
    pub fn write_4016(&mut self, value: u8) {
        self.out_pending = value & 0x07;
    }

    /// Commit pending `OUT0–OUT2` levels at the GET-to-PUT boundary (`S-NES-SYS` §2).
    pub fn commit_out_on_put(&mut self, profile: NesConsoleProfile) {
        self.out_latched = self.out_pending;
        if (self.out_latched & 0x01) != 0 {
            self.reload_shifts(profile);
        }
    }

    fn reload_shifts(&mut self, profile: NesConsoleProfile) {
        self.shift[0] = self.pad_live[0];
        self.shift[1] = if profile.pad2_lacks_select_start() {
            self.pad_live[1] & !(JoyButton::Select as u8 | JoyButton::Start as u8)
        } else {
            self.pad_live[1]
        };
        self.shifts_done = [0, 0];
    }

    /// CPU read of `$4016` (`port == 0`) or `$4017` (`port == 1`).
    pub fn read_port(&mut self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        if strobe {
            self.reload_shifts(profile);
        }
        let bit0 = if self.shifts_done[port] >= 8 {
            1
        } else {
            self.shift[port] & 0x01
        };
        if !strobe {
            self.shift[port] = (self.shift[port] >> 1) | 0x80;
            self.shifts_done[port] = self.shifts_done[port].saturating_add(1);
        }
        compose_port_byte(port, bit0, self.mic_live, profile, open_bus)
    }

    /// Strictly side-effect-free peek of `$4016` (`port == 0`) or `$4017` (`port == 1`).
    #[must_use]
    pub const fn peek_port(&self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        let bit0 = if strobe {
            let live = if port == 1 && profile.pad2_lacks_select_start() {
                self.pad_live[1] & !(JoyButton::Select as u8 | JoyButton::Start as u8)
            } else {
                self.pad_live[port]
            };
            live & 0x01
        } else if self.shifts_done[port] >= 8 {
            1
        } else {
            self.shift[port] & 0x01
        };
        compose_port_byte(port, bit0, self.mic_live, profile, open_bus)
    }
}

const fn compose_port_byte(
    port: usize,
    bit0: u8,
    mic_live: bool,
    profile: NesConsoleProfile,
    open_bus: u8,
) -> u8 {
    let mut driven = bit0 & 0x01;
    if port == 0 && profile.has_pad2_mic() && mic_live {
        driven |= 0x04;
    }
    let open_mask = if port == 0 {
        profile.port1_open_bus_mask()
    } else {
        profile.port2_open_bus_mask()
    };
    (open_bus & open_mask) | (driven & !open_mask)
}
