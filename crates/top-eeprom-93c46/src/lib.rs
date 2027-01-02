// SPDX-License-Identifier: MPL-2.0
//! # 93C46 and 93C56 Microwire serial EEPROMs
//!
//! ## Used in
//!
//! 93C46: CPS-2, System 32, Model 1, NAOMI. 93C56: Psikyo SH-2 boards.
//!
//! ## Overview and pin map
//!
//! The 93C46 is a 1024-bit array organised as 128 bytes (Dash) or 64 words
//! (CPS-2). The 93C56 has 2048 bits, here as 256 bytes only.
//! The board supplies elapsed time in its own ticks and persists the bytes
//! in address order, high byte first for words. CS selects, rising SK
//! samples DI, DO is pulled high when undriven. Protocol confidence:
//! official for the Microchip profiles \[1,4], single-source for the
//! population and wiring \[2,3,5].
//!
//! ## Instruction map
//!
//! Ignore leading zeros. Receive a start one, two opcode bits and seven
//! (×8) or six (×16) address bits, all MSB first. X means don't care.
//! A 93C56 in ×8 takes **nine** address bits. The first one is ignored in
//! the commands that name a cell, and the first two select among the others
//! \[4, table 1-4].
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
//! 5. The two parts save under different chunk tags, `E93C` and `E956`.
//!    The image of one never restores into the other.
//!
//! ## Known unknowns
//!
//! U-5642 tracks site selection, sequential read and actual part timings
//! of the 93C46 and U-6532 those of the 93C56.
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
//! - \[4] Microchip, 93AA56A/B/C, 93LC56A/B/C, 93C56A/B/C, DS21794F, tables
//!   1-2 and 1-4, §§2.1–2.9.
//!   <https://ww1.microchip.com/downloads/en/DeviceDoc/21794F.pdf>
//! - \[5] docs/research/psikyo-sh2/README.md §7.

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
    const fn geometry(self) -> Geometry {
        match self {
            Self::X8 => Geometry {
                address_bits: 7,
                data_bits: 8,
                last: 127,
            },
            Self::X16 => Geometry {
                address_bits: 6,
                data_bits: 16,
                last: 63,
            },
        }
    }
}

/// Marks the 93C56. Pin ORG is low: 256 bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bytes256;

#[derive(Clone, Copy)]
struct Geometry {
    /// Address bits on the wire, ignored ones included.
    address_bits: u8,
    data_bits: u8,
    /// Last cell, also the mask of the address bits that count.
    last: u8,
}

const BYTES_256: Geometry = Geometry {
    address_bits: 9,
    data_bits: 8,
    last: 255,
};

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

/// Command logic of a 93C46. The durable array is a separate memory block.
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

    fn valid(self, part: Geometry) -> bool {
        if self.address > part.last {
            return false;
        }
        let busy = self.deadline.is_some();
        if busy
            && (!self.enabled
                || !matches!(self.phase, Phase::Deselected | Phase::Hold | Phase::Poll))
        {
            return false;
        }
        let width = part.data_bits;
        match self.phase {
            Phase::Deselected | Phase::Start | Phase::Hold | Phase::Poll => {
                self.bits == 0 && (width == 16 || self.shift <= 255)
            }
            Phase::Read => self.bits <= width && !self.all && (width == 16 || self.shift <= 255),
            Phase::Payload => self.bits < width && self.shift >> self.bits == 0,
            Phase::Header => self.bits < 2 + part.address_bits && self.shift >> self.bits == 0,
        }
    }
}

/// Command logic of a 93C56. It has its own layout because the address field
/// of [`State`] stops at 127.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State56 {
    phase: Phase,
    clock: bool,
    enabled: bool,
    address: u8,
    bits: u8,
    shift: u16,
    all: bool,
    deadline: Option<u64>,
}

pod_struct!(State56 {
    1 => phase: Phase,
    2 => clock: bool,
    3 => enabled: bool,
    4 => address: u8,
    5 => bits: u8 => 0..11,
    6 => shift: u16,
    7 => all: bool,
    8 => deadline: Option<u64>,
});

impl State56 {
    #[must_use]
    pub const fn reset() -> Self {
        Self::pack(&State::reset(Organization::X8))
    }

