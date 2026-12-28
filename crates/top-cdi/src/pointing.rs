// SPDX-License-Identifier: MPL-2.0
//! # CD-i pointing devices: serial protocol and four device classes
//!
//! ## Overview
//!
//! Every CD-i controller is a pointing device on an asynchronous serial line
//! wired to the player's control microcontroller (the SLAVE on Mono-I boards,
//! not the SCC68070 UART). Green Book Appendix VII.2 §2.5.1.1 \[2] defines
//! four pointing-device classes; the Philips pointing-device technical note
//! \[1] specifies the electrical interface, serial framing, identification
//! handshake, and 3-byte and 4-byte wire packets. Confidence: **official**
//! \[1]\[2] for the classes, line parameters, ID bytes, 3-byte packet layout,
//! and 4-byte 10-bit absolute coordinate format; implementation choices are
//! marked `choice` and tracked in \[U-4661].
//!
//! | Item | Value | Source |
//! |---|---|---|
//! | Electrical | RS-232 levels on an 8-pin mini-DIN | official \[1] |
//! | Rate | 1200 baud (standard), or 9600 baud (optional) | official \[1] |
//! | Frame | 1 start bit (`0`), 7 data bits LSB-first, no parity, 2 stop bits (`11`) | official \[1] |
//! | Handshake | player negates then asserts `RTS`; device raises `CTS` and sends 1-byte ID | official \[1] (timing [U-4661]) |
//!
//! | ID byte | Binary (7-bit) | Device class | Packet | Max rate (1200 baud) | Examples |
//! |---|---|---|---|---|---|
//! | `M` (`0x4D`) | `1001101` | Relative coordinate | 3 bytes | 40 pkt/s | mouse, trackball |
//! | `J` (`0x4A`) | `1001010` | Maneuvering | 3 bytes | 40 pkt/s | gamepad, D-pad, thumbstick |
//! | `T` (`0x54`) | `1010100` | Absolute coordinate | 4 bytes | 30 pkt/s | graphics tablet |
//! | `S` (`0x53`) | `1010011` | Absolute screen | 4 bytes | 30 pkt/s | light pen, touchscreen, light gun |
//!
//! ## Packet layouts
//!
//! All bytes on the line are 7-bit (`d6..d0`, bit 7 is always `0`). Bit 6
//! (`SYNC = 0x40`) is `1` on byte 0 and `0` on every continuation byte so the
//! receiver resynchronizes after a dropped or corrupted byte.
//!
//! ### 3-byte relative and maneuvering packet (`M`, `J`)
//!
//! ```text
//! byte 0   1  b1  b2  Y7  Y6  X7  X6
//! byte 1   0  X5  X4  X3  X2  X1  X0
//! byte 2   0  Y5  Y4  Y3  Y2  Y1  Y0
//! ```
//!
//! `X` and `Y` are two's-complement signed 8-bit displacements (`-128..=127`);
//! right (`+X`) and down (`+Y`) are positive. `b1` (`0x20`) and `b2` (`0x10`)
//! are active-high button states. Official \[1].
//!
//! ### 4-byte absolute and absolute-screen packet (`T`, `S`)
//!
//! ```text
//! byte 0   1  b1  b2  X9  X8  X7  X6
//! byte 1   0  pd   0  Y9  Y8  Y7  Y6
//! byte 2   0  X5  X4  X3  X2  X1  X0
//! byte 3   0  Y5  Y4  Y3  Y2  Y1  Y0
//! ```
//!
//! `X` and `Y` are unsigned 10-bit coordinates (`0..=1023`, `$000..=$3FF`)
//! with `(0, 0)` at top-left and `(1023, 1023)` at bottom-right. `pd` (`0x20`
//! in byte 1) is the pen-down / active-area contact flag (`1` = pen/finger on
//! active surface, `0` = lifted or out of range); bit 4 of byte 1 is reserved
//! `0`. Official \[1] (bit-4 receive tolerance is [U-4661]).
//!
//! ## Behaviour and quirks
//!
//! 1. **Relative devices (`M`) send on change.** A mouse or trackball is
//!    silent while nothing moves and no button changes. Pending deltas clamp
//!    to `-128..=127` per packet without sign wraparound and clear on latch.
//!    Official \[1] for change-only reporting; saturation/clear rule is
//!    `choice` ([U-4661]).
//! 2. **Maneuvering devices (`J`) repeat while deflected.** A D-pad,
//!    thumbstick, or joystick holds its `(X, Y)` deflection across packets and
//!    transmits continuously at up to 40 packets per second at 1200 baud while
//!    `(X, Y) != (0, 0)`. It is silent when centered with unchanged buttons
//!    and transmits immediately whenever a button changes state. Official \[1].
//! 3. **Absolute (`T`) and absolute-screen (`S`) devices** both use the 4-byte
//!    10-bit packet format. While `pd` is `1`, packets stream continuously at
//!    up to 30 packets per second at 1200 baud. A button change or `pd`
//!    transition (including pen lift `1 -> 0`) dispatches a packet even when
//!    not touching, after which the device falls silent while lifted.
//!    Coordinates above `1023` clamp to `1023` without wrapping. Packet layout
//!    from \[1]; lifted-motion silence, strict bit-4 check, and display
//!    scaling are `choice` ([U-4661]).
//! 4. **7N2 framing and packet time.** Each byte occupies 10 bit times on the
//!    wire (1 start, 7 data, 2 stop): `1/120 s` (8.333 ms) at 1200 baud. A
//!    3-byte packet takes 30 bit times (25 ms -> 40 pkt/s); a 4-byte packet
//!    takes 40 bit times (33.333 ms -> 30 pkt/s). Arithmetic on \[1].
//! 5. **`RTS`/`CTS` identification handshake.** Negating `RTS` aborts any
//!    in-flight packet and drops `CTS`. Asserting `RTS` raises `CTS` and
//!    causes the device to send its 1-byte identification character before
//!    resuming normal packet reports. Exact minimum `RTS` low pulse width,
//!    device response delay, and Mono-I `CTS` wiring are undocumented
//!    ([U-4661]).
//! 6. **Display scaling and dual-port arbitration.** Scaling 10-bit absolute
//!    coordinates `(0..=1023, 0..=1023)` into the SLAVE's `(0..=767, 0..=559)`
//!    Channel A range, mapping `pd == 0` to `POINTER_ACTIVE`, per-class `0xF3`
//!    pointer-type codes, and simultaneous front/rear port arbitration on
//!    Mono-I are undocumented ([U-4661], [U-4660]).
//! 7. **Keyboards** use separate identification bytes and protocols; out of
//!    the first plan.
//!
//! ## Known unknowns
//!
//! - [U-4660]: SLAVE channel messages, Channel B, and internal ROM versions.
//! - [U-4661]: pointing-device `RTS`/`CTS` timing, 10-bit absolute scaling in
//!   SLAVE firmware, `0xF3` per-class codes, and dual-port arbitration.
//!
//! ## References
//!
//! - \[1] Philips, *CD-i pointing devices* note, August 1990.
//!   <https://icdia.co.uk/docs/pointing_devices.pdf>
//! - \[2] Philips / Sony, *CD-i Full Functional Specification* (Green Book),
//!   Appendix VII.2, §2.5.1.1 (Pointing Devices).
//!   <https://icdia.co.uk/docs/>
//! - \[3] cdifan, *cdichips*, `mc6805slave.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/mc6805slave.md>
//!
//! [U-4660]: ../../../docs/unknowns/U-4660-cdi-slave-messages.md
//! [U-4661]: ../../../docs/unknowns/U-4661-cdi-pointing-devices.md

