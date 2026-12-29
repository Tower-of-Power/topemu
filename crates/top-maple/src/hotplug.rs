// SPDX-License-Identifier: MPL-2.0
//! # Maple Hot-Plug and Port Scan Topology (`MPL-15`)
//!
//! **Used in:** Sega Dreamcast Maple bus port management (`MPL-15`).
//!
//! ## Overview
//!
//! The Dreamcast exposes four front controller ports (A–D, indices `0..4`).
//! Each port accepts one main device (`Address::MAIN`, bit 5), and a main
//! device can host up to five expansion sockets (`SUB_0`..`SUB_4`, bits
//! `0..=4`).
//!
//! [`PortTopology`] tracks attachment state, per-slot enumeration lifecycle
//! (`Empty` / `Waiting` / `Ready` / `Killed`), light-gun signal ownership,
//! and a wrapping attach/detach generation counter per port in a compact,
//! allocation-free `Pod` structure.
//!
//! ## Behaviour and quirks
//!
//! 1. **Dynamic sub-device presence bitmask.** Every reply from a main device
//!    encodes the live presence mask of connected expansion sockets
//!    (`SUB_0`..`SUB_4`) in bits `0..=4` of the reply header's `sender`
//!    address. When a sub-device is attached or detached, subsequent
//!    `DeviceStatus`, `DeviceAllStatus`, `DataTransfer`, and `DeviceReply`
//!    headers immediately reflect the updated bitmask. (`official` \[1] §3.2.3)
//! 2. **Unplugged ports and sub-devices.** Requests addressed to an empty
//!    port, an empty sub-device socket, or a sub-device socket whose main
//!    device is absent yield [`Reply::NONE`] (`Command::NoResponse`,
//!    transport word `0xFFFF_FFFF`). (`official` \[2] §5.1.1)
//! 3. **Reset-on-replug semantics.** Attaching or replugging a main device
//!    clears all child expansion sockets, clears gun mode, increments the
//!    port's `generation` counter, and places the slot in
//!    [`SlotLifecycle::Waiting`] so ordinary polls receive `NoResponse` until
//!    a fresh `DeviceRequest` (`01`) completes. Attaching or replugging a
//!    sub-device similarly places that socket in [`SlotLifecycle::Waiting`].
//!    Callers should also reset or replace the underlying [`Device`] instance
//!    when physically replugging it.
//! 4. **Port reset and kill.** `TablePattern::Reset` transitions every
//!    attached main device and sub-device on that port back to
//!    [`SlotLifecycle::Waiting`] (reviving `Killed` slots) and releases gun
//!    mode. `DeviceKill` transitions the responding slot to
//!    [`SlotLifecycle::Killed`], silencing it until a port reset or replug.
//!    (`official` \[1])
//! 5. **Light-gun signal line.** While a port holds gun mode
//!    (`TablePattern::LightGun`), ordinary frame traffic on that port returns
//!    `NoResponse` until `TablePattern::LightGunReturn` or `TablePattern::Reset`
//!    releases it. (`official` \[2] §5.1.1)
//!
//! ## Known unknowns
//!
//! - `U-5271`: exact wire timeout/completion instants on unplugged ports and
//!   undefined DMA table patterns (`1`, `5`, `6`).
//!
//! ## References
//!
//! 1. Sega, *Maple Bus 1.0 Standard Specification* rev 0.82 §§3.2.3, 6.1
//!    (summarised in `docs/research/dc/maple.md`).
//! 2. Sega, *Dreamcast / Dev.Box System Architecture* §5.1.1
//!    (summarised in `docs/research/dc/maple.md`).

use top_state::{StateError, pod_enum, pod_struct};

use crate::device::{Device, Reply};
use crate::frame::{Address, Command, Header, MAX_PAYLOAD_WORDS, TableEntry, TablePattern};

/// Number of front Maple controller ports (A–D).
pub const PORT_COUNT: usize = 4;

/// Number of expansion sockets per main device (`SUB_0`..`SUB_4`).
pub const SUB_SLOT_COUNT: usize = 5;

/// Bitmask covering the five expansion-socket bits (`0..=4`).
pub const SUB_SLOT_MASK: u8 = Address::SOCKETS;

/// Attachment and enumeration lifecycle state of a Maple main or sub slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum SlotLifecycle {
    /// No device physically attached.
    #[default]
    Empty = 0,
    /// Physically attached, waiting for `DeviceRequest` (`01`).
    Waiting = 1,
    /// Enumerated by `DeviceRequest` (`01`) and accepting commands.
    Ready = 2,
    /// Shut down by `DeviceKill` (`04`) until port reset or replug.
    Killed = 3,
}

pod_enum!(SlotLifecycle: u8 {
    Empty = 0,
    Waiting = 1,
    Ready = 2,
    Killed = 3,
});

