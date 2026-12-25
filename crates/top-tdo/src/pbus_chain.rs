// SPDX-License-Identifier: MPL-2.0
//! Control Port link (PBUS spec §§1–8).
//!
//! 1. `Load` applies pending host topology, snapshots the input packets, and
//!    transfers output bits using the previous topology. Empty slots have
//!    no wire length. Packets shift MSB first, followed by pull-up bits.
//! 2. A MADAM beat unloads the old word and starts shifting the next one.
//!    The initial beat uses the baseline pull-up sludge word. Completion can
//!    precede the last bit.
//! 3. Each outgoing word clocks MSB first. The last bits reach the nearest
//!    pod and the preceding bits reach downstream pods, using each pod's
//!    own output width.
//!
//! The Stage 2 schedule uses a 500 µs Load and 8 µs per bit on the 25 MHz
//! grid. Silicon timing and illegal rewrites remain under U-1070. Host
//! topology changes take effect at `Load` (physical hot-plug is U-1071).
//! The analog headphone path is U-1076.
//!
//! References: `pbus.rs:116–223,301–539`, ADR-0026 D4–D6.

use top_clio::Clio;
use top_state::{Pod, StateError};
use top_time::TdoTimebase;

use devices::{Device, HostSlot, MAX_OUT_BITS, PACKET_BYTES};
#[doc(hidden)]
pub use gun::GunLatch;
use gun::{Beam, GunTiming};

pub use devices::TdoController;

mod devices;
mod gun;

/// Board control-port state chunk at path `[6, 0, 0, 0]`.
pub const PBUS_CHUNK: [u8; 4] = *b"TPBS";
/// Version of the control-port state chunk.
pub const PBUS_VERSION: u16 = 2;
/// Number of host slots supported by the retail chain.
pub const PBUS_SLOTS: usize = 8;

const WORD_BITS: u8 = 32;
const MAX_IN_BITS: u16 = 576; // Eight 72-bit flightsticks.
const OUT_WORDS: usize = PBUS_SLOTS * MAX_OUT_BITS / 32;
#[doc(hidden)]
pub const LOAD_CLOCKS: u64 = 12_500;
#[doc(hidden)]
pub const BIT_CLOCKS: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
#[doc(hidden)]
pub enum Phase {
    Idle = 0,
    Load = 1,
    Shift = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[doc(hidden)]
pub struct LatchedSlot {
    #[id(1)]
    device: Device,
    #[id(2)]
    #[doc(hidden)]
    pub packet: [u8; PACKET_BYTES],
    #[id(3)]
    #[doc(hidden)]
    pub command: u32,
    #[id(4)]
    #[doc(hidden)]
    pub gun: GunLatch,
}

impl LatchedSlot {
    const EMPTY: Self = Self {
        device: Device::Empty,
        packet: [0xFF; PACKET_BYTES],
        command: 0,
        gun: GunLatch::CLEAR,
    };

    fn valid(self, timing: GunTiming) -> bool {
        self.device.valid_packet(self.packet, timing)
            && self.command < (1 << self.device.output_bits())
            && if self.device == Device::Gun {
                self.gun.valid(timing)
            } else {
                self.gun == GunLatch::CLEAR
            }
    }
}

/// Savestate continuation of the PBUS wire and attached devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[retired(1, 2, 3, 4, 5, 6, 7)]
pub struct TdoPbusState {
    #[id(8)]
    shift_word: u32,
    #[id(9)]
    #[doc(hidden)]
    pub shifted: u8,
    #[id(10)]
    #[doc(hidden)]
    pub phase: Phase,
    #[id(11)]
    #[doc(hidden)]
    pub next_edge: Option<u64>,
    #[id(12)]
    frame_open: bool,
    #[id(13)]
    host: [HostSlot; PBUS_SLOTS],
    #[id(14)]
    #[doc(hidden)]
    pub latched: [LatchedSlot; PBUS_SLOTS],
    #[id(15)]
    #[doc(hidden)]
    pub incoming_bit: u16,
    #[id(16)]
    outgoing: [u32; OUT_WORDS],
}

impl TdoPbusState {
    #[must_use]
    pub const fn power_on() -> Self {
        let mut host = [HostSlot::EMPTY; PBUS_SLOTS];
        host[0] = HostSlot::PAD;
        Self {
            host,
            latched: [LatchedSlot::EMPTY; PBUS_SLOTS],
            incoming_bit: 0,
            outgoing: [0; OUT_WORDS],
            shift_word: u32::MAX,
            shifted: 0,
            phase: Phase::Idle,
            next_edge: None,
            frame_open: false,
        }
    }

