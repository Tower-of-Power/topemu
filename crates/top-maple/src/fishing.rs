// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Dreamcast Fishing Controller (`FT0`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-13`).
//!
//! ## Overview
//!
//! The Dreamcast Fishing Controller implements Maple function type 0 (`FT0`,
//! mask `0x0000_0001`, [`FunctionSet::CONTROLLER`]) with the standard
//! controller's digital buttons (`0x06FE`) and all six analogue slots
//! (`0x003F_0000`), for a combined definition word of `0x003F_06FE`.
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
//! | `0..2` | Active-low buttons (`u16` LE, mask `0x06FE`; absent bits high) | `0xFFFF` |
//! | `2` | Reel crank (`0x00..=0xFF`, `U-5272` for transfer function) | `0x00` |
//! | `3` | Acceleration Z (proposed positive: away from player) | `0x80` |
//! | `4` | Thumbstick X (positive: right) | `0x80` |
//! | `5` | Thumbstick Y (positive: down) | `0x80` |
//! | `6` | Acceleration X (positive: right) | `0x80` |
//! | `7` | Acceleration Y (positive: down) | `0x80` |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    controller stays silent (`NoResponse`) until a valid `DeviceRequest`
//!    (`01`). After `DeviceKill` (`04`) it stays silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset return buttons and axes to
//!    neutral. (`consensus` \[1]\[2])
//! 2. **Definition mask.** `0x003F_06FE` is `consensus` \[2]\[3]. Product
//!    string, currents, exact reel transfer function, and accelerometer scale
//!    are `single-source` \[3] / pending retail capture (`U-5272`).
//! 3. **Thumbstick D-pad coupling.** Retail units may assert D-pad bits on
//!    large thumbstick excursions. [`FishingController::set_stick_with_dpad`]
//!    provides opt-in threshold coupling while raw setters leave the D-pad
//!    independent.
//! 4. **Malformed frame lengths.** Unexpected payload lengths reply
//!    `RequestResend` (`FC`). `GetCondition` naming any function other than
//!    `FT0` replies `FunctionNotSupported` (`FE`). Unknown commands reply
//!    `UnknownCommand` (`FD`). (`choice`, matching `vibration.rs`)
//!
//! ## Known unknowns
//!
//! - `U-5272`: reel crank transfer function, accelerometer axis calibration
//!   and polarity, and retail product identification fields.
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

/// `FT0` function definition word for the Dreamcast Fishing Controller
/// (`consensus` \[2]\[3]).
pub const DEFINITION: u32 = 0x003F_06FE;

/// Buttons physically present on the Fishing Controller (low half of
/// [`DEFINITION`]).
pub const BUTTONS: u16 = 0x06FE;

/// Neutral value for the thumbstick and accelerometer axes.
pub const NEUTRAL_AXIS: u8 = 0x80;

/// Neutral value for the reel crank channel (`U-5272`).
pub const NEUTRAL_REEL: u8 = 0x00;

/// Placeholder standby current in tenths of a `mA` (43.0 `mA`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 430;

/// Placeholder maximum current in tenths of a `mA` (50.0 `mA`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Maple command lifecycle mode of a fishing controller (quirk 1).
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

/// Input condition of a Dreamcast Fishing Controller in wire slot order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Condition {
    /// Active-low buttons (`u16` LE, mask `0x06FE`; absent bits high).
    pub buttons: u16,
    /// Reel crank byte (`0x00..=0xFF`, `U-5272`).
    pub reel: u8,
    /// Z-axis acceleration (`0x80` rest, positive away from player).
    pub accel_z: u8,
    /// Thumbstick X (`0x80` centre, positive right).
    pub stick_x: u8,
    /// Thumbstick Y (`0x80` centre, positive down).
    pub stick_y: u8,
    /// X-axis acceleration (`0x80` rest, positive right).
    pub accel_x: u8,
    /// Y-axis acceleration (`0x80` rest, positive down).
    pub accel_y: u8,
}

impl Default for Condition {
    fn default() -> Self {
        Self::idle()
    }
}

impl Condition {
    /// All buttons released, reel stopped (`0x00`), stick and accelerometer
    /// centred (`0x80`).
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            buttons: 0xFFFF,
            reel: NEUTRAL_REEL,
            accel_z: NEUTRAL_AXIS,
            stick_x: NEUTRAL_AXIS,
            stick_y: NEUTRAL_AXIS,
            accel_x: NEUTRAL_AXIS,
            accel_y: NEUTRAL_AXIS,
        }
    }

    /// Converts to the generic [`ControllerCondition`] wire representation.
    #[must_use]
    pub const fn to_controller_condition(self) -> ControllerCondition {
        ControllerCondition {
            buttons: self.buttons | !BUTTONS,
            triggers: [self.reel, self.accel_z],
            axes: [self.stick_x, self.stick_y, self.accel_x, self.accel_y],
        }
    }

    /// Encodes the three payload words of the `DataTransfer` reply.
    #[must_use]
    pub const fn to_words(self) -> [u32; 3] {
        self.to_controller_condition().to_words()
    }
}