impl SlotLifecycle {
    /// Whether a device is physically present in this slot.
    #[must_use]
    pub const fn is_attached(self) -> bool {
        !matches!(self, Self::Empty)
    }

    /// Whether the slot is enumerated and ready for ordinary commands.
    #[must_use]
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}

/// Hot-plug and enumeration state for a single Maple port and its five
/// expansion sockets (`SUB_0`..`SUB_4`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PortSlot {
    main_state: SlotLifecycle,
    sub_states: [SlotLifecycle; SUB_SLOT_COUNT],
    generation: u32,
    gun_mode: bool,
}

pod_struct!(PortSlot {
    1 => main_state: SlotLifecycle,
    2 => sub_states: [SlotLifecycle; SUB_SLOT_COUNT],
    3 => generation: u32,
    4 => gun_mode: bool,
});

impl PortSlot {
    /// Creates an empty port slot with no main device or sub-devices attached.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            main_state: SlotLifecycle::Empty,
            sub_states: [SlotLifecycle::Empty; SUB_SLOT_COUNT],
            generation: 0,
            gun_mode: false,
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        if !self.main_state.is_attached() {
            if self.gun_mode {
                return false;
            }
            let mut idx = 0;
            while idx < SUB_SLOT_COUNT {
                if self.sub_states[idx].is_attached() {
                    return false;
                }
                idx += 1;
            }
        }
        true
    }

    /// Current lifecycle state of the main device slot.
    #[must_use]
    pub const fn main_state(self) -> SlotLifecycle {
        self.main_state
    }

    /// Current lifecycle state of expansion socket `socket` (`0..5`).
    #[must_use]
    pub const fn sub_state(self, socket: u8) -> Option<SlotLifecycle> {
        if socket < 5 {
            Some(self.sub_states[socket as usize])
        } else {
            None
        }
    }

    /// Monotonic wrapping counter incremented on attach/detach transitions.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.generation
    }

    /// Whether the port currently holds the light-gun signal line.
    #[must_use]
    pub const fn gun_mode(self) -> bool {
        self.gun_mode
    }

    /// Whether a main device is physically attached to this port.
    #[must_use]
    pub const fn has_main(self) -> bool {
        self.main_state.is_attached()
    }

    /// Whether a sub-device is physically attached in `socket` (`0..5`).
    #[must_use]
    pub const fn has_sub(self, socket: u8) -> bool {
        if socket < 5 {
            self.sub_states[socket as usize].is_attached()
        } else {
            false
        }
    }

    /// 5-bit presence mask of attached expansion sockets (`SUB_0`..`SUB_4`).
    #[must_use]
    pub const fn sub_mask(self) -> u8 {
        if !self.has_main() {
            return 0;
        }
        let mut mask = 0u8;
        let mut idx = 0;
        while idx < SUB_SLOT_COUNT {
            if self.sub_states[idx].is_attached() {
                mask |= 1 << idx;
            }
            idx += 1;
        }
        mask
    }

    /// Reply `sender` address for the main device on `port`, including the live
    /// expansion-socket presence bitmask (`SUB_0`..`SUB_4`).
    #[must_use]
    pub const fn main_reply_sender(self, port: u8) -> Address {
        Address(Address::main(port).0 | self.sub_mask())
    }

    /// Attaches or replugs a main device on this port. Clears any previous
    /// child sockets and gun mode, bumps `generation`, and enforces
    /// reset-on-replug ([`SlotLifecycle::Waiting`]).
    pub const fn attach_main(&mut self) {
        self.main_state = SlotLifecycle::Waiting;
        self.sub_states = [SlotLifecycle::Empty; SUB_SLOT_COUNT];
        self.gun_mode = false;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Detaches the main device and all attached sub-devices on this port.
    /// Returns `true` if a device was previously attached.
    pub const fn detach_main(&mut self) -> bool {
        if !self.has_main() {
            return false;
        }
        self.main_state = SlotLifecycle::Empty;
        self.sub_states = [SlotLifecycle::Empty; SUB_SLOT_COUNT];
        self.gun_mode = false;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// Attaches or replugs a sub-device in `socket` (`0..5`). Requires an
    /// attached main device. Enforces reset-on-replug
    /// ([`SlotLifecycle::Waiting`]).
    pub const fn attach_sub(&mut self, socket: u8) -> bool {
        if socket >= 5 || !self.has_main() {
            return false;
        }
        self.sub_states[socket as usize] = SlotLifecycle::Waiting;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// Detaches a sub-device from `socket` (`0..5`). Returns `true` if a
    /// sub-device was previously present in that socket.
    pub const fn detach_sub(&mut self, socket: u8) -> bool {
        if socket >= 5 {
            return false;
        }
        let idx = socket as usize;
        if !self.sub_states[idx].is_attached() {
            return false;
        }
        self.sub_states[idx] = SlotLifecycle::Empty;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// Applies a Maple port reset: clears gun mode and resets every attached
    /// main device and sub-device to [`SlotLifecycle::Waiting`].
    pub const fn port_reset(&mut self) {
        self.gun_mode = false;
        if self.main_state.is_attached() {
            self.main_state = SlotLifecycle::Waiting;
        }
        let mut idx = 0;
        while idx < SUB_SLOT_COUNT {
            if self.sub_states[idx].is_attached() {
                self.sub_states[idx] = SlotLifecycle::Waiting;
            }
            idx += 1;
        }
    }

    /// Grants or releases the light-gun signal line on this port. Returns
    /// `false` if enabling gun mode on an empty port.
    pub const fn set_gun_mode(&mut self, active: bool) -> bool {
        if active && !self.has_main() {
            return false;
        }
        self.gun_mode = active;
        true
    }
}

/// Deterministic `Pod` Maple port and expansion-socket topology for all four
/// Dreamcast ports (A–D).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PortTopology {
    ports: [PortSlot; PORT_COUNT],
}

pod_struct!(PortTopology {
    1 => ports: [PortSlot; PORT_COUNT],
});

impl PortTopology {
    /// Creates a topology with all four ports empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ports: [PortSlot::empty(); PORT_COUNT],
        }
    }

    /// Validates cross-field invariants on snapshot load (`ADR-0003` §2.2).
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        let mut idx = 0;
        while idx < PORT_COUNT {
            if !self.ports[idx].is_valid() {
                return false;
            }
            idx += 1;
        }
        true
    }

    /// Restores a topology from a decoded `Pod` state snapshot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any port violates topology
    /// invariants (for example sub-devices or gun mode on an empty port).
    pub fn from_state(state: &Self) -> Result<Self, StateError> {
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(*state)
    }

    /// Returns a shared view of `port` (`0..4`).
    #[must_use]
    pub const fn port(&self, port: u8) -> Option<&PortSlot> {
        if port < 4 {
            Some(&self.ports[port as usize])
        } else {
            None
        }
    }

    /// Returns a mutable view of `port` (`0..4`).
    pub const fn port_mut(&mut self, port: u8) -> Option<&mut PortSlot> {
        if port < 4 {
            Some(&mut self.ports[port as usize])
        } else {
            None
        }
    }

    /// 4-bit mask of ports (`0..4`) with an attached main device.
    #[must_use]
    pub const fn occupied_ports(&self) -> u8 {
        let mut mask = 0u8;
        let mut idx = 0;
        while idx < PORT_COUNT {
            if self.ports[idx].has_main() {
                mask |= 1 << idx;
            }
            idx += 1;
        }
        mask
    }

    /// 5-bit expansion-socket presence mask (`SUB_0`..`SUB_4`) for `port`.
    #[must_use]
    pub const fn sub_mask(&self, port: u8) -> u8 {
        if port < 4 {
            self.ports[port as usize].sub_mask()
        } else {
            0
        }
    }

    /// Attaches or replugs a main device on `port` (`0..4`).
    pub const fn attach_main(&mut self, port: u8) -> bool {
        if port >= 4 {
            return false;
        }
        self.ports[port as usize].attach_main();
        true
    }

    /// Detaches the main device and its sub-devices from `port` (`0..4`).
    pub const fn detach_main(&mut self, port: u8) -> bool {
        if port >= 4 {
            return false;
        }
        self.ports[port as usize].detach_main()
    }

    /// Attaches or replugs a sub-device in `socket` (`0..5`) of `port` (`0..4`).
    pub const fn attach_sub(&mut self, port: u8, socket: u8) -> bool {
        if port >= 4 {
            return false;
        }
        self.ports[port as usize].attach_sub(socket)
    }

    /// Detaches the sub-device in `socket` (`0..5`) of `port` (`0..4`).
    pub const fn detach_sub(&mut self, port: u8, socket: u8) -> bool {
        if port >= 4 {
            return false;
        }
        self.ports[port as usize].detach_sub(socket)
    }

    /// Resets `port` (`0..4`) to [`SlotLifecycle::Waiting`] on all attached slots.
    pub const fn port_reset(&mut self, port: u8) -> bool {
        if port >= 4 {
            return false;
        }
        self.ports[port as usize].port_reset();
        true
    }

    /// Resets all four ports.
    pub const fn reset_all(&mut self) {
        let mut idx = 0;
        while idx < PORT_COUNT {
            self.ports[idx].port_reset();
            idx += 1;
        }
    }

    /// Applies non-frame DMA table entry patterns (`Reset`, `LightGun`,
    /// `LightGunReturn`, `Nop`) to the addressed port and returns the decoded
    /// [`TablePattern`].
    pub const fn apply_table_pattern(&mut self, entry: TableEntry) -> TablePattern {
        let port = entry.port() as usize;
        let pattern = entry.pattern();
        match pattern {
            TablePattern::Reset => self.ports[port].port_reset(),
            TablePattern::LightGun => {
                let _ = self.ports[port].set_gun_mode(true);
            }
            TablePattern::LightGunReturn => {
                let _ = self.ports[port].set_gun_mode(false);
            }
            TablePattern::Normal | TablePattern::Nop | TablePattern::Undefined(_) => {}
        }
        pattern
    }

    /// Routes a frame targeting a main device (`Address::is_main()`), updating
    /// slot lifecycle and stamping the live `SUB_0`..`SUB_4` presence bitmask
    /// into the reply header's `sender` address.
    pub fn route_main<D: Device>(
        &mut self,
        header: Header,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        device: Option<&mut D>,
    ) -> (Header, Reply) {
        let port = header.recipient.port();
        if !header.recipient.is_main() {
            return no_response(header);
        }
        let slot = &mut self.ports[usize::from(port)];
        if slot.gun_mode {
            return no_response(header);
        }
        let Some(dev) = device else {
            return no_response(header);
        };
        if !can_accept(slot.main_state, header.command) {
            return no_response(header);
        }
        let reply = dev.request(header.command, payload, out);
        if reply.command == Command::NoResponse {
            return no_response(header);
        }
        advance_lifecycle(&mut slot.main_state, header.command, reply.command);
        let reply_header = Header {
            command: reply.command.to_byte(),
            recipient: Address::host(port),
            sender: slot.main_reply_sender(port),
            words: reply.words,
        };
        (reply_header, reply)
    }

    /// Routes a frame targeting a single expansion socket
    /// (`Address::socket_index() == Some(socket)`), updating slot lifecycle.
    pub fn route_sub<D: Device>(
        &mut self,
        header: Header,
        payload: &[u32],
        out: &mut [u32; MAX_PAYLOAD_WORDS],
        device: Option<&mut D>,
    ) -> (Header, Reply) {
        let port = header.recipient.port();
        let Some(socket) = header.recipient.socket_index() else {
            return no_response(header);
        };
        let slot = &mut self.ports[usize::from(port)];
        if !slot.has_main() || slot.gun_mode {
            return no_response(header);
        }
        let Some(dev) = device else {
            return no_response(header);
        };
        let sub_state = &mut slot.sub_states[usize::from(socket)];
        if !can_accept(*sub_state, header.command) {
            return no_response(header);
        }
        let reply = dev.request(header.command, payload, out);
        if reply.command == Command::NoResponse {
            return no_response(header);
        }
        advance_lifecycle(sub_state, header.command, reply.command);
        let reply_header = Header {
            command: reply.command.to_byte(),
            recipient: Address::host(port),
            sender: Address::socket(port, socket),
            words: reply.words,
        };
        (reply_header, reply)
    }
}

