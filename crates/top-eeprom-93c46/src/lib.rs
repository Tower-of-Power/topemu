// SPDX-License-Identifier: MPL-2.0
//! # 93C46 Microwire serial EEPROM
//!
//! ## Overview and pin map
//!
//! A 1024-bit array organised as 128 bytes (Dash) or 64 words (CPS-2).
//! The board supplies elapsed time in its own ticks and persists 128 bytes
//! in address order, high byte first for words. CS selects, rising SK
//! samples DI, DO is pulled high when undriven. Protocol confidence:
//! official for the Microchip 93C46 profile \[1], single-source for the
//! population and wiring \[2,3].
//!
//! ## Instruction map
//!
//! Ignore leading zeros. Receive a start one, two opcode bits and seven
//! (×8) or six (×16) address bits, all MSB first. X means don't care.
//!
//! ```text
//! opcode  address   command   payload
//! 10      A         READ      dummy zero, then 8/16 bits out
//! 01      A         WRITE     8/16 bits in
//! 11      A         ERASE     one cell
//! 00      11X...    EWEN      enable writes
//! 00      00X...    EWDS      disable writes
//! 00      01X...    WRAL      8/16 bits in, all cells
//! 00      10X...    ERAL      erase all
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. The last READ address edge produces the dummy zero. Subsequent edges
//!    shift data, advancing to the next cell and wrapping without another
//!    dummy. Sampling DO alone never advances the command.
//! 2. Power up write disabled. EWEN survives deselection until EWDS or
//!    power-off. A falling CS abandons a partial command. While protected,
//!    ignore all four modifications. Erase sets every selected bit to one.
//! 3. Use the 5 V 93C profile \[1,2]. The final address (erase) or payload
//!    (write) edge starts programming. Keep the pending operation separate
//!    from durable bytes until its deadline. Ignore clocks during busy.
//!    After reselect, DO is low until completion and high when ready.
//!    A new CS cycle ends polling. No host time or poll count is involved.
//! 4. A board chooses durations separately for each operation. Persist
//!    array bytes only at the NVRAM boundary. Snapshots also retain the
//!    pins, shifter, write protection, operation and absolute deadline.
//!
//! ## Known unknowns
//!
//! U-5642 tracks site selection, sequential read and actual part timings.
//! Use the generic sequential read profile pending measurements. Do not
//! carry over cartridge-specific read termination or strobe decoding.
//!
//! ## References
//!
//! - \[1] Microchip, 93AA46A/B/C, 93LC46A/B/C, 93C46A/B/C, DS20001749K,
//!   instruction sets and functional description §§2–3.
//!   <https://ww1.microchip.com/downloads/en/DeviceDoc/20001749K.pdf>
//! - \[2] `TopEmu` 88e33b612, crates/top-cart/src/microwire.rs:27–76,186–187.
//! - \[3] `TopEmu` 5d041a182, docs/research/cps1/README.md:168–174 and
//!   docs/research/cps2/README.md:161–188.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_enum, pod_struct};

#[cfg(test)]
mod tests;

/// Pin ORG, fixed at construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Organization {
    X8 = 0,
    X16 = 1,
}
pod_enum!(Organization: u8 { X8 = 0, X16 = 1 });

impl Organization {
    const fn address_bits(self) -> u8 {
        match self {
            Self::X8 => 7,
            Self::X16 => 6,
        }
    }

    const fn data_bits(self) -> u8 {
        match self {
            Self::X8 => 8,
            Self::X16 => 16,
        }
    }

    const fn mask(self) -> u8 {
        (1 << self.address_bits()) - 1
    }
}

/// Durations in the same board ticks as the pin timestamps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub write: u64,
    pub erase: u64,
    pub write_all: u64,
    pub erase_all: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Phase {
    Start = 0,
    Header = 1,
    Payload = 2,
    Read = 3,
    Hold = 4,
    Poll = 5,
    Deselected = 6,
}
pod_enum!(Phase: u8 { Start = 0, Header = 1, Payload = 2, Read = 3, Hold = 4, Poll = 5, Deselected = 6 });

/// Command logic. The durable array is a separate memory block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    org: Organization,
    phase: Phase,
    clock: bool,
    enabled: bool,
    address: u8,
    bits: u8,
    shift: u16,
    all: bool,
    deadline: Option<u64>,
}

pod_struct!(State {
    1 => org: Organization,
    2 => phase: Phase,
    3 => clock: bool,
    4 => enabled: bool,
    5 => address: u8 => 0..128,
    6 => bits: u8 => 0..17,
    7 => shift: u16,
    8 => all: bool,
    9 => deadline: Option<u64>,
});

impl State {
    #[must_use]
    pub const fn reset(org: Organization) -> Self {
        Self {
            org,
            phase: Phase::Deselected,
            clock: false,
            enabled: false,
            address: 0,
            bits: 0,
            shift: 0,
            all: false,
            deadline: None,
        }
    }

    fn valid(self) -> bool {
        if self.address > self.org.mask() {
            return false;
        }
        let busy = self.deadline.is_some();
        if busy
            && (!self.enabled
                || !matches!(self.phase, Phase::Deselected | Phase::Hold | Phase::Poll))
        {
            return false;
        }
        let width = self.org.data_bits();
        match self.phase {
            Phase::Deselected | Phase::Start | Phase::Hold | Phase::Poll => {
                self.bits == 0 && (width == 16 || self.shift <= 255)
            }
            Phase::Read => self.bits <= width && !self.all && (width == 16 || self.shift <= 255),
            Phase::Payload => self.bits < width && self.shift >> self.bits == 0,
            Phase::Header => {
                self.bits < 2 + self.org.address_bits() && self.shift >> self.bits == 0
            }
        }
    }
}

