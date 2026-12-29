// SPDX-License-Identifier: MPL-2.0
//! Atomiswave M4 specialized cabinet control kits behind the extension,
//! Maple, and G2 I/O boundary (`README.md` §§5, 7, `plan.md` §5 M4,
//! `U-5920..U-5922`).
//!
//! # Supported cabinet kits
//!
//! | Kit | Reference class | Extension ID (`0x0060_0284`) | Guest report boundary |
//! |---|---|---|---|
//! | [`FourPlayerKit`] | `ggisuka` | `0x00` (`Controller`, `Controller`) | 4 × Maple FT0 ports (`0..=3`), 4 active-low coin chutes (`0x0060_0280`), 4 coin meters/lockouts (`0x0060_0288` + `0x0060_028C`) |
//! | [`DrivingKit`] | `maxspeed`, `ftspeed` | `0x00` (`Controller`, `Controller`) | Base digital panel + gear shifter on port 0, analog wheel/gas/brake on port 2 (`FT0` `[rtrig, ltrig, joy1x]`), lamps & wheel motor on `0x0060_028C` |
//! | [`LightGunKit`] | `sprtshot` (`AM3AGT-02`) | `0x50` (`LightGun`, `LightGun`) | 2 guns on ports 2/3 (`CN4/5`, `CN2/3`): trigger/reload/start via FT0, beam-gated `SPG_TRIGGER_POS` X/Y latch, offscreen suppression |
//! | [`RelativeEncoderKit`] | `basschal`, `waidrive` | `0xA0` (`Mouse`, `Mouse`) | 2 relative encoder channels on ports 2/3: signed 10-bit biased (`+0x200`) FT9 reports, reset on read, polarity flags |
//!
//! # Behaviour and quirks
//!
//! 1. **Extension-port ID readback (`0x0060_0284`).** Bits `5..=4` and `7..=6`
//!    report the hardware extension codes of ports 2 and 3 (`0` controller,
//!    `1` light gun, `2` / `3` mouse/encoder; `single-source`, U-5922). Each
//!    kit configures [`CabinetIo::set_extension_kinds`] explicitly and never
//!    infers hardware from a game title.
//! 2. **4-player independent coins and counters.** Chutes 1..=4 arrive on G2
//!    `0x0060_0280` bits `0..=3` independently of Maple FT0 reports. Base coin
//!    meters/lockouts 1–2 latch at `0x0060_0288`; expansion meters/lockouts
//!    3–4 latch at `0x0060_028C` (`CN304`, provisional, U-5921..U-5922). Only
//!    rising edges (`0 -> 1`) increment counters.
//! 3. **Driving topology and integer calibration.** Follows Flycast's F12
//!    topology as the initial comparison baseline (`README.md` §7, U-5922):
//!    base digital controls and gear switches stay on port 0 while analog
//!    steering, accelerator, and brake axes report on extension port 2. Dead
//!    zone and polarity inversion use exact integer arithmetic (`no float`).
//! 4. **Light-gun optical latch and offscreen suppression.** A gun pulse
//!    latches `SPG_TRIGGER_POS` (`(y << 16) | x`) only when gun mode is armed,
//!    trigger is active, and aim is onscreen (`!offscreen` and within active
//!    raster dimensions). Offscreen shots suppress the latch cleanly without
//!    fabricating coordinates (`official` Maple FT7 contract, `single-source`
//!    AM3AGT-02 routing, U-5922).
//! 5. **Relative-encoder reset on read.** Signed relative X, Y, and reel/wheel
//!    counts accumulate with saturating `i32` arithmetic. Each guest
//!    `poll_report` emits clamped 10-bit deltas (`-512..=+511`, biased by
//!    `+0x200` in FT9 format) and resets all three accumulators to `0` while
//!    leaving buttons intact. Side-effect-free `peek_report` never clears
//!    pending counts (`consensus` Maple FT9, `single-source` AW wiring, U-5922).
//!
//! # Known unknowns
//!
//! - `U-5920` — JAMMA Maple bridge timing and ID strings.
//! - `U-5921` — Coin meters, lockouts, and chute electrical polarity.
//! - `U-5922` — Expansion ID readback, driving port assignment, gun timing at
//!   15/31 kHz, and relative-encoder accumulator width.
//!
//! # References
//!
//! - \[1] `docs/research/atomiswave/README.md:258–316,356–415`.
//! - \[2] `docs/research/atomiswave/plan.md:302–316`.
//! - \[3] MAME `src/mame/sega/dc_atomiswave.cpp:398–416,458–494,706–836,1527–1537`.
//! - \[4] Flycast `core/hw/naomi/atomiswave.cpp:39–144`,
//!   `core/hw/maple/maple_cfg.cpp:282–330`.
//! - \[5] `crates/top-maple/src/{lightgun,mouse,fishing}.rs` (Maple FT7/FT9/FT0
//!   wire payload conventions).

use crate::io::{
    CabinetIo, CabinetIoState, DipSwitches, ExtensionKind, FT0_AXIS_CENTER, FT0_IDLE_MASK,
    FT0_PUSH1_BIT, FT0_PUSH2_BIT, FT0_START_BIT, G2_EXT_OUT_OFFSET, PLAYER_DOWN, PLAYER_PUSH1,
    PLAYER_PUSH2, PLAYER_PUSH3, PLAYER_PUSH4, PLAYER_UP, PLAYER_VALID_MASK, VideoMode,
};
use top_state::{Pod, StateError};

/// Neutral 10-bit bias for Maple FT9 relative encoder axes (`0x200` = 512).
pub const ENCODER_AXIS_BIAS: u16 = 0x0200;
/// Minimum signed delta representable in one 10-bit FT9 report (`-512`).
pub const ENCODER_DELTA_MIN: i16 = -512;
/// Maximum signed delta representable in one 10-bit FT9 report (`+511`).
pub const ENCODER_DELTA_MAX: i16 = 511;
/// Valid 4-bit active-high button mask for relative encoder channels (`0..=3`).
pub const ENCODER_BUTTON_MASK: u8 = 0x0F;
/// Maximum symmetric steering dead-zone radius around center `0x80`.
pub const MAX_STEERING_DEAD_ZONE: u8 = 64;

