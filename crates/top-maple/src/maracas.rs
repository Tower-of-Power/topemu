// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Dreamcast Maracas Controller (`FT0`, `U-5272`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-14`).
//!
//! ## Overview
//!
//! The Sega Dreamcast Maracas controller (bundled with *Samba de Amigo*)
//! implements Maple function type 0 (`FT0`, mask `0x0000_0001`,
//! [`FunctionSet::CONTROLLER`]) with definition word `0x003C_090F`. It reports
//! two shake switches, two buttons, two tracking-lost flags, and two raw X/Y
//! position pairs from the external ultrasonic sensor bar.
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `02` `AllStatusRequest` | — | 0 | `06` `DeviceAllStatus` (48 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, resets inputs, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, resets inputs, silent until port reset |
//! | `09` `GetCondition` | `FT0` | 1 (`F`) | `08` `DataTransfer` (3 words: `F`, 8 condition bytes) |
//!
//! `GetCondition` (`FT0`) condition payload (8 bytes after `F`):
//!
//! | Byte | Field | Neutral |
//! |---|---|---|
//! | `0..2` | Active-low buttons (`u16` LE, mask `0x090F`; absent bits high) | `0xFFFF` |
//! | `2` | Slot 1 (absent, forced `0x00`) | `0x00` |
//! | `3` | Slot 2 (absent, forced `0x00`) | `0x00` |
//! | `4` | Position pair 0 X (`U-5272` for hand order & calibration) | `0x80` |
//! | `5` | Position pair 0 Y (`U-5272` for hand order & calibration) | `0x80` |
//! | `6` | Position pair 1 X (`U-5272` for hand order & calibration) | `0x80` |
//! | `7` | Position pair 1 Y (`U-5272` for hand order & calibration) | `0x80` |
//!
//! Button bit assignments (mask `0x090F`, `single-source` \[3], `U-5272`):
//!
//! | Bit | `FT0` name | Reported meaning |
//! |---|---|---|
//! | 0 | `C` | Left button |
//! | 1 | `B` | Left shake |
//! | 2 | `A` | Right shake |
//! | 3 | `Start` | Right button |
//! | 8 | `Z` | Right tracking lost |
//! | 11 | `D` | Left tracking lost |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    maracas stay silent (`NoResponse`) until a valid `DeviceRequest` (`01`).
//!    After `DeviceKill` (`04`) they stay silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset return buttons and position
//!    pairs to neutral. (`consensus` \[1]\[2])
//! 2. **Independent shake bits and positions.** Position pairs (`pair0`,
//!    `pair1`) are stored and reported strictly independently of the shake
//!    bits (`A`/`B`). No unverified ultrasonic sensor calibration curve or
//!    synthetic shake-to-position coupling is applied (`U-5272`).
//! 3. **Slots 1 and 2 are absent.** Definition `0x003C_090F` advertises only
//!    slots `3..=6` (bits `18..=21`); bytes 2 and 3 always read `0x00`.
//!    (`consensus` \[2]\[3] for mask)
//! 4. **Malformed frame lengths.** Unexpected payload lengths reply
//!    `RequestResend` (`FC`). `GetCondition` naming any function other than
//!    `FT0` replies `FunctionNotSupported` (`FE`). Unknown commands reply
//!    `UnknownCommand` (`FD`). (`choice`, matching `vibration.rs`)
//!
//! ## Known unknowns
//!
//! - `U-5272`: which position pair belongs to the left vs right maraca,
//!   ultrasonic bar calibration and coordinate range, exact shake switch
//!   assignments, and retail product identification fields.
//! - `U-5274`: retail current ratings, byte order of current fields, free
//!   status layout, and replies to malformed requests.
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 FT0 Controller Function* rev 0.90
//!    (summarised in `docs/research/dc/maple.md`).
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/include/dc/maple/controller.h:242–317,328–334`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:289–314,1428–1559`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{ControllerCondition, Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// `FT0` function definition word for the Maracas Controller
/// (`consensus` \[2]\[3]).
pub const DEFINITION: u32 = 0x003C_090F;

/// Buttons physically present on the Maracas Controller (low half of
/// [`DEFINITION`]).
pub const BUTTONS: u16 = 0x090F;

/// Neutral raw byte value for position pairs (`U-5272`).
pub const NEUTRAL_POS: u8 = 0x80;

/// Placeholder standby current in tenths of a `mA` (43.0 `mA`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 430;

/// Placeholder maximum current in tenths of a `mA` (50.0 `mA`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Active-low button bit assignments for the Maracas Controller
/// (`single-source` \[3], `U-5272`).
pub struct Buttons;

impl Buttons {
    /// Left button (`C`, bit 0).
    pub const LEFT_BUTTON: u16 = ControllerCondition::C;
    /// Left maraca shake switch (`B`, bit 1).
    pub const LEFT_SHAKE: u16 = ControllerCondition::B;
    /// Right maraca shake switch (`A`, bit 2).
    pub const RIGHT_SHAKE: u16 = ControllerCondition::A;
    /// Right button (`Start`, bit 3).
    pub const RIGHT_BUTTON: u16 = ControllerCondition::START;
    /// Right maraca tracking-lost indicator (`Z`, bit 8).
    pub const RIGHT_TRACKING_LOST: u16 = ControllerCondition::Z;
    /// Left maraca tracking-lost indicator (`D`, bit 11).
    pub const LEFT_TRACKING_LOST: u16 = ControllerCondition::D;
}

/// Maple command lifecycle mode of a maracas controller (quirk 1).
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

/// Raw `FT0` condition of the Maracas Controller (`U-5272`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Condition {
    /// Active-low buttons (`u16` LE, mask `0x090F`; absent bits high).
    pub buttons: u16,
    /// First raw X/Y position pair (`pair0_x`, `pair0_y`). Hand order is `U-5272`.
    pub pair0: [u8; 2],
    /// Second raw X/Y position pair (`pair1_x`, `pair1_y`). Hand order is `U-5272`.
    pub pair1: [u8; 2],
}

impl Default for Condition {
    fn default() -> Self {
        Self::idle()
    }
}

impl Condition {
    /// All buttons released and both position pairs centred at `0x80`.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            buttons: 0xFFFF,
            pair0: [NEUTRAL_POS; 2],
            pair1: [NEUTRAL_POS; 2],
        }
    }

    /// Converts to the generic [`ControllerCondition`] wire representation
    /// (absent slots 1 and 2 forced to `0x00`).
    #[must_use]
    pub const fn to_controller_condition(self) -> ControllerCondition {
        ControllerCondition {
            buttons: self.buttons | !BUTTONS,
            triggers: [0x00, 0x00],
            axes: [self.pair0[0], self.pair0[1], self.pair1[0], self.pair1[1]],
        }
    }

    /// Encodes the three payload words of the `DataTransfer` reply.
    #[must_use]
    pub const fn to_words(self) -> [u32; 3] {
        self.to_controller_condition().to_words()
    }
}

