// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Arcade Stick and Twin Stick (`FT0`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-12`).
//!
//! ## Overview
//!
//! Both the Dreamcast Arcade Stick (`ASCII STICK`) and Twin Stick implement
//! Maple function type 0 (`FT0`, mask `0x0000_0001`,
//! [`FunctionSet::CONTROLLER`]) with digital-only button sets and no analogue
//! triggers or thumbsticks. They are kept separate from
//! [`crate::controller::Controller`] so the standard controller's API and
//! `Pod` layout stay untouched.
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `02` `AllStatusRequest` | — | 0 | `06` `DeviceAllStatus` (48 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, clears buttons, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, clears buttons, silent until port reset |
//! | `09` `GetCondition` | `FT0` | 1 (`F`) | `08` `DataTransfer` (3 words: `F`, 8 condition bytes) |
//!
//! `FT0` function definition words:
//!
//! | Device | Definition | Present bits |
//! |---|---|---|
//! | Arcade Stick | `0x0000_07FF` | `C`, `B`, `A`, `Start`, primary D-pad, `Z`, `Y`, `X` (bits `0..=10`) |
//! | Twin Stick (default) | `0x0000_FEFE` | `B`, `A`, `Start`, primary D-pad, `Y`, `X`, `D`, second D-pad (excludes `C`/`Z`, `single-source` \[3]) |
//! | Twin Stick (with `C`/`Z`) | `0x0000_FFFF` | Same plus `C` (bit 0) and `Z` (bit 8) (`U-5272`) |
//!
//! `GetCondition` (`FT0`) condition payload (8 bytes after `F`):
//!
//! | Bytes | Field |
//! |---|---|
//! | `0..2` | Active-low buttons (`u16` LE; absent bits forced high) |
//! | `2..8` | Six unused analogue slots filled with `0x80` (`single-source` \[3]) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) both
//!    devices stay silent (`NoResponse`) until a valid `DeviceRequest` (`01`).
//!    After `DeviceKill` (`04`) they stay silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset release all buttons.
//!    (`consensus` \[1]\[2])
//! 2. **Arcade Stick (`0x0000_07FF`).** Six face buttons (`A`, `B`, `C`, `X`,
//!    `Y`, `Z`), `Start`, and primary D-pad. `D`, second D-pad, and all six
//!    analogue slots are absent. (`consensus` \[2]\[3] for definition mask)
//! 3. **Twin Stick (`0x0000_FEFE` / `0x0000_FFFF`).** Left stick maps to the
//!    primary D-pad (bits `4..=7`); right stick maps to the second D-pad
//!    (bits `12..=15`). Left trigger/turbo map to `X`/`Y` (bits `10`/`9`),
//!    right trigger/turbo to `A`/`B` (bits `2`/`1`), special to `D` (bit 11),
//!    and `Start` to bit 3. Flycast omits `C` and `Z` (`0x0000_FEFE`); KOS's
//!    capability mask includes them (`0x0000_FFFF`, `U-5272`).
//! 4. **Unused analogue slots.** All six unused analogue bytes read `0x80`
//!    (`single-source` \[3]).
//! 5. **Malformed frame lengths.** Unexpected payload lengths reply
//!    `RequestResend` (`FC`). `GetCondition` naming any function other than
//!    `FT0` replies `FunctionNotSupported` (`FE`). Unknown commands reply
//!    `UnknownCommand` (`FD`). (`choice`, matching `vibration.rs`)
//!
//! ## Known unknowns
//!
//! - `U-5272`: Twin Stick `C`/`Z` presence mask on retail units and exact
//!   identification strings.
//! - `U-5274`: retail current ratings, byte order of current fields, free
//!   status layout, and replies to malformed requests.
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 FT0 Controller Function* rev 0.90
//!    (summarised in `docs/research/dc/maple.md`).
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/include/dc/maple/controller.h:242–317,328–334,400–426,444–462`
//!    and `kernel/arch/dreamcast/hardware/maple/controller.c:28–38,148–181`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:26–31,77–115,137–212,245–282,289–314,1428–1559`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{ControllerCondition, Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// `FT0` function definition word for the Arcade Stick (`consensus` \[2]\[3]).
pub const ARCADE_STICK_DEFINITION: u32 = 0x0000_07FF;

/// Buttons present on the Arcade Stick (low half of [`ARCADE_STICK_DEFINITION`]).
pub const ARCADE_STICK_BUTTONS: u16 = 0x07FF;

/// Default `FT0` function definition word for the Twin Stick (excludes `C`
/// and `Z`, `single-source` \[3], `U-5272`).
pub const TWIN_STICK_DEFINITION: u32 = 0x0000_FEFE;

/// Alternate `FT0` function definition word for the Twin Stick including `C`
/// and `Z` (KOS capability mask, `U-5272`).
pub const TWIN_STICK_DEFINITION_EXTENDED: u32 = 0x0000_FFFF;

/// Buttons present on the default Twin Stick descriptor (`0xFEFE`).
pub const TWIN_STICK_BUTTONS: u16 = 0xFEFE;

/// Placeholder standby current in tenths of a `mA` (43.0 `mA`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 430;

/// Placeholder maximum current in tenths of a `mA` (50.0 `mA`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Active-low button bit assignments for the Dreamcast Twin Stick.
pub struct TwinStickButtons;

impl TwinStickButtons {
    /// C button (bit 0; only present with [`TWIN_STICK_DEFINITION_EXTENDED`]).
    pub const C: u16 = ControllerCondition::C;
    /// Right turbo button (`B`, bit 1).
    pub const RIGHT_TURBO: u16 = ControllerCondition::B;
    /// Right trigger button (`A`, bit 2).
    pub const RIGHT_TRIGGER: u16 = ControllerCondition::A;
    /// Start button (bit 3).
    pub const START: u16 = ControllerCondition::START;
    /// Left stick up (primary D-pad up, bit 4).
    pub const LEFT_UP: u16 = ControllerCondition::UP;
    /// Left stick down (primary D-pad down, bit 5).
    pub const LEFT_DOWN: u16 = ControllerCondition::DOWN;
    /// Left stick left (primary D-pad left, bit 6).
    pub const LEFT_LEFT: u16 = ControllerCondition::LEFT;
    /// Left stick right (primary D-pad right, bit 7).
    pub const LEFT_RIGHT: u16 = ControllerCondition::RIGHT;
    /// Z button (bit 8; only present with [`TWIN_STICK_DEFINITION_EXTENDED`]).
    pub const Z: u16 = ControllerCondition::Z;
    /// Left turbo button (`Y`, bit 9).
    pub const LEFT_TURBO: u16 = ControllerCondition::Y;
    /// Left trigger button (`X`, bit 10).
    pub const LEFT_TRIGGER: u16 = ControllerCondition::X;
    /// Special button (`D`, bit 11).
    pub const SPECIAL: u16 = ControllerCondition::D;
    /// Right stick up (second D-pad up, bit 12).
    pub const RIGHT_UP: u16 = 1 << 12;
    /// Right stick down (second D-pad down, bit 13).
    pub const RIGHT_DOWN: u16 = 1 << 13;
    /// Right stick left (second D-pad left, bit 14).
    pub const RIGHT_LEFT: u16 = 1 << 14;
    /// Right stick right (second D-pad right, bit 15).
    pub const RIGHT_RIGHT: u16 = 1 << 15;
}

/// Maple command lifecycle mode shared by both stick controllers (quirk 1).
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

/// Serialisable scalar state of [`ArcadeStick`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArcadeStickState {
    mode: Mode,
    buttons: u16,
}

pod_struct!(ArcadeStickState {
    1 => mode: Mode,
    2 => buttons: u16,
});

impl Default for ArcadeStickState {
    fn default() -> Self {
        Self::power_on()
    }
}

impl ArcadeStickState {
    /// Initial power-on state: waiting for `DeviceRequest`, all buttons released.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mode: Mode::Waiting,
            buttons: 0xFFFF,
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.buttons & !ARCADE_STICK_BUTTONS == !ARCADE_STICK_BUTTONS
    }
}

