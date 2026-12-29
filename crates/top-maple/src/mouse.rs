// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Maple Mouse (`FT9`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-10`).
//!
//! ## Overview
//!
//! The Dreamcast Mouse plugs into a main Maple port and implements function
//! type 9 (`FT9`, mask `0x0000_0200`, [`FunctionSet::MOUSE`] /
//! [`FunctionSet::POINTING`]). It reports active-low buttons and three signed
//! relative 10-bit axes (`dx`, `dy`, `wheel`) biased at `0x200` (512) and
//! clamped to `0x000..=0x3FF` (`-512..=+511`). Reading the condition clears
//! all accumulated relative deltas.
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, clears buttons/deltas, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, clears buttons/deltas, silent until port reset |
//! | `09` `GetCondition` | `FT9` | 1 (`F`) | `08` `DataTransfer` (6 words: `F`, 20 bytes) |
//!
//! `FT9` function definition word (`0x000E_0700`, `single-source` \[3]):
//!
//! | Byte | Value | Meaning |
//! |---|---|---|
//! | 0 | `0x00` | Reserved / flags |
//! | 1 | `0x0E` | Buttons advertised: bits `1..=3` (`B`, `A`, `Start`) |
//! | 2 | `0x07` | Axes advertised: bits `0..=2` (`X`, `Y`, `Wheel`) |
//! | 3 | `0x00` | Reserved |
//!
//! `GetCondition` condition payload (20 bytes / 5 words after `F`):
//!
//! | Bytes | Field |
//! |---|---|
//! | 0 | Active-low buttons (`bit 0 = C`, `bit 1 = B`, `bit 2 = A`, `bit 3 = Start`, bits `4..=7` high) |
//! | 1 | Options (`0x00`) |
//! | 2 | Overflow (`0x00`, `U-5276`) |
//! | 3 | Reserved (`0x00`) |
//! | `4..6` | Relative X axis (`u16` LE, biased `+0x200`, clamped `0x000..=0x3FF`) |
//! | `6..8` | Relative Y axis (`u16` LE, biased `+0x200`, clamped `0x000..=0x3FF`) |
//! | `8..10` | Relative wheel axis (`u16` LE, biased `+0x200`, clamped `0x000..=0x3FF`) |
//! | `10..20` | Five unused axes, each neutral `0x0200` (`u16` LE) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    mouse stays silent (`NoResponse`) until a valid `DeviceRequest` (`01`).
//!    After `DeviceKill` (`04`) it stays silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset clear buttons and pending
//!    relative deltas. While killed, [`Mouse::add_motion`] is ignored.
//!    (`consensus` \[1]\[2]\[3])
//! 2. **Device identification.** The status block advertises
//!    [`FunctionSet::MOUSE`] (`0x0000_0200`), definition word `0x000E_0700`
//!    (`single-source` \[3]), area `0xFF`, connector direction `0`, product
//!    name `"Dreamcast Mouse"`, Sega licence text, standby current `400`
//!    (40.0 `mA`, `0x0190`) and maximum current `500` (50.0 `mA`, `0x01F4`)
//!    (`single-source`, `U-5274`).
//! 3. **Relative deltas and reset-on-read.** Pending `dx`, `dy` and `wheel`
//!    deltas accumulate with saturating `i16` arithmetic. On a valid
//!    `GetCondition` reply each axis is clamped to `-512..=511`, biased by
//!    `+0x200` (`+1` encodes as LE bytes `01 02`), and all three pending
//!    deltas are cleared to `0` while buttons remain held. Failed requests
//!    (`FC`/`FE`/`FD`) never clear pending deltas. (`consensus` \[2]\[3])
//! 4. **Button mapping disagreement.** Left (`A`, bit 2) and right (`B`,
//!    bit 1) are `consensus` \[2]\[3]. Flycast names bit 3 as wheel click and
//!    advertises bits `1..=3` (`0x0E`), whereas KOS names bit 0 middle and
//!    bit 3 side (`U-5276`). All four bits `0..=3` are accepted by
//!    [`Mouse::set_button`] / [`Mouse::set_buttons`]; upper bits `4..=7`
//!    always read high (`1`).
//! 5. **Malformed frame lengths.** Commands with an unexpected payload length
//!    reply `RequestResend` (`FC`). `GetCondition` naming any function other
//!    than `FT9` replies `FunctionNotSupported` (`FE`). Unknown command bytes
//!    (including `AllStatusRequest` and storage commands) reply
//!    `UnknownCommand` (`FD`). (`choice`, matching `vibration.rs`)
//!
//! ## Known unknowns
//!
//! - `U-5274`: byte order of current fields and replies to malformed requests.
//! - `U-5276`: physical wiring of wheel-click/middle/side button bits and
//!   overflow byte behaviour on retail hardware.
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 Standard Specification* rev 0.82 and *FT9
//!    Pointing Function* rev 0.91 (summarised in `docs/research/dc/maple.md`).
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/hardware/maple/mouse.c:13–62` and
//!    `kernel/arch/dreamcast/include/dc/maple/mouse.h:37–45`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:1237–1255,1275–1308`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DeviceInfo, FunctionSet, padded};

