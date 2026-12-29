// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Maple Light Gun (`FT7` + `FT0`)
//!
//! **Used in:** Sega Dreamcast main controller ports (`MPL-11`, paired with
//! Holly `HOL-16` `SPG_TRIGGER_POS`).
//!
//! ## Overview
//!
//! The Dreamcast Light Gun plugs into a main Maple port and advertises both
//! the light-gun function (`FT7`, mask `0x0000_0080`, [`FunctionSet::GUN`])
//! and the controller function (`FT0`, mask `0x0000_0001`,
//! [`FunctionSet::CONTROLLER`]) for a combined mask of `0x0000_0081`.
//!
//! Digital buttons (trigger as `A`, `B`, `Start`, and the primary D-pad) are
//! polled through `FT0` `GetCondition`. Screen aim coordinates are **not**
//! carried inside the Maple reply: instead, the transport grants the port's
//! signal line via DMA command table pattern `2` ([`TablePattern::LightGun`]),
//! and a sensor pulse latches the Holly raster H/V counters into
//! `SPG_TRIGGER_POS` (`0x005F_80C4`, SH-4 alias `0xA05F_80C4`).
//!
//! [`LightGun`] models the device protocol, one or more expansion sockets
//! (`SUB_0`..`SUB_4` presence mask; retail hardware provides one socket),
//! and a deterministic beam-latch helper ([`BeamLatch`] /
//! [`LightGun::request_latch`]) ready to feed Holly's `SPG_TRIGGER_POS` latch.
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `02` `AllStatusRequest` | — | 0 | `06` `DeviceAllStatus` (48 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, clears buttons/aim/latch, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, clears buttons/aim/latch, silent until port reset |
//! | `09` `GetCondition` | `FT0` | 1 (`F`) | `08` `DataTransfer` (3 words: `F`, 8 condition bytes) |
//!
//! Device status fields (`function_data` in descending function bit order):
//!
//! | Field | Value | Meaning |
//! |---|---|---|
//! | `functions` | `0x0000_0081` | `FT7` (gun) \| `FT0` (controller) |
//! | `function_data[0]` | `0x0000_0000` | `FT7` gun definition |
//! | `function_data[1]` | `0x0000_00FE` | `FT0` buttons (`B`, `A`, `Start`, D-pad; no axes) |
//! | `function_data[2]` | `0x0000_0000` | Unused |
//!
//! `GetCondition` (`FT0`) condition payload (8 bytes after `F`):
//!
//! | Bytes | Field |
//! |---|---|
//! | `0..2` | Active-low buttons (`u16` LE; absent bits forced high) |
//! | `2..4` | Absent triggers (`0x00`, `0x00`, `single-source` \[3]) |
//! | `4..8` | Absent analogue axes (`0x80`, `0x80`, `0x80`, `0x80`, `single-source` \[3]) |
//!
//! `SPG_TRIGGER_POS` latch encoding ([`BeamLatch::to_spg_trigger_pos`]):
//!
//! | Bits | Field |
//! |---|---|
//! | `9..=0` | Horizontal beam position (`0..=1023`) |
//! | `25..=16` | Vertical beam position (`0..=1023`) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    gun stays silent (`NoResponse`) until a valid `DeviceRequest` (`01`).
//!    After `DeviceKill` (`04`) it stays silent until a port reset.
//!    `DeviceReset`, `DeviceKill` and port reset clear buttons, aim coordinates
//!    and `gun_mode` while preserving the attached sub-device socket mask.
//!    (`consensus` \[1]\[2])
//! 2. **Device identification.** The status block advertises mask
//!    `0x0000_0081`, definitions `[0x0000_0000, 0x0000_00FE, 0x0000_0000]`,
//!    area `0xFF`, connector direction `0`, product name `"Dreamcast Gun"`,
//!    Sega licence text, standby current `430` (43.0 `mA`) and maximum current
//!    `500` (50.0 `mA`) (placeholder currents pending retail capture,
//!    `U-5274`). `AllStatusRequest` appends 80 space bytes as free status.
//!    (`official` \[1] for mask/latch, `single-source` \[3] for profile)
//! 3. **Trigger and missed pulse.** `FT0` bit 2 (`A`) is the trigger, bit 1
//!    (`B`) is the secondary button, bit 3 is `Start`, and bits `4..=7` are
//!    the D-pad. All other button bits stay high (`1`). A sensor pulse only
//!    produces a [`BeamLatch`] when the device is running, the transport has
//!    granted gun mode, and the aim is **on screen** (`!off_screen`). Pulling
//!    the trigger off screen (or without gun mode) yields `None`, leaving
//!    Holly's `SPG_TRIGGER_POS` unchanged. (`official` \[1], `consensus` \[2])
//! 4. **Polling `FT7` directly.** `GetCondition` accepts `FT0` only. Asking
//!    for `FT7` (`0x0000_0080`) or any other function replies
//!    `FunctionNotSupported` (`FE`). Malformed payload lengths reply
//!    `RequestResend` (`FC`). Unknown commands reply `UnknownCommand` (`FD`).
//!    (`choice`, matching `vibration.rs` and `keyboard.rs`)
//! 5. **Sub-device sockets.** Retail guns provide one expansion socket
//!    (`SUB_0`). [`LightGun::reply_sender`] ORs the attached socket bitmask
//!    (`SUB_0`..`SUB_4`, bits `0..=4`) into the main device reply sender
//!    address.
//!
//! ## Known unknowns
//!
//! - `U-5274`: retail light-gun current ratings, byte order of current fields,
//!   free status layout, and replies to malformed requests.
//! - `U-5276`: `FT5` AR gun protocol and auxiliary light-gun quirks.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture* §5.1.1 and *Maple Bus
//!    1.0 FT7 Gun Function* rev 0.85 (summarised in `docs/research/dc/maple.md`).
//! 2. Marcus Comstedt, "Dreamcast Programming: Maple bus",
//!    <https://mc.pp.se/dc/maplebus.html>, and `KallistiOS` at
//!    `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/hardware/maple/lightgun.c:13–22`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:1323–1415`.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{ControllerCondition, Device, Reply};
use crate::frame::{Address, Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// `FT7` function definition word (`0x0000_0000`).
pub const DEFINITION_GUN: u32 = 0x0000_0000;

/// `FT0` function definition word for the Dreamcast Gun (`0x0000_00FE`:
/// `B`, `A`, `Start`, and primary D-pad; no axes).
pub const DEFINITION_CONTROLLER: u32 = 0x0000_00FE;

/// Combined function mask (`FT7 | FT0 = 0x0000_0081`).
pub const FUNCTIONS: FunctionSet = FunctionSet::GUN.union(FunctionSet::CONTROLLER);

/// Buttons physically present on the Dreamcast Gun (low half of
/// [`DEFINITION_CONTROLLER`]).
pub const BUTTONS: u16 = 0x00FE;

/// Trigger button bit (`FT0` `A`, active low).
pub const TRIGGER: u16 = ControllerCondition::A;

/// Secondary button bit (`FT0` `B`, active low).
pub const BUTTON_B: u16 = ControllerCondition::B;

/// Start button bit (`FT0` `Start`, active low).
pub const BUTTON_START: u16 = ControllerCondition::START;

/// Maximum 10-bit horizontal or vertical coordinate accepted by
/// `SPG_TRIGGER_POS` (`0x03FF`).
pub const MAX_COORD: u16 = 0x03FF;

/// Primary expansion socket index present on retail Dreamcast Light Guns.
pub const PRIMARY_SOCKET: u8 = 0;

/// Number of addressable Maple expansion sockets (`SUB_0`..`SUB_4`).
pub const MAX_SOCKETS: u8 = 5;

/// Placeholder standby current in tenths of a `mA` (43.0 `mA`, `U-5274`).
pub const STANDBY_CURRENT: u16 = 430;

/// Placeholder maximum current in tenths of a `mA` (50.0 `mA`, `U-5274`).
pub const MAXIMUM_CURRENT: u16 = 500;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Maple command lifecycle mode of a light gun (quirk 1).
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

/// Latched beam position formatted for Holly's `SPG_TRIGGER_POS` register
/// (`0x005F_80C4`, `HOL-16`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BeamLatch {
    /// Horizontal raster position (10 bits, `0..=0x03FF`).
    pub h: u16,
    /// Vertical raster position (10 bits, `0..=0x03FF`).
    pub v: u16,
}

impl BeamLatch {
    /// Encodes `(h, v)` as a `SPG_TRIGGER_POS` register value: `h` in bits
    /// `9..=0` and `v` in bits `25..=16`.
    #[must_use]
    pub const fn to_spg_trigger_pos(self) -> u32 {
        let h = (self.h & MAX_COORD) as u32;
        let v = (self.v & MAX_COORD) as u32;
        (v << 16) | h
    }
}

/// Serialisable scalar state of a protocol-level Maple Light Gun (`FT7`+`FT0`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    buttons: u16,
    aim_x: u16,
    aim_y: u16,
    off_screen: bool,
    gun_mode: bool,
    attached_sockets: u8,
}