    /// End of the program cycle in progress, for the checks of a board.
    #[must_use]
    pub const fn busy_until(&self) -> Option<u64> {
        self.deadline
    }

    const fn pack(state: &State) -> Self {
        Self {
            phase: state.phase,
            clock: state.clock,
            enabled: state.enabled,
            address: state.address,
            bits: state.bits,
            shift: state.shift,
            all: state.all,
            deadline: state.deadline,
        }
    }

    const fn unpack(&self) -> State {
        State {
            org: Organization::X8,
            phase: self.phase,
            clock: self.clock,
            enabled: self.enabled,
            address: self.address,
            bits: self.bits,
            shift: self.shift,
            all: self.all,
            deadline: self.deadline,
        }
    }
}

/// One serial part. `C` is what the board fixes at construction.
pub struct Serial<C> {
    state: State,
    config: C,
    part: Geometry,
    timing: Timing,
    array: MemBlock,
}

pub type Eeprom93c46 = Serial<Organization>;
pub type Eeprom93c56 = Serial<Bytes256>;

impl Serial<Organization> {
    /// Supply the persisted image or an erased array. Board identity binds timing.
    #[must_use]
    pub fn new(id: MemId, org: Organization, timing: Timing, bytes: &[u8; 128]) -> Self {
        Self::with_part(id, org, org, org.geometry(), timing, bytes)
    }
}

impl Serial<Bytes256> {
    /// Supply the persisted image or an erased array. Board identity binds timing.
    #[must_use]
    pub fn new(id: MemId, timing: Timing, bytes: &[u8; 256]) -> Self {
        Self::with_part(id, Bytes256, Organization::X8, BYTES_256, timing, bytes)
    }
}

impl<C> Serial<C> {
    fn with_part(
        id: MemId,
        config: C,
        org: Organization,
        part: Geometry,
        timing: Timing,
        bytes: &[u8],
    ) -> Self {
        let mut array = MemBlock::new(id, MemClass::Durable, bytes.len());
        let written = array.write(0, bytes);
        debug_assert!(written);
        Self {
            state: State::reset(org),
            config,
            part,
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
            0..=self.part.last
        } else {
            state.address..=state.address
        };
        for cell in range {
            let index = usize::from(cell);
            let written = match state.org {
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
            return state.bits != 0 && state.shift & (1 << (self.part.data_bits - state.bits)) != 0;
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
                if state.phase == Phase::Header && state.bits == 2 + self.part.address_bits {
                    self.decode(now);
                } else if state.phase == Phase::Payload && state.bits == self.part.data_bits {
                    self.program(now, false);
                }
            }
            Phase::Read => {
                if state.bits == self.part.data_bits {
                    state.address = state.address.wrapping_add(1) & self.part.last;
                    state.bits = 0;
                }
                if state.bits == 0 {
                    let i = usize::from(state.address);
                    let bytes = self.array.bytes();
                    state.shift = match state.org {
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
        let width = self.part.address_bits;
        let opcode = state.shift >> width;
        let sub = (state.shift >> (width - 2)) & 3;
        state.address = state.shift.to_le_bytes()[0] & self.part.last;
        state.shift = 0;
        state.bits = 0;
        state.all = opcode == 0;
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
            state.shift = u16::MAX >> (16 - self.part.data_bits);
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
        &self.config
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, state: &State) {
        self.state = *state;
    }

    fn validate(state: &State, org: &Organization) -> Result<(), StateError> {
        if state.org == *org && state.valid(org.geometry()) {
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

impl Stateful for Eeprom93c56 {
    type Scalars = State56;
    type Config = Bytes256;
    const CHUNK: [u8; 4] = *b"E956";
    const VERSION: u16 = 1;

    fn config(&self) -> &Bytes256 {
        &self.config
    }
    fn save_scalars(&self, out: &mut State56) {
        *out = State56::pack(&self.state);
    }
    fn load_scalars(&mut self, state: &State56) {
        self.state = state.unpack();
    }

    fn validate(state: &State56, _: &Bytes256) -> Result<(), StateError> {
        if state.unpack().valid(BYTES_256) {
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
