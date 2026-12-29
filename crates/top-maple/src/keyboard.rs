// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Maple Keyboard (`FT6`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-09`).
//!
//! ## Overview
//!
//! The Dreamcast Keyboard plugs into a main Maple port and implements function
//! type 6 (`FT6`, mask `0x0000_0040`, [`FunctionSet::KEYBOARD`]). It reports
//! raw HID-style key identities prior to layout translation or key repeat, an
//! 8-bit modifier mask, an 8-bit LED state mask, and six simultaneous key
//! slots with rollover overflow reporting (`0x01` in all six slots when more
//! than six distinct non-modifier keys are held).
//!
//! This module tracks all 254 non-reserved key identities (`0x02..=0xFF`) in a
//! compact 32-byte bitmap so releasing a key after rollover cleanly restores
//! the remaining pressed keys in deterministic ascending scan order.
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `02` `AllStatusRequest` | — | 0 | `06` `DeviceAllStatus` (48 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, clears keys/mods/LEDs, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, clears keys/mods/LEDs, silent until port reset |
//! | `09` `GetCondition` | `FT6` | 1 (`F`) | `08` `DataTransfer` (3 words: `F`, 8 key bytes) |
//!
//! `FT6` function definition word (big-endian bytes `4..8` of `DeviceStatus`):
//!
//! | Byte | Meaning |
//! |---|---|
//! | 0 | Layout code (`1` JP, `2` US, `3` UK, `4` DE, `5` FR, `6` IT, `7` ES) |
//! | 1 | Key-count code (`2` = 92 keys, `5` = 104 keys, `6` = 105 keys) |
//! | 2 | Reserved (`0x00`) |
//! | 3 | LED control flag (`0x80`, keyboard-controlled LEDs) |
//!
//! `GetCondition` condition payload (8 bytes after `F`):
//!
//! | Byte | Field |
//! |---|---|
//! | 0 | Pressed modifier bitmask (`L Ctrl/Shift/Alt/S1`, `R Ctrl/Shift/Alt/S2`, bits `0..=7`) |
//! | 1 | LED state bitmask (`Num`, `Caps`, `Scroll` in bits `0..=2`; `Kana`, `Power`, `Shift` in bits `5..=7`) |
//! | `2..=7` | Six simultaneous HID-style keycodes (`0x00` unused, `0x01` rollover, `0x04` = `A`) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    keyboard stays silent (`NoResponse`) until a valid `DeviceRequest`
//!    (`01`). After `DeviceKill` (`04`) it stays silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset clear modifiers, LEDs and
//!    the pressed-key bitmap while preserving the configured [`Layout`].
//!    (`consensus` \[1]\[2]\[3])
//! 2. **Device identification.** The status block advertises
//!    [`FunctionSet::KEYBOARD`] (`0x0000_0040`), the layout's definition word
//!    (layout code `1..=7` is `consensus` \[2]\[3]; key-count code and trailing
//!    `00 80` are `single-source` \[3]), area `0xFF`, connector direction `0`,
//!    product name `"Dreamcast Keyboard"`, Sega licence text, standby current
//!    `430` (43.0 `mA`) and maximum current `500` (50.0 `mA`) (placeholder
//!    currents pending retail keyboard capture, `U-5274`).
//!    `AllStatusRequest` appends 80 space bytes as free status (`U-5274`).
//! 3. **Six-key rollover.** Up to six distinct non-modifier keys are reported
//!    in ascending keycode order with trailing `0x00` padding. When seven or
//!    more distinct keys are held simultaneously, all six slots report
//!    [`KEY_ROLLOVER`] (`0x01`). Codes `0x00` and `0x01` are ignored by key
//!    press helpers. (`consensus` \[2]\[3])
//! 4. **Malformed frame lengths.** Commands with an unexpected payload length
//!    reply `RequestResend` (`FC`). `GetCondition` naming any function other
//!    than `FT6` replies `FunctionNotSupported` (`FE`). Unknown command bytes
//!    reply `UnknownCommand` (`FD`). (`choice`, matching `vibration.rs`)
//! 5. **LED bits.** Bits `3..=4` of the LED byte are reserved and masked to
//!    `0` on the wire. Bit assignments (`Num`/`Caps`/`Scroll` in `0..=2`,
//!    `Kana`/`Power`/`Shift` in `5..=7`) are `single-source` \[2]; Flycast
//!    always returns zero for LEDs \[3].
//!
//! ## Known unknowns
//!
//! - `U-5274`: retail current ratings, byte order of current fields, free
//!   status layout, and replies to malformed requests.
//! - `U-5276`: auxiliary peripheral details across retail revisions.
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 Standard Specification* rev 0.82 and *FT6 Keyboard
//!    Function* rev 0.90 (summarised in `docs/research/dc/maple.md`).
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/include/dc/maple/keyboard.h:74–82,139–146,177–183,195–201,433–441`
//!    and `kernel/arch/dreamcast/hardware/maple/keyboard.c:579–604,789–795`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:1156–1216`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// Keycode indicating an unused slot.
pub const KEY_NONE: u8 = 0x00;

/// Keycode filling all six slots during rollover (`> 6` keys pressed).
pub const KEY_ROLLOVER: u8 = 0x01;

/// HID-style keycode for the `A` key (`0x04`).
pub const KEY_A: u8 = 0x04;

/// Maximum number of simultaneous non-modifier keycodes reported in a packet.
pub const MAX_KEYS: usize = 6;

/// Size in bytes of the 256-bit pressed-key tracking bitmap.
pub const KEY_BITMAP_LEN: usize = 32;

/// Trailing definition byte advertising keyboard-controlled LEDs
/// (`single-source` \[3]).
pub const DEFINITION_LEDS_FLAG: u8 = 0x80;

/// Placeholder standby current in tenths of a `mA` (43.0 `mA`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 430;

/// Placeholder maximum current in tenths of a `mA` (50.0 `mA`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Maple command lifecycle mode of a keyboard (quirk 1).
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

/// Regional keyboard layout advertised in the `FT6` function definition word
/// (`consensus` \[2]\[3] for codes `1..=7`; key-count codes `single-source`
/// \[3]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Layout {
    /// Japanese layout (`1`, 92-key code `2`).
    Japan = 1,
    /// US layout (`2`, 104-key code `5`).
    #[default]
    Us = 2,
    /// UK layout (`3`, 105-key code `6`).
    Uk = 3,
    /// German layout (`4`, 105-key code `6`).
    Germany = 4,
    /// French layout (`5`, 105-key code `6`).
    France = 5,
    /// Italian layout (`6`, 105-key code `6`).
    Italy = 6,
    /// Spanish layout (`7`, 105-key code `6`).
    Spain = 7,
}