use top_state::{pod_enum, pod_struct};

/// Standard and optional fast line rates in baud.
pub const BAUD_STANDARD: u32 = 1200;
pub const BAUD_FAST: u32 = 9600;
/// Bit times of one 7N2 byte on the wire (1 start, 7 data, 2 stop; quirk 4).
pub const BITS_PER_BYTE: u32 = 10;
/// Byte periods per second at the standard 1200-baud line rate (`120`).
pub const BYTES_PER_SECOND_STANDARD: u32 = BAUD_STANDARD / BITS_PER_BYTE;
/// Bytes per packet for 3-byte (`M`/`J`) and 4-byte (`T`/`S`) devices.
pub const RELATIVE_PACKET_BYTES: usize = 3;
pub const ABSOLUTE_PACKET_BYTES: usize = 4;
/// Maximum bytes in any pointing-device packet.
pub const MAX_PACKET_BYTES: usize = ABSOLUTE_PACKET_BYTES;
/// Highest packet rate of a maneuvering or relative device at 1200 baud.
pub const MANEUVERING_PACKETS_PER_SECOND: u32 = BAUD_STANDARD / (BITS_PER_BYTE * 3);
/// Highest packet rate of an absolute or screen device at 1200 baud.
pub const ABSOLUTE_PACKETS_PER_SECOND: u32 = BAUD_STANDARD / (BITS_PER_BYTE * 4);
const _: () = assert!(RELATIVE_PACKET_BYTES == 3 && ABSOLUTE_PACKET_BYTES == 4);