/// Atomiswave cabinet control kit configuration (`plan.md` §1 D5, §5 M4).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum CabinetKitKind {
    /// Stock 2-player JAMMA panel (ports 0–1 FT0, chutes 1–2).
    #[default]
    Standard2Player = 0,
    /// 4-player / 4-chute kit (`ggisuka`-class).
    FourPlayer = 1,
    /// Driving kit (`maxspeed` / `ftspeed`-class).
    Driving = 2,
    /// Dual light-gun kit (`sprtshot`-class, `AM3AGT-02`).
    LightGun = 3,
    /// Relative-encoder / fishing / trackball kit (`basschal` / `waidrive`-class).
    RelativeEncoder = 4,
}

impl CabinetKitKind {
    /// Hardware extension-port type codes for Maple ports 2 and 3 reported in
    /// G2 register `0x0060_0284` bits `5..=4` and `7..=6` (`README.md` §§5, 7).
    #[must_use]
    pub const fn extension_kinds(self) -> (ExtensionKind, ExtensionKind) {
        match self {
            Self::Standard2Player | Self::FourPlayer | Self::Driving => {
                (ExtensionKind::Controller, ExtensionKind::Controller)
            }
            Self::LightGun => (ExtensionKind::LightGun, ExtensionKind::LightGun),
            Self::RelativeEncoder => (ExtensionKind::Mouse, ExtensionKind::Mouse),
        }
    }

    /// Expected default hardware ID byte read at G2 `0x0060_0284` before any
    /// software latch write (`0x00`, `0x50`, or `0xA0`).
    #[must_use]
    pub const fn expected_ext_id_byte(self) -> u8 {
        let (p2, p3) = self.extension_kinds();
        ((p2 as u8) << 4) | ((p3 as u8) << 6)
    }
}

// ===========================================================================
// 1. 4-Player / 4-Chute Kit (`ggisuka`-class)
// ===========================================================================

/// Serializable state of the 4-player expansion coin counters (chutes 3–4)
/// paired with base [`CabinetIoState`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct FourPlayerState {
    #[id(1)]
    pub base: CabinetIoState,
    #[id(2)]
    pub ext_meter_lockout_latch: u8,
    #[id(3)]
    pub ext_meter_edges: [u32; 2],
    #[id(4)]
    pub ext_last_meter_tick: [u64; 2],
}

impl FourPlayerState {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        Self {
            base: CabinetIoState::new(dips),
            ext_meter_lockout_latch: 0,
            ext_meter_edges: [0; 2],
            ext_last_meter_tick: [0; 2],
        }
    }

    /// Validate 4-player kit state before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid base inputs or latches.
    pub const fn validate(&self) -> Result<(), StateError> {
        if let Err(err) = self.base.validate() {
            return Err(err);
        }
        if self.ext_meter_lockout_latch & !0x0F != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// 4-player / 4-chute Atomiswave cabinet kit (`ggisuka`-class).
///
/// Exposes four independent FT0 player ports (`0..=3`), four active-low coin
/// chutes (`0x0060_0280` bits `0..=3`), and four independent coin counters and
/// lockouts (`0x0060_0288` for chutes 1–2, `0x0060_028C` `CN304` for chutes
/// 3–4; `README.md` §§5, 7, U-5921..U-5922).
pub struct FourPlayerKit {
    io: CabinetIo,
    ext_meter_lockout_latch: u8,
    ext_meter_edges: [u32; 2],
    ext_last_meter_tick: [u64; 2],
}

impl FourPlayerKit {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        let mut io = CabinetIo::new(dips);
        let (p2, p3) = CabinetKitKind::FourPlayer.extension_kinds();
        io.set_extension_kinds(p2, p3);
        Self {
            io,
            ext_meter_lockout_latch: 0,
            ext_meter_edges: [0; 2],
            ext_last_meter_tick: [0; 2],
        }
    }

    #[must_use]
    pub const fn io(&self) -> &CabinetIo {
        &self.io
    }

    #[must_use]
    pub const fn save_state(&self) -> FourPlayerState {
        FourPlayerState {
            base: self.io.save_state(),
            ext_meter_lockout_latch: self.ext_meter_lockout_latch,
            ext_meter_edges: self.ext_meter_edges,
            ext_last_meter_tick: self.ext_last_meter_tick,
        }
    }

    /// Validate and restore 4-player kit state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid scalars.
    pub const fn load_state(&mut self, state: FourPlayerState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.io.load_state(state.base) {
            return Err(err);
        }
        self.ext_meter_lockout_latch = state.ext_meter_lockout_latch;
        self.ext_meter_edges = state.ext_meter_edges;
        self.ext_last_meter_tick = state.ext_last_meter_tick;
        Ok(())
    }

    /// Update all 4 players' active-high button masks and 4 coin/service/test
    /// switches at `now`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any player bit outside
    /// [`PLAYER_VALID_MASK`] is set.
    pub const fn set_inputs(
        &mut self,
        now: u64,
        players: [u16; 4],
        switches: u8,
    ) -> Result<(), StateError> {
        self.io.set_inputs(now, players, switches)
    }

    /// Active-low FT0 condition report for any of the four players (`0..=3`).
    #[must_use]
    pub const fn ft0_condition(&self, port: u8) -> crate::io::Ft0Condition {
        self.io.ft0_condition(port)
    }

    /// Rising-edge coin counts across all four chutes (`0..=3`).
    #[must_use]
    pub const fn coin_edges(&self) -> [u32; 4] {
        self.io.coin_edges()
    }

    /// Rising-edge coin counter (meter) counts across all four chutes:
    /// `[chute1, chute2, chute3, chute4]`.
    #[must_use]
    pub const fn meter_edges(&self) -> [u32; 4] {
        let base = self.io.meter_edges();
        [
            base[0],
            base[1],
            self.ext_meter_edges[0],
            self.ext_meter_edges[1],
        ]
    }

    /// Timestamps of the last rising meter edge for all four chutes.
    #[must_use]
    pub const fn last_meter_ticks(&self) -> [u64; 4] {
        let base = self.io.state().last_meter_tick;
        [
            base[0],
            base[1],
            self.ext_last_meter_tick[0],
            self.ext_last_meter_tick[1],
        ]
    }

    /// Active-high coin lockout bitmask across all 4 chutes (bits `0..=3`).
    #[must_use]
    pub const fn lockouts(&self) -> u8 {
        let base = self.io.lockouts();
        let ext = (self.ext_meter_lockout_latch >> 2) & 0x03;
        base | (ext << 2)
    }

    /// Read a G2 cabinet register (`0x280..=0x28C`).
    #[must_use]
    pub const fn read_g2(&self, offset: u16) -> Option<u32> {
        self.io.read_g2(offset)
    }

    /// Write a G2 cabinet register (`0x280..=0x28C`), decoding expansion
    /// meters 3–4 (bits `0..=1`) and lockouts 3–4 (bits `2..=3`) at `0x28C`.
    pub const fn write_g2(&mut self, now: u64, offset: u16, value: u32) -> bool {
        if !self.io.write_g2(now, offset, value) {
            return false;
        }
        if offset == G2_EXT_OUT_OFFSET {
            let [b0, _, _, _] = value.to_le_bytes();
            let next = b0 & 0x0F;
            let prev = self.ext_meter_lockout_latch;
            let rising = next & !prev;
            let mut m = 0;
            while m < 2 {
                let bit = 1u8 << m;
                if rising & bit != 0 {
                    self.ext_meter_edges[m] = self.ext_meter_edges[m].saturating_add(1);
                    self.ext_last_meter_tick[m] = now;
                }
                m += 1;
            }
            self.ext_meter_lockout_latch = next;
        }
        true
    }
}