/// Protocol-level Dreamcast Arcade Stick (`ASCII STICK`, `FT0` `0x0000_07FF`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ArcadeStick {
    state: ArcadeStickState,
}

impl ArcadeStick {
    /// Creates a newly powered-on arcade stick waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: ArcadeStickState::power_on(),
        }
    }

    /// Rebuilds an arcade stick from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if absent button bits are low.
    pub fn from_state(state: ArcadeStickState) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this arcade stick.
    #[must_use]
    pub const fn state(&self) -> ArcadeStickState {
        self.state
    }

    /// Whether the arcade stick has been initialised and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Current active-low button mask with absent bits forced high.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.state.buttons | !ARCADE_STICK_BUTTONS
    }

    /// Sets the active-low button mask; absent bits (`D`, second pad) stay high.
    pub const fn set_buttons(&mut self, buttons: u16) {
        self.state.buttons = buttons | !ARCADE_STICK_BUTTONS;
    }

    /// Sets a single button bit pressed (`true` -> `0`) or released (`false` -> `1`).
    pub const fn set_button(&mut self, bit: u16, pressed: bool) {
        let mask = bit & ARCADE_STICK_BUTTONS;
        if pressed {
            self.state.buttons &= !mask;
        } else {
            self.state.buttons |= mask;
        }
        self.state.buttons |= !ARCADE_STICK_BUTTONS;
    }

    /// Current `FT0` condition with all six unused analogue slots at `0x80`.
    #[must_use]
    pub const fn condition(&self) -> ControllerCondition {
        ControllerCondition {
            buttons: self.buttons(),
            triggers: [0x80; 2],
            axes: [0x80; 4],
        }
    }

    /// Handles a Maple port reset: releases buttons and waits for `DeviceRequest`.
    pub const fn port_reset(&mut self) {
        self.state = ArcadeStickState::power_on();
    }
}

