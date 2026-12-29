// SPDX-License-Identifier: MPL-2.0
//! # Protocol-level Vibration (Puru Puru) Pack (`FT8`, `HKT-8600`)
//!
//! **Used in:** Sega Dreamcast controller expansion sockets (`MPL-08`,
//! `ADR-0065` §12, `ADR-0092`).
//!
//! ## Overview
//!
//! The Dreamcast Vibration Pack (Puru Puru Pack in Japan, Jump Pack in North
//! America, retail model `HKT-8600`) plugs into a controller expansion socket
//! and implements Maple function type 8 (`FT8`, mask `0x0000_0100`,
//! [`FunctionSet::VIBRATION`]). It drives a single eccentric vibration motor
//! (`VN = 1`) with 3-bit intensity levels (`0..=7`), frequency codes
//! (`4..=59`, roughly 3–30 `Hz`), optional ramp (convergent decay or divergent
//! attack) and continuous mode bounded by a programmable auto-stop timer.
//!
//! This module implements the protocol-level unit ([`VibrationPack`]), its
//! decoded 32-bit effect word ([`Effect`]), and its serialisable scalar state
//! ([`State`]). No wall-clock time or floating-point arithmetic is used; time
//! advances strictly through [`VibrationPack::step_ms`].
//!
//! ## Command and payload map
//!
//! | Command | Function | Payload (words) | Reply |
//! |---|---|---|---|
//! | `01` `DeviceRequest` | — | 0 | `05` `DeviceStatus` (28 words) |
//! | `02` `AllStatusRequest` | — | 0 | `06` `DeviceAllStatus` (48 words) |
//! | `03` `DeviceReset` | — | 0 | `07` `ACK`, stops motor, waits for `01` |
//! | `04` `DeviceKill` | — | 0 | `07` `ACK`, stops motor, silent until port reset |
//! | `09` `GetCondition` | `FT8` | 1 (`F`) | `08` `DataTransfer` (2 words: `F`, last effect) |
//! | `0A` `GetMediaInfo` | `FT8` | 2 (`F`, `Z`) | `08` `DataTransfer` (2 words: `F`, `10 E0 07 3B`) |
//! | `0B` `BlockRead` | `FT8` | 2 (`F`, `0`) | `08` `DataTransfer` (3 words: `F`, `0`, `02 00 tt 00`) |
//! | `0C` `BlockWrite` | `FT8` | 3 (`F`, `0`, cfg) | `07` `ACK`, sets auto-stop byte `tt` (byte 2) |
//! | `0E` `SetCondition` | `FT8` | 2 (`F`, effect) | `07` `ACK`, updates motor state |
//!
//! `SetCondition` effect word (4 `LE` bytes after `F`):
//!
//! | Byte | Bits | Field |
//! |---|---|---|
//! | 0 | `7..=4` | Motor / vibration source number `VN` (`1` on retail pack) |
//! | 0 | `3..=1` | Reserved (must be `0`) |
//! | 0 | `0` | Continuous flag (`CNT`) |
//! | 1 | `7` | Convergent / ramp-down flag (`INH`) |
//! | 1 | `6..=4` | Plus / forward intensity (`0..=7`) |
//! | 1 | `3` | Divergent / ramp-up flag (`EXH`) |
//! | 1 | `2..=0` | Minus / backward intensity (`0..=7`) |
//! | 2 | `7..=0` | Frequency code (`4..=59` when active) |
//! | 3 | `7..=0` | Inclination period (cycles per ramp step) |
//!
//! `GetMediaInfo` capability word (`LE` bytes `[0x10, 0xE0, 0x07, 0x3B]`):
//!
//! | Byte | Value | Meaning |
//! |---|---|---|
//! | 0 | `0x10` | `VN = 1` (bits `7..=4`), `VP = 0` (bits `3..=0`) |
//! | 1 | `0xE0` | `VD` capability flags (`single-source` \[3], `U-5276`) |
//! | 2 | `0x07` | Max power level (`7`, `single-source` \[3], `U-5276`) |
//! | 3 | `0x3B` | Max frequency code (`59`, `single-source` \[3]) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Lifecycle.** After power-on, port reset or `DeviceReset` (`03`) the
//!    pack stays silent (`NoResponse`) until `DeviceRequest` (`01`). After
//!    `DeviceKill` (`04`) it stays silent until a port reset. `DeviceReset`
//!    and `DeviceKill` immediately stop the motor and clear the last accepted
//!    effect. (`consensus` \[1]\[2]\[3])
//! 2. **Device identification.** The status block advertises
//!    [`FunctionSet::VIBRATION`] (`0x0000_0100`), definition word `0x0101_0000`
//!    (`single-source` \[3]), area `0xFF`, connector direction `0`, product
//!    name `"Puru Puru Pack"`, Sega licence text, standby current `200`
//!    (20.0 `mA`) and maximum current `1600` (160.0 `mA`) (`hw-measured` \[6]).
//!    `AllStatusRequest` appends the 80-byte retail extension string
//!    (`hw-measured` \[5], two 40-byte space-padded fields: `U-5274`).
//! 3. **Direction sign disagreement.** `KOS` names bits `2..=0` backward
//!    (minus) and bits `6..=4` forward (plus); Flycast labels the signs
//!    oppositely (`U-5276`). Both fields are preserved in [`Direction`] while
//!    [`VibrationPack::motor_intensity`] exposes the scalar host magnitude
//!    (`ADR-0065` §12).
//! 4. **Frequency and auto-stop scaling.** `GetMediaInfo`, `BlockRead`
//!    auto-stop readback (`02 00 tt 00`), `BlockWrite` auto-stop update, and
//!    `GetCondition` returning the last effect are `single-source` \[3].
//!    Auto-stop byte `tt` maps to `(tt + 1) * 250 ms` (default `19` = 5000
//!    `ms`, \[3]\[4]). Frequency estimates use `freq / 2 + 1` `Hz` (integer
//!    division, `single-source` \[4], `U-5276`).
//! 5. **Invalid effect parameters.** Effects with `VN != 1`, non-zero reserved
//!    bits, both directions non-zero, both ramp flags set, or an out-of-range
//!    frequency (`< 4` or `> 59`) while power is non-zero are ignored without
//!    modifying the active motor state or `last_effect`, and still reply
//!    `ACK` (`07`) on the bus so callers do not jam waiting on `FC` retries
//!    (`choice`, `U-5276`). Zero power on both directions with valid metadata
//!    always stops the motor even when `freq == 0` (`consensus` \[2]\[3]).
//! 6. **Deterministic ramps and expiry.** Non-continuous steady effects run for
//!    one estimated cycle period (capped by auto-stop). Continuous effects run
//!    until stopped or auto-stop expires. Convergent (`INH`) effects decrement
//!    power by 1 every `inc` cycles until reaching 0. Divergent (`EXH`)
//!    effects increment power by 1 every `inc` cycles up to `7`, holding for
//!    one final step when non-continuous or until auto-stop when continuous.
//!    Lowering `auto_stop` via `BlockWrite` clamps any active `remaining_ms`.
//!    Advancing via `step_ms` is split-invariant: stepping `a` then `b`
//!    equals stepping `a + b`. (`choice`, `U-5276`)
//! 7. **Malformed frame lengths.** Commands with an unexpected payload length
//!    (or non-zero selector word on `BlockRead` / `BlockWrite`) reply
//!    `RequestResend` (`FC`). Requests naming any function other than `FT8`
//!    reply `FunctionNotSupported` (`FE`). Unknown command bytes reply
//!    `UnknownCommand` (`FD`). (`choice`, matching `vmu.rs`)
//!
//! ## Known unknowns
//!
//! - `U-5274`: byte order of current fields, free-status padding, and replies
//!   to malformed requests.
//! - `U-5276`: direction sign polarity, exact frequency and auto-stop scaling,
//!   and `GetMediaInfo` flag bit definitions on retail hardware.
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 Standard Specification* rev 0.82 and *FT8
//!    Vibration Function* rev 0.80 (summarised in `docs/research/dc/maple.md`).
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/include/dc/maple/purupuru.h:71–95` and
//!    `kernel/arch/dreamcast/hardware/maple/purupuru.c:20–33`.
//! 3. `Flycast` at `b515623c6a88a10b76417891119cbe5c02faee23`,
//!    `core/hw/maple/maple_devs.cpp:1020–1129`.
//! 4. `DreamPicoPort` at `ae7ed77e21b825e5126bfa4f33deb82a39aa841c`,
//!    `src/hostLib/peripherals/DreamcastVibration.cpp:148–171`.
//! 5. Dreamcast Wiki, *Puru Puru Pack* retail `HKT-8600` device info dump
//!    (`Version 1.000,1998/11/10,315-6211-AH`, `Vibration Motor:1`,
//!    `Fm:4 - 30Hz`, `Pow:7`), <https://dreamcast.wiki/>.
//! 6. Gamoover, retail `HKT-8600` Maple status block capture (standby `200` /
//!    20.0 `mA`, maximum `1600` / 160.0 `mA`), <https://www.gamoover.net/>.

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{Device, Reply};
use crate::frame::{Command, MAX_PAYLOAD_WORDS};
use crate::function::{DEVICE_INFO_WORDS, DeviceInfo, FunctionSet, padded};

/// Function definition word for the retail Puru Puru Pack (`single-source` \[3]).
pub const DEFINITION: u32 = 0x0101_0000;

/// Four-byte `GetMediaInfo` capability payload (`single-source` \[3], `U-5276`).
pub const MEDIA_INFO: [u8; 4] = [0x10, 0xE0, 0x07, 0x3B];

/// Motor / vibration source number (`VN`) on the retail single-motor pack.
pub const MOTOR_NUMBER: u8 = 1;

/// Maximum 3-bit vibration intensity level.
pub const MAX_POWER: u8 = 7;

/// Minimum operating frequency code for retail hardware.
pub const MIN_FREQ: u8 = 4;

/// Maximum operating frequency code for retail hardware (`0x3B`).
pub const MAX_FREQ: u8 = 59;

/// Default auto-stop byte (`(19 + 1) * 250 ms = 5_000 ms`).
pub const DEFAULT_AUTO_STOP: u8 = 19;

/// Milliseconds represented by each auto-stop step (`single-source` \[3]).
pub const AUTO_STOP_STEP_MS: u32 = 250;

/// Standby current in tenths of a `mA` (20.0 `mA`, `hw-measured` \[6]).
pub const STANDBY_CURRENT: u16 = 200;

/// Maximum current in tenths of a `mA` (160.0 `mA`, `hw-measured` \[6]).
pub const MAXIMUM_CURRENT: u16 = 1_600;

/// Exclusive upper bound for 3-bit power fields (`0..8`).
const POWER_END: u8 = MAX_POWER + 1;

/// Bytes in each of the two fields of the `AllStatusRequest` free status.
const FREE_FIELD: usize = 40;

/// Maple command lifecycle mode of a vibration pack (quirk 1).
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

/// Direction of motor rotation selected by an `FT8` effect (quirk 3, `U-5276`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Direction {
    /// Motor idle / no direction selected.
    #[default]
    None = 0,
    /// Lower power field (bits `2..=0`, `KOS` backward / minus).
    Minus = 1,
    /// Upper power field (bits `6..=4`, `KOS` forward / plus).
    Plus = 2,
}

pod_enum!(Direction: u8 { None = 0, Minus = 1, Plus = 2 });

/// Envelope ramp mode of an active `FT8` vibration effect (quirk 6).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Ramp {
    /// Steady intensity (or motor stopped).
    #[default]
    None = 0,
    /// Convergent (`INH`): intensity decreases by 1 per ramp step down to 0.
    Convergent = 1,
    /// Divergent (`EXH`): intensity increases by 1 per ramp step up to 7.
    Divergent = 2,
}

pod_enum!(Ramp: u8 { None = 0, Convergent = 1, Divergent = 2 });

/// Decoded 32-bit `FT8` `SetCondition` vibration effect word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Effect {
    /// Vibration source / motor number (`VN`, bits `7..=4` of byte 0).
    pub motor: u8,
    /// Reserved bits (`3..=1` of byte 0; must be `0`).
    pub reserved: u8,
    /// Continuous vibration flag (`CNT`, bit `0` of byte 0).
    pub continuous: bool,
    /// Minus / backward power (`0..=7`, bits `2..=0` of byte 1).
    pub minus_power: u8,
    /// Plus / forward power (`0..=7`, bits `6..=4` of byte 1).
    pub plus_power: u8,
    /// Divergent / ramp-up flag (`EXH`, bit `3` of byte 1).
    pub divergent: bool,
    /// Convergent / ramp-down flag (`INH`, bit `7` of byte 1).
    pub convergent: bool,
    /// Frequency code (byte 2, `4..=59` when active).
    pub freq: u8,
    /// Inclination period in cycles per ramp step (byte 3).
    pub inc: u8,
}

impl Effect {
    /// Decodes a little-endian `SetCondition` payload word into effect fields.
    #[must_use]
    pub const fn from_word(word: u32) -> Self {
        let [head, power_flags, freq, inc] = word.to_le_bytes();
        Self {
            motor: head >> 4,
            reserved: (head >> 1) & 0x07,
            continuous: head & 0x01 != 0,
            minus_power: power_flags & 0x07,
            plus_power: (power_flags >> 4) & 0x07,
            divergent: power_flags & 0x08 != 0,
            convergent: power_flags & 0x80 != 0,
            freq,
            inc,
        }
    }

    /// Encodes the effect fields back into a little-endian payload word.
    #[must_use]
    pub const fn to_word(self) -> u32 {
        let cont = if self.continuous { 1 } else { 0 };
        let exh = if self.divergent { 0x08 } else { 0 };
        let inh = if self.convergent { 0x80 } else { 0 };
        let head = (self.motor << 4) | ((self.reserved & 0x07) << 1) | cont;
        let power_flags = (self.minus_power & 0x07) | exh | ((self.plus_power & 0x07) << 4) | inh;
        u32::from_le_bytes([head, power_flags, self.freq, self.inc])
    }

    /// Whether the effect is valid for the retail single-motor pack (quirk 5).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        if self.motor != MOTOR_NUMBER || self.reserved != 0 {
            return false;
        }
        if self.minus_power > MAX_POWER || self.plus_power > MAX_POWER {
            return false;
        }
        if self.minus_power != 0 && self.plus_power != 0 {
            return false;
        }
        if self.divergent && self.convergent {
            return false;
        }
        if self.minus_power == 0 && self.plus_power == 0 {
            true
        } else {
            matches!(self.freq, MIN_FREQ..=MAX_FREQ)
        }
    }

    /// Whether this is a valid stop command (both power fields zero).
    #[must_use]
    pub const fn is_stop(self) -> bool {
        self.is_valid() && self.minus_power == 0 && self.plus_power == 0
    }

    /// Selected intensity level (`0..=7`). Returns `0` if both fields are zero.
    #[must_use]
    pub const fn power(self) -> u8 {
        if self.minus_power == 0 {
            self.plus_power
        } else {
            self.minus_power
        }
    }

    /// Selected rotation direction, or [`Direction::None`] when stopped.
    #[must_use]
    pub const fn direction(self) -> Direction {
        if self.minus_power > 0 {
            Direction::Minus
        } else if self.plus_power > 0 {
            Direction::Plus
        } else {
            Direction::None
        }
    }

    /// Selected ramp mode.
    #[must_use]
    pub const fn ramp(self) -> Ramp {
        if self.convergent {
            Ramp::Convergent
        } else if self.divergent {
            Ramp::Divergent
        } else {
            Ramp::None
        }
    }

    /// Estimated motor frequency in `Hz` (`freq / 2 + 1`, `single-source` \[4],
    /// `U-5276`).
    #[must_use]
    pub const fn estimated_freq_hz(freq: u8) -> u32 {
        let code = u32::from_le_bytes([freq, 0, 0, 0]);
        (code / 2) + 1
    }

    /// Estimated duration of one vibration cycle in `ms` (`single-source` \[4],
    /// `U-5276`).
    #[must_use]
    pub const fn cycle_period_ms(freq: u8) -> u32 {
        1_000 / Self::estimated_freq_hz(freq)
    }
}

/// Serialisable scalar state of a protocol-level Vibration (Puru Puru) Pack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    mode: Mode,
    last_effect: u32,
    auto_stop: u8,
    active: bool,
    direction: Direction,
    ramp: Ramp,
    base_power: u8,
    current_power: u8,
    freq: u8,
    step_interval_ms: u32,
    elapsed_ms: u32,
    remaining_ms: u32,
}

pod_struct!(State {
    1 => mode: Mode,
    2 => last_effect: u32,
    3 => auto_stop: u8,
    4 => active: bool,
    5 => direction: Direction,
    6 => ramp: Ramp,
    7 => base_power: u8 => 0..POWER_END,
    8 => current_power: u8 => 0..POWER_END,
    9 => freq: u8,
    10 => step_interval_ms: u32,
    11 => elapsed_ms: u32,
    12 => remaining_ms: u32,
});

impl Default for State {
    fn default() -> Self {
        Self::power_on()
    }
}

impl State {
    /// Initial power-on state (waiting for `DeviceRequest`, motor stopped,
    /// default 5000 `ms` auto-stop).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            mode: Mode::Waiting,
            last_effect: 0,
            auto_stop: DEFAULT_AUTO_STOP,
            active: false,
            direction: Direction::None,
            ramp: Ramp::None,
            base_power: 0,
            current_power: 0,
            freq: 0,
            step_interval_ms: 0,
            elapsed_ms: 0,
            remaining_ms: 0,
        }
    }

    /// Auto-stop duration in milliseconds (`(auto_stop + 1) * 250 ms`).
    #[must_use]
    pub const fn auto_stop_ms(&self) -> u32 {
        let count = u32::from_le_bytes([self.auto_stop, 0, 0, 0]) + 1;
        count * AUTO_STOP_STEP_MS
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if !matches!(self.mode, Mode::Running) && self.last_effect != 0 {
            return false;
        }
        if !self.active {
            return self.direction == Direction::None
                && self.ramp == Ramp::None
                && self.base_power == 0
                && self.current_power == 0
                && self.freq == 0
                && self.step_interval_ms == 0
                && self.elapsed_ms == 0
                && self.remaining_ms == 0;
        }
        if !matches!(self.mode, Mode::Running) {
            return false;
        }
        let effect = Effect::from_word(self.last_effect);
        let effect_ok = effect.is_valid()
            && !effect.is_stop()
            && effect.power() == self.base_power
            && effect.direction() == self.direction
            && effect.freq == self.freq;
        let bounds_ok = self.direction != Direction::None
            && self.base_power > 0
            && self.base_power <= MAX_POWER
            && self.current_power > 0
            && self.current_power <= MAX_POWER
            && (MIN_FREQ..=MAX_FREQ).contains(&self.freq)
            && self.remaining_ms > 0
            && self.remaining_ms <= self.auto_stop_ms()
            && self.elapsed_ms.checked_add(self.remaining_ms).is_some();
        if !effect_ok || !bounds_ok {
            return false;
        }
        self.ramp_is_valid()
    }

    fn ramp_is_valid(&self) -> bool {
        match self.ramp {
            Ramp::None => self.step_interval_ms == 0 && self.current_power == self.base_power,
            Ramp::Convergent => {
                if self.step_interval_ms == 0 {
                    return false;
                }
                let steps =
                    u8::try_from(self.elapsed_ms / self.step_interval_ms).unwrap_or(u8::MAX);
                self.current_power == self.base_power.saturating_sub(steps)
            }
            Ramp::Divergent => {
                if self.step_interval_ms == 0 {
                    return false;
                }
                let steps =
                    u8::try_from(self.elapsed_ms / self.step_interval_ms).unwrap_or(u8::MAX);
                self.current_power == self.base_power.saturating_add(steps).min(MAX_POWER)
            }
        }
    }
}

/// Protocol-level Sega Dreamcast Vibration (Puru Puru) Pack (`FT8`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VibrationPack {
    state: State,
}

impl VibrationPack {
    /// Creates a newly powered-on vibration pack waiting for `DeviceRequest`.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: State::power_on(),
        }
    }

    /// Rebuilds a pack from its serialised scalar state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if cross-field invariants fail.
    pub fn from_state(state: &State) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(Self { state: *state })
    }

    /// Returns the serialisable scalar state of this pack.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Whether the pack has been initialised by `DeviceRequest` and is not killed.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state.mode, Mode::Running)
    }

    /// Whether the vibration motor is currently active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.state.active
    }

    /// Current discrete motor intensity (`0..=7`).
    #[must_use]
    pub const fn current_power(&self) -> u8 {
        self.state.current_power
    }

    /// Current motor strength normalised for host haptic output (`0..=65_535`,
    /// `ADR-0065` §12 `Motor::Strong`).
    #[must_use]
    pub const fn motor_intensity(&self) -> u16 {
        let power = u32::from_le_bytes([self.state.current_power, 0, 0, 0]);
        let max = u32::from_le_bytes([MAX_POWER, 0, 0, 0]);
        let scaled = (power * 65_535) / max;
        let [b0, b1, _, _] = scaled.to_le_bytes();
        u16::from_le_bytes([b0, b1])
    }

    /// Active motor rotation direction, or [`Direction::None`] when stopped.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        self.state.direction
    }

    /// Active envelope ramp mode.
    #[must_use]
    pub const fn ramp(&self) -> Ramp {
        self.state.ramp
    }

    /// Milliseconds remaining before the active effect stops automatically.
    #[must_use]
    pub const fn remaining_ms(&self) -> u32 {
        self.state.remaining_ms
    }

    /// Milliseconds elapsed since the active effect started.
    #[must_use]
    pub const fn elapsed_ms(&self) -> u32 {
        self.state.elapsed_ms
    }

    /// Current auto-stop setting byte (`tt`).
    #[must_use]
    pub const fn auto_stop(&self) -> u8 {
        self.state.auto_stop
    }

    /// Current auto-stop duration in milliseconds (`(tt + 1) * 250 ms`).
    #[must_use]
    pub const fn auto_stop_ms(&self) -> u32 {
        self.state.auto_stop_ms()
    }

    /// Last accepted 32-bit `SetCondition` effect word.
    #[must_use]
    pub const fn last_effect(&self) -> u32 {
        self.state.last_effect
    }

    /// Handles a Maple port reset (`TablePattern::Reset`): stops the motor and
    /// restores default power-on state waiting for `DeviceRequest`.
    pub const fn port_reset(&mut self) {
        self.state = State::power_on();
    }

    /// Advances the deterministic motor timer and ramp state by `delta_ms`
    /// milliseconds. Stepping `a` then `b` yields the exact same state as
    /// stepping `a + b`.
    pub fn step_ms(&mut self, delta_ms: u32) {
        if !self.state.active || delta_ms == 0 {
            return;
        }
        let elapsed = self.state.elapsed_ms.saturating_add(delta_ms);
        let remaining = self.state.remaining_ms.saturating_sub(delta_ms);
        if remaining == 0 {
            self.stop_motor();
            return;
        }
        self.state.elapsed_ms = elapsed;
        self.state.remaining_ms = remaining;
        match self.state.ramp {
            Ramp::None => {}
            Ramp::Convergent => {
                let steps = u8::try_from(elapsed / self.state.step_interval_ms).unwrap_or(u8::MAX);
                let power = self.state.base_power.saturating_sub(steps);
                if power == 0 {
                    self.stop_motor();
                } else {
                    self.state.current_power = power;
                }
            }
            Ramp::Divergent => {
                let steps = u8::try_from(elapsed / self.state.step_interval_ms).unwrap_or(u8::MAX);
                self.state.current_power =
                    self.state.base_power.saturating_add(steps).min(MAX_POWER);
            }
        }
    }

    const fn stop_motor(&mut self) {
        self.state.active = false;
        self.state.direction = Direction::None;
        self.state.ramp = Ramp::None;
        self.state.base_power = 0;
        self.state.current_power = 0;
        self.state.freq = 0;
        self.state.step_interval_ms = 0;
        self.state.elapsed_ms = 0;
        self.state.remaining_ms = 0;
    }

    fn apply_set_condition(&mut self, payload: &[u32]) -> Reply {
        if payload.len() != 2 {
            return Reply::RESEND;
        }
        let raw = payload[1];
        let effect = Effect::from_word(raw);
        if !effect.is_valid() {
            return Reply::ACK;
        }
        if effect.is_stop() {
            self.state.last_effect = raw;
            self.stop_motor();
            return Reply::ACK;
        }
        self.start_effect(effect, raw);
        Reply::ACK
    }

    fn start_effect(&mut self, effect: Effect, raw: u32) {
        let power = effect.power();
        let cycle_ms = Effect::cycle_period_ms(effect.freq);
        let max_ms = self.auto_stop_ms();
        let requested_ramp = effect.ramp();
        let step_interval_ms = match requested_ramp {
            Ramp::None => 0,
            Ramp::Convergent | Ramp::Divergent => {
                if effect.inc == 0 {
                    0
                } else {
                    u32::from(effect.inc).saturating_mul(cycle_ms)
                }
            }
        };
        let ramp = if step_interval_ms == 0 {
            Ramp::None
        } else {
            requested_ramp
        };
        let duration_ms = match ramp {
            Ramp::None if effect.continuous => max_ms,
            Ramp::None => cycle_ms.min(max_ms),
            Ramp::Convergent => u32::from(power)
                .saturating_mul(step_interval_ms)
                .min(max_ms),
            Ramp::Divergent if effect.continuous => max_ms,
            Ramp::Divergent => u32::from(MAX_POWER - power + 1)
                .saturating_mul(step_interval_ms)
                .min(max_ms),
        };
        self.state.last_effect = raw;
        if duration_ms == 0 {
            self.stop_motor();
            return;
        }
        self.state.active = true;
        self.state.direction = effect.direction();
        self.state.ramp = ramp;
        self.state.base_power = power;
        self.state.current_power = power;
        self.state.freq = effect.freq;
        self.state.step_interval_ms = step_interval_ms;
        self.state.elapsed_ms = 0;
        self.state.remaining_ms = duration_ms;
    }

    fn handle_function_command(
        &mut self,
        command: Command,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
    ) -> Reply {
        let Some(&func_word) = payload.first() else {
            return Reply::RESEND;
        };
        if FunctionSet::from_wire(func_word) != FunctionSet::VIBRATION {
            return Reply::UNSUPPORTED;
        }
        match command {
            Command::GetCondition => {
                if payload.len() != 1 {
                    return Reply::RESEND;
                }
                out[0] = FunctionSet::VIBRATION.to_wire();
                out[1] = self.state.last_effect;
                Reply {
                    command: Command::DataTransfer,
                    words: 2,
                }
            }
            Command::GetMediaInfo => {
                if payload.len() != 2 {
                    return Reply::RESEND;
                }
                out[0] = FunctionSet::VIBRATION.to_wire();
                out[1] = u32::from_le_bytes(MEDIA_INFO);
                Reply {
                    command: Command::DataTransfer,
                    words: 2,
                }
            }
            Command::BlockRead => {
                if payload.len() != 2 || payload[1] != 0 {
                    return Reply::RESEND;
                }
                out[0] = FunctionSet::VIBRATION.to_wire();
                out[1] = 0;
                out[2] = u32::from_le_bytes([0x02, 0x00, self.state.auto_stop, 0x00]);
                Reply {
                    command: Command::DataTransfer,
                    words: 3,
                }
            }
            Command::BlockWrite => {
                if payload.len() != 3 || payload[1] != 0 {
                    return Reply::RESEND;
                }
                let [_, _, auto_stop, _] = payload[2].to_le_bytes();
                self.state.auto_stop = auto_stop;
                if self.state.active {
                    let max_ms = self.auto_stop_ms();
                    self.state.remaining_ms = self.state.remaining_ms.min(max_ms);
                }
                Reply::ACK
            }
            Command::SetCondition => self.apply_set_condition(payload),
            _ => Reply::UNKNOWN,
        }
    }

    /// The two 40-byte free-status fields of `HKT-8600` as payload words
    /// (`hw-measured` \[5], padding `U-5274`).
    fn free_status() -> [u32; FREE_FIELD / 2] {
        let version: [u8; FREE_FIELD] = padded(b"Version 1.000,1998/11/10,315-6211-AH");
        let capabilities: [u8; FREE_FIELD] = padded(b"Vibration Motor:1 , Fm:4 - 30Hz ,Pow:7");
        let mut words = [0u32; FREE_FIELD / 2];
        let bytes = version.chunks_exact(4).chain(capabilities.chunks_exact(4));
        for (word, chunk) in words.iter_mut().zip(bytes) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }
}

/// Copies `data` into `out` starting at word index `at`.
fn put(out: &mut [u32; MAX_PAYLOAD_WORDS], at: usize, data: &[u32]) {
    out[at..at + data.len()].copy_from_slice(data);
}

impl Device for VibrationPack {
    /// Device status block for the retail Sega Puru Puru Pack (`HKT-8600`).
    fn info(&self) -> DeviceInfo {
        DeviceInfo {
            functions: FunctionSet::VIBRATION,
            function_data: [DEFINITION, 0, 0],
            area_code: 0xFF,
            connector_direction: 0,
            product_name: padded(b"Puru Puru Pack"),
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
                self.state.mode = Mode::Killed;
                self.state.last_effect = 0;
                self.stop_motor();
                Reply::ACK
            }
            Some(
                cmd @ (Command::GetCondition
                | Command::GetMediaInfo
                | Command::BlockRead
                | Command::BlockWrite
                | Command::SetCondition),
            ) => self.handle_function_command(cmd, payload, out),
            _ => Reply::UNKNOWN,
        }
    }
}
