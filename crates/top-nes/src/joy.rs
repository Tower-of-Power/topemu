// SPDX-License-Identifier: MPL-2.0
//! Controller I/O ports (`$4016` / `$4017`), `OUT0–OUT2` strobe latch,
//! peripheral attachment topology, and serial/parallel peripheral routing
//! (`S-NES-SYS` §2, `S-NES-IO` notes 1–11, ADR-0029 §1.2).

use top_bus::av::PixelCode;
use top_io::nes::{
    FamilyTrainerState, FourScoreState, Hori4PlayersState, MatSide, MicInputMode, MultitapMode,
    NesExpansionDevice, NesPortDevice, PowerPadState, SnesMouseState, VausState, ZapperState,
    ZapperTrigger,
};
use top_state::{Pod, StateError};
use top_time::NesTimingProfile;

use super::profile::NesConsoleProfile;

/// Standard 8-button NES / Famicom controller bit assignments in serial read order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum JoyButton {
    A = 0x01,
    B = 0x02,
    Select = 0x04,
    Start = 0x08,
    Up = 0x10,
    Down = 0x20,
    Left = 0x40,
    Right = 0x80,
}

/// Serializable scalar state of the two controller ports and expansion peripherals.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[retired(2)]
pub struct JoyPortsState {
    #[id(1)]
    pub pad_live: [u8; 2],
    #[id(3)]
    pub out_pending: u8,
    #[id(4)]
    pub out_latched: u8,
    #[id(5)]
    pub shift: [u8; 2],
    #[id(6)]
    pub shifts_done: [u8; 2],
    #[id(7)]
    pub port_devices: [NesPortDevice; 2],
    #[id(8)]
    pub expansion_device: NesExpansionDevice,
    #[id(9)]
    pub zappers: [ZapperState; 2],
    /// Per-port bitmask indicating a hot-plug occurred while `/OE` was already low
    /// and the old sampled driven bits are preserved until `/OE` releases (`S-NES-IO` note 10).
    #[id(10)]
    pub oe_hold_mask: u8,
    /// Preserved driven bits for each port whose bit is set in `oe_hold_mask`.
    #[id(11)]
    pub oe_hold_driven: [u8; 2],
    #[id(12)]
    pub four_score: FourScoreState,
    #[id(13)]
    pub hori: Hori4PlayersState,
    /// Arkanoid Vaus paddle state: index `0` = J1, index `1` = J2 or DA-15.
    #[id(14)]
    pub vaus: [VausState; 2],
    #[id(15)]
    pub power_pads: [PowerPadState; 2],
    #[id(16)]
    pub trainer: FamilyTrainerState,
    /// Passive SNES Mouse state: index `0` = J1, index `1` = J2, index `2` = DA-15.
    #[id(17)]
    pub mice: [SnesMouseState; 3],
    /// RF Famicom controller-2 microphone input mode (`S-NES-IO` note 9).
    #[id(18)]
    pub mic_mode: MicInputMode,
}