/// Function definition word for the Dreamcast Mouse (`single-source` \[3]).
pub const DEFINITION: u32 = 0x000E_0700;

/// Neutral 10-bit relative axis value (`0x200` = 512, `consensus` \[2]\[3]).
pub const NEUTRAL_AXIS: u16 = 0x0200;

/// Minimum signed relative delta encoded as `0x000`.
pub const MIN_DELTA: i16 = -512;

/// Maximum signed relative delta encoded as `0x3FF`.
pub const MAX_DELTA: i16 = 511;

/// Standby current in tenths of a `mA` (40.0 `mA`, `0x0190`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 400;

/// Maximum current in tenths of a `mA` (50.0 `mA`, `0x01F4`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Signed neutral axis offset (`512`).
const NEUTRAL_AXIS_SIGNED: i16 = 0x0200;

/// Maple command lifecycle mode of a mouse (quirk 1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Mode {
    /// Waiting for `DeviceRequest` (`01`).
    #[default]
    Waiting = 0,
    /// Initialised and accepting commands.
    Running = 1,
    /// Shut down by `DeviceKill` (`04`) until port reset.
    Killed = 2,
}

pod_enum!(Mode: u8 { Waiting = 0, Running = 1, Killed = 2 });

/// Active-low mouse button byte (`0` = pressed, `1` = released).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Buttons(pub u8);

impl Default for Buttons {
    fn default() -> Self {
        Self::IDLE
    }
}

impl Buttons {
    /// C / middle button (bit 0, `U-5276`).
    pub const C: u8 = 1 << 0;
    /// B / right button (bit 1, `consensus` \[2]\[3]).
    pub const B: u8 = 1 << 1;
    /// A / left button (bit 2, `consensus` \[2]\[3]).
    pub const A: u8 = 1 << 2;
    /// Start / wheel-click / side button (bit 3, `U-5276`).
    pub const START: u8 = 1 << 3;
    /// Mask of the four addressable button bits (`0..=3`).
    pub const ALL_MASK: u8 = Self::C | Self::B | Self::A | Self::START;

    /// All buttons released (all bits high).
    pub const IDLE: Self = Self(0xFF);

    /// Returns the wire-ready active-low byte with unused bits `4..=7` high.
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        self.0 | !Self::ALL_MASK
    }

    /// Sets a button bit pressed (`true` -> `0`) or released (`false` -> `1`).
    pub const fn set(&mut self, bit: u8, pressed: bool) {
        let mask = bit & Self::ALL_MASK;
        if pressed {
            self.0 &= !mask;
        } else {
            self.0 |= mask;
        }
        self.0 |= !Self::ALL_MASK;
    }

    /// Whether all bits in `bit` are currently pressed (`0`).
    #[must_use]
    pub const fn is_pressed(self, bit: u8) -> bool {
        let mask = bit & Self::ALL_MASK;
        mask != 0 && (self.0 & mask) == 0
    }
}