/// Mask of the 7 valid serial data bits (`d6..d0`).
pub const DATA_MASK: u8 = 0x7f;
/// Marker bit of byte 0 of every packet (`d6 = 1`).
pub const SYNC: u8 = 0x40;
/// Button bits in byte 0 of every packet.
pub const BUTTON_1: u8 = 0x20;
pub const BUTTON_2: u8 = 0x10;
/// Pen-down / active-area bit in byte 1 of a 4-byte absolute packet (`d5`).
pub const PEN_DOWN: u8 = 0x20;
/// Reserved bit in byte 1 of a 4-byte absolute packet (`d4`, always 0).
pub const ABSOLUTE_RESERVED: u8 = 0x10;
/// Largest 10-bit coordinate of an absolute or screen packet (`0..=1023`).
pub const ABSOLUTE_MAX: u16 = 0x03ff;

/// Stop-bit pattern (bits 8 and 9 set) in a 10-bit 7N2 serial frame.
pub const FRAME_STOP_BITS: u16 = 0b11_0000_0000;
/// Mask of all 10 bits in a 7N2 serial frame (start, 7 data, 2 stop).
pub const FRAME_MASK: u16 = 0x03ff;

/// Wraps a 7-bit serial byte (`0x00..=0x7F`) in a 10-bit 7N2 wire frame:
/// bit 0 = start (`0`), bits 1..=7 = data LSB-first (`d0..d6`), bits 8..=9 =
/// two stop bits (`1, 1`). Returns `None` if bit 7 of `byte` is set.
#[must_use]
pub const fn encode_frame(byte: u8) -> Option<u16> {
    if byte & !DATA_MASK != 0 {
        return None;
    }
    Some(((byte as u16) << 1) | FRAME_STOP_BITS)
}

/// Validates and strips a 10-bit 7N2 serial wire frame, returning its 7-bit
/// payload (`0x00..=0x7F`). Returns `None` on framing errors (non-zero start
/// bit, missing stop bit, or stray bits above bit 9).
#[must_use]
pub const fn decode_frame(frame: u16) -> Option<u8> {
    if frame & !FRAME_MASK != 0 || frame & 1 != 0 || frame & FRAME_STOP_BITS != FRAME_STOP_BITS {
        return None;
    }
    let [_, low] = (frame >> 1).to_be_bytes();
    Some(low & DATA_MASK)
}

/// One of the four Green Book Appendix VII.2 §2.5.1.1 pointing-device classes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum DeviceClass {
    /// Mouse or trackball (`M`), 3-byte relative packets on change.
    #[default]
    Relative = 0,
    /// Gamepad, D-pad, or thumbstick (`J`), 3-byte repeating packets while deflected.
    Maneuvering = 1,
    /// Graphics tablet (`T`), 4-byte 10-bit absolute coordinate packets.
    Absolute = 2,
    /// Light pen, touchscreen, or light gun (`S`), 4-byte 10-bit screen packets.
    AbsoluteScreen = 3,
}

pod_enum!(DeviceClass: u8 {
    Relative = 0,
    Maneuvering = 1,
    Absolute = 2,
    AbsoluteScreen = 3,
});

impl DeviceClass {
    /// The 7-bit identification byte answered when the player asserts `RTS`.
    #[must_use]
    pub const fn identification(self) -> u8 {
        match self {
            Self::Relative => b'M',
            Self::Maneuvering => b'J',
            Self::Absolute => b'T',
            Self::AbsoluteScreen => b'S',
        }
    }

    /// Recognises a device class from its 7-bit identification byte.
    #[must_use]
    pub const fn from_identification(byte: u8) -> Option<Self> {
        match byte & DATA_MASK {
            b'M' => Some(Self::Relative),
            b'J' => Some(Self::Maneuvering),
            b'T' => Some(Self::Absolute),
            b'S' => Some(Self::AbsoluteScreen),
            _ => None,
        }
    }

    /// Wire bytes per packet (`3` for relative/maneuvering, `4` for absolute/screen).
    #[must_use]
    pub const fn packet_bytes(self) -> usize {
        match self {
            Self::Relative | Self::Maneuvering => RELATIVE_PACKET_BYTES,
            Self::Absolute | Self::AbsoluteScreen => ABSOLUTE_PACKET_BYTES,
        }
    }

    /// Whether this class transmits 4-byte 10-bit absolute coordinate packets.
    #[must_use]
    pub const fn is_absolute(self) -> bool {
        matches!(self, Self::Absolute | Self::AbsoluteScreen)
    }