impl JoyPortsState {
    /// Deterministic cold power-on controller state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            pad_live: [0; 2],
            out_pending: 0,
            out_latched: 0,
            shift: [0; 2],
            shifts_done: [0; 2],
            port_devices: [NesPortDevice::StandardPad, NesPortDevice::StandardPad],
            expansion_device: NesExpansionDevice::Unplugged,
            zappers: [ZapperState::cold(); 2],
            oe_hold_mask: 0,
            oe_hold_driven: [0; 2],
            four_score: FourScoreState::cold(),
            hori: Hori4PlayersState::cold(),
            vaus: [VausState::cold(); 2],
            power_pads: [PowerPadState::cold(); 2],
            trainer: FamilyTrainerState::cold(),
            mice: [SnesMouseState::cold(); 3],
            mic_mode: MicInputMode::Silent,
        }
    }

    /// Warm reset clears pending/latched `OUT` pins while preserving attached
    /// peripherals and host input levels.
    pub fn reset_warm(&mut self) {
        self.out_pending = 0;
        self.out_latched = 0;
        self.shift = [0; 2];
        self.shifts_done = [0; 2];
        self.oe_hold_mask = 0;
        self.oe_hold_driven = [0; 2];
    }

    /// Whether `device` is electrically valid on jack `port` (`0` = J1, `1` = J2)
    /// for `profile` (`S-NES-IO` note 10).
    #[must_use]
    pub const fn port_device_supported(
        profile: NesConsoleProfile,
        port: usize,
        device: NesPortDevice,
    ) -> bool {
        if port >= 2 {
            return false;
        }
        match profile {
            NesConsoleProfile::FamicomRf => matches!(device, NesPortDevice::StandardPad),
            NesConsoleProfile::AvFamicom => matches!(
                device,
                NesPortDevice::Unplugged
                    | NesPortDevice::StandardPad
                    | NesPortDevice::FourScore
                    | NesPortDevice::SnesMouse
            ),
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::PalNes
            | NesConsoleProfile::Dendy => true,
        }
    }

    /// Whether `device` is electrically valid on the DA-15 expansion port for
    /// `profile` (`S-NES-IO` note 10).
    #[must_use]
    pub const fn expansion_device_supported(
        profile: NesConsoleProfile,
        device: NesExpansionDevice,
    ) -> bool {
        match profile {
            NesConsoleProfile::FamicomRf | NesConsoleProfile::AvFamicom => true,
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::PalNes
            | NesConsoleProfile::Dendy => matches!(device, NesExpansionDevice::Unplugged),
        }
    }

    /// Whether `profile` can route a Zapper to controller buffer `port`
    /// (`0` = `$4016`, `1` = `$4017` via J2 or DA-15; `S-NES-IO` note 10).
    #[must_use]
    pub const fn zapper_port_supported(profile: NesConsoleProfile, port: usize) -> bool {
        match profile {
            NesConsoleProfile::FamicomRf | NesConsoleProfile::AvFamicom => port == 1,
            NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::PalNes
            | NesConsoleProfile::Dendy => port < 2,
        }
    }

    /// Whether `profile` can route an Arkanoid Vaus to slot `port`
    /// (`0` = J1, `1` = J2 or Famicom DA-15; `S-NES-IO` notes 6, 10).
    #[must_use]
    pub const fn vaus_port_supported(profile: NesConsoleProfile, port: usize) -> bool {
        Self::zapper_port_supported(profile, port)
    }

    /// Whether `profile` can route an SNES Mouse to slot `port`
    /// (`0` = J1, `1` = J2, `2` = Famicom DA-15; `S-NES-IO` notes 9–10).
    #[must_use]
    pub const fn mouse_port_supported(profile: NesConsoleProfile, port: usize) -> bool {
        match port {
            0 | 1 => !matches!(profile, NesConsoleProfile::FamicomRf),
            2 => matches!(
                profile,
                NesConsoleProfile::FamicomRf | NesConsoleProfile::AvFamicom
            ),
            _ => false,
        }
    }

    /// Whether a Zapper is currently attached on buffer `port` (`0` = `$4016`, `1` = `$4017`).
    #[must_use]
    pub const fn zapper_attached(&self, port: usize) -> bool {
        match port {
            0 => matches!(self.port_devices[0], NesPortDevice::Zapper),
            1 => {
                matches!(self.port_devices[1], NesPortDevice::Zapper)
                    || matches!(self.expansion_device, NesExpansionDevice::Zapper)
            }
            _ => false,
        }
    }

    /// Whether any Zapper is currently attached on either controller buffer.
    #[must_use]
    pub const fn has_zapper(&self) -> bool {
        self.zapper_attached(0) || self.zapper_attached(1)
    }

    /// Whether a Four Score is currently attached across `J1+J2`.
    #[must_use]
    pub const fn four_score_attached(&self) -> bool {
        matches!(self.port_devices[0], NesPortDevice::FourScore)
            && matches!(self.port_devices[1], NesPortDevice::FourScore)
    }

    /// Whether an Arkanoid Vaus is currently attached on slot `port` (`0` = J1, `1` = J2/DA-15).
    #[must_use]
    pub const fn vaus_attached(&self, port: usize) -> bool {
        match port {
            0 => matches!(self.port_devices[0], NesPortDevice::Vaus),
            1 => {
                matches!(self.port_devices[1], NesPortDevice::Vaus)
                    || matches!(self.expansion_device, NesExpansionDevice::Vaus)
            }
            _ => false,
        }
    }

    /// Whether a Power Pad is currently attached on jack `port` (`0` = J1, `1` = J2).
    #[must_use]
    pub const fn power_pad_attached(&self, port: usize) -> bool {
        port < 2 && self.port_devices[port].power_pad_side().is_some()
    }

    /// Whether a Family Trainer mat is currently attached on the DA-15 port.
    #[must_use]
    pub const fn family_trainer_attached(&self) -> bool {
        self.expansion_device.family_trainer_side().is_some()
    }

    /// Whether an SNES Mouse is currently attached on slot `port` (`0` = J1, `1` = J2, `2` = DA-15).
    #[must_use]
    pub const fn mouse_attached(&self, port: usize) -> bool {
        match port {
            0 | 1 => matches!(self.port_devices[port], NesPortDevice::SnesMouse),
            2 => matches!(
                self.expansion_device,
                NesExpansionDevice::SnesMousePort1 | NesExpansionDevice::SnesMousePort2
            ),
            _ => false,
        }
    }

    /// Validate scalar and attachment invariants against `profile`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `OUT` latches, attachments, hold latches,
    /// or peripheral states violate console invariants.
    pub fn validate(&self, profile: NesConsoleProfile) -> Result<(), StateError> {
        if (self.out_pending & !0x07) != 0
            || (self.out_latched & !0x07) != 0
            || (self.oe_hold_mask & !0x03) != 0
        {
            return Err(StateError::InvalidScalar);
        }
        if !profile.has_pad2_mic() && self.mic_mode != MicInputMode::Silent {
            return Err(StateError::InvalidScalar);
        }
        if !Self::expansion_device_supported(profile, self.expansion_device) {
            return Err(StateError::InvalidScalar);
        }
        if (self.port_devices[0] == NesPortDevice::FourScore)
            != (self.port_devices[1] == NesPortDevice::FourScore)
        {
            return Err(StateError::InvalidScalar);
        }
        self.four_score.validate()?;
        if !self.four_score_attached() && self.four_score != FourScoreState::cold() {
            return Err(StateError::InvalidScalar);
        }
        self.hori.validate()?;
        if self.expansion_device != NesExpansionDevice::Hori4Players
            && self.hori != Hori4PlayersState::cold()
        {
            return Err(StateError::InvalidScalar);
        }
        self.trainer.validate()?;
        if !self.family_trainer_attached() && self.trainer != FamilyTrainerState::cold() {
            return Err(StateError::InvalidScalar);
        }
        self.mice[2].validate()?;
        if !self.mouse_attached(2) && self.mice[2] != SnesMouseState::cold() {
            return Err(StateError::InvalidScalar);
        }
        for port in 0..2 {
            self.validate_port(profile, port)?;
        }
        Ok(())
    }

    fn validate_port(&self, profile: NesConsoleProfile, port: usize) -> Result<(), StateError> {
        if !Self::port_device_supported(profile, port, self.port_devices[port]) {
            return Err(StateError::InvalidScalar);
        }
        if (self.oe_hold_mask & (1u8 << port)) == 0 && self.oe_hold_driven[port] != 0 {
            return Err(StateError::InvalidScalar);
        }
        self.zappers[port].validate()?;
        if !self.zapper_attached(port) && self.zappers[port] != ZapperState::cold() {
            return Err(StateError::InvalidScalar);
        }
        self.vaus[port].validate()?;
        if !self.vaus_attached(port) && self.vaus[port] != VausState::cold() {
            return Err(StateError::InvalidScalar);
        }
        self.power_pads[port].validate()?;
        if !self.power_pad_attached(port) && self.power_pads[port] != PowerPadState::cold() {
            return Err(StateError::InvalidScalar);
        }
        self.mice[port].validate()?;
        if !self.mouse_attached(port) && self.mice[port] != SnesMouseState::cold() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Validate scalar invariants and active deadlines against the exclusive `cut` tick.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid scalars or un-expired past deadlines.
    pub fn validate_cut(&self, profile: NesConsoleProfile, cut: u64) -> Result<(), StateError> {
        self.validate(profile)?;
        self.zappers[0].validate_cut(cut)?;
        self.zappers[1].validate_cut(cut)?;
        if self.four_score_attached() {
            self.four_score.validate_cut(cut)?;
        }
        Ok(())
    }

    /// Update the live button mask for controller port `0` or `1` when a standard pad is attached.
    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        if port < 2 && self.port_devices[port] == NesPortDevice::StandardPad {
            self.pad_live[port] = buttons;
        }
    }

    /// Update the live controller-2 microphone push-to-talk input (`FamicomRf`, pulsed `frame % 3 == 0`).
    pub fn set_mic(&mut self, active: bool) {
        self.mic_mode = if active {
            MicInputMode::PushToTalk
        } else {
            MicInputMode::Silent
        };
    }

    /// Update the live controller-2 microphone push-to-talk input, gated by `profile`.
    pub fn set_mic_ptt(&mut self, profile: NesConsoleProfile, held: bool) {
        if profile.has_pad2_mic() {
            self.set_mic(held);
        }
    }

    /// Update the live controller-2 direct recorded/timestamped microphone threshold level (`FamicomRf`).
    pub fn set_mic_level(&mut self, profile: NesConsoleProfile, high: bool) {
        if profile.has_pad2_mic() {
            self.mic_mode = if high {
                MicInputMode::DirectHigh
            } else {
                MicInputMode::Silent
            };
        }
    }

    /// Update live 8-button state for a Four Score adapter socket (`0..4`).
    pub fn set_four_score_pad(&mut self, socket: usize, buttons: u8) {
        if self.four_score_attached() {
            self.four_score.set_pad(socket, buttons);
        }
    }

    /// Update Four Score mode and common turbo switches (`S-NES-IO` note 4).
    pub fn configure_four_score(&mut self, mode: MultitapMode, turbo_a: bool, turbo_b: bool) {
        if self.four_score_attached() {
            let out0_high = (self.out_latched & 0x01) != 0;
            self.four_score.configure(mode, turbo_a, turbo_b, out0_high);
        }
    }

    /// Update live 8-button state for a Hori 4 Players adapter socket (`0..4`).
    pub fn set_hori_pad(&mut self, socket: usize, buttons: u8) {
        if self.expansion_device == NesExpansionDevice::Hori4Players {
            self.hori.set_pad(socket, buttons);
        }
    }

    /// Queue or immediately latch a Hori 4 Players mode switch (`S-NES-IO` notes 4–5).
    pub fn set_hori_mode(&mut self, mode: MultitapMode) {
        if self.expansion_device == NesExpansionDevice::Hori4Players {
            let out0_high = (self.out_latched & 0x01) != 0;
            self.hori.set_mode(mode, out0_high);
        }
    }

    /// Update live calibrated position and fire button for an attached Arkanoid Vaus (`0` = J1, `1` = J2/DA-15).
    pub fn set_vaus(&mut self, port: usize, position: u8, fire: bool) {
        if self.vaus_attached(port) {
            self.vaus[port].set_input(position, fire);
        }
    }

    /// Update the 12-contact live mask for an attached Power Pad (`0` = J1, `1` = J2).
    pub fn set_power_pad(&mut self, port: usize, contacts: u16) {
        if self.power_pad_attached(port) {
            self.power_pads[port].set_contacts(contacts);
        }
    }

    /// Update the 12-contact live mask for an attached Family Trainer mat (DA-15).
    pub fn set_family_trainer(&mut self, contacts: u16) {
        if self.family_trainer_attached() {
            self.trainer.set_contacts(contacts);
        }
    }

    /// Accumulate relative motion and update button levels for an attached SNES Mouse (`0` = J1, `1` = J2, `2` = DA-15).
    pub fn set_mouse(&mut self, port: usize, dx: i8, dy: i8, buttons: u8) {
        if self.mouse_attached(port) {
            self.mice[port].add_input(dx, dy, buttons);
        }
    }

    /// Hot-plug a device on jack `port` (`0` = J1, `1` = J2) at tick `0`, frame `0`.
    pub fn attach_port(
        &mut self,
        port: usize,
        device: NesPortDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
    ) {
        self.attach_port_at(port, device, oe_active, profile, 0, 0);
    }

    /// The devices of both jacks after `device` goes into jack `port`: a Four
    /// Score takes both, and taking its place leaves the other one empty.
    #[must_use]
    pub fn jacks_after(
        jacks: [NesPortDevice; 2],
        port: usize,
        device: NesPortDevice,
    ) -> [NesPortDevice; 2] {
        if port >= 2 || jacks[port] == device {
            return jacks;
        }
        if device == NesPortDevice::FourScore {
            return [device; 2];
        }
        let mut after = jacks;
        if jacks[port] == NesPortDevice::FourScore {
            after = [NesPortDevice::Unplugged; 2];
        }
        after[port] = device;
        after
    }

    /// Hot-plug a device on jack `port` (`0` = J1, `1` = J2), applying Four Score atomically
    /// across `J1+J2` and preserving any in-progress low `/OE` sample (`S-NES-IO` note 10).
    pub fn attach_port_at(
        &mut self,
        port: usize,
        device: NesPortDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
        at: u64,
        frame_ordinal: u64,
    ) {
        if port >= 2 || self.port_devices[port] == device {
            return;
        }
        let after = Self::jacks_after(self.port_devices, port, device);
        if device == NesPortDevice::FourScore {
            self.hold_oe_if_low(0, oe_active, profile, at, frame_ordinal);
            self.hold_oe_if_low(1, oe_active, profile, at, frame_ordinal);
            self.clear_port_slot(0, self.port_devices[0], NesPortDevice::FourScore);
            self.clear_port_slot(1, self.port_devices[1], NesPortDevice::FourScore);
            self.port_devices = after;
            self.four_score = FourScoreState::cold_at(at);
            return;
        }
        if self.port_devices[port] == NesPortDevice::FourScore {
            let other = 1 - port;
            self.hold_oe_if_low(0, oe_active, profile, at, frame_ordinal);
            self.hold_oe_if_low(1, oe_active, profile, at, frame_ordinal);
            self.four_score = FourScoreState::cold();
            self.clear_port_slot(port, NesPortDevice::FourScore, device);
            self.clear_port_slot(other, NesPortDevice::FourScore, NesPortDevice::Unplugged);
            self.port_devices = after;
            return;
        }
        self.hold_oe_if_low(port, oe_active, profile, at, frame_ordinal);
        let prev = self.port_devices[port];
        self.clear_port_slot(port, prev, device);
        self.port_devices = after;
    }

    /// Hot-plug a peripheral on the Famicom DA-15 expansion port at tick `0`, frame `0`.
    pub fn attach_expansion(
        &mut self,
        device: NesExpansionDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
    ) {
        self.attach_expansion_at(device, oe_active, profile, 0, 0);
    }

    /// Hot-plug a peripheral on the Famicom DA-15 expansion port, preserving console pads
    /// and any in-progress low `/OE` sample (`S-NES-IO` note 10).
    pub fn attach_expansion_at(
        &mut self,
        device: NesExpansionDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
        at: u64,
        frame_ordinal: u64,
    ) {
        if self.expansion_device == device {
            return;
        }
        let prev = self.expansion_device;
        for port in 0..2 {
            if expansion_touches_port(prev, port) || expansion_touches_port(device, port) {
                self.hold_oe_if_low(port, oe_active, profile, at, frame_ordinal);
            }
        }
        self.expansion_device = device;
        if prev == NesExpansionDevice::Zapper || device == NesExpansionDevice::Zapper {
            self.zappers[1] = ZapperState::cold();
        }
        if prev == NesExpansionDevice::Hori4Players || device == NesExpansionDevice::Hori4Players {
            self.hori = Hori4PlayersState::cold();
        }
        if prev == NesExpansionDevice::Vaus || device == NesExpansionDevice::Vaus {
            self.vaus[1] = VausState::cold();
        }
        if prev.family_trainer_side().is_some() || device.family_trainer_side().is_some() {
            self.trainer = FamilyTrainerState::cold();
        }
        if is_expansion_mouse(prev) || is_expansion_mouse(device) {
            self.mice[2] = SnesMouseState::cold();
        }
    }

    fn hold_oe_if_low(
        &mut self,
        port: usize,
        oe_active: u8,
        profile: NesConsoleProfile,
        at: u64,
        frame_ordinal: u64,
    ) {
        let bit = 1u8 << port;
        if (oe_active & bit) != 0 && (self.oe_hold_mask & bit) == 0 {
            self.oe_hold_driven[port] = self.peek_driven_bits(port, profile, at, frame_ordinal);
            self.oe_hold_mask |= bit;
        }
    }

    fn clear_port_slot(&mut self, port: usize, prev: NesPortDevice, next: NesPortDevice) {
        self.pad_live[port] = 0;
        self.shift[port] = 0;
        self.shifts_done[port] = 0;
        if prev == NesPortDevice::Zapper || next == NesPortDevice::Zapper {
            self.zappers[port] = ZapperState::cold();
        }
        if prev == NesPortDevice::Vaus || next == NesPortDevice::Vaus {
            self.vaus[port] = VausState::cold();
        }
        if prev.power_pad_side().is_some() || next.power_pad_side().is_some() {
            self.power_pads[port] = PowerPadState::cold();
        }
        if prev == NesPortDevice::SnesMouse || next == NesPortDevice::SnesMouse {
            self.mice[port] = SnesMouseState::cold();
        }
    }

    /// Deliver timestamped Zapper aim and trigger state for buffer `port`.
    #[allow(
        clippy::too_many_arguments,
        reason = "flat scalar payload matching NesHostEvent::Zapper without extra wrapper"
    )]
    pub fn set_zapper(
        &mut self,
        port: usize,
        x: u8,
        y: u8,
        offscreen: bool,
        trigger: ZapperTrigger,
        at: u64,
        timing: NesTimingProfile,
    ) {
        if !self.zapper_attached(port) {
            return;
        }
        self.zappers[port].set_aim(x, y, offscreen);
        self.zappers[port].set_trigger(trigger, at, timing);
    }

    /// Observe one canonical PPU dot emitted inside the `256×240` aperture (`S-NES-IO` note 3).
    pub fn observe_zapper_dot(
        &mut self,
        x: u8,
        y: u8,
        code: PixelCode,
        at: u64,
        timing: NesTimingProfile,
    ) {
        if self.zapper_attached(0) {
            self.zappers[0].observe_pixel(x, y, code, at, timing);
        }
        if self.zapper_attached(1) {
            self.zappers[1].observe_pixel(x, y, code, at, timing);
        }
    }

    /// Expire active Zapper optical and trigger deadlines at `at`.
    pub fn expire_zappers(&mut self, at: u64) {
        if self.zapper_attached(0) {
            self.zappers[0].expire(at);
        }
        if self.zapper_attached(1) {
            self.zappers[1].expire(at);
        }
    }

    /// Clear any preserved `/OE`-low hot-plug latch on `port` when `/OE` rises.
    ///
    /// Returns `true` if a hold latch was active (suppressing a spurious shift on the new device).
    pub fn clear_oe_hold(&mut self, port: usize) -> bool {
        let bit = 1u8 << port;
        if (self.oe_hold_mask & bit) != 0 {
            self.oe_hold_mask &= !bit;
            self.oe_hold_driven[port] = 0;
            true
        } else {
            false
        }
    }

    /// Latch a CPU write to `$4016` (`D2..D0 -> OUT2..OUT0`).
    ///
    /// Pending `OUT` levels reach the pins at the next GET-to-PUT boundary (`S-NES-SYS` §2).
    pub fn write_4016(&mut self, value: u8) {
        self.out_pending = value & 0x07;
    }

    /// Commit pending `OUT0–OUT2` levels at the GET-to-PUT boundary (`S-NES-SYS` §2).
    pub fn commit_out_on_put(&mut self, profile: NesConsoleProfile) {
        let prev_out0 = (self.out_latched & 0x01) != 0;
        self.out_latched = self.out_pending;
        let next_out0 = (self.out_latched & 0x01) != 0;
        if next_out0 {
            self.reload_shifts(profile);
        } else if prev_out0 {
            // Level-sensitive parallel loads capture the last live state on falling OUT0,
            // and falling-edge devices (Vaus, SNES Mouse) latch their new serial reports.
            self.reload_shifts(profile);
            self.latch_on_out0_fall();
        }
    }

    pub fn reload_shifts(&mut self, profile: NesConsoleProfile) {
        if self.port_devices[0] == NesPortDevice::StandardPad {
            self.shift[0] = self.pad_live[0];
            self.shifts_done[0] = 0;
        }
        if self.port_devices[1] == NesPortDevice::StandardPad {
            self.shift[1] = if profile.pad2_lacks_select_start() {
                self.pad_live[1] & !(JoyButton::Select as u8 | JoyButton::Start as u8)
            } else {
                self.pad_live[1]
            };
            self.shifts_done[1] = 0;
        }
        if self.four_score_attached() {
            self.four_score.on_out0_high();
        }
        if self.expansion_device == NesExpansionDevice::Hori4Players {
            self.hori.on_out0_high();
        }
        for port in 0..2 {
            if let Some(side) = self.port_devices[port].power_pad_side() {
                self.power_pads[port].reload(side);
            }
        }
    }

    fn latch_on_out0_fall(&mut self) {
        for port in 0..2 {
            if self.vaus_attached(port) {
                self.vaus[port].latch_on_out0_fall();
            }
            if self.port_devices[port] == NesPortDevice::SnesMouse {
                self.mice[port].latch_report();
            }
        }
        if self.mouse_attached(2) {
            self.mice[2].latch_report();
        }
    }

    /// Advance all serial peripherals clocked by `/OE` release on `port` (`0` = `/OE1`, `1` = `/OE2`).
    pub fn clock_port(&mut self, port: usize) {
        if port >= 2 || self.clear_oe_hold(port) {
            return;
        }
        let strobe = (self.out_latched & 0x01) != 0;
        match self.port_devices[port] {
            NesPortDevice::StandardPad => {
                if !strobe {
                    self.shift[port] = (self.shift[port] >> 1) | 0x80;
                    self.shifts_done[port] = self.shifts_done[port].saturating_add(1);
                }
            }
            NesPortDevice::FourScore => {
                if !strobe {
                    self.four_score.clock(port);
                }
            }
            NesPortDevice::Vaus => {
                // Vaus shifts on /OE even while OUT0 is high before the next falling edge.
                self.vaus[port].clock();
            }
            NesPortDevice::PowerPadSideB | NesPortDevice::PowerPadSideA => {
                if !strobe {
                    self.power_pads[port].clock();
                }
            }
            NesPortDevice::SnesMouse => {
                // Mouse cycles sensitivity when OUT0 is high and shifts report when OUT0 is low.
                self.mice[port].clock(strobe);
            }
            NesPortDevice::Unplugged | NesPortDevice::Zapper => {}
        }
        match self.expansion_device {
            NesExpansionDevice::Hori4Players => {
                if !strobe {
                    self.hori.clock(port);
                }
            }
            NesExpansionDevice::Vaus => {
                if port == 1 {
                    self.vaus[1].clock();
                }
            }
            NesExpansionDevice::SnesMousePort1 => {
                if port == 0 {
                    self.mice[2].clock(strobe);
                }
            }
            NesExpansionDevice::SnesMousePort2 => {
                if port == 1 {
                    self.mice[2].clock(strobe);
                }
            }
            NesExpansionDevice::Unplugged
            | NesExpansionDevice::Zapper
            | NesExpansionDevice::FamilyTrainerSideB
            | NesExpansionDevice::FamilyTrainerSideA => {}
        }
    }

    /// CPU read of `$4016` (`port == 0`) or `$4017` (`port == 1`) at tick `0`, frame `0`.
    pub fn read_port(&mut self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        self.read_port_at(port, profile, open_bus, 0, 0)
    }

    /// CPU read of `$4016` (`port == 0`) or `$4017` (`port == 1`) at `(at, frame_ordinal)`.
    pub fn read_port_at(
        &mut self,
        port: usize,
        profile: NesConsoleProfile,
        open_bus: u8,
        at: u64,
        frame_ordinal: u64,
    ) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        if strobe {
            self.reload_shifts(profile);
        }
        let result = self.peek_port_at(port, profile, open_bus, at, frame_ordinal);
        self.clock_port(port);
        result
    }

    /// Strictly side-effect-free peek of `$4016` (`port == 0`) or `$4017` (`port == 1`)
    /// at tick `0`, frame `0`.
    #[must_use]
    pub const fn peek_port(&self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        self.peek_port_at(port, profile, open_bus, 0, 0)
    }

    /// Strictly side-effect-free peek of `$4016` (`port == 0`) or `$4017` (`port == 1`)
    /// at `(at, frame_ordinal)`.
    #[must_use]
    pub const fn peek_port_at(
        &self,
        port: usize,
        profile: NesConsoleProfile,
        open_bus: u8,
        at: u64,
        frame_ordinal: u64,
    ) -> u8 {
        let driven = if (self.oe_hold_mask & (1u8 << port)) != 0 {
            self.oe_hold_driven[port]
        } else {
            self.peek_driven_bits(port, profile, at, frame_ordinal)
        };
        let open_mask = if port == 0 {
            profile.port1_open_bus_mask()
        } else {
            profile.port2_open_bus_mask()
        };
        (open_bus & open_mask) | (driven & !open_mask)
    }

    const fn peek_pad_bit0(&self, port: usize, profile: NesConsoleProfile) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        if strobe {
            let live = if port == 1 && profile.pad2_lacks_select_start() {
                self.pad_live[1] & !(JoyButton::Select as u8 | JoyButton::Start as u8)
            } else {
                self.pad_live[port]
            };
            live & 0x01
        } else if self.shifts_done[port] >= 8 {
            1
        } else {
            self.shift[port] & 0x01
        }
    }

    const fn peek_driven_bits(
        &self,
        port: usize,
        profile: NesConsoleProfile,
        at: u64,
        frame_ordinal: u64,
    ) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        let timing = profile.timing();
        let mut driven = match self.port_devices[port] {
            NesPortDevice::Unplugged => 0,
            NesPortDevice::StandardPad => self.peek_pad_bit0(port, profile) & 0x01,
            NesPortDevice::Zapper => self.zappers[port].d3_d4_bits(),
            NesPortDevice::FourScore => self.four_score.peek_bit(port, strobe, at, timing) & 0x01,
            NesPortDevice::Vaus => {
                let fire = if self.vaus[port].fire { 0x08 } else { 0x00 };
                let pos = if self.vaus[port].serial_bit() != 0 {
                    0x10
                } else {
                    0x00
                };
                fire | pos
            }
            NesPortDevice::PowerPadSideB => {
                self.power_pads[port].peek_d3_d4(strobe, MatSide::SideB)
            }
            NesPortDevice::PowerPadSideA => {
                self.power_pads[port].peek_d3_d4(strobe, MatSide::SideA)
            }
            NesPortDevice::SnesMouse => self.mice[port].read_bit(strobe) & 0x01,
        };
        if port == 0 && profile.has_pad2_mic() && self.mic_mode.active(frame_ordinal) {
            driven |= 0x04;
        }
        driven |= self.peek_expansion_bits(port, strobe);
        driven
    }

    const fn peek_expansion_bits(&self, port: usize, strobe: bool) -> u8 {
        match self.expansion_device {
            NesExpansionDevice::Unplugged => 0,
            NesExpansionDevice::Zapper => {
                if port == 1 {
                    self.zappers[1].d3_d4_bits()
                } else {
                    0
                }
            }
            NesExpansionDevice::Hori4Players => (self.hori.peek_bit(port, strobe) & 0x01) << 1,
            NesExpansionDevice::Vaus => {
                if port == 0 {
                    if self.vaus[1].fire { 0x02 } else { 0x00 }
                } else if self.vaus[1].serial_bit() != 0 {
                    0x02
                } else {
                    0x00
                }
            }
            NesExpansionDevice::FamilyTrainerSideB => {
                if port == 1 {
                    self.trainer.read_bits(self.out_latched, MatSide::SideB)
                } else {
                    0
                }
            }
            NesExpansionDevice::FamilyTrainerSideA => {
                if port == 1 {
                    self.trainer.read_bits(self.out_latched, MatSide::SideA)
                } else {
                    0
                }
            }
            NesExpansionDevice::SnesMousePort1 => {
                if port == 0 {
                    (self.mice[2].read_bit(strobe) & 0x01) << 1
                } else {
                    0
                }
            }
            NesExpansionDevice::SnesMousePort2 => {
                if port == 1 {
                    (self.mice[2].read_bit(strobe) & 0x01) << 1
                } else {
                    0
                }
            }
        }
    }
}

const fn expansion_touches_port(device: NesExpansionDevice, port: usize) -> bool {
    match device {
        NesExpansionDevice::Unplugged => false,
        NesExpansionDevice::Zapper
        | NesExpansionDevice::FamilyTrainerSideB
        | NesExpansionDevice::FamilyTrainerSideA
        | NesExpansionDevice::SnesMousePort2 => port == 1,
        NesExpansionDevice::SnesMousePort1 => port == 0,
        NesExpansionDevice::Hori4Players | NesExpansionDevice::Vaus => true,
    }
}

const fn is_expansion_mouse(device: NesExpansionDevice) -> bool {
    matches!(
        device,
        NesExpansionDevice::SnesMousePort1 | NesExpansionDevice::SnesMousePort2
    )
}