/// Serialisable scalar state of [`TwinStick`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TwinStickState {
    mode: Mode,
    buttons: u16,
    include_cz: bool,
}

pod_struct!(TwinStickState {
    1 => mode: Mode,
    2 => buttons: u16,
    3 => include_cz: bool,
});

impl Default for TwinStickState {
    fn default() -> Self {
        Self::power_on(false)
    }
}

impl TwinStickState {
    /// Initial power-on state: waiting for `DeviceRequest`, all buttons released.
    #[must_use]
    pub const fn power_on(include_cz: bool) -> Self {
        Self {
            mode: Mode::Waiting,
            buttons: 0xFFFF,
            include_cz,
        }
    }

    /// Present-button mask for this descriptor variant.
    #[must_use]
    pub const fn button_mask(self) -> u16 {
        if self.include_cz {
            0xFFFF
        } else {
            TWIN_STICK_BUTTONS
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        let absent = !self.button_mask();
        self.buttons & absent == absent
    }
}

/// Protocol-level Dreamcast Twin Stick (`FT0` `0x0000_FEFE` or `0x0000_FFFF`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TwinStick {
    state: TwinStickState,
}

impl TwinStick {
    /// Creates a newly powered-on Twin Stick using the default `0x0000_FEFE`
    /// descriptor (`C` and `Z` absent, `single-source` \[3]).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: TwinStickState::power_on(false),
        }
    }

    /// Creates a Twin Stick selecting either `0x0000_FEFE` (`include_cz = false`)
    /// or `0x0000_FFFF` (`include_cz = true`, KOS capability mask, `U-5272`).
    #[must_use]
    pub const fn with_cz_mask(include_cz: bool) -> Self {
        Self {
            state: TwinStickState::power_on(include_cz),
        }
    }

    /// Rebuilds a Twin Stick from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if absent button bits are low.
    pub fn from_state(state: TwinStickState) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this Twin Stick.
    #[must_use]
    pub const fn state(&self) -> TwinStickState {
        self.state
    }

    /// Whether the Twin Stick has been initialised and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Whether this instance advertises `C` and `Z` (`0x0000_FFFF`).
    #[must_use]
    pub const fn includes_cz(&self) -> bool {
        self.state.include_cz
    }

    /// Function definition word advertised in `DeviceStatus`.
    #[must_use]
    pub const fn definition(&self) -> u32 {
        if self.state.include_cz {
            TWIN_STICK_DEFINITION_EXTENDED
        } else {
            TWIN_STICK_DEFINITION
        }
    }

    /// Current active-low button mask with absent bits forced high.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.state.buttons | !self.state.button_mask()
    }

    /// Sets the active-low button mask; absent bits stay high.
    pub const fn set_buttons(&mut self, buttons: u16) {
        self.state.buttons = buttons | !self.state.button_mask();
    }

    /// Sets a single button bit pressed (`true` -> `0`) or released (`false` -> `1`).
    pub const fn set_button(&mut self, bit: u16, pressed: bool) {
        let mask = bit & self.state.button_mask();
        if pressed {
            self.state.buttons &= !mask;
        } else {
            self.state.buttons |= mask;
        }
        self.state.buttons |= !self.state.button_mask();
    }

    /// Current `FT0` condition with all six unused analogue slots at `0x80`.
    #[must_use]
    pub const fn condition(&self) -> ControllerCondition {
        ControllerCondition {
            buttons: self.buttons(),
            triggers: [0x80; 2],
            axes: [0x80; 4],
        }
    }

    /// Handles a Maple port reset: releases buttons and waits for
    /// `DeviceRequest`, preserving the descriptor variant.
    pub const fn port_reset(&mut self) {
        self.state = TwinStickState::power_on(self.state.include_cz);
    }
}