    pub fn set_controller(
        &mut self,
        slot: u8,
        host: Option<TdoController>,
        timebase: TdoTimebase,
    ) -> bool {
        let Some(pending) = self.host.get_mut(usize::from(slot)) else {
            return false;
        };
        pending.set(host, GunTiming::new(timebase));
        true
    }

    /// Next `Load` or serial bit edge, if the link is active.
    #[must_use]
    pub const fn next_edge(&self) -> Option<u64> {
        self.next_edge
    }

    /// Bits clocked in the currently shifting word.
    #[must_use]
    pub const fn bits_shifted(&self) -> u8 {
        self.shifted
    }

    /// Most recent command latched by a connected device, such as a pad's
    /// headphone route or a gun's LEDs. An empty or invalid slot returns `None`.
    #[must_use]
    pub fn output_command(&self, slot: u8) -> Option<u32> {
        let slot = self.latched.as_slice().get(usize::from(slot))?;
        (slot.device != Device::Empty).then_some(slot.command)
    }

    /// Incoming bit index within the currently latched chain.
    #[must_use]
    pub const fn incoming_bit_index(&self) -> u16 {
        self.incoming_bit
    }

    /// The current mixed transmit/receive word and raw outgoing history.
    #[must_use]
    pub const fn peek_wire(&self) -> (u32, &[u32; OUT_WORDS]) {
        (self.shift_word, &self.outgoing)
    }

    /// Whether the next serial edge is the device `Load` pulse.
    #[must_use]
    pub fn load_pending(&self) -> bool {
        self.phase == Phase::Load
    }

    /// Current host input encoded as a preview packet. The light-gun
    /// optical hit is determined only by the actual `Load` and beam timing.
    /// Returns device code, valid packet length and the padded packet.
    #[must_use]
    pub fn peek_live_packet(&self, slot: usize) -> Option<(u8, usize, [u8; PACKET_BYTES])> {
        let mut host = *self.host.as_slice().get(slot)?;
        Some((
            host.device as u8,
            host.device.input_bytes(),
            host.load(None),
        ))
    }

    /// Latched device code, valid packet length and padded input packet.
    #[must_use]
    pub fn peek_latched_packet(&self, slot: usize) -> Option<(u8, usize, [u8; PACKET_BYTES])> {
        let slot = self.latched.as_slice().get(slot)?;
        Some((slot.device as u8, slot.device.input_bytes(), slot.packet))
    }

    /// Pending aim target, armed target, and captured hit in gun counter units.
    #[must_use]
    pub fn peek_gun_counters(&self, slot: usize) -> Option<[Option<u32>; 3]> {
        let host = self.host.as_slice().get(slot)?;
        let latched = self.latched.as_slice().get(slot)?;
        Some([host.gun_target, latched.gun.armed, latched.gun.hit])
    }

    #[must_use]
    pub const fn frame_open(&self) -> bool {
        self.frame_open
    }

    pub fn close_frame(&mut self) {
        self.frame_open = false;
    }

    pub fn reset_link(&mut self) {
        let host = self.host;
        *self = Self::power_on();
        self.host = host;
    }

    #[must_use]
    pub fn armed_guns(&self) -> bool {
        self.latched.iter().any(|slot| slot.gun.armed.is_some())
    }

    /// Pending edge that latches the devices, the only one that can arm a gun.
    /// It is known [`LOAD_CLOCKS`] ahead.
    #[must_use]
    pub fn pending_load(&self) -> Option<u64> {
        self.next_edge.filter(|_| self.phase == Phase::Load)
    }

    #[must_use]
    pub fn next_beam_edge(
        &self,
        clio: &Clio,
        dot_epoch: u64,
        timebase: TdoTimebase,
    ) -> Option<u64> {
        if !self.armed_guns() {
            return None;
        }
        let beam = Beam::new(clio, dot_epoch, u64::from(timebase.dot()));
        let timing = GunTiming::new(timebase);
        self.latched
            .iter()
            .filter_map(|slot| slot.gun.armed)
            .map(|counter| beam.next(timing.dot(counter)))
            .min()
    }

    pub fn capture_beam(&mut self, clio: &Clio, timebase: TdoTimebase) {
        if !self.armed_guns() {
            return;
        }
        let beam = Beam::new(clio, 0, u64::from(timebase.dot()));
        let timing = GunTiming::new(timebase);
        for slot in &mut self.latched {
            if slot
                .gun
                .armed
                .is_some_and(|counter| beam.at(timing.dot(counter)))
            {
                slot.gun.hit = slot.gun.armed.take();
            }
        }
    }

