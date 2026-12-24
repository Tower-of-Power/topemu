// SPDX-License-Identifier: MPL-2.0
//! Console ports 0, 1, 4 and 5: front-panel buttons, the two hand
//! controllers and the outputs that feed the video and tone circuits (crate
//! header, port map and quirks 2 and 3).
//!
//! All values are in program terms. A port read gives the output latch OR
//! what the outside asserts; a switch that is **released** asserts its bit,
//! so a pressed switch reads 0 once the program has cleared the latch.

/// Port 0 output: pulsing this bit requests a frame-buffer write.
pub const PORT0_WRITE_STROBE: u8 = 0x20;
/// Port 0 output: 1 disables the controller input buffers.
pub const PORT0_CONTROLLER_DISABLE: u8 = 0x40;
/// Port 0 input bits that carry the four front-panel buttons.
pub const PORT0_BUTTONS: u8 = 0x0f;
/// Port 1 output: the two colour bits of the cell being written.
pub const PORT1_COLOUR: u8 = 0xc0;
/// Port 4 output: the complemented column, seven bits.
pub const PORT4_COLUMN: u8 = 0x7f;
/// Port 5 output: the complemented row, six bits.
pub const PORT5_ROW: u8 = 0x3f;
/// Port 5 output: the tone select, two bits.
pub const PORT5_TONE: u8 = 0xc0;

/// Front-panel button bits, set when pressed. The first four are bits of port
/// 0. Reset drives the CPU reset pin and no port.
pub mod button {
    pub const TIME: u8 = 0x01;
    pub const MODE: u8 = 0x02;
    pub const HOLD: u8 = 0x04;
    pub const START: u8 = 0x08;
    pub const RESET: u8 = 0x10;
}

/// Hand controller switch bits, set when closed.
pub mod switch {
    pub const RIGHT: u8 = 0x01;
    pub const LEFT: u8 = 0x02;
    pub const BACK: u8 = 0x04;
    pub const FORWARD: u8 = 0x08;
    pub const TWIST_COUNTER_CLOCKWISE: u8 = 0x10;
    pub const TWIST_CLOCKWISE: u8 = 0x20;
    pub const PULL: u8 = 0x40;
    pub const PUSH: u8 = 0x80;
    /// Right-controller bits whose buffers the port 0 bit does not gate
    /// (quirk 3).
    pub const UNGATED_ON_RIGHT: u8 = 0x3f;
}

/// The switches a person holds at one instant; a set bit is a closed switch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Panel {
    /// [`button`] bits.
    pub buttons: u8,
    /// [`switch`] bits of the right hand controller (port 1).
    pub right: u8,
    /// [`switch`] bits of the left hand controller (port 4).
    pub left: u8,
}

impl Panel {
    /// What the buttons assert on port 0. Bits 4 to 7 have no input.
    #[must_use]
    pub const fn port0(self) -> u8 {
        !self.buttons & PORT0_BUTTONS
    }

    /// What the right controller asserts on port 1, given the port 0 latch.
    /// Bits 0 to 5 pass through plain inverters; only bits 6 and 7 go
    /// through the gated buffer.
    #[must_use]
    pub const fn port1(self, port0_latch: u8) -> u8 {
        let released = !self.right;
        if port0_latch & PORT0_CONTROLLER_DISABLE == 0 {
            released
        } else {
            released & switch::UNGATED_ON_RIGHT
        }
    }

    /// What the left controller asserts on port 4, given the port 0 latch.
    /// All eight bits go through the gated buffer.
    #[must_use]
    pub const fn port4(self, port0_latch: u8) -> u8 {
        if port0_latch & PORT0_CONTROLLER_DISABLE == 0 {
            !self.left
        } else {
            0
        }
    }
}