    /// Maximum packet rate in packets per second at a given baud rate.
    #[must_use]
    pub const fn max_packets_per_second(self, baud: u32) -> u32 {
        let bytes = match self {
            Self::Relative | Self::Maneuvering => 3,
            Self::Absolute | Self::AbsoluteScreen => 4,
        };
        baud / (BITS_PER_BYTE * bytes)
    }
}

/// One 3-byte report of a relative (`M`) or maneuvering (`J`) pointing device.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Motion {
    pub button_1: bool,
    pub button_2: bool,
    /// Signed 8-bit horizontal displacement (`-128..=127`); positive is right.
    pub x: i8,
    /// Signed 8-bit vertical displacement (`-128..=127`); positive is down.
    pub y: i8,
}

impl Motion {
    /// Encodes the three 7-bit bytes on the line, byte 0 first.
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

    /// Rebuilds a 3-byte report from three received bytes. Returns `None` when
    /// any byte sets bit 7, byte 0 lacks `SYNC`, or a later byte sets `SYNC`.
    #[must_use]
    pub const fn decode(bytes: [u8; RELATIVE_PACKET_BYTES]) -> Option<Self> {
        if (bytes[0] | bytes[1] | bytes[2]) & !DATA_MASK != 0 {
            return None;
        }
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

/// One 4-byte report of an absolute (`T`) or absolute-screen (`S`) pointing device.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Absolute {
    pub button_1: bool,
    pub button_2: bool,
    /// Pointing indicator on the active surface (`1` = pen/finger down, `0` = lifted).
    pub pen_down: bool,
    /// Unsigned 10-bit horizontal coordinate (`0..=1023`), `0` at left.
    pub x: u16,
    /// Unsigned 10-bit vertical coordinate (`0..=1023`), `0` at top.
    pub y: u16,
}

impl Absolute {
    /// Returns a copy with `x` and `y` clamped to `0..=ABSOLUTE_MAX` (`1023`).
    #[must_use]
    pub const fn clamped(self) -> Self {
        Self {
            x: clamp_u16(self.x, ABSOLUTE_MAX),
            y: clamp_u16(self.y, ABSOLUTE_MAX),
            ..self
        }
    }

    /// Encodes the four 7-bit bytes on the line, byte 0 first. Coordinates
    /// above [`ABSOLUTE_MAX`] clamp to `1023` instead of wrapping.
    #[must_use]
    pub const fn encode(self) -> [u8; ABSOLUTE_PACKET_BYTES] {
        let x = clamp_u16(self.x, ABSOLUTE_MAX);
        let y = clamp_u16(self.y, ABSOLUTE_MAX);
        let [_, x_hi] = (x >> 6).to_be_bytes();
        let [_, y_hi] = (y >> 6).to_be_bytes();
        let [_, x_lo] = x.to_be_bytes();
        let [_, y_lo] = y.to_be_bytes();
        let mut byte0 = SYNC | (x_hi & 0x0f);
        if self.button_1 {
            byte0 |= BUTTON_1;
        }
        if self.button_2 {
            byte0 |= BUTTON_2;
        }
        let mut byte1 = y_hi & 0x0f;
        if self.pen_down {
            byte1 |= PEN_DOWN;
        }
        let byte2 = x_lo & 0x3f;
        let byte3 = y_lo & 0x3f;
        [byte0, byte1, byte2, byte3]
    }

    /// Rebuilds a 4-byte report from four received bytes. Returns `None` when
    /// any byte sets bit 7, byte 0 lacks `SYNC`, a later byte sets `SYNC`, or
    /// reserved bit 4 of byte 1 is set.
    #[must_use]
    pub const fn decode(bytes: [u8; ABSOLUTE_PACKET_BYTES]) -> Option<Self> {
        if (bytes[0] | bytes[1] | bytes[2] | bytes[3]) & !DATA_MASK != 0 {
            return None;
        }
        if bytes[0] & SYNC == 0
            || bytes[1] & SYNC != 0
            || bytes[2] & SYNC != 0
            || bytes[3] & SYNC != 0
        {
            return None;
        }
        if bytes[1] & ABSOLUTE_RESERVED != 0 {
            return None;
        }
        let x = (((bytes[0] & 0x0f) as u16) << 6) | ((bytes[2] & 0x3f) as u16);
        let y = (((bytes[1] & 0x0f) as u16) << 6) | ((bytes[3] & 0x3f) as u16);
        Some(Self {
            button_1: bytes[0] & BUTTON_1 != 0,
            button_2: bytes[0] & BUTTON_2 != 0,
            pen_down: bytes[1] & PEN_DOWN != 0,
            x,
            y,
        })
    }