/// Serialisable scalar state of a protocol-level Maracas Controller (`FT0`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    buttons: u16,
    pair0: [u8; 2],
    pair1: [u8; 2],
}

pod_struct!(State {
    1 => mode: Mode,
    2 => buttons: u16,
    3 => pair0: [u8; 2],
    4 => pair1: [u8; 2],
});

impl Default for State {
    fn default() -> Self {
        Self::power_on()
    }
}

impl State {
    /// Initial power-on state: waiting for `DeviceRequest`, neutral inputs.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mode: Mode::Waiting,
            buttons: 0xFFFF,
            pair0: [NEUTRAL_POS; 2],
            pair1: [NEUTRAL_POS; 2],
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.buttons & !BUTTONS == !BUTTONS
    }
}

/// Protocol-level Sega Dreamcast Maracas Controller (`FT0`, `0x003C_090F`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MaracasController {
    state: State,
}

impl MaracasController {
    /// Creates a newly powered-on maracas controller waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Rebuilds a maracas controller from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if absent button bits are low.
    pub fn from_state(state: State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this maracas controller.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Whether the maracas controller has been initialised and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Current active-low button mask with absent bits forced high.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.state.buttons | !BUTTONS
    }

    /// Sets the active-low button mask; absent bits remain high.
    pub const fn set_buttons(&mut self, buttons: u16) {
        self.state.buttons = buttons | !BUTTONS;
    }

    /// Sets a single button bit pressed (`true` -> `0`) or released (`false` -> `1`).
    pub const fn set_button(&mut self, bit: u16, pressed: bool) {
        let mask = bit & BUTTONS;
        if pressed {
            self.state.buttons &= !mask;
        } else {
            self.state.buttons |= mask;
        }
        self.state.buttons |= !BUTTONS;
    }

    /// Sets the first raw X/Y position pair independently of shake bits
    /// (hand assignment is `U-5272`).
    pub const fn set_pair0(&mut self, x: u8, y: u8) {
        self.state.pair0 = [x, y];
    }

    /// Sets the second raw X/Y position pair independently of shake bits
    /// (hand assignment is `U-5272`).
    pub const fn set_pair1(&mut self, x: u8, y: u8) {
        self.state.pair1 = [x, y];
    }

    /// Replaces the full raw condition; absent button bits remain high.
    pub const fn set_condition(&mut self, condition: Condition) {
        self.state.buttons = condition.buttons | !BUTTONS;
        self.state.pair0 = condition.pair0;
        self.state.pair1 = condition.pair1;
    }

    /// Current raw maracas condition snapshot.
    #[must_use]
    pub const fn condition(&self) -> Condition {
        Condition {
            buttons: self.buttons(),
            pair0: self.state.pair0,
            pair1: self.state.pair1,
        }
    }

    /// Handles a Maple port reset: returns inputs to neutral and waits for
    /// `DeviceRequest`.
    pub const fn port_reset(&mut self) {
        self.state = State::power_on();
    }

    fn free_status() -> [u32; FREE_FIELD / 2] {
        let word = u32::from_le_bytes([b' '; 4]);
        [word; FREE_FIELD / 2]
    }
}

fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for MaracasController {
    /// Device status block for the Maracas Controller (`FT0`, `U-5272`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Maracas Controller"),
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
                if FunctionSet::from_wire(func_word) != FunctionSet::CONTROLLER {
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