pod_enum!(Layout: u8 {
    Japan = 1,
    Us = 2,
    Uk = 3,
    Germany = 4,
    France = 5,
    Italy = 6,
    Spain = 7,
});

impl Layout {
    /// Decodes a numeric layout code (`1..=7`).
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => Self::Japan,
            2 => Self::Us,
            3 => Self::Uk,
            4 => Self::Germany,
            5 => Self::France,
            6 => Self::Italy,
            7 => Self::Spain,
            _ => return None,
        })
    }

    /// Numeric layout code stored in byte 0 of the `FT6` definition word.
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Key-count code stored in byte 1 of the `FT6` definition word
    /// (`single-source` \[3]).
    #[must_use]
    pub const fn key_count_code(self) -> u8 {
        match self {
            Self::Japan => 2,
            Self::Us => 5,
            Self::Uk | Self::Germany | Self::France | Self::Italy | Self::Spain => 6,
        }
    }

    /// Big-endian `FT6` function definition word for this layout.
    #[must_use]
    pub const fn definition(self) -> u32 {
        u32::from_be_bytes([
            self.code(),
            self.key_count_code(),
            0x00,
            DEFINITION_LEDS_FLAG,
        ])
    }
}

/// Active-high modifier key bitmask (condition byte 0, `single-source` \[2]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers(pub u8);

impl Modifiers {
    /// Left Control (bit 0).
    pub const L_CTRL: u8 = 1 << 0;
    /// Left Shift (bit 1).
    pub const L_SHIFT: u8 = 1 << 1;
    /// Left Alt (bit 2).
    pub const L_ALT: u8 = 1 << 2;
    /// Left S1 / Meta / Super (bit 3).
    pub const L_S1: u8 = 1 << 3;
    /// Right Control (bit 4).
    pub const R_CTRL: u8 = 1 << 4;
    /// Right Shift (bit 5).
    pub const R_SHIFT: u8 = 1 << 5;
    /// Right Alt (bit 6).
    pub const R_ALT: u8 = 1 << 6;
    /// Right S2 / Meta / Super (bit 7).
    pub const R_S2: u8 = 1 << 7;

    /// No modifiers pressed.
    pub const NONE: Self = Self(0);
}

/// Keyboard LED indicator bitmask (condition byte 1, `single-source` \[2]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Leds(pub u8);

impl Leds {
    /// Num Lock LED (bit 0).
    pub const NUM_LOCK: u8 = 1 << 0;
    /// Caps Lock LED (bit 1).
    pub const CAPS_LOCK: u8 = 1 << 1;
    /// Scroll Lock LED (bit 2).
    pub const SCROLL_LOCK: u8 = 1 << 2;
    /// Reserved bits forced clear on the wire (bits `3..=4`).
    pub const RESERVED_MASK: u8 = 0x18;
    /// Kana LED (bit 5).
    pub const KANA: u8 = 1 << 5;
    /// Power LED (bit 6).
    pub const POWER: u8 = 1 << 6;
    /// Shift LED (bit 7).
    pub const SHIFT: u8 = 1 << 7;