// ===========================================================================
// 2. Driving Kit (`maxspeed` / `ftspeed`-class)
// ===========================================================================

/// Gear shifter state for driving cabinets (4-speed H-gate or sequential).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum GearPosition {
    #[default]
    Neutral = 0,
    First = 1,
    Second = 2,
    Third = 3,
    Fourth = 4,
    ShiftUp = 5,
    ShiftDown = 6,
}

impl GearPosition {
    /// Active-high logical player switch bits representing this gear position
    /// on the base digital panel (`U-5922`).
    #[must_use]
    pub const fn digital_bits(self) -> u16 {
        match self {
            Self::Neutral => 0,
            Self::First => PLAYER_PUSH1,
            Self::Second => PLAYER_PUSH2,
            Self::Third => PLAYER_PUSH3,
            Self::Fourth => PLAYER_PUSH4,
            Self::ShiftUp => PLAYER_UP,
            Self::ShiftDown => PLAYER_DOWN,
        }
    }
}

/// Integer calibration and polarity settings for a driving cabinet (`U-5922`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct DrivingCalibration {
    /// Symmetric dead-zone radius around steering center `0x80` (`0..=64`).
    #[id(1)]
    pub steering_dead_zone: u8,
    #[id(2)]
    pub invert_steering: bool,
    #[id(3)]
    pub invert_accelerator: bool,
    #[id(4)]
    pub invert_brake: bool,
}

impl DrivingCalibration {
    /// Validate calibration parameters.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `steering_dead_zone > 64`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.steering_dead_zone > MAX_STEERING_DEAD_ZONE {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    #[must_use]
    pub const fn apply_steering(&self, raw: u8) -> u8 {
        let oriented = if self.invert_steering {
            0xFF - raw
        } else {
            raw
        };
        if oriented.abs_diff(FT0_AXIS_CENTER) <= self.steering_dead_zone {
            FT0_AXIS_CENTER
        } else {
            oriented
        }
    }

    #[must_use]
    pub const fn apply_accelerator(&self, raw: u8) -> u8 {
        if self.invert_accelerator {
            0xFF - raw
        } else {
            raw
        }
    }

    #[must_use]
    pub const fn apply_brake(&self, raw: u8) -> u8 {
        if self.invert_brake { 0xFF - raw } else { raw }
    }
}

/// Active-high host input frame for a driving cabinet (`maxspeed`/`ftspeed`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DrivingInput {
    /// Steering wheel position: `0x00` = full left, `0x80` = center, `0xFF` = full right.
    #[id(1)]
    pub steering: u8,
    /// Accelerator pedal: `0x00` = released, `0xFF` = full throttle.
    #[id(2)]
    pub accelerator: u8,
    /// Brake pedal: `0x00` = released, `0xFF` = full brake.
    #[id(3)]
    pub brake: u8,
    #[id(4)]
    pub gear: GearPosition,
    /// Additional active-high panel buttons (e.g. Start, View).
    #[id(5)]
    pub buttons: u16,
    /// Cabinet switches (coins, service, test).
    #[id(6)]
    pub switches: u8,
}

impl Default for DrivingInput {
    fn default() -> Self {
        Self::centered()
    }
}

impl DrivingInput {
    /// Neutral resting driving input (centered wheel, released pedals, neutral gear).
    #[must_use]
    pub const fn centered() -> Self {
        Self {
            steering: FT0_AXIS_CENTER,
            accelerator: 0,
            brake: 0,
            gear: GearPosition::Neutral,
            buttons: 0,
            switches: 0,
        }
    }
}

/// Decoded lamp and steering-motor command latched from G2 `0x0060_028C`
/// (`README.md` §§5, 7, U-5922).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct DrivingOutput {
    #[id(1)]
    pub lamps: u8,
    #[id(2)]
    pub motor_command: u8,
    #[id(3)]
    pub last_update_tick: u64,
}