    /// Scales the 10-bit coordinate `(0..=1023, 0..=1023)` onto `(0..=max_x,
    /// 0..=max_y)` with nearest-integer rounding (`choice`, [U-4661]).
    #[must_use]
    pub const fn scale_to_display(self, max_x: u16, max_y: u16) -> (u16, u16) {
        (
            scale_coord(clamp_u16(self.x, ABSOLUTE_MAX), max_x),
            scale_coord(clamp_u16(self.y, ABSOLUTE_MAX), max_y),
        )
    }
}

/// A decoded pointing-device packet of either wire format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Packet {
    Motion(Motion),
    Absolute(Absolute),
}

impl Packet {
    /// Encodes the packet into a 4-byte buffer and returns `(buffer, length)`.
    #[must_use]
    pub const fn encode(self) -> ([u8; MAX_PACKET_BYTES], usize) {
        match self {
            Self::Motion(motion) => {
                let [b0, b1, b2] = motion.encode();
                ([b0, b1, b2, 0], RELATIVE_PACKET_BYTES)
            }
            Self::Absolute(abs) => (abs.encode(), ABSOLUTE_PACKET_BYTES),
        }
    }

    /// Decodes a packet slice for `class`.
    #[must_use]
    pub fn decode(class: DeviceClass, bytes: &[u8]) -> Option<Self> {
        match class {
            DeviceClass::Relative | DeviceClass::Maneuvering => {
                let [b0, b1, b2] = *bytes else {
                    return None;
                };
                Motion::decode([b0, b1, b2]).map(Self::Motion)
            }
            DeviceClass::Absolute | DeviceClass::AbsoluteScreen => {
                let [b0, b1, b2, b3] = *bytes else {
                    return None;
                };
                Absolute::decode([b0, b1, b2, b3]).map(Self::Absolute)
            }
        }
    }
}

/// Event delivered by the host-side serial receiver after a byte arrives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialEvent {
    /// The device answered an `RTS` assertion with its 1-byte class ID.
    Identified(DeviceClass),
    /// A complete 3-byte or 4-byte packet was framed and decoded.
    Packet(DeviceClass, Packet),
}

/// Physical inputs presented to a serial pointing device on one byte clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PortInput {
    pub class: DeviceClass,
    pub button_1: bool,
    pub button_2: bool,
    /// Pending horizontal delta (`Relative`) or held deflection (`Maneuvering`).
    pub dx: i16,
    /// Pending vertical delta (`Relative`) or held deflection (`Maneuvering`).
    pub dy: i16,
    /// 10-bit horizontal coordinate (`Absolute`, `AbsoluteScreen`).
    pub x: u16,
    /// 10-bit vertical coordinate (`Absolute`, `AbsoluteScreen`).
    pub y: u16,
}

const LINE_RTS: u8 = 0x01;
const LINE_CTS: u8 = 0x02;
const LINE_IDENTIFIED: u8 = 0x04;
const LINE_AWAITING_ID: u8 = 0x08;
const LINE_DIRTY: u8 = 0x10;
const LINE_MASK: u8 = LINE_RTS | LINE_CTS | LINE_IDENTIFIED | LINE_AWAITING_ID | LINE_DIRTY;

const STATE_PEN_DOWN: u8 = 0x01;
const STATE_LAST_BUTTON_1: u8 = 0x02;
const STATE_LAST_BUTTON_2: u8 = 0x04;
const STATE_LAST_PEN_DOWN: u8 = 0x08;
const STATE_MASK: u8 =
    STATE_PEN_DOWN | STATE_LAST_BUTTON_1 | STATE_LAST_BUTTON_2 | STATE_LAST_PEN_DOWN;

/// Bidirectional serial link state of one pointing-device port (device
/// transmitter, `RTS`/`CTS` control lines, and host packet receiver).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialLink {
    lines: u8,
    state_bits: u8,
    detected: Option<DeviceClass>,
    tx_buf: [u8; MAX_PACKET_BYTES],
    tx_pos: u8,
    tx_len: u8,
    rx_buf: [u8; MAX_PACKET_BYTES],
    rx_len: u8,
}

pod_struct!(SerialLink {
    1 => lines: u8,
    2 => state_bits: u8,
    3 => detected: Option<DeviceClass>,
    4 => tx_buf: [u8; MAX_PACKET_BYTES],
    5 => tx_pos: u8,
    6 => tx_len: u8,
    7 => rx_buf: [u8; MAX_PACKET_BYTES],
    8 => rx_len: u8,
});

impl Default for SerialLink {
    fn default() -> Self {
        Self::IDLE
    }
}