    /// All LEDs off.
    pub const NONE: Self = Self(0);

    /// Returns the wire-ready LED byte with reserved bits cleared.
    #[must_use]
    pub const fn wire_byte(self) -> u8 {
        self.0 & !Self::RESERVED_MASK
    }
}

/// The 8-byte condition payload of an `FT6` keyboard reply.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Condition {
    /// Pressed modifier keys (`Modifiers` flags, active high).
    pub modifiers: u8,
    /// Active indicator LEDs (`Leds` flags, reserved bits `3..=4` clear).
    pub leds: u8,
    /// Six simultaneous HID-style keycodes (`KEY_NONE` unused, `KEY_ROLLOVER` overflow).
    pub keys: [u8; MAX_KEYS],
}

pod_struct!(Condition {
    1 => modifiers: u8,
    2 => leds: u8,
    3 => keys: [u8; MAX_KEYS],
});

impl Condition {
    /// No modifiers, no LEDs, and no keys pressed.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            modifiers: 0,
            leds: 0,
            keys: [KEY_NONE; MAX_KEYS],
        }
    }

    /// Encodes the 8-byte condition body as raw little-endian frame bytes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 8] {
        [
            self.modifiers,
            Leds(self.leds).wire_byte(),
            self.keys[0],
            self.keys[1],
            self.keys[2],
            self.keys[3],
            self.keys[4],
            self.keys[5],
        ]
    }

    /// The three payload words of the `DataTransfer` reply (`F` + 8 bytes).
    #[must_use]
    pub const fn to_words(self) -> [u32; 3] {
        let b = self.to_bytes();
        [
            FunctionSet::KEYBOARD.to_wire(),
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        ]
    }
}

/// Serialisable scalar state of a protocol-level Maple Keyboard (`FT6`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    layout: Layout,
    modifiers: u8,
    leds: u8,
    pressed: [u8; KEY_BITMAP_LEN],
}

pod_struct!(State {
    1 => mode: Mode,
    2 => layout: Layout,
    3 => modifiers: u8,
    4 => leds: u8,
    5 => pressed: [u8; KEY_BITMAP_LEN],
});

impl Default for State {
    fn default() -> Self {
        Self::power_on(Layout::default())
    }
}

impl State {
    /// Initial power-on state for the given regional layout.
    #[must_use]
    pub const fn power_on(layout: Layout) -> Self {
        Self {
            mode: Mode::Waiting,
            layout,
            modifiers: 0,
            leds: 0,
            pressed: [0; KEY_BITMAP_LEN],
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        // Codes 0x00 (unused) and 0x01 (rollover) are not physical keys.
        if self.pressed[0] & 0x03 != 0 {
            return false;
        }
        self.leds & Leds::RESERVED_MASK == 0
    }
}

/// Protocol-level Sega Dreamcast Maple Keyboard (`FT6`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Keyboard {
    state: State,
}

impl Keyboard {
    /// Creates a newly powered-on keyboard with the given regional layout.
    #[must_use]
    pub const fn new(layout: Layout) -> Self {
        Self {
            state: State::power_on(layout),
        }
    }

