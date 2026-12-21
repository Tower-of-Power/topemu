// SPDX-License-Identifier: MPL-2.0
//! Controller I/O ports (`$4016` / `$4017`), `OUT0–OUT2` strobe latch,
//! peripheral attachment topology, and Zapper optical/trigger routing
//! (`S-NES-SYS` §2, `S-NES-IO` notes 1–3, 10–11, ADR-0029 §1.2).

use top_bus::av::PixelCode;
use top_io::nes::{NesExpansionDevice, NesPortDevice, ZapperState, ZapperTrigger};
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

/// Serializable scalar state of the two controller ports and expansion Zapper.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct JoyPortsState {
    #[id(1)]
    pub pad_live: [u8; 2],
    #[id(2)]
    pub mic_live: bool,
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
}

impl JoyPortsState {
    /// Deterministic cold power-on controller state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            pad_live: [0; 2],
            mic_live: false,
            out_pending: 0,
            out_latched: 0,
            shift: [0; 2],
            shifts_done: [0; 2],
            port_devices: [NesPortDevice::StandardPad, NesPortDevice::StandardPad],
            expansion_device: NesExpansionDevice::Unplugged,
            zappers: [ZapperState::cold(); 2],
            oe_hold_mask: 0,
            oe_hold_driven: [0; 2],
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
            NesConsoleProfile::AvFamicom => {
                matches!(
                    device,
                    NesPortDevice::Unplugged | NesPortDevice::StandardPad
                )
            }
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

    /// Validate scalar and attachment invariants against `profile`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `OUT` latches, attachments, hold latches,
    /// or Zapper states violate console invariants.
    pub fn validate(&self, profile: NesConsoleProfile) -> Result<(), StateError> {
        if (self.out_pending & !0x07) != 0
            || (self.out_latched & !0x07) != 0
            || (self.oe_hold_mask & !0x03) != 0
        {
            return Err(StateError::InvalidScalar);
        }
        if !Self::expansion_device_supported(profile, self.expansion_device) {
            return Err(StateError::InvalidScalar);
        }
        for port in 0..2 {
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
        }
        Ok(())
    }

    /// Validate scalar invariants and Zapper deadlines against the exclusive `cut` tick.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] on invalid scalars or un-expired past deadlines.
    pub fn validate_cut(&self, profile: NesConsoleProfile, cut: u64) -> Result<(), StateError> {
        self.validate(profile)?;
        self.zappers[0].validate_cut(cut)?;
        self.zappers[1].validate_cut(cut)?;
        Ok(())
    }

    /// Update the live button mask for controller port `0` or `1` when a standard pad is attached.
    pub fn set_pad(&mut self, port: usize, buttons: u8) {
        if port < 2 && self.port_devices[port] == NesPortDevice::StandardPad {
            self.pad_live[port] = buttons;
        }
    }

    /// Update the live controller-2 microphone level (`FamicomRf`).
    pub fn set_mic(&mut self, active: bool) {
        self.mic_live = active;
    }

    /// Hot-plug a device on jack `port` (`0` = J1, `1` = J2), clearing the old device's
    /// state and preserving any in-progress low `/OE` sample (`S-NES-IO` note 10).
    /// Non-cut attach queueing is caller-gated (`NesSession` enforces `next_topology_cut`).
    pub fn attach_port(
        &mut self,
        port: usize,
        device: NesPortDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
    ) {
        if port >= 2 || self.port_devices[port] == device {
            return;
        }
        let bit = 1u8 << port;
        if (oe_active & bit) != 0 && (self.oe_hold_mask & bit) == 0 {
            self.oe_hold_driven[port] = self.peek_driven_bits(port, profile);
            self.oe_hold_mask |= bit;
        }
        let prev = self.port_devices[port];
        self.port_devices[port] = device;
        self.pad_live[port] = 0;
        self.shift[port] = 0;
        self.shifts_done[port] = 0;
        if prev == NesPortDevice::Zapper || device == NesPortDevice::Zapper {
            self.zappers[port] = ZapperState::cold();
        }
    }

    /// Hot-plug a peripheral on the Famicom DA-15 expansion port (`$4017` D3/D4),
    /// preserving the console pads and any in-progress low `/OE2` sample (`S-NES-IO` note 10).
    pub fn attach_expansion(
        &mut self,
        device: NesExpansionDevice,
        oe_active: u8,
        profile: NesConsoleProfile,
    ) {
        if self.expansion_device == device {
            return;
        }
        if (oe_active & 0x02) != 0 && (self.oe_hold_mask & 0x02) == 0 {
            self.oe_hold_driven[1] = self.peek_driven_bits(1, profile);
            self.oe_hold_mask |= 0x02;
        }
        self.expansion_device = device;
        self.zappers[1] = ZapperState::cold();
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
    pub(crate) fn clear_oe_hold(&mut self, port: usize) -> bool {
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
        self.out_latched = self.out_pending;
        if (self.out_latched & 0x01) != 0 {
            self.reload_shifts(profile);
        }
    }

    pub(crate) fn reload_shifts(&mut self, profile: NesConsoleProfile) {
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
    }

    /// CPU read of `$4016` (`port == 0`) or `$4017` (`port == 1`).
    pub fn read_port(&mut self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        let strobe = (self.out_latched & 0x01) != 0;
        if strobe {
            self.reload_shifts(profile);
        }
        let bit0 = if self.shifts_done[port] >= 8 {
            1
        } else {
            self.shift[port] & 0x01
        };
        let result = self.compose_port_byte(port, bit0, profile, open_bus);
        if !strobe
            && self.port_devices[port] == NesPortDevice::StandardPad
            && (self.oe_hold_mask & (1u8 << port)) == 0
        {
            self.shift[port] = (self.shift[port] >> 1) | 0x80;
            self.shifts_done[port] = self.shifts_done[port].saturating_add(1);
        }
        result
    }

    /// Strictly side-effect-free peek of `$4016` (`port == 0`) or `$4017` (`port == 1`).
    #[must_use]
    pub const fn peek_port(&self, port: usize, profile: NesConsoleProfile, open_bus: u8) -> u8 {
        let bit0 = self.peek_pad_bit0(port, profile);
        self.compose_port_byte(port, bit0, profile, open_bus)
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

    const fn peek_driven_bits(&self, port: usize, profile: NesConsoleProfile) -> u8 {
        let bit0 = self.peek_pad_bit0(port, profile);
        self.live_driven_bits(port, bit0, profile)
    }

    const fn live_driven_bits(&self, port: usize, bit0: u8, profile: NesConsoleProfile) -> u8 {
        let mut driven = if matches!(self.port_devices[port], NesPortDevice::StandardPad) {
            bit0 & 0x01
        } else {
            0
        };
        if port == 0 && profile.has_pad2_mic() && self.mic_live {
            driven |= 0x04;
        }
        if self.zapper_attached(port) {
            driven |= self.zappers[port].d3_d4_bits();
        }
        driven
    }

    const fn compose_port_byte(
        &self,
        port: usize,
        bit0: u8,
        profile: NesConsoleProfile,
        open_bus: u8,
    ) -> u8 {
        let driven = if (self.oe_hold_mask & (1u8 << port)) != 0 {
            self.oe_hold_driven[port]
        } else {
            self.live_driven_bits(port, bit0, profile)
        };
        let open_mask = if port == 0 {
            profile.port1_open_bus_mask()
        } else {
            profile.port2_open_bus_mask()
        };
        (open_bus & open_mask) | (driven & !open_mask)
    }
}