impl SerialLink {
    /// Reset/unpowered link: `RTS` negated, `CTS` low, no buffered bytes.
    pub const IDLE: Self = Self {
        lines: 0,
        state_bits: 0,
        detected: None,
        tx_buf: [0; MAX_PACKET_BYTES],
        tx_pos: 0,
        tx_len: 0,
        rx_buf: [0; MAX_PACKET_BYTES],
        rx_len: 0,
    };

    /// Current level of the player's `RTS` output line.
    #[must_use]
    pub const fn rts(&self) -> bool {
        self.lines & LINE_RTS != 0
    }

    /// Current level of the device's `CTS` status output line.
    #[must_use]
    pub const fn cts(&self) -> bool {
        self.lines & LINE_CTS != 0
    }

    /// Whether the device has finished transmitting its post-`RTS` ID byte.
    #[must_use]
    pub const fn identified(&self) -> bool {
        self.lines & LINE_IDENTIFIED != 0
    }

    /// Whether the host receiver is awaiting the 1-byte post-`RTS` ID.
    #[must_use]
    pub const fn awaiting_id(&self) -> bool {
        self.lines & LINE_AWAITING_ID != 0
    }

    /// Device class identified on this port by the receiver, if any.
    #[must_use]
    pub const fn detected_class(&self) -> Option<DeviceClass> {
        self.detected
    }

    /// Current pen-down / active-area state for `Absolute` / `AbsoluteScreen`.
    #[must_use]
    pub const fn pen_down(&self) -> bool {
        self.state_bits & STATE_PEN_DOWN != 0
    }

    /// Sets the pen-down / active-area state, marking the link dirty on change.
    pub fn set_pen_down(&mut self, down: bool) {
        if self.pen_down() != down {
            if down {
                self.state_bits |= STATE_PEN_DOWN;
            } else {
                self.state_bits &= !STATE_PEN_DOWN;
            }
            self.lines |= LINE_DIRTY;
        }
    }

    /// Marks the link as needing a report on the next transmit opportunity.
    pub fn mark_dirty(&mut self) {
        self.lines |= LINE_DIRTY;
    }

    /// Clears serial framing and drops `RTS` so the next poll re-identifies
    /// the device, while keeping the current physical `pen_down` state.
    pub fn reset_handshake(&mut self) {
        let pen = self.state_bits & STATE_PEN_DOWN;
        *self = Self {
            state_bits: pen,
            ..Self::IDLE
        };
    }

    /// Drives the player's `RTS` line for a connected device of `class`.
    ///
    /// Negating `RTS` (`false`) halts transmission, drops `CTS`, and clears
    /// partial buffers. Asserting `RTS` (`false -> true`) raises `CTS`, arms
    /// the receiver for identification, and queues the 1-byte device ID.
    pub fn set_rts(&mut self, class: DeviceClass, asserted: bool) {
        if !asserted {
            self.lines &= !(LINE_RTS | LINE_CTS | LINE_IDENTIFIED | LINE_AWAITING_ID);
            self.detected = None;
            self.tx_buf = [0; MAX_PACKET_BYTES];
            self.tx_pos = 0;
            self.tx_len = 0;
            self.rx_buf = [0; MAX_PACKET_BYTES];
            self.rx_len = 0;
            return;
        }
        if !self.rts() {
            self.lines |= LINE_RTS | LINE_CTS | LINE_AWAITING_ID;
            self.lines &= !LINE_IDENTIFIED;
            self.detected = None;
            self.tx_buf = [class.identification(), 0, 0, 0];
            self.tx_pos = 0;
            self.tx_len = 1;
            self.rx_buf = [0; MAX_PACKET_BYTES];
            self.rx_len = 0;
        }
    }