/// The 20-byte condition payload of an `FT9` pointing device reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Condition {
    /// Active-low buttons (`bit 0 = C`, `bit 1 = B`, `bit 2 = A`, `bit 3 = Start`).
    pub buttons: u8,
    /// Options byte (`0x00`).
    pub options: u8,
    /// Overflow byte (`0x00`, `U-5276`).
    pub overflow: u8,
    /// Reserved byte (`0x00`).
    pub reserved: u8,
    /// Signed relative X delta (clamped to `-512..=511` on encode).
    pub dx: i16,
    /// Signed relative Y delta (clamped to `-512..=511` on encode).
    pub dy: i16,
    /// Signed relative wheel delta (clamped to `-512..=511` on encode).
    pub wheel: i16,
}

pod_struct!(Condition {
    1 => buttons: u8,
    2 => options: u8,
    3 => overflow: u8,
    4 => reserved: u8,
    5 => dx: i16,
    6 => dy: i16,
    7 => wheel: i16,
});

impl Default for Condition {
    fn default() -> Self {
        Self::idle()
    }
}

impl Condition {
    /// All buttons released and all relative deltas at zero.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            buttons: Buttons::IDLE.0,
            options: 0,
            overflow: 0,
            reserved: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
        }
    }

    /// Encodes the 20-byte condition body as raw little-endian frame bytes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 20] {
        let [dx0, dx1] = encode_axis(self.dx).to_le_bytes();
        let [dy0, dy1] = encode_axis(self.dy).to_le_bytes();
        let [dw0, dw1] = encode_axis(self.wheel).to_le_bytes();
        let [n0, n1] = NEUTRAL_AXIS.to_le_bytes();
        [
            Buttons(self.buttons).wire_byte(),
            self.options,
            self.overflow,
            self.reserved,
            dx0,
            dx1,
            dy0,
            dy1,
            dw0,
            dw1,
            n0,
            n1,
            n0,
            n1,
            n0,
            n1,
            n0,
            n1,
            n0,
            n1,
        ]
    }

    /// The six payload words of the `DataTransfer` reply (`F` + 20 bytes).
    #[must_use]
    pub const fn to_words(self) -> [u32; 6] {
        let b = self.to_bytes();
        [
            FunctionSet::MOUSE.to_wire(),
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            u32::from_le_bytes([b[16], b[17], b[18], b[19]]),
        ]
    }
}

/// Clamps a signed relative delta to `-512..=511` and biases by `0x200`.
const fn encode_axis(delta: i16) -> u16 {
    let clamped = if delta < MIN_DELTA {
        MIN_DELTA
    } else if delta > MAX_DELTA {
        MAX_DELTA
    } else {
        delta
    };
    u16::from_le_bytes((clamped + NEUTRAL_AXIS_SIGNED).to_le_bytes())
}

/// Serialisable scalar state of a protocol-level Maple Mouse (`FT9`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    buttons: u8,
    dx: i16,
    dy: i16,
    wheel: i16,
}

pod_struct!(State {
    1 => mode: Mode,
    2 => buttons: u8,
    3 => dx: i16,
    4 => dy: i16,
    5 => wheel: i16,
});

impl Default for State {
    fn default() -> Self {
        Self::power_on()
    }
}

impl State {
    /// Initial power-on state (waiting for `DeviceRequest`, idle buttons, zero deltas).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mode: Mode::Waiting,
            buttons: Buttons::IDLE.0,
            dx: 0,
            dy: 0,
            wheel: 0,
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        // Upper unused button bits (4..=7) are active-low and must remain high.
        if self.buttons & !Buttons::ALL_MASK != !Buttons::ALL_MASK {
            return false;
        }
        // A killed mouse holds no pending relative motion.
        if matches!(self.mode, Mode::Killed) && (self.dx != 0 || self.dy != 0 || self.wheel != 0) {
            return false;
        }
        true
    }
}

/// Protocol-level Sega Dreamcast Maple Mouse (`FT9`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Mouse {
    state: State,
}