/// Serializable state of [`DrivingKit`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DrivingKitState {
    #[id(1)]
    pub base: CabinetIoState,
    #[id(2)]
    pub calibration: DrivingCalibration,
    #[id(3)]
    pub input: DrivingInput,
    #[id(4)]
    pub output: DrivingOutput,
}

impl DrivingKitState {
    /// Validate driving kit state before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid base, calibration, or
    /// button masks.
    pub const fn validate(&self) -> Result<(), StateError> {
        if let Err(err) = self.base.validate() {
            return Err(err);
        }
        if let Err(err) = self.calibration.validate() {
            return Err(err);
        }
        if self.input.buttons & !PLAYER_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Atomiswave driving cabinet kit (`maxspeed` / `ftspeed`-class).
///
/// Follows Flycast's F12 baseline topology (`README.md` §7, U-5922):
/// - Port 0: base digital panel (Start, View, gear shifter switches, Service/Test).
/// - Port 2: calibrated analog axes in FT0 layout (`[accelerator, brake,
///   steering, 0x80, 0x80, 0x80]`).
/// - G2 `0x0060_0284`: `0x00` (`Controller`, `Controller`).
/// - G2 `0x0060_028C`: lamp bitmask (low byte) and motor command (high byte).
pub struct DrivingKit {
    io: CabinetIo,
    calibration: DrivingCalibration,
    input: DrivingInput,
    output: DrivingOutput,
}

impl DrivingKit {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        let mut io = CabinetIo::new(dips);
        let (p2, p3) = CabinetKitKind::Driving.extension_kinds();
        io.set_extension_kinds(p2, p3);
        Self {
            io,
            calibration: DrivingCalibration {
                steering_dead_zone: 0,
                invert_steering: false,
                invert_accelerator: false,
                invert_brake: false,
            },
            input: DrivingInput::centered(),
            output: DrivingOutput {
                lamps: 0,
                motor_command: 0,
                last_update_tick: 0,
            },
        }
    }

    /// Configure dead-zone and polarity calibration.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if calibration is out of range.
    pub const fn set_calibration(
        &mut self,
        calibration: DrivingCalibration,
    ) -> Result<(), StateError> {
        if let Err(err) = calibration.validate() {
            return Err(err);
        }
        self.calibration = calibration;
        Ok(())
    }

    #[must_use]
    pub const fn calibration(&self) -> DrivingCalibration {
        self.calibration
    }

    #[must_use]
    pub const fn output(&self) -> DrivingOutput {
        self.output
    }

    #[must_use]
    pub const fn io(&self) -> &CabinetIo {
        &self.io
    }

    #[must_use]
    pub const fn save_state(&self) -> DrivingKitState {
        DrivingKitState {
            base: self.io.save_state(),
            calibration: self.calibration,
            input: self.input,
            output: self.output,
        }
    }

    /// Validate and restore driving kit state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid state fields.
    pub const fn load_state(&mut self, state: DrivingKitState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.io.load_state(state.base) {
            return Err(err);
        }
        self.calibration = state.calibration;
        self.input = state.input;
        self.output = state.output;
        Ok(())
    }

    /// Update steering wheel, accelerator, brake, gear shifter, and switches
    /// at `now`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined button bits are set.
    pub const fn set_input(&mut self, now: u64, input: DrivingInput) -> Result<(), StateError> {
        if input.buttons & !PLAYER_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        let panel_bits = (input.buttons | input.gear.digital_bits()) & PLAYER_VALID_MASK;
        if let Err(err) = self
            .io
            .set_inputs(now, [panel_bits, 0, 0, 0], input.switches)
        {
            return Err(err);
        }
        self.input = input;
        Ok(())
    }

    /// Effective calibrated steering byte (`0x00` left, `0x80` center, `0xFF` right).
    #[must_use]
    pub const fn effective_steering(&self) -> u8 {
        self.calibration.apply_steering(self.input.steering)
    }

    /// Effective calibrated accelerator byte (`0x00` released..`0xFF` full).
    #[must_use]
    pub const fn effective_accelerator(&self) -> u8 {
        self.calibration.apply_accelerator(self.input.accelerator)
    }

    /// Effective calibrated brake byte (`0x00` released..`0xFF` full).
    #[must_use]
    pub const fn effective_brake(&self) -> u8 {
        self.calibration.apply_brake(self.input.brake)
    }

    /// Guest Maple FT0 report for `port` (`0..=3`).
    ///
    /// - Port 0: base digital panel (gear switches + buttons + Test/Service)
    ///   with centered axes.
    /// - Port 2: calibrated `[accelerator, brake, steering, 0x80, 0x80, 0x80]`.
    /// - Ports 1, 3: idle centered reports.
    #[must_use]
    pub const fn ft0_condition(&self, port: u8) -> crate::io::Ft0Condition {
        if port == 2 {
            crate::io::Ft0Condition {
                buttons_active_low: FT0_IDLE_MASK,
                axes: [
                    self.effective_accelerator(),
                    self.effective_brake(),
                    self.effective_steering(),
                    FT0_AXIS_CENTER,
                    FT0_AXIS_CENTER,
                    FT0_AXIS_CENTER,
                ],
            }
        } else {
            self.io.ft0_condition(port)
        }
    }

    #[must_use]
    pub const fn read_g2(&self, offset: u16) -> Option<u32> {
        self.io.read_g2(offset)
    }

    /// Write a G2 cabinet register; writes to `0x0060_028C` latch lamp and
    /// steering-motor commands with timestamp `now`.
    pub const fn write_g2(&mut self, now: u64, offset: u16, value: u32) -> bool {
        if !self.io.write_g2(now, offset, value) {
            return false;
        }
        if offset == G2_EXT_OUT_OFFSET {
            let [lamps, motor_command, _, _] = value.to_le_bytes();
            if lamps != self.output.lamps || motor_command != self.output.motor_command {
                self.output = DrivingOutput {
                    lamps,
                    motor_command,
                    last_update_tick: now,
                };
            }
        }
        true
    }
}

// ===========================================================================
// 3. Light-Gun Kit (`sprtshot`-class, `AM3AGT-02`)
// ===========================================================================

/// Active raster bounds used for light-gun onscreen/offscreen classification
/// (`README.md` §§6–7).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct RasterGeometry {
    #[id(1)]
    pub width: u16,
    #[id(2)]
    pub height: u16,
    #[id(3)]
    pub interlaced: bool,
}