    /// Advances the device transmitter by one 7N2 byte period.
    ///
    /// Returns the next 7-bit byte to place on `RXD`, or `None` when `RTS` is
    /// negated or the device is idle. For [`DeviceClass::Relative`], latching a
    /// packet clamps `(dx, dy)` to `-128..=127` and clears `input.dx`/`input.dy`.
    /// For [`DeviceClass::Maneuvering`], deflection persists across packets.
    pub fn next_tx_byte(&mut self, input: &mut PortInput) -> Option<u8> {
        if !self.rts() {
            return None;
        }
        if self.tx_pos < self.tx_len {
            let byte = self.tx_buf[usize::from(self.tx_pos)];
            self.tx_pos += 1;
            if self.tx_pos == self.tx_len {
                self.tx_buf = [0; MAX_PACKET_BYTES];
                self.tx_pos = 0;
                self.tx_len = 0;
                if !self.identified() {
                    self.lines |= LINE_IDENTIFIED;
                }
            }
            return Some(byte);
        }
        if !self.identified() {
            return None;
        }
        let buttons_changed =
            input.button_1 != self.last_button_1() || input.button_2 != self.last_button_2();
        let dirty = self.lines & LINE_DIRTY != 0;
        match input.class {
            DeviceClass::Relative => {
                if input.dx == 0 && input.dy == 0 && !buttons_changed && !dirty {
                    return None;
                }
                let packet = Motion {
                    button_1: input.button_1,
                    button_2: input.button_2,
                    x: clamp_i8(input.dx),
                    y: clamp_i8(input.dy),
                };
                input.dx = 0;
                input.dy = 0;
                Some(self.latch_motion(packet))
            }
            DeviceClass::Maneuvering => {
                if input.dx == 0 && input.dy == 0 && !buttons_changed && !dirty {
                    return None;
                }
                let packet = Motion {
                    button_1: input.button_1,
                    button_2: input.button_2,
                    x: clamp_i8(input.dx),
                    y: clamp_i8(input.dy),
                };
                Some(self.latch_motion(packet))
            }
            DeviceClass::Absolute | DeviceClass::AbsoluteScreen => {
                let pen_down = self.pen_down();
                let pen_changed = pen_down != self.last_pen_down();
                if !pen_down && !pen_changed && !buttons_changed && !dirty {
                    return None;
                }
                let packet = Absolute {
                    button_1: input.button_1,
                    button_2: input.button_2,
                    pen_down,
                    x: clamp_u16(input.x, ABSOLUTE_MAX),
                    y: clamp_u16(input.y, ABSOLUTE_MAX),
                };
                Some(self.latch_absolute(packet))
            }
        }
    }

    fn latch_motion(&mut self, packet: Motion) -> u8 {
        let [b0, b1, b2] = packet.encode();
        self.tx_buf = [b0, b1, b2, 0];
        self.tx_pos = 1;
        self.tx_len = 3;
        self.record_buttons(packet.button_1, packet.button_2);
        self.lines &= !LINE_DIRTY;
        b0
    }

    fn latch_absolute(&mut self, packet: Absolute) -> u8 {
        let encoded = packet.encode();
        self.tx_buf = encoded;
        self.tx_pos = 1;
        self.tx_len = 4;
        self.record_buttons(packet.button_1, packet.button_2);
        if packet.pen_down {
            self.state_bits |= STATE_LAST_PEN_DOWN;
        } else {
            self.state_bits &= !STATE_LAST_PEN_DOWN;
        }
        self.lines &= !LINE_DIRTY;
        encoded[0]
    }

    /// Feeds one 7-bit byte from `RXD` into the host-side receiver.
    ///
    /// Self-resynchronizes on any byte with [`SYNC`] set once identified.
    pub fn receive_byte(&mut self, byte: u8) -> Option<SerialEvent> {
        if byte & !DATA_MASK != 0 {
            self.rx_buf = [0; MAX_PACKET_BYTES];
            self.rx_len = 0;
            return None;
        }
        if self.awaiting_id() {
            if let Some(class) = DeviceClass::from_identification(byte) {
                self.detected = Some(class);
                self.lines &= !LINE_AWAITING_ID;
                self.rx_buf = [0; MAX_PACKET_BYTES];
                self.rx_len = 0;
                return Some(SerialEvent::Identified(class));
            }
            return None;
        }
        let class = self.detected?;
        if byte & SYNC != 0 {
            self.rx_buf = [byte, 0, 0, 0];
            self.rx_len = 1;
            return None;
        }
        if self.rx_len == 0 {
            return None;
        }
        let expected = class.packet_bytes();
        let index = usize::from(self.rx_len);
        if index >= expected {
            self.rx_buf = [0; MAX_PACKET_BYTES];
            self.rx_len = 0;
            return None;
        }
        self.rx_buf[index] = byte;
        self.rx_len += 1;
        if usize::from(self.rx_len) == expected {
            let packet = Packet::decode(class, &self.rx_buf[..expected]);
            self.rx_buf = [0; MAX_PACKET_BYTES];
            self.rx_len = 0;
            return packet.map(|decoded| SerialEvent::Packet(class, decoded));
        }
        None
    }

    /// Advances a full 7N2 wire loopback transfer by one byte period: transmits
    /// the next byte from the device, frames and checks it with [`encode_frame`]
    /// and [`decode_frame`], and feeds it to the receiver.
    pub fn transfer_byte(&mut self, input: &mut PortInput) -> Option<SerialEvent> {
        let byte = self.next_tx_byte(input)?;
        let frame = encode_frame(byte)?;
        let decoded = decode_frame(frame)?;
        self.receive_byte(decoded)
    }