pub struct Eeprom93c46 {
    state: State,
    org: Organization,
    timing: Timing,
    array: MemBlock,
}

impl Eeprom93c46 {
    /// Supply the persisted image or an erased array. Board identity binds timing.
    #[must_use]
    pub fn new(id: MemId, org: Organization, timing: Timing, bytes: &[u8; 128]) -> Self {
        let mut array = MemBlock::new(id, MemClass::Durable, 128);
        let written = array.write(0, bytes);
        debug_assert!(written);
        Self {
            state: State::reset(org),
            org,
            timing,
            array,
        }
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.array.bytes()
    }

    #[must_use]
    pub const fn busy_until(&self) -> Option<u64> {
        self.state.deadline
    }

    /// Complete a due operation before sampling pins at this timestamp.
    pub fn advance(&mut self, now: u64) {
        let state = &mut self.state;
        if state.deadline.is_none_or(|end| now < end) {
            return;
        }
        state.deadline = None;
        let range = if state.all {
            0..=self.org.mask()
        } else {
            state.address..=state.address
        };
        for cell in range {
            let index = usize::from(cell);
            let written = match self.org {
                Organization::X8 => self.array.set(index, state.shift.to_le_bytes()[0]),
                Organization::X16 => self.array.set16w(index, state.shift),
            };
            debug_assert!(written);
        }
    }

    /// Sample DO without generating a clock. Advance to the sample time first.
    #[must_use]
    pub fn data_out(&self) -> bool {
        let state = &self.state;
        if state.phase == Phase::Deselected {
            return true;
        }
        if state.deadline.is_some() {
            return false;
        }
        if state.phase == Phase::Read {
            return state.bits != 0
                && state.shift & (1 << (self.org.data_bits() - state.bits)) != 0;
        }
        true
    }

    /// Apply simultaneous pin levels at monotonically increasing board times.
    pub fn drive(&mut self, now: u64, cs: bool, sk: bool, di: bool) {
        self.advance(now);
        let state = &mut self.state;
        let rising = !state.clock && sk;
        state.clock = sk;
        if cs == (state.phase == Phase::Deselected) {
            state.bits = 0;
            state.phase = if !cs {
                Phase::Deselected
            } else if state.deadline.is_some() {
                Phase::Poll
            } else {
                Phase::Start
            };
            if state.deadline.is_none() {
                state.shift = 0;
                state.all = false;
            }
        }
        if cs && rising && state.deadline.is_none() {
            self.clock_in(now, di);
        }
    }

    fn clock_in(&mut self, now: u64, di: bool) {
        let state = &mut self.state;
        match state.phase {
            Phase::Start if di => {
                state.shift = 0;
                state.phase = Phase::Header;
            }
            Phase::Header | Phase::Payload => {
                state.shift = (state.shift << 1) | u16::from(di);
                state.bits += 1;
                if state.phase == Phase::Header && state.bits == 2 + self.org.address_bits() {
                    self.decode(now);
                } else if state.phase == Phase::Payload && state.bits == self.org.data_bits() {
                    self.program(now, false);
                }
            }
            Phase::Read => {
                if state.bits == self.org.data_bits() {
                    state.address = (state.address + 1) & self.org.mask();
                    state.bits = 0;
                }
                if state.bits == 0 {
                    let i = usize::from(state.address);
                    let bytes = self.array.bytes();
                    state.shift = match self.org {
                        Organization::X8 => u16::from(bytes[i]),
                        Organization::X16 => u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]]),
                    };
                }
                state.bits += 1;
            }
            Phase::Deselected | Phase::Start | Phase::Hold | Phase::Poll => {}
        }
    }

    fn decode(&mut self, now: u64) {
        let state = &mut self.state;
        let width = self.org.address_bits();
        let opcode = state.shift >> width;
        state.address = state.shift.to_le_bytes()[0] & self.org.mask();
        state.shift = 0;
        state.bits = 0;
        state.all = opcode == 0;
        let sub = state.address >> (width - 2);
        match (opcode, sub) {
            (2, _) => state.phase = Phase::Read,
            (1, _) | (0, 1) => state.phase = Phase::Payload,
            (3, _) | (0, 2) => self.program(now, true),
            _ => {
                state.enabled = sub == 3;
                state.phase = Phase::Hold;
            }
        }
    }

    fn program(&mut self, now: u64, erase: bool) {
        let state = &mut self.state;
        state.bits = 0;
        state.phase = Phase::Hold;
        if !state.enabled {
            return;
        }
        if erase {
            state.shift = u16::MAX >> (16 - self.org.data_bits());
        }
        let delay = match (state.all, erase) {
            (false, false) => self.timing.write,
            (false, true) => self.timing.erase,
            (true, false) => self.timing.write_all,
            (true, true) => self.timing.erase_all,
        };
        state.deadline = Some(now.saturating_add(delay));
        self.advance(now);
    }
}

impl Stateful for Eeprom93c46 {
    type Scalars = State;
    type Config = Organization;
    const CHUNK: [u8; 4] = *b"E93C";
    const VERSION: u16 = 1;

    fn config(&self) -> &Organization {
        &self.org
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, state: &State) {
        self.state = *state;
    }

    fn validate(state: &State, org: &Organization) -> Result<(), StateError> {
        if state.org == *org && state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.array);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.array);
    }
}
