// SPDX-License-Identifier: MPL-2.0
//! The device contract and the standard controller's condition.
//!
//! ## Controller condition
//!
//! The reply to a get-condition request for the controller function is a
//! data transfer of three words: the function word, then eight bytes.
//! Official \[5] §4.1 and §5.1.
//!
//! | Byte | Field |
//! |---|---|
//! | 0..2 | Buttons, little-endian, active low |
//! | 2 | Right trigger, 0 released to 255 pressed |
//! | 3 | Left trigger |
//! | 4 | Stick X, 0 left, 128 centre, 255 right |
//! | 5 | Stick Y, 0 up, 128 centre, 255 down |
//! | 6 | Second stick X (128 when absent) |
//! | 7 | Second stick Y (128 when absent) |
//!
//! Button bits: 0 C, 1 B, 2 A, 3 Start, 4 up, 5 down, 6 left, 7 right, 8 Z,
//! 9 Y, 10 X, 11 D, 12..15 second pad up, down, left, right. The standard
//! controller has neither C, Z, D nor the second pad; its function
//! definition word says which bits exist. Official \[5] §3.3 and \[6] §4.1.
//! \[1] §5.2 prints the bytes `00 06 0F FE` for it. That does not fit the
//! buttons it lists: with X and Y in bits 10 and 9 and four analogue axes
//! from bit 16 on, the word is `000F06FE`, and \[6] §3.1 prints that.
//!
//! The special controllers reuse this layout with other meanings for the
//! analogue bytes (U-5272). References are those of the crate header.

use top_state::pod_struct;

use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DeviceInfo, FunctionSet};

/// What a device answers: the reply command and how many payload words it
/// wrote.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reply {
    /// Reply command.
    pub command: Command,
    /// Payload words written to the output buffer.
    pub words: u8,
}

impl Reply {
    /// The device stays silent; the transport stores its no-response word.
    pub const NONE: Self = Self {
        command: Command::NoResponse,
        words: 0,
    };
    /// An acknowledge with no data.
    pub const ACK: Self = Self {
        command: Command::DeviceReply,
        words: 0,
    };
    /// The command is not known to the device.
    pub const UNKNOWN: Self = Self {
        command: Command::UnknownCommand,
        words: 0,
    };
    /// The addressed function is not implemented by the device.
    pub const UNSUPPORTED: Self = Self {
        command: Command::FunctionNotSupported,
        words: 0,
    };
    /// Ask the host to resend a malformed request.
    pub const RESEND: Self = Self {
        command: Command::RequestResend,
        words: 0,
    };
}

/// A Maple device: a main device on a port or a sub-device in a socket.
///
/// The transport calls [`Device::request`] once per frame addressed to the
/// device, at the emulated instant the frame ends. Reply latency is the
/// transport's concern (U-5271). Routing to sub-devices is done by the
/// part that hosts them, not by this trait.
pub trait Device {
    /// The device status block.
    fn info(&self) -> DeviceInfo;

    /// Handles one request. `command` is the raw command byte and `payload`
    /// its additional words as loaded from memory (little-endian). The
    /// device writes its reply payload to `out` and returns the reply
    /// command and length.
    fn request(
        &mut self,
        command: u8,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
    ) -> Reply;
}

/// The input state of a standard controller, in wire form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerCondition {
    /// Button bits, active low.
    pub buttons: u16,
    /// Right and left trigger.
    pub triggers: [u8; 2],
    /// Stick X, stick Y, second stick X, second stick Y.
    pub axes: [u8; 4],
}

pod_struct!(ControllerCondition {
    1 => buttons: u16,
    2 => triggers: [u8; 2],
    3 => axes: [u8; 4],
});

impl ControllerCondition {
    /// C button.
    pub const C: u16 = 1 << 0;
    /// B button.
    pub const B: u16 = 1 << 1;
    /// A button.
    pub const A: u16 = 1 << 2;
    /// Start button.
    pub const START: u16 = 1 << 3;
    /// Pad up.
    pub const UP: u16 = 1 << 4;
    /// Pad down.
    pub const DOWN: u16 = 1 << 5;
    /// Pad left.
    pub const LEFT: u16 = 1 << 6;
    /// Pad right.
    pub const RIGHT: u16 = 1 << 7;
    /// Z button.
    pub const Z: u16 = 1 << 8;
    /// Y button.
    pub const Y: u16 = 1 << 9;
    /// X button.
    pub const X: u16 = 1 << 10;
    /// D button.
    pub const D: u16 = 1 << 11;

    /// Nothing pressed, triggers released, sticks centred.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            buttons: 0xFFFF,
            triggers: [0; 2],
            axes: [0x80; 4],
        }
    }

    /// The three payload words of the data-transfer reply.
    #[must_use]
    pub const fn to_words(self) -> [u32; 3] {
        let [low, high] = self.buttons.to_le_bytes();
        [
            FunctionSet::CONTROLLER.to_wire(),
            u32::from_le_bytes([low, high, self.triggers[0], self.triggers[1]]),
            u32::from_le_bytes(self.axes),
        ]
    }
}