impl RasterGeometry {
    /// Standard 31 kHz progressive VGA raster (`640 × 480`).
    pub const VGA_31KHZ: Self = Self {
        width: 640,
        height: 480,
        interlaced: false,
    };

    /// Standard 15 kHz interlaced cabinet RGB field (`640 × 240`).
    pub const RGB_15KHZ: Self = Self {
        width: 640,
        height: 240,
        interlaced: true,
    };

    #[must_use]
    pub const fn for_video_mode(mode: VideoMode) -> Self {
        match mode {
            VideoMode::Rgb15kHz => Self::RGB_15KHZ,
            VideoMode::Vga31kHz => Self::VGA_31KHZ,
        }
    }

    /// Validate that raster dimensions fit inside the 10-bit `SPG_TRIGGER_POS`
    /// counter fields (`1..=1023`).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if dimensions are zero or `> 1023`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.width == 0 || self.height == 0 || self.width > 1023 || self.height > 1023 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Host input frame for one Atomiswave light gun (`AM3AGT-02`).
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct LightGunInput {
    #[id(1)]
    pub trigger: bool,
    /// Separate pump / reload switch (independent of offscreen aim).
    #[id(2)]
    pub reload: bool,
    #[id(3)]
    pub start: bool,
    #[id(4)]
    pub aim_x: u16,
    #[id(5)]
    pub aim_y: u16,
    /// Explicitly aimed offscreen (suppresses optical sensor latch).
    #[id(6)]
    pub offscreen: bool,
}

/// Latched optical beam coordinates ready for Holly `SPG_TRIGGER_POS`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct GunPulseLatch {
    #[id(1)]
    pub x: u16,
    #[id(2)]
    pub y: u16,
    #[id(3)]
    pub field_parity: u8,
    #[id(4)]
    pub tick: u64,
}

impl GunPulseLatch {
    /// Encode into Holly `SPG_TRIGGER_POS` (`0x005F_80C4`): bits `9..=0` = H,
    /// bits `25..=16` = V (matching `top-maple/src/lightgun.rs`).
    #[must_use]
    pub const fn to_spg_trigger_pos(self) -> u32 {
        (((self.y as u32) & 0x03FF) << 16) | ((self.x as u32) & 0x03FF)
    }
}

/// Per-gun persistent state for P1 (port 2) or P2 (port 3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct LightGunChannelState {
    #[id(1)]
    pub input: LightGunInput,
    #[id(2)]
    pub effective_offscreen: bool,
    #[id(3)]
    pub gun_mode_armed: bool,
    #[id(4)]
    pub latched: bool,
    #[id(5)]
    pub last_latch: GunPulseLatch,
    #[id(6)]
    pub trigger_edges: u32,
    #[id(7)]
    pub offscreen_shots: u32,
}

/// Serializable state of [`LightGunKit`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct LightGunKitState {
    #[id(1)]
    pub base: CabinetIoState,
    #[id(2)]
    pub raster: RasterGeometry,
    #[id(3)]
    pub guns: [LightGunChannelState; 2],
}

impl LightGunKitState {
    /// Validate light-gun kit state before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if base state, raster geometry, or
    /// latched coordinates violate hardware bounds.
    pub const fn validate(&self) -> Result<(), StateError> {
        if let Err(err) = self.base.validate() {
            return Err(err);
        }
        if let Err(err) = self.raster.validate() {
            return Err(err);
        }
        let mut i = 0;
        while i < 2 {
            let gun = &self.guns[i];
            if gun.last_latch.field_parity > 1
                || gun.last_latch.x >= self.raster.width
                || gun.last_latch.y >= self.raster.height
            {
                return Err(StateError::InvalidScalar);
            }
            if gun.latched && gun.effective_offscreen {
                return Err(StateError::InvalidScalar);
            }
            i += 1;
        }
        Ok(())
    }
}

/// Dual light-gun cabinet kit (`sprtshot`-class, `AM3AGT-02` sub-board).
///
/// Configures G2 `0x0060_0284` to `(LightGun, LightGun)` (`0x50`) and maps
/// gun 0 (P1, `CN4/5`) to Maple port 2 and gun 1 (P2, `CN2/3`) to Maple port 3.
pub struct LightGunKit {
    io: CabinetIo,
    raster: RasterGeometry,
    guns: [LightGunChannelState; 2],
}