fn free_status() -> [u32; FREE_FIELD / 2] {
    let word = u32::from_le_bytes([b' '; 4]);
    [word; FREE_FIELD / 2]
}

fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

fn handle_ft0_stick_request(
    mode: &mut Mode,
    command: u8,
    payload: &[u32],
    out: &mut [u32; MAX_PAYLOAD_WORDS],
    info: &DeviceInfo,
    condition: ControllerCondition,
) -> Reply {
    let command = Command::from_byte(command);
    match (*mode, command) {
        (Mode::Waiting, Some(Command::DeviceRequest)) => {
            if !payload.is_empty() {
                return Reply::RESEND;
            }
            *mode = Mode::Running;
        }
        (Mode::Killed | Mode::Waiting, _) => return Reply::NONE,
        (Mode::Running, _) => {}
    }
    match command {
        Some(Command::DeviceRequest) => {
            if !payload.is_empty() {
                return Reply::RESEND;
            }
            put(out, 0, &info.to_words());
            Reply {
                command: Command::DeviceStatus,
                words: 28,
            }
        }
        Some(Command::AllStatusRequest) => {
            if !payload.is_empty() {
                return Reply::RESEND;
            }
            put(out, 0, &info.to_words());
            put(out, DEVICE_INFO_WORDS, &free_status());
            Reply {
                command: Command::DeviceAllStatus,
                words: 48,
            }
        }
        Some(Command::DeviceReset) => {
            if !payload.is_empty() {
                return Reply::RESEND;
            }
            *mode = Mode::Waiting;
            Reply::ACK
        }
        Some(Command::DeviceKill) => {
            if !payload.is_empty() {
                return Reply::RESEND;
            }
            *mode = Mode::Killed;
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
            put(out, 0, &condition.to_words());
            Reply {
                command: Command::DataTransfer,
                words: 3,
            }
        }
        _ => Reply::UNKNOWN,
    }
}

impl Device for ArcadeStick {
    /// Device status block for the Arcade Stick (`ASCII STICK`, `FT0`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [ARCADE_STICK_DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Arcade Stick"),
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
        let info = self.info();
        let condition = self.condition();
        let mut mode = self.state.mode;
        let reply = handle_ft0_stick_request(&mut mode, command, payload, out, &info, condition);
        match (Command::from_byte(command), reply.command) {
            (Some(Command::DeviceReset), Command::DeviceReply) => {
                self.state = ArcadeStickState::power_on();
            }
            (Some(Command::DeviceKill), Command::DeviceReply) => {
                self.state = ArcadeStickState::power_on();
                self.state.mode = Mode::Killed;
            }
            (Some(Command::DeviceRequest), Command::DeviceStatus) => {
                self.state.mode = mode;
            }
            _ => {}
        }
        reply
    }
}

impl Device for TwinStick {
    /// Device status block for the Twin Stick (`FT0`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::CONTROLLER,
            function_data: [self.definition(), 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Twin Stick"),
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
        let info = self.info();
        let condition = self.condition();
        let include_cz = self.state.include_cz;
        let mut mode = self.state.mode;
        let reply = handle_ft0_stick_request(&mut mode, command, payload, out, &info, condition);
        match (Command::from_byte(command), reply.command) {
            (Some(Command::DeviceReset), Command::DeviceReply) => {
                self.state = TwinStickState::power_on(include_cz);
            }
            (Some(Command::DeviceKill), Command::DeviceReply) => {
                self.state = TwinStickState::power_on(include_cz);
                self.state.mode = Mode::Killed;
            }
            (Some(Command::DeviceRequest), Command::DeviceStatus) => {
                self.state.mode = mode;
            }
            _ => {}
        }
        reply
    }
}