    /// Unload the previous wire word and start `Load` or the next fast shift.
    pub fn exchange_word(&mut self, at: u64, clock: u64, send: u32, complete: bool) -> u32 {
        let first = !self.frame_open;
        let receive = if first { u32::MAX } else { self.shift_word };
        self.shift_word = send;
        self.frame_open = !complete;
        self.phase = if first { Phase::Load } else { Phase::Shift };
        self.next_edge =
            Some(at.saturating_add(clock * if first { LOAD_CLOCKS } else { BIT_CLOCKS }));
        receive
    }

    pub fn advance(&mut self, at: u64, clock: u64) {
        if self.next_edge != Some(at) {
            return;
        }
        if self.phase == Phase::Load {
            self.load_devices();
            self.phase = Phase::Shift;
        } else {
            self.shift_bit();
        }
        self.next_edge =
            (self.phase != Phase::Idle).then_some(at.saturating_add(clock * BIT_CLOCKS));
    }

    fn load_devices(&mut self) {
        let mut offset = 0;
        for (latched, host) in self.latched.iter_mut().zip(&mut self.host) {
            let width = latched.device.output_bits();
            let same_device = latched.device == host.device;
            let command = if same_device && width != 0 {
                command_at(&self.outgoing, offset, width)
            } else {
                0
            };
            offset += width;
            let hit = if same_device && host.gun_target.is_some() {
                latched.gun.hit
            } else {
                None
            };
            *latched = LatchedSlot {
                device: host.device,
                packet: host.load(hit),
                command,
                gun: GunLatch {
                    armed: host.gun_target,
                    hit: None,
                },
            };
        }
        self.incoming_bit = 0;
        self.outgoing = [0; OUT_WORDS];
    }

    fn input_bit(&self) -> bool {
        let mut byte_offset = usize::from(self.incoming_bit / 8);
        for slot in &self.latched {
            let count = slot.device.input_bytes();
            if byte_offset < count {
                return slot.packet[byte_offset] & (0x80 >> (self.incoming_bit % 8)) != 0;
            }
            byte_offset -= count;
        }
        true
    }

    fn shift_bit(&mut self) {
        let incoming = self.input_bit();
        self.incoming_bit = (self.incoming_bit + 1).min(MAX_IN_BITS);
        let mut carry = self.shift_word >> 31;
        for word in &mut self.outgoing {
            let next = *word >> 31;
            *word = (*word << 1) | carry;
            carry = next;
        }
        self.shift_word = (self.shift_word << 1) | u32::from(incoming);
        self.shifted += 1;
        if self.shifted == WORD_BITS {
            self.shifted = 0;
            self.phase = Phase::Idle;
        }
    }

    /// Validate a decoded link against its video profile.
    ///
    /// # Errors
    /// Returns `InvalidScalar` for invalid wire progress, packets, host input
    /// or optical latch state.
    pub fn validate(&self, timebase: TdoTimebase) -> Result<(), StateError> {
        let phase_valid = match self.phase {
            Phase::Idle => self.next_edge.is_none() && self.shifted == 0,
            Phase::Load => self.next_edge.is_some() && self.shifted == 0,
            Phase::Shift => self.next_edge.is_some() && self.shifted < WORD_BITS,
        };
        if !phase_valid
            || self.incoming_bit > MAX_IN_BITS
            || (self.incoming_bit < MAX_IN_BITS
                && self.incoming_bit % u16::from(WORD_BITS) != u16::from(self.shifted))
        {
            return Err(StateError::InvalidScalar);
        }
        let timing = GunTiming::new(timebase);
        for (host, latched) in self.host.iter().zip(&self.latched) {
            if !host.valid()
                || host
                    .gun_target
                    .is_some_and(|counter| !timing.valid(counter))
                || !latched.valid(timing)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    /// Checks the next wire deadline against the restored scheduler cut.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the deadline falls outside the current phase window.
    pub fn validate_cut(&self, serviced: u64, cut: u64, clock: u64) -> Result<(), StateError> {
        let window = if self.phase == Phase::Load {
            LOAD_CLOCKS
        } else {
            BIT_CLOCKS
        };
        if self
            .next_edge
            .is_some_and(|edge| edge < serviced || edge.saturating_sub(cut) > clock * window)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

fn command_at(outgoing: &[u32; OUT_WORDS], offset: usize, width: usize) -> u32 {
    let index = offset / 32;
    let low = u64::from(outgoing[index]);
    let high = u64::from(outgoing.as_slice().get(index + 1).copied().unwrap_or(0));
    let bits = ((high << 32) | low) >> (offset % 32);
    let mask = (1 << width) - 1;
    u32::try_from(bits & mask).unwrap_or(0)
}

#[cfg(test)]
mod tests;