pod_struct!(State {
    1 => mode: Mode,
    2 => buttons: u16,
    3 => aim_x: u16,
    4 => aim_y: u16,
    5 => off_screen: bool,
    6 => gun_mode: bool,
    7 => attached_sockets: u8,
});

impl Default for State {
    fn default() -> Self {
        Self::power_on()
    }
}

impl State {
    /// Initial power-on state: waiting for `DeviceRequest`, all buttons
    /// released, aim at `(0, 0)` off screen, gun mode inactive, no sub-devices.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mode: Mode::Waiting,
            buttons: 0xFFFF,
            aim_x: 0,
            aim_y: 0,
            off_screen: true,
            gun_mode: false,
            attached_sockets: 0,
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        // Absent active-low button bits must remain high.
        if self.buttons & !BUTTONS != !BUTTONS {
            return false;
        }
        // Coordinates must fit Holly's 10-bit SPG_TRIGGER_POS fields.
        if self.aim_x > MAX_COORD || self.aim_y > MAX_COORD {
            return false;
        }
        // Only the 5 Maple expansion socket bits may be set.
        if self.attached_sockets & !Address::SOCKETS != 0 {
            return false;
        }
        // Only a running gun may hold the transport's gun signal line.
        if self.gun_mode && !matches!(self.mode, Mode::Running) {
            return false;
        }
        true
    }
}

