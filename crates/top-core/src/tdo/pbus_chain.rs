// SPDX-License-Identifier: MPL-2.0
//! Control Port link and the standard 16-bit pad (PBUS spec §§1–5).
//!
//! 1. A slow `Load` pulse latches pad buttons and the preceding outgoing audio
//!    command. Connected pads shift in slot order, most significant bit
//!    first, followed by pull-up bits. Empty host slots have no wire length.
//! 2. A MADAM beat unloads the old word and starts shifting the next one.
//!    The initial beat uses the baseline pull-up sludge word. Completion can
//!    precede the last bit.
//! 3. Each outgoing word clocks least significant bit first. The last two
//!    bits reach the nearest pad and preceding pairs reach downstream pads.
//!
//! Timing uses the approximate FZ-1 load and fast clock intervals on the fixed
//! 25 MHz grid. Exact clock behavior remains U-1070. Audio routing is latched;
//! the analog headphone path is U-1076.
//!
//! References: `pbus.rs:116–177,301–383,410–425`, ADR-0026 D4–D6.

use top_state::{Pod, StateError};

/// Board control-port state chunk at path `[6, 0, 0, 0]`.
pub const PBUS_CHUNK: [u8; 4] = *b"TPBS";
/// Version of the control-port state chunk.
pub const PBUS_VERSION: u16 = 1;
/// Number of standard pads supported by the retail chain.
pub const PBUS_SLOTS: usize = 8;

const PAD_ID: u16 = 0x8000;
const BUTTONS: u16 = 0x1FFC;
const WORD_BITS: u8 = 32;
const PAD_BITS: u8 = 16;
const LOAD_CLOCKS: u64 = 25_000;
const BIT_CLOCKS: u64 = 318;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    Idle = 0,
    Load = 1,
    Shift = 2,
}

/// Savestate continuation of the PBUS wire and attached standard pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TdoPbusState {
    #[id(1)]
    connected: u8,
    #[id(2)]
    buttons: [u16; PBUS_SLOTS],
    #[id(3)]
    latched_slots: u8,
    #[id(4)]
    packets: [u16; PBUS_SLOTS],
    #[id(5)]
    audio: [u8; PBUS_SLOTS],
    #[id(6)]
    incoming_bit: u8,
    #[id(7)]
    outgoing: u16,
    #[id(8)]
    shift_word: u32,
    #[id(9)]
    shifted: u8,
    #[id(10)]
    phase: Phase,
    #[id(11)]
    next_edge: Option<u64>,
    #[id(12)]
    frame_open: bool,
}

impl TdoPbusState {
    pub(super) const fn power_on() -> Self {
        Self {
            connected: 1,
            buttons: [0; PBUS_SLOTS],
            latched_slots: 0,
            packets: [u16::MAX; PBUS_SLOTS],
            audio: [0; PBUS_SLOTS],
            incoming_bit: 0,
            outgoing: 0,
            shift_word: u32::MAX,
            shifted: 0,
            phase: Phase::Idle,
            next_edge: None,
            frame_open: false,
        }
    }