impl LightGunKit {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        let mut io = CabinetIo::new(dips);
        let (p2, p3) = CabinetKitKind::LightGun.extension_kinds();
        io.set_extension_kinds(p2, p3);
        let raster = RasterGeometry::for_video_mode(dips.video_mode());
        let empty = LightGunChannelState {
            input: LightGunInput {
                trigger: false,
                reload: false,
                start: false,
                aim_x: 0,
                aim_y: 0,
                offscreen: true,
            },
            effective_offscreen: true,
            gun_mode_armed: false,
            latched: false,
            last_latch: GunPulseLatch {
                x: 0,
                y: 0,
                field_parity: 0,
                tick: 0,
            },
            trigger_edges: 0,
            offscreen_shots: 0,
        };
        Self {
            io,
            raster,
            guns: [empty; 2],
        }
    }

    #[must_use]
    pub const fn io(&self) -> &CabinetIo {
        &self.io
    }

    #[must_use]
    pub const fn raster(&self) -> RasterGeometry {
        self.raster
    }

    /// Update active raster dimensions (e.g., on SPG mode change between
    /// 15 kHz and 31 kHz). Re-evaluates onscreen/offscreen state immediately
    /// and invalidates any stored latch coordinates that fall outside the new
    /// raster bounds.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid raster bounds.
    pub const fn set_raster(&mut self, raster: RasterGeometry) -> Result<(), StateError> {
        if let Err(err) = raster.validate() {
            return Err(err);
        }
        self.raster = raster;
        let mut i = 0;
        while i < 2 {
            let gun = &mut self.guns[i];
            let off = gun.input.offscreen
                || gun.input.aim_x >= raster.width
                || gun.input.aim_y >= raster.height;
            let latch_oob = gun.last_latch.x >= raster.width || gun.last_latch.y >= raster.height;
            gun.effective_offscreen = off;
            if off || latch_oob {
                gun.latched = false;
            }
            if latch_oob {
                gun.last_latch = GunPulseLatch {
                    x: 0,
                    y: 0,
                    field_parity: 0,
                    tick: 0,
                };
            }
            i += 1;
        }
        Ok(())
    }

    /// Update active raster bounds from a cabinet [`VideoMode`] (`Rgb15kHz`
    /// 640×240 or `Vga31kHz` 640×480), invalidating any out-of-bounds latch.
    pub const fn set_video_mode(&mut self, mode: VideoMode) {
        let _ = self.set_raster(RasterGeometry::for_video_mode(mode));
    }

    #[must_use]
    pub const fn save_state(&self) -> LightGunKitState {
        LightGunKitState {
            base: self.io.save_state(),
            raster: self.raster,
            guns: self.guns,
        }
    }

    /// Validate and restore light-gun kit state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid state fields.
    pub const fn load_state(&mut self, state: LightGunKitState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.io.load_state(state.base) {
            return Err(err);
        }
        self.raster = state.raster;
        self.guns = state.guns;
        Ok(())
    }

    /// Update cabinet switches (coins, test, service) and base panel buttons.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid player masks.
    pub const fn set_cabinet_inputs(
        &mut self,
        now: u64,
        players: [u16; 2],
        switches: u8,
    ) -> Result<(), StateError> {
        self.io
            .set_inputs(now, [players[0], players[1], 0, 0], switches)
    }

    /// Update gun `gun` (`0` = P1/port 2, `1` = P2/port 3) trigger, reload,
    /// aim coordinates, and offscreen flag.
    ///
    /// Moving offscreen clears any active latch so stale onscreen coordinates
    /// are never returned on a reload shot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `gun >= 2`.
    pub const fn set_gun_input(&mut self, gun: u8, input: LightGunInput) -> Result<(), StateError> {
        if gun >= 2 {
            return Err(StateError::InvalidScalar);
        }
        let slot = &mut self.guns[gun as usize];
        let effective_offscreen = input.offscreen
            || input.aim_x >= self.raster.width
            || input.aim_y >= self.raster.height;
        let rising_trigger = input.trigger && !slot.input.trigger;
        if rising_trigger {
            slot.trigger_edges = slot.trigger_edges.saturating_add(1);
            if effective_offscreen {
                slot.offscreen_shots = slot.offscreen_shots.saturating_add(1);
            }
        }
        if effective_offscreen || !input.trigger {
            slot.latched = false;
        }
        slot.input = input;
        slot.effective_offscreen = effective_offscreen;
        Ok(())
    }

    /// Grant or revoke Maple gun-mode beam-latch permission for `gun` (`0..2`).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `gun >= 2`.
    pub const fn set_gun_mode(&mut self, gun: u8, armed: bool) -> Result<(), StateError> {
        if gun >= 2 {
            return Err(StateError::InvalidScalar);
        }
        let slot = &mut self.guns[gun as usize];
        slot.gun_mode_armed = armed;
        if !armed {
            slot.latched = false;
        }
        Ok(())
    }

    /// Evaluate whether the optical sensor for `gun` produces a raster pulse
    /// at `now` and `field_parity` (`0` = even/progressive, `1` = odd field).
    ///
    /// Returns `Some(GunPulseLatch)` only when `gun < 2`, gun mode is armed,
    /// trigger is held, and aim is onscreen (`!effective_offscreen`).
    pub const fn sample_optical_pulse(
        &mut self,
        gun: u8,
        now: u64,
        field_parity: u8,
    ) -> Option<GunPulseLatch> {
        if gun >= 2 {
            return None;
        }
        let slot = &mut self.guns[gun as usize];
        if !slot.gun_mode_armed || !slot.input.trigger || slot.effective_offscreen {
            slot.latched = false;
            return None;
        }
        let latch = GunPulseLatch {
            x: slot.input.aim_x,
            y: slot.input.aim_y,
            field_parity: field_parity & 1,
            tick: now,
        };
        slot.latched = true;
        slot.last_latch = latch;
        Some(latch)
    }

    /// Clear any active latch for `gun` (`0..2`) between frames/scans.
    pub const fn clear_latch(&mut self, gun: u8) {
        if gun < 2 {
            self.guns[gun as usize].latched = false;
        }
    }

    /// Side-effect-free inspection of gun channel state (`0..2`).
    #[must_use]
    pub const fn gun_state(&self, gun: u8) -> Option<&LightGunChannelState> {
        if gun < 2 {
            Some(&self.guns[gun as usize])
        } else {
            None
        }
    }

    /// Currently active latched coordinates for `gun`, or `None` when
    /// unlatched / offscreen.
    #[must_use]
    pub const fn latched_pulse(&self, gun: u8) -> Option<GunPulseLatch> {
        if gun < 2 && self.guns[gun as usize].latched {
            Some(self.guns[gun as usize].last_latch)
        } else {
            None
        }
    }

    /// Maple FT0 condition report for `port` (`0..=3`):
    /// - Ports 0..1: base JAMMA panel (with Test/Service on port 0).
    /// - Ports 2..3: light guns 0 and 1 (trigger = `A`/Push1, reload/pump =
    ///   `B`/Push2, Start = Start; absent triggers `0x00`, axes `0x80`).
    #[must_use]
    pub const fn ft0_condition(&self, port: u8) -> crate::io::Ft0Condition {
        if port == 2 || port == 3 {
            let gun = &self.guns[(port - 2) as usize];
            let mut pressed = 0u16;
            if gun.input.trigger {
                pressed |= FT0_PUSH1_BIT;
            }
            if gun.input.reload {
                pressed |= FT0_PUSH2_BIT;
            }
            if gun.input.start {
                pressed |= FT0_START_BIT;
            }
            crate::io::Ft0Condition {
                buttons_active_low: FT0_IDLE_MASK & !pressed,
                axes: [
                    0x00,
                    0x00,
                    FT0_AXIS_CENTER,
                    FT0_AXIS_CENTER,
                    FT0_AXIS_CENTER,
                    FT0_AXIS_CENTER,
                ],
            }
        } else {
            self.io.ft0_condition(port)
        }
    }

    #[must_use]
    pub const fn read_g2(&self, offset: u16) -> Option<u32> {
        self.io.read_g2(offset)
    }

    pub const fn write_g2(&mut self, now: u64, offset: u16, value: u32) -> bool {
        self.io.write_g2(now, offset, value)
    }
}