    /// Whether the serial link holds a reachable saved state for a device of
    /// `class`.
    #[must_use]
    pub fn is_valid_for(&self, class: DeviceClass) -> bool {
        if self.lines & !LINE_MASK != 0 || self.state_bits & !STATE_MASK != 0 {
            return false;
        }
        if !class.is_absolute() && self.state_bits & (STATE_PEN_DOWN | STATE_LAST_PEN_DOWN) != 0 {
            return false;
        }
        let send_len = usize::from(self.tx_len);
        let send_pos = usize::from(self.tx_pos);
        let recv_len = usize::from(self.rx_len);
        if send_len > MAX_PACKET_BYTES || recv_len > MAX_PACKET_BYTES {
            return false;
        }
        if send_len == 0 {
            if send_pos != 0 {
                return false;
            }
        } else if send_pos >= send_len {
            return false;
        }
        if !self.tx_buf[..send_len].iter().all(|&b| b & !DATA_MASK == 0)
            || !self.tx_buf[send_len..].iter().all(|&b| b == 0)
        {
            return false;
        }
        if !self.rx_buf[..recv_len].iter().all(|&b| b & !DATA_MASK == 0)
            || !self.rx_buf[recv_len..].iter().all(|&b| b == 0)
        {
            return false;
        }
        if !self.rts() {
            return !self.cts()
                && !self.identified()
                && !self.awaiting_id()
                && self.detected.is_none()
                && send_len == 0
                && recv_len == 0;
        }
        if !self.cts() {
            return false;
        }
        if !self.identified() {
            return self.awaiting_id()
                && self.detected.is_none()
                && send_len == 1
                && send_pos == 0
                && self.tx_buf[0] == class.identification()
                && recv_len == 0;
        }
        if self.awaiting_id() || self.detected != Some(class) {
            return false;
        }
        let packet_len = class.packet_bytes();
        let send_ok = send_len == 0
            || (send_len == packet_len
                && send_pos > 0
                && self.tx_buf[0] & SYNC != 0
                && (self.tx_buf[0] & BUTTON_1 != 0) == self.last_button_1()
                && (self.tx_buf[0] & BUTTON_2 != 0) == self.last_button_2()
                && self.tx_buf[1..send_len].iter().all(|&b| b & SYNC == 0)
                && (!class.is_absolute()
                    || (self.tx_buf[1] & ABSOLUTE_RESERVED == 0
                        && (self.tx_buf[1] & PEN_DOWN != 0) == self.last_pen_down())));
        let recv_ok = recv_len == 0
            || (recv_len < packet_len
                && self.rx_buf[0] & SYNC != 0
                && self.rx_buf[1..recv_len].iter().all(|&b| b & SYNC == 0));
        send_ok && recv_ok
    }

    /// Strict validation for synchronous loopback links (such as the Mono-I
    /// board, which advances transmit and receive together in [`Self::transfer_byte`]).
    #[must_use]
    pub fn is_valid_loopback(&self, class: DeviceClass) -> bool {
        if !self.is_valid_for(class) {
            return false;
        }
        let pos = usize::from(self.tx_pos);
        self.tx_pos == self.rx_len && self.rx_buf[..pos] == self.tx_buf[..pos]
    }

    const fn last_button_1(&self) -> bool {
        self.state_bits & STATE_LAST_BUTTON_1 != 0
    }

    const fn last_button_2(&self) -> bool {
        self.state_bits & STATE_LAST_BUTTON_2 != 0
    }

    const fn last_pen_down(&self) -> bool {
        self.state_bits & STATE_LAST_PEN_DOWN != 0
    }

    fn record_buttons(&mut self, button_1: bool, button_2: bool) {
        if button_1 {
            self.state_bits |= STATE_LAST_BUTTON_1;
        } else {
            self.state_bits &= !STATE_LAST_BUTTON_1;
        }
        if button_2 {
            self.state_bits |= STATE_LAST_BUTTON_2;
        } else {
            self.state_bits &= !STATE_LAST_BUTTON_2;
        }
    }
}

const fn clamp_u16(value: u16, max: u16) -> u16 {
    if value > max { max } else { value }
}

fn clamp_i8(value: i16) -> i8 {
    i8::try_from(value.clamp(i16::from(i8::MIN), i16::from(i8::MAX))).unwrap_or(0)
}

const fn scale_coord(value: u16, max: u16) -> u16 {
    let scaled = (value as u32 * max as u32 + (ABSOLUTE_MAX as u32 / 2)) / ABSOLUTE_MAX as u32;
    let [_, _, hi, lo] = scaled.to_be_bytes();
    u16::from_be_bytes([hi, lo])
}
