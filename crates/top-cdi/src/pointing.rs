// SPDX-License-Identifier: MPL-2.0
//! CD-i pointing devices: the serial protocol of the controller ports.
//!
//! # Overview
//!
//! Every CD-i controller is a pointing device on a serial line. Official
//! \[1].
//!
//! | Item | Value |
//! |---|---|
//! | Electrical | RS-232 levels on an 8-pin mini-DIN |
//! | Rate | 1200 baud, or 9600 baud |
//! | Frame | 7 data bits, 2 stop bits |
//! | Identification | the player toggles RTS, the device answers one byte |
//!
//! | Identification byte | Device class | Examples |
//! |---|---|---|
//! | `M` | relative | mouse, trackball |
//! | `J` | maneuvering | gamepad, joystick |
//! | `T` | absolute | graphics tablet |
//! | `S` | absolute screen | light pen, light gun |
//!
//! # Packets
//!
//! Relative and maneuvering devices send three bytes of 7 bits:
//!
//! ```text
//! byte 0   1  b1 b2 Y7 Y6 X7 X6
//! byte 1   0  X5 X4 X3 X2 X1 X0
//! byte 2   0  Y5 Y4 Y3 Y2 Y1 Y0
//! ```
//!
//! X and Y are signed 8-bit movements; right and down are positive.
//!
//! # Behaviour and quirks
//!
//! 1. **Relative devices send on change.** A mouse is silent while nothing
//!    moves and no button changes.
//! 2. **Maneuvering devices repeat.** A gamepad sends continuously while it
//!    is deflected, at most 40 packets per second at 1200 baud.
//! 3. **Absolute devices** send four bytes with 10-bit X and Y and a
//!    pen-down bit. Their bit layout is in \[1] and is transcribed with the
//!    input ticket; it is not encoded here.
//! 4. **Keyboards** use other identification bytes and their own documents;
//!    out of the first plan.
//! 5. **Packet time.** A byte is 10 bit times on the line (start, 7 data, 2
//!    stop), so a three-byte packet takes 30 bit times: 25 ms at 1200 baud,
//!    which is where the 40 packets per second of quirk 2 comes from.
//!    Arithmetic on \[1].
//!
//! # References
//!
//! - \[1] Philips, *CD-i pointing devices* note, August 1990.
//!   <https://icdia.co.uk/docs/pointing_devices.pdf>

/// Line rates in baud.
pub const BAUD_STANDARD: u32 = 1200;
pub const BAUD_FAST: u32 = 9600;
/// Bit times of one byte on the line (quirk 5).
pub const BITS_PER_BYTE: u32 = 10;
/// Bytes of a relative or maneuvering packet, and of an absolute packet.
pub const RELATIVE_PACKET_BYTES: usize = 3;
pub const ABSOLUTE_PACKET_BYTES: usize = 4;
/// Highest packet rate of a maneuvering device at 1200 baud.
pub const MANEUVERING_PACKETS_PER_SECOND: u32 = 40;

/// Marker bit of the first byte of a packet.
pub const SYNC: u8 = 0x40;
/// Button bits in the first byte.
pub const BUTTON_1: u8 = 0x20;
pub const BUTTON_2: u8 = 0x10;

/// Device class, from the identification byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceClass {
    Relative,
    Maneuvering,
    Absolute,
    AbsoluteScreen,
}

impl DeviceClass {
    /// The byte the device answers when the player toggles RTS.
    #[must_use]
    pub const fn identification(self) -> u8 {
        match self {
            Self::Relative => b'M',
            Self::Maneuvering => b'J',
            Self::Absolute => b'T',
            Self::AbsoluteScreen => b'S',
        }
    }

    /// The class of an identification byte.
    #[must_use]
    pub const fn from_identification(byte: u8) -> Option<Self> {
        match byte & 0x7f {
            b'M' => Some(Self::Relative),
            b'J' => Some(Self::Maneuvering),
            b'T' => Some(Self::Absolute),
            b'S' => Some(Self::AbsoluteScreen),
            _ => None,
        }
    }

    /// Bytes per packet.
    #[must_use]
    pub const fn packet_bytes(self) -> usize {
        match self {
            Self::Relative | Self::Maneuvering => RELATIVE_PACKET_BYTES,
            Self::Absolute | Self::AbsoluteScreen => ABSOLUTE_PACKET_BYTES,
        }
    }
}

/// One report of a relative or maneuvering device.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Motion {
    pub button_1: bool,
    pub button_2: bool,
    /// Positive is right.
    pub x: i8,
    /// Positive is down.
    pub y: i8,
}

impl Motion {
    /// The three bytes on the line, first byte first.
    #[must_use]
    pub const fn encode(self) -> [u8; RELATIVE_PACKET_BYTES] {
        let [x] = self.x.to_ne_bytes();
        let [y] = self.y.to_ne_bytes();
        let mut first = SYNC | ((y >> 6) << 2) | (x >> 6);
        if self.button_1 {
            first |= BUTTON_1;
        }
        if self.button_2 {
            first |= BUTTON_2;
        }
        [first, x & 0x3f, y & 0x3f]
    }

    /// Rebuilds a report from three received bytes. `None` when the first
    /// byte lacks the marker or a later byte carries it.
    #[must_use]
    pub const fn decode(bytes: [u8; RELATIVE_PACKET_BYTES]) -> Option<Self> {
        if bytes[0] & SYNC == 0 || bytes[1] & SYNC != 0 || bytes[2] & SYNC != 0 {
            return None;
        }
        let x = ((bytes[0] & 0x03) << 6) | (bytes[1] & 0x3f);
        let y = ((bytes[0] & 0x0c) << 4) | (bytes[2] & 0x3f);
        Some(Self {
            button_1: bytes[0] & BUTTON_1 != 0,
            button_2: bytes[0] & BUTTON_2 != 0,
            x: i8::from_ne_bytes([x]),
            y: i8::from_ne_bytes([y]),
        })
    }
}