/// Builds a `DeviceRequest` header addressing the main device on `port`.
#[must_use]
pub const fn scan_port_header(port: u8) -> Header {
    Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::main(port),
        sender: Address::host(port),
        words: 0,
    }
}

/// Builds a `DeviceRequest` header addressing `socket` (`0..5`) on `port`.
#[must_use]
pub const fn scan_sub_header(port: u8, socket: u8) -> Header {
    Header {
        command: Command::DeviceRequest.to_byte(),
        recipient: Address::socket(port, socket),
        sender: Address::host(port),
        words: 0,
    }
}

const fn no_response(request: Header) -> (Header, Reply) {
    (
        Header {
            command: Command::NoResponse.to_byte(),
            recipient: request.sender,
            sender: request.recipient,
            words: 0,
        },
        Reply::NONE,
    )
}

const fn can_accept(state: SlotLifecycle, raw_command: u8) -> bool {
    match state {
        SlotLifecycle::Empty | SlotLifecycle::Killed => false,
        SlotLifecycle::Waiting => matches!(
            Command::from_byte(raw_command),
            Some(Command::DeviceRequest)
        ),
        SlotLifecycle::Ready => true,
    }
}

const fn advance_lifecycle(state: &mut SlotLifecycle, raw_command: u8, reply_command: Command) {
    match (Command::from_byte(raw_command), reply_command) {
        (Some(Command::DeviceRequest), Command::DeviceStatus) => {
            *state = SlotLifecycle::Ready;
        }
        (Some(Command::DeviceReset), Command::DeviceReply) => {
            *state = SlotLifecycle::Waiting;
        }
        (Some(Command::DeviceKill), Command::DeviceReply) => {
            *state = SlotLifecycle::Killed;
        }
        _ => {}
    }
}