/// Serialisable scalar state of a protocol-level Fishing Controller (`FT0`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    buttons: u16,
    reel: u8,
    accel_z: u8,
    stick_x: u8,
    stick_y: u8,
    accel_x: u8,
    accel_y: u8,
}

pod_struct!(State {
    1 => mode: Mode,
    2 => buttons: u16,
    3 => reel: u8,
    4 => accel_z: u8,
    5 => stick_x: u8,
    6 => stick_y: u8,
    7 => accel_x: u8,
    8 => accel_y: u8,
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
            reel: NEUTRAL_REEL,
            accel_z: NEUTRAL_AXIS,
            stick_x: NEUTRAL_AXIS,
            stick_y: NEUTRAL_AXIS,
            accel_x: NEUTRAL_AXIS,
            accel_y: NEUTRAL_AXIS,
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.buttons & !BUTTONS == !BUTTONS
    }
}

/// Converts a signed axis delta (`-128..=127`) to biased `u8` (`0..=255`).
const fn bias_signed(delta: i8) -> u8 {
    delta.to_le_bytes()[0].wrapping_add(0x80)
}

/// Protocol-level Sega Dreamcast Fishing Controller (`FT0`, `0x003F_06FE`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FishingController {
    state: State,
}

impl FishingController {
    /// Creates a newly powered-on fishing controller waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Rebuilds a fishing controller from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if absent button bits are low.
    pub fn from_state(state: State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this fishing controller.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Whether the fishing controller has been initialised and is not killed.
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

    /// Sets the reel crank channel (`0x00..=0xFF`, `U-5272`).
    pub const fn set_reel(&mut self, reel: u8) {
        self.state.reel = reel;
    }

    /// Sets thumbstick coordinates (`0x80` centre).
    pub const fn set_stick(&mut self, x: u8, y: u8) {
        self.state.stick_x = x;
        self.state.stick_y = y;
    }

    /// Sets thumbstick coordinates and asserts matching D-pad bits when an
    /// axis deviates from `0x80` by more than `deadzone`.
    pub const fn set_stick_with_dpad(&mut self, x: u8, y: u8, deadzone: u8) {
        self.state.stick_x = x;
        self.state.stick_y = y;
        let low = NEUTRAL_AXIS.saturating_sub(deadzone);
        let high = NEUTRAL_AXIS.saturating_add(deadzone);
        let dpad = ControllerCondition::UP
            | ControllerCondition::DOWN
            | ControllerCondition::LEFT
            | ControllerCondition::RIGHT;
        self.state.buttons |= dpad;
        if y < low {
            self.state.buttons &= !ControllerCondition::UP;
        } else if y > high {
            self.state.buttons &= !ControllerCondition::DOWN;
        }
        if x < low {
            self.state.buttons &= !ControllerCondition::LEFT;
        } else if x > high {
            self.state.buttons &= !ControllerCondition::RIGHT;
        }
        self.state.buttons |= !BUTTONS;
    }

    /// Sets raw 3-axis accelerometer channels (`0x80` rest, `U-5272`).
    pub const fn set_accel(&mut self, x: u8, y: u8, z: u8) {
        self.state.accel_x = x;
        self.state.accel_y = y;
        self.state.accel_z = z;
    }

    /// Sets reel and signed centred axes (`-128..=127` biased around `0x80`).
    pub const fn set_axes_signed(
        &mut self,
        reel: u8,
        stick_x: i8,
        stick_y: i8,
        accel_x: i8,
        accel_y: i8,
        accel_z: i8,
    ) {
        self.state.reel = reel;
        self.state.stick_x = bias_signed(stick_x);
        self.state.stick_y = bias_signed(stick_y);
        self.state.accel_x = bias_signed(accel_x);
        self.state.accel_y = bias_signed(accel_y);
        self.state.accel_z = bias_signed(accel_z);
    }

    /// Replaces the entire input condition; absent button bits stay high.
    pub const fn set_condition(&mut self, condition: Condition) {
        self.state.buttons = condition.buttons | !BUTTONS;
        self.state.reel = condition.reel;
        self.state.accel_z = condition.accel_z;
        self.state.stick_x = condition.stick_x;
        self.state.stick_y = condition.stick_y;
        self.state.accel_x = condition.accel_x;
        self.state.accel_y = condition.accel_y;
    }

    /// Current fishing controller condition snapshot.
    #[must_use]
    pub const fn condition(&self) -> Condition {
        Condition {
            buttons: self.buttons(),
            reel: self.state.reel,
            accel_z: self.state.accel_z,
            stick_x: self.state.stick_x,
            stick_y: self.state.stick_y,
            accel_x: self.state.accel_x,
            accel_y: self.state.accel_y,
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

impl Device for FishingController {
    /// Device status block for the Dreamcast Fishing Controller (`FT0`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Fishing Controller"),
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