    pub(super) fn set_pad(&mut self, slot: u8, host: Option<u16>) -> bool {
        let Some(buttons) = self.buttons.get_mut(usize::from(slot)) else {
            return false;
        };
        let bit = 1 << slot;
        if let Some(pressed) = host {
            *buttons = pad_buttons(pressed);
            self.connected |= bit;
        } else {
            *buttons = 0;
            self.connected &= !bit;
        }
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

    pub(super) const fn frame_open(&self) -> bool {
        self.frame_open
    }

    pub(super) fn close_frame(&mut self) {
        self.frame_open = false;
    }

    pub(super) fn reset_link(&mut self) {
        let connected = self.connected;
        let buttons = self.buttons;
        *self = Self::power_on();
        self.connected = connected;
        self.buttons = buttons;
    }

    /// Unload the previous wire word and start `Load` or the next fast shift.
    pub(super) fn exchange_word(&mut self, at: u64, clock: u64, send: u32, complete: bool) -> u32 {
        let first = !self.frame_open;
        let receive = if first { u32::MAX } else { self.shift_word };
        self.shift_word = send.reverse_bits();
        self.frame_open = !complete;
        self.phase = if first { Phase::Load } else { Phase::Shift };
        self.next_edge = Some(at + clock * if first { LOAD_CLOCKS } else { BIT_CLOCKS });
        receive
    }

    pub(super) fn advance(&mut self, at: u64, clock: u64) {
        if self.next_edge != Some(at) {
            return;
        }
        if self.phase == Phase::Load {
            self.load_pads();
            self.phase = Phase::Shift;
        } else {
            self.shift_bit();
        }
        self.next_edge = (self.phase != Phase::Idle).then_some(at + clock * BIT_CLOCKS);
    }

    fn load_pads(&mut self) {
        let mut commands = self.outgoing;
        self.packets.fill(u16::MAX);
        let mut packet = 0;
        for (slot, &buttons) in self.buttons.iter().enumerate() {
            let bit = 1 << slot;
            let mut audio = 0;
            if self.latched_slots & bit != 0 {
                audio = commands.to_le_bytes()[0] & 3;
                commands >>= 2;
            }
            if self.connected & bit != 0 {
                self.packets[packet] = PAD_ID | buttons;
                packet += 1;
            } else {
                audio = 0;
            }
            self.audio[slot] = audio;
        }
        self.latched_slots = self.connected;
        self.incoming_bit = 0;
        self.outgoing = 0;
    }

    fn shift_bit(&mut self) {
        let incoming = self
            .packets
            .get(usize::from(self.incoming_bit / PAD_BITS))
            .is_none_or(|word| word & (0x8000 >> (self.incoming_bit % PAD_BITS)) != 0);
        self.incoming_bit = (self.incoming_bit + 1).min(PAD_BITS * 8);
        self.outgoing = (self.outgoing << 1) | u16::from(self.shift_word >> 31 != 0);
        self.shift_word = (self.shift_word << 1) | u32::from(incoming);
        self.shifted += 1;
        if self.shifted == WORD_BITS {
            self.shifted = 0;
            self.phase = Phase::Idle;
        }
    }

    pub(super) fn validate(&self) -> Result<(), StateError> {
        let phase_valid = match self.phase {
            Phase::Idle => self.next_edge.is_none() && self.shifted == 0,
            Phase::Load => self.next_edge.is_some() && self.shifted == 0,
            Phase::Shift => self.next_edge.is_some() && self.shifted < WORD_BITS,
        };
        if !phase_valid
            || self.incoming_bit > PAD_BITS * 8
            || (self.incoming_bit < PAD_BITS * 8 && self.incoming_bit % WORD_BITS != self.shifted)
        {
            return Err(StateError::InvalidScalar);
        }
        let pads = self.latched_slots.count_ones() as usize;
        for slot in 0..PBUS_SLOTS {
            let packet = self.packets[slot];
            if (slot < pads && packet & !BUTTONS != PAD_ID)
                || (slot >= pads && packet != u16::MAX)
                || self.buttons[slot] & !BUTTONS != 0
                || (self.connected & (1 << slot) == 0 && self.buttons[slot] != 0)
                || self.audio[slot] > 3
                || (self.latched_slots & (1 << slot) == 0 && self.audio[slot] != 0)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    pub(super) fn validate_cut(&self, cut: u64, clock: u64) -> Result<(), StateError> {
        let window = if self.phase == Phase::Load {
            LOAD_CLOCKS
        } else {
            BIT_CLOCKS
        };
        if self
            .next_edge
            .is_some_and(|edge| edge < cut || edge - cut > clock * window)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Map host `RetroPad` positions (B, Y, Select, Start, Up, Down, Left, Right,
/// A, X, L, R) onto the 3DO wire. Face buttons Y/B/A are A/B/C; Select and
/// Start are Stop and Play. Both shoulders map directly.
fn pad_buttons(pressed: u16) -> u16 {
    const MAP: [u16; 12] = [
        1 << 7,
        1 << 8,
        1 << 4,
        1 << 5,
        1 << 11,
        1 << 12,
        1 << 9,
        1 << 10,
        1 << 6,
        0,
        1 << 2,
        1 << 3,
    ];
    MAP.into_iter().enumerate().fold(0, |packet, (bit, wire)| {
        if pressed & (1 << bit) != 0 {
            packet | wire
        } else {
            packet
        }
    })
}

#[cfg(test)]
mod tests;