// ===========================================================================
// 4. Relative-Encoder / Fishing Kit (`basschal` / `waidrive`-class)
// ===========================================================================

/// Per-channel signed relative-encoder / reel / trackball state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct RelativeEncoderChannelState {
    #[id(1)]
    pub accum_x: i32,
    #[id(2)]
    pub accum_y: i32,
    #[id(3)]
    pub accum_reel: i32,
    #[id(4)]
    pub buttons: u8,
    #[id(5)]
    pub invert_x: bool,
    #[id(6)]
    pub invert_y: bool,
    #[id(7)]
    pub invert_reel: bool,
    #[id(8)]
    pub poll_count: u32,
}

impl RelativeEncoderChannelState {
    /// Validate channel button bits before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined button bits are set.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.buttons & !ENCODER_BUTTON_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    const fn build_report(&self) -> RelativeEncoderReport {
        let raw_x = if self.invert_x {
            self.accum_x.saturating_neg()
        } else {
            self.accum_x
        };
        let raw_y = if self.invert_y {
            self.accum_y.saturating_neg()
        } else {
            self.accum_y
        };
        let raw_reel = if self.invert_reel {
            self.accum_reel.saturating_neg()
        } else {
            self.accum_reel
        };

        let (dx, ox) = clamp_encoder_delta(raw_x);
        let (dy, oy) = clamp_encoder_delta(raw_y);
        let (dreel, or) = clamp_encoder_delta(raw_reel);
        let overflow =
            (if ox { 1 } else { 0 }) | (if oy { 2 } else { 0 }) | (if or { 4 } else { 0 });

        RelativeEncoderReport {
            buttons_active_low: 0xF0 | (!self.buttons & ENCODER_BUTTON_MASK),
            dx,
            dy,
            dreel,
            overflow,
        }
    }
}

const fn clamp_encoder_delta(delta: i32) -> (i16, bool) {
    if delta < ENCODER_DELTA_MIN as i32 {
        (ENCODER_DELTA_MIN, true)
    } else if delta > ENCODER_DELTA_MAX as i32 {
        (ENCODER_DELTA_MAX, true)
    } else {
        #[allow(clippy::cast_possible_truncation)]
        (delta as i16, false)
    }
}

const fn bias_encoder_axis(delta: i16) -> u16 {
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    let biased = ((ENCODER_AXIS_BIAS as i32) + (delta as i32)) as u16;
    biased & 0x03FF
}

/// Guest report read from a relative-encoder / fishing / trackball channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelativeEncoderReport {
    /// Active-low buttons (bits `0..=3`), upper bits `4..=7` always high (`1`).
    pub buttons_active_low: u8,
    /// Clamped signed relative X delta (`-512..=+511`).
    pub dx: i16,
    /// Clamped signed relative Y delta (`-512..=+511`).
    pub dy: i16,
    /// Clamped signed relative rotary / fishing reel delta (`-512..=+511`).
    pub dreel: i16,
    /// Overflow indicator bits (`bit 0 = X`, `bit 1 = Y`, `bit 2 = reel`).
    pub overflow: u8,
}

impl RelativeEncoderReport {
    /// Encode as the 20-byte Maple FT9 condition payload (active-low buttons,
    /// options/overflow/reserved bytes, three biased 10-bit LE axes, and five
    /// neutral `0x0200` axes; matches `top-maple/src/mouse.rs`).
    #[must_use]
    pub const fn to_ft9_bytes(self) -> [u8; 20] {
        let [x_lo, x_hi] = bias_encoder_axis(self.dx).to_le_bytes();
        let [y_lo, y_hi] = bias_encoder_axis(self.dy).to_le_bytes();
        let [r_lo, r_hi] = bias_encoder_axis(self.dreel).to_le_bytes();
        let [n_lo, n_hi] = ENCODER_AXIS_BIAS.to_le_bytes();
        [
            self.buttons_active_low,
            0x00,
            self.overflow,
            0x00,
            x_lo,
            x_hi,
            y_lo,
            y_hi,
            r_lo,
            r_hi,
            n_lo,
            n_hi,
            n_lo,
            n_hi,
            n_lo,
            n_hi,
            n_lo,
            n_hi,
            n_lo,
            n_hi,
        ]
    }
}

/// Serializable state of [`RelativeEncoderKit`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct RelativeEncoderKitState {
    #[id(1)]
    pub base: CabinetIoState,
    #[id(2)]
    pub channels: [RelativeEncoderChannelState; 2],
}

impl RelativeEncoderKitState {
    /// Validate relative-encoder kit state before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid base or channel state.
    pub const fn validate(&self) -> Result<(), StateError> {
        if let Err(err) = self.base.validate() {
            return Err(err);
        }
        let mut i = 0;
        while i < 2 {
            if let Err(err) = self.channels[i].validate() {
                return Err(err);
            }
            i += 1;
        }
        Ok(())
    }
}