/// Protocol-level Sega Dreamcast Maple Light Gun (`FT7` + `FT0`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LightGun {
    state: State,
}

impl LightGun {
    /// Creates a newly powered-on light gun waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Rebuilds a light gun from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if snapshot invariants fail.
    pub fn from_state(state: State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state })
    }

    /// Returns the serialisable scalar state of this light gun.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Whether the gun has been initialised by `DeviceRequest` and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Current active-low button bitmask with absent bits high.
    #[must_use]
    pub const fn buttons(&self) -> u16 {
        self.state.buttons | !BUTTONS
    }

    /// Replaces the active-low button mask; absent bits remain high.
    pub const fn set_buttons(&mut self, buttons: u16) {
        self.state.buttons = buttons | !BUTTONS;
    }

    /// Sets the trigger (`FT0` `A`) pressed (`true`) or released (`false`).
    pub const fn set_trigger(&mut self, pressed: bool) {
        if pressed {
            self.state.buttons &= !TRIGGER;
        } else {
            self.state.buttons |= TRIGGER;
        }
        self.state.buttons |= !BUTTONS;
    }

    /// Whether the trigger (`FT0` `A`) is currently pulled.
    #[must_use]
    pub const fn trigger_pressed(&self) -> bool {
        self.state.buttons & TRIGGER == 0
    }

    /// Updates aim coordinates (clamped to `0..=0x03FF`) and off-screen state.
    pub const fn set_aim(&mut self, x: u16, y: u16, off_screen: bool) {
        self.state.aim_x = if x > MAX_COORD { MAX_COORD } else { x };
        self.state.aim_y = if y > MAX_COORD { MAX_COORD } else { y };
        self.state.off_screen = off_screen;
    }

    /// Current aim coordinates `(x, y)` in 10-bit Holly raster units.
    #[must_use]
    pub const fn aim(&self) -> (u16, u16) {
        (self.state.aim_x, self.state.aim_y)
    }

    /// Whether the gun is currently aimed off screen.
    #[must_use]
    pub const fn is_off_screen(&self) -> bool {
        self.state.off_screen
    }

    /// Updates whether the Maple transport has granted this port the signal
    /// line (`TablePattern::LightGun` / `TablePattern::LightGunReturn`).
    /// Ignored if the gun is not running.
    pub const fn set_gun_mode(&mut self, active: bool) {
        self.state.gun_mode = active && matches!(self.state.mode, Mode::Running);
    }

    /// Whether gun mode is currently active on this gun.
    #[must_use]
    pub const fn in_gun_mode(&self) -> bool {
        self.state.gun_mode
    }

    /// Attempts to produce a beam-latch coordinate for Holly `SPG_TRIGGER_POS`.
    ///
    /// Returns `Some(BeamLatch)` only when the gun is running, gun mode has
    /// been granted by the transport, and the aim is on screen. A missed pulse
    /// (off screen or outside gun mode) returns `None` so `SPG_TRIGGER_POS`
    /// keeps its previous value.
    #[must_use]
    pub const fn request_latch(&self) -> Option<BeamLatch> {
        if self.is_running() && self.state.gun_mode && !self.state.off_screen {
            Some(BeamLatch {
                h: self.state.aim_x,
                v: self.state.aim_y,
            })
        } else {
            None
        }
    }

    /// Convenience helper combining [`Self::request_latch`] with
    /// [`Self::trigger_pressed`].
    #[must_use]
    pub const fn trigger_latch(&self) -> Option<BeamLatch> {
        if self.trigger_pressed() {
            self.request_latch()
        } else {
            None
        }
    }

    /// Marks an expansion socket (`0..5`, retail gun uses `0`) as occupied.
    /// Returns `false` if `socket >= 5`.
    pub const fn attach_sub_device(&mut self, socket: u8) -> bool {
        if socket >= MAX_SOCKETS {
            return false;
        }
        self.state.attached_sockets |= 1 << socket;
        true
    }

    /// Marks an expansion socket (`0..5`) as empty.
    /// Returns `false` if `socket >= 5`.
    pub const fn detach_sub_device(&mut self, socket: u8) -> bool {
        if socket >= MAX_SOCKETS {
            return false;
        }
        self.state.attached_sockets &= !(1 << socket);
        true
    }

    /// Replaces the 5-bit expansion-socket presence mask (`SUB_0`..`SUB_4`).
    pub const fn set_attached_sockets(&mut self, mask: u8) {
        self.state.attached_sockets = mask & Address::SOCKETS;
    }

    /// Current 5-bit expansion-socket presence mask (`SUB_0`..`SUB_4`).
    #[must_use]
    pub const fn attached_sockets(&self) -> u8 {
        self.state.attached_sockets & Address::SOCKETS
    }

    /// Computes the reply sender address for `port`, including any attached
    /// sub-device socket bits (crate quirk 1).
    #[must_use]
    pub const fn reply_sender(&self, port: u8) -> Address {
        Address(Address::main(port).0 | self.attached_sockets())
    }

    /// Current `FT0` wire-format condition snapshot.
    #[must_use]
    pub const fn condition(&self) -> ControllerCondition {
        ControllerCondition {
            buttons: self.buttons(),
            triggers: [0x00, 0x00],
            axes: [0x80; 4],
        }
    }

    /// Handles a Maple port reset (`TablePattern::Reset`): clears volatile
    /// button, aim and gun-mode state while preserving attached sockets.
    pub const fn port_reset(&mut self) {
        let sockets = self.state.attached_sockets;
        self.state = State::power_on();
        self.state.attached_sockets = sockets;
    }

    fn free_status() -> [u32; FREE_FIELD / 2] {
        let word = u32::from_le_bytes([b' '; 4]);
        [word; FREE_FIELD / 2]
    }
}

/// Copies `data` into `out` starting at word index `at`.
fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for LightGun {
    /// Device status block for the Dreamcast Light Gun (`FT7` + `FT0`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FUNCTIONS,
            function_data: [DEFINITION_GUN, DEFINITION_CONTROLLER, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Dreamcast Gun"),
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
                self.port_reset();
                Reply::ACK
            }
            Some(Command::DeviceKill) => {
                if !payload.is_empty() {
                    return Reply::RESEND;
                }
                self.port_reset();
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