    /// Creates a newly powered-on US layout keyboard waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self::new(Layout::Us)
    }

    /// Rebuilds a keyboard from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if snapshot invariants fail.
    pub fn from_state(state: &State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state: *state })
    }

    /// Returns the serialisable scalar state of this keyboard.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Configured regional keyboard layout.
    #[must_use]
    pub const fn layout(&self) -> Layout {
        self.state.layout
    }

    /// Changes the regional keyboard layout advertised in `DeviceStatus`.
    pub const fn set_layout(&mut self, layout: Layout) {
        self.state.layout = layout;
    }

    /// Whether the keyboard has been initialised by `DeviceRequest` and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Current pressed modifier bitmask.
    #[must_use]
    pub const fn modifiers(&self) -> u8 {
        self.state.modifiers
    }

    /// Sets the pressed modifier bitmask (`Modifiers` flags).
    pub const fn set_modifiers(&mut self, modifiers: u8) {
        self.state.modifiers = modifiers;
    }

    /// Current LED bitmask with reserved bits cleared.
    #[must_use]
    pub const fn leds(&self) -> u8 {
        Leds(self.state.leds).wire_byte()
    }

    /// Sets the LED state bitmask (`Leds` flags); reserved bits `3..=4` are cleared.
    pub const fn set_leds(&mut self, leds: u8) {
        self.state.leds = Leds(leds).wire_byte();
    }

    /// Marks a non-reserved HID-style keycode (`0x02..=0xFF`) pressed.
    /// Codes `0x00` and `0x01` are ignored.
    pub fn press_key(&mut self, key: u8) {
        if key <= KEY_ROLLOVER {
            return;
        }
        let (byte_idx, mask) = key_slot(key);
        self.state.pressed[byte_idx] |= mask;
    }

    /// Marks a HID-style keycode released. Codes `0x00` and `0x01` are ignored.
    pub fn release_key(&mut self, key: u8) {
        if key <= KEY_ROLLOVER {
            return;
        }
        let (byte_idx, mask) = key_slot(key);
        self.state.pressed[byte_idx] &= !mask;
    }

    /// Replaces the pressed-key set with all valid keycodes in `keys`.
    /// Passing more than six distinct keys triggers rollover (`0x01`).
    pub fn set_keys(&mut self, keys: &[u8]) {
        self.state.pressed = [0; KEY_BITMAP_LEN];
        for &key in keys {
            self.press_key(key);
        }
    }

    /// Clears all pressed keys, modifiers, and LEDs while keeping the layout.
    pub const fn clear_keys(&mut self) {
        self.state.modifiers = 0;
        self.state.leds = 0;
        self.state.pressed = [0; KEY_BITMAP_LEN];
    }

    /// Whether the given keycode is currently held.
    #[must_use]
    pub fn is_key_pressed(&self, key: u8) -> bool {
        if key <= KEY_ROLLOVER {
            return false;
        }
        let (byte_idx, mask) = key_slot(key);
        self.state.pressed[byte_idx] & mask != 0
    }

    /// Number of distinct non-modifier keys currently held.
    #[must_use]
    pub fn pressed_count(&self) -> usize {
        let mut total = 0usize;
        for &byte in &self.state.pressed {
            total += usize::try_from(byte.count_ones()).unwrap_or(0);
        }
        total
    }

    /// Computes the wire-format 8-byte condition (`modifiers`, `leds`, 6 keys).
    ///
    /// When more than six distinct keys are held, all six key slots report
    /// [`KEY_ROLLOVER`] (`0x01`).
    #[must_use]
    pub fn condition(&self) -> Condition {
        let mut keys = [KEY_NONE; MAX_KEYS];
        let mut count = 0usize;
        for (byte_idx, &bits) in self.state.pressed.iter().enumerate() {
            let mut remaining = bits;
            let mut bit = 0u8;
            while remaining != 0 {
                if remaining & 1 != 0 {
                    if count == MAX_KEYS {
                        return Condition {
                            modifiers: self.state.modifiers,
                            leds: Leds(self.state.leds).wire_byte(),
                            keys: [KEY_ROLLOVER; MAX_KEYS],
                        };
                    }
                    let base = u8::try_from(byte_idx).unwrap_or(0) << 3;
                    keys[count] = base | bit;
                    count += 1;
                }
                remaining >>= 1;
                bit += 1;
            }
        }
        Condition {
            modifiers: self.state.modifiers,
            leds: Leds(self.state.leds).wire_byte(),
            keys,
        }
    }

    /// Handles a Maple port reset (`TablePattern::Reset`): clears volatile
    /// keyboard state and waits for `DeviceRequest`, preserving layout.
    pub const fn port_reset(&mut self) {
        self.state = State::power_on(self.state.layout);
    }

    fn free_status() -> [u32; FREE_FIELD / 2] {
        let word = u32::from_le_bytes([b' '; 4]);
        [word; FREE_FIELD / 2]
    }
}

fn key_slot(key: u8) -> (usize, u8) {
    (usize::from(key >> 3), 1u8 << (key & 7))
}

/// Copies `data` into `out` starting at word index `at`.
fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for Keyboard {
    /// Device status block for the Dreamcast Keyboard (`FT6`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::KEYBOARD,
            function_data: [self.state.layout.definition(), 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Keyboard"),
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
            Some(Command::AllStatusRequest) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                put(out, 0, &self.info().to_words());
                put(out, DEVICE_INFO_WORDS, &Self::free_status());
                Reply {
                    command: Command::DeviceAllStatus,
                    words: 48,
                }
            }
            Some(Command::DeviceReset) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state = State::power_on(self.state.layout);
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.state = State::power_on(self.state.layout);
                self.state.mode = Mode::Killed;
                Reply::ACK
            }
            Some(Command::GetCondition) => {
                let Some(&func_word) = payload.first() else {
                    return Reply::RESEND;
                };
                if FunctionSet::from_wire(func_word) != FunctionSet::KEYBOARD {
                    return Reply::UNSUPPORTED;
                }
                if payload.len() != 1 {
                    return Reply::RESEND;
                }
                put(out, 0, &self.condition().to_words());
                Reply {
                    command: Command::DataTransfer,
                    words: 3,
                }
            }
            _ => Reply::UNKNOWN,
        }
    }
}