/// Relative-encoder / fishing / trackball kit (`basschal` / `waidrive`-class).
///
/// Configures G2 `0x0060_0284` to `(Mouse, Mouse)` (`0xA0`, or `MouseAlt`
/// `0xF0` if selected) and tracks two independent signed relative channels on
/// Maple ports 2 and 3 with reset-on-read consumption.
pub struct RelativeEncoderKit {
    io: CabinetIo,
    channels: [RelativeEncoderChannelState; 2],
}

impl RelativeEncoderKit {
    #[must_use]
    pub const fn new(dips: DipSwitches) -> Self {
        let mut io = CabinetIo::new(dips);
        let (p2, p3) = CabinetKitKind::RelativeEncoder.extension_kinds();
        io.set_extension_kinds(p2, p3);
        let empty = RelativeEncoderChannelState {
            accum_x: 0,
            accum_y: 0,
            accum_reel: 0,
            buttons: 0,
            invert_x: false,
            invert_y: false,
            invert_reel: false,
            poll_count: 0,
        };
        Self {
            io,
            channels: [empty; 2],
        }
    }

    /// Override extension port codes (e.g., `ExtensionKind::MouseAlt` -> `0xF0`).
    pub const fn set_extension_kinds(&mut self, port2: ExtensionKind, port3: ExtensionKind) {
        self.io.set_extension_kinds(port2, port3);
    }

    #[must_use]
    pub const fn io(&self) -> &CabinetIo {
        &self.io
    }

    #[must_use]
    pub const fn save_state(&self) -> RelativeEncoderKitState {
        RelativeEncoderKitState {
            base: self.io.save_state(),
            channels: self.channels,
        }
    }

    /// Validate and restore relative-encoder kit state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid state fields.
    pub const fn load_state(&mut self, state: RelativeEncoderKitState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        if let Err(err) = self.io.load_state(state.base) {
            return Err(err);
        }
        self.channels = state.channels;
        Ok(())
    }

    /// Update base JAMMA players 0–1 and cabinet switches (coins/service/test).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid player masks.
    pub const fn set_cabinet_inputs(
        &mut self,
        now: u64,
        players: [u16; 2],
        switches: u8,
    ) -> Result<(), StateError> {
        self.io
            .set_inputs(now, [players[0], players[1], 0, 0], switches)
    }

    /// Configure polarity inversion flags for `channel` (`0` = port 2,
    /// `1` = port 3).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `channel >= 2`.
    pub const fn set_polarity(
        &mut self,
        channel: u8,
        invert_x: bool,
        invert_y: bool,
        invert_reel: bool,
    ) -> Result<(), StateError> {
        if channel >= 2 {
            return Err(StateError::InvalidScalar);
        }
        let ch = &mut self.channels[channel as usize];
        ch.invert_x = invert_x;
        ch.invert_y = invert_y;
        ch.invert_reel = invert_reel;
        Ok(())
    }

    /// Set active-high buttons (`0..=3`) for `channel` (`0..2`).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `channel >= 2` or undefined
    /// button bits are set.
    pub const fn set_buttons(&mut self, channel: u8, buttons: u8) -> Result<(), StateError> {
        if channel >= 2 || buttons & !ENCODER_BUTTON_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        self.channels[channel as usize].buttons = buttons;
        Ok(())
    }

    /// Accumulate signed relative motion deltas (`dx`, `dy`, `dreel`) on
    /// `channel` (`0..2`) using saturating `i32` arithmetic.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `channel >= 2`.
    pub const fn add_delta(
        &mut self,
        channel: u8,
        dx: i32,
        dy: i32,
        dreel: i32,
    ) -> Result<(), StateError> {
        if channel >= 2 {
            return Err(StateError::InvalidScalar);
        }
        let ch = &mut self.channels[channel as usize];
        ch.accum_x = ch.accum_x.saturating_add(dx);
        ch.accum_y = ch.accum_y.saturating_add(dy);
        ch.accum_reel = ch.accum_reel.saturating_add(dreel);
        Ok(())
    }

    /// Side-effect-free debugger peek of the next report for `channel` (`0..2`).
    /// Never clears pending accumulators.
    #[must_use]
    pub const fn peek_report(&self, channel: u8) -> Option<RelativeEncoderReport> {
        if channel < 2 {
            Some(self.channels[channel as usize].build_report())
        } else {
            None
        }
    }

    /// Guest poll of `channel` (`0..2`): emits the clamped signed FT9 report
    /// and **resets all three relative accumulators to `0`**, preserving held
    /// buttons (`README.md` §7).
    pub const fn poll_report(&mut self, channel: u8) -> Option<RelativeEncoderReport> {
        if channel >= 2 {
            return None;
        }
        let ch = &mut self.channels[channel as usize];
        let report = ch.build_report();
        ch.accum_x = 0;
        ch.accum_y = 0;
        ch.accum_reel = 0;
        ch.poll_count = ch.poll_count.saturating_add(1);
        Some(report)
    }

    /// Explicitly clear pending relative accumulators on `channel` (`0..2`)
    /// (for example on Maple `DeviceReset` / `DeviceKill`).
    pub const fn reset_channel(&mut self, channel: u8) {
        if channel < 2 {
            let ch = &mut self.channels[channel as usize];
            ch.accum_x = 0;
            ch.accum_y = 0;
            ch.accum_reel = 0;
            ch.buttons = 0;
        }
    }

    #[must_use]
    pub const fn channel_state(&self, channel: u8) -> Option<&RelativeEncoderChannelState> {
        if channel < 2 {
            Some(&self.channels[channel as usize])
        } else {
            None
        }
    }

    #[must_use]
    pub const fn read_g2(&self, offset: u16) -> Option<u32> {
        self.io.read_g2(offset)
    }

    pub const fn write_g2(&mut self, now: u64, offset: u16, value: u32) -> bool {
        self.io.write_g2(now, offset, value)
    }
}