impl Mouse {
    /// Creates a newly powered-on mouse waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Rebuilds a mouse from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if snapshot invariants fail.
    pub fn from_state(state: State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this mouse.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Whether the mouse has been initialised by `DeviceRequest` and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Current active-low button byte.
    #[must_use]
    pub const fn buttons(&self) -> u8 {
        Buttons(self.state.buttons).wire_byte()
    }

    /// Replaces the active-low button byte; unused bits `4..=7` stay high.
    pub const fn set_buttons(&mut self, buttons: u8) {
        self.state.buttons = Buttons(buttons).wire_byte();
    }

    /// Sets a single button bit pressed (`true` -> `0`) or released (`false` -> `1`).
    pub const fn set_button(&mut self, bit: u8, pressed: bool) {
        let mut buttons = Buttons(self.state.buttons);
        buttons.set(bit, pressed);
        self.state.buttons = buttons.0;
    }

    /// Accumulates signed relative motion (`dx`, `dy`, `wheel`) with saturating
    /// `i16` arithmetic. Ignored while the mouse is killed.
    pub const fn add_motion(&mut self, dx: i16, dy: i16, wheel: i16) {
        if matches!(self.state.mode, Mode::Killed) {
            return;
        }
        self.state.dx = self.state.dx.saturating_add(dx);
        self.state.dy = self.state.dy.saturating_add(dy);
        self.state.wheel = self.state.wheel.saturating_add(wheel);
    }

    /// Pending accumulated relative deltas `(dx, dy, wheel)`.
    #[must_use]
    pub const fn pending_deltas(&self) -> (i16, i16, i16) {
        (self.state.dx, self.state.dy, self.state.wheel)
    }

    /// Returns the condition snapshot without clearing pending deltas.
    #[must_use]
    pub const fn condition(&self) -> Condition {
        Condition {
            buttons: self.buttons(),
            options: 0,
            overflow: 0,
            reserved: 0,
            dx: self.state.dx,
            dy: self.state.dy,
            wheel: self.state.wheel,
        }
    }

    /// Handles a Maple port reset (`TablePattern::Reset`): clears buttons and
    /// pending deltas and waits for `DeviceRequest`.
    pub const fn port_reset(&mut self) {
        self.state = State::power_on();
    }
}

/// Copies `data` into `out` starting at word index `at`.
fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for Mouse {
    /// Device status block for the Dreamcast Mouse (`FT9`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::MOUSE,
            function_data: [DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Mouse"),
            licence: padded(b"Produced By or Under License From SEGA ENTERPRISES,LTD."),
            standby_current: STANDBY_CURRENT,
            maximum_current: MAXIMUM_CURRENT,
        }
    }

    fn request(
        &mut self,
        command: u8,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
    ) -> Reply {
        let command = Command::from_byte(command);
        match (self.state.mode, command) {
            (Mode::Waiting, Some(Command::DeviceRequest)) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state.mode = Mode::Running;
            }
            (Mode::Killed | Mode::Waiting, _) => return Reply::NONE,
            (Mode::Running, _) => {}
        }
        match command {
            Some(Command::DeviceRequest) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                put(out, 0, &self.info().to_words());
                Reply {
                    command: Command::DeviceStatus,
                    words: 28,
                }
            }
            Some(Command::DeviceReset) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state = State::power_on();
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state = State::power_on();
                self.state.mode = Mode::Killed;
                Reply::ACK
            }
            Some(Command::GetCondition) => {
                let Some(&func_word) = payload.first() else {
                    return Reply::RESEND;
                };
                if FunctionSet::from_wire(func_word) != FunctionSet::MOUSE {
                    return Reply::UNSUPPORTED;
                }
                if payload.len() != 1 {
                    return Reply::RESEND;
                }
                let words = self.condition().to_words();
                put(out, 0, &words);
                self.state.dx = 0;
                self.state.dy = 0;
                self.state.wheel = 0;
                Reply {
                    command: Command::DataTransfer,
                    words: 6,
                }
            }
            _ => Reply::UNKNOWN,
        }
    }
}
