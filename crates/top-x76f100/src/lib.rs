// SPDX-License-Identifier: MPL-2.0
//! # X76F100 password-protected serial flash
//!
//! ## Overview and pin map
//!
//! Xicor part with 112 bytes in fourteen 8-byte sectors, a write password
//! and a read password of eight bytes each, a counter of wrong passwords and
//! a fixed 32-bit response to reset \[1]. Arcade boards use it as the serial
//! identity of a cartridge. Confidence is official \[1] except where a quirk
//! names U-5844.
//!
//! ```text
//! CS   in   low selects the part, high releases SDA and aborts the transfer
//! RST  in   a high pulse while selected starts the response to reset
//! SCL  in   rising samples SDA, falling moves the output
//! SDA  i/o  open drain, MSB first, low in the ninth clock acknowledges
//! ```
//!
//! ## Command map
//!
//! SDA falling while SCL is high is a start, SDA rising is a stop. The byte
//! after a start is one of these, and each needs the named password:
//!
//! ```text
//! 100SSSS0  write sector S         write password, eight data bytes, stop
//! 100SSSS1  read from sector S     read password, any number of bytes
//! 11111100  change write password  write password, eight new bytes, stop
//! 11111110  change read password   write password, eight new bytes, stop
//! 01010101  password poll          none, asks whether the password matched
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. After the eighth password byte the part runs a nonvolatile cycle
//!    whether or not the password matched, and answers nothing until it ends.
//!    The host sends a start and the poll command. An acknowledge means the
//!    password matched, and the data phase follows in the same transfer.
//! 2. No byte is acknowledged during a nonvolatile cycle. Starts are still
//!    seen then, since polling needs them, but stops are not. A stop in
//!    standby does nothing either (U-5844), so it does not matter whether the
//!    cycle ends before or after the stop that follows a refused poll.
//! 3. A read crosses into the next sector and wraps after sector 13. The
//!    host acknowledges each byte it wants to follow with another.
//! 4. A write or a password change needs exactly eight bytes and a stop.
//!    Anything else leaves the store as it was. A poll after a password
//!    change is acknowledged once the new password is stored.
//! 5. Wrong passwords of either kind share one counter, and a correct one
//!    clears it. When it overflows the part zeroes both passwords and the
//!    array. The overflow is taken at the eighth wrong password (U-5844).
//! 6. An unknown command, and a sector above 13 (U-5844), gets no acknowledge
//!    and returns the part to standby.
//! 7. The response to reset is sent LSB first. RST falling presents the first
//!    bit and each later falling SCL the next, repeating after 32 bits. The
//!    pulse ends any other transfer and drops an accepted password. A pulse
//!    in the middle of a response only stops it (U-5844), and one during a
//!    nonvolatile cycle does nothing.
//! 8. While the part drives SDA it sees neither starts nor stops \[1, page 3].
//!    A response to reset never ends by itself, so the host raises CS before
//!    the next command (U-5844).
//! 9. When SCL and SDA change in the same pin write, the change counts as
//!    data and never as a start or a stop.
//!
//! ## Store
//!
//! The image has 132 bytes: the response to reset, the write password, the
//! read password and the array. Passwords are in transmission order. This
//! crate keeps one more byte for the counter of wrong passwords. The image
//! always comes from the owner of the part. There is no blank default here,
//! because a made-up identity would look like a working cartridge.
//!
//! ## Known unknowns
//!
//! U-5844 tracks what the datasheet leaves open: the attempt that overflows
//! the counter, whether the counter survives power-off, sectors 14 and 15,
//! reset pulses without a clock or outside standby, a stop in standby, and a
//! stop in a response. The board supplies the length of the nonvolatile cycle
//! in its own ticks: typically 5 ms, at most 10 ms \[1].
//!
//! ## References
//!
//! - \[1] Xicor, X76F100 Secure `SerialFlash`, REV 1.0, 6/22/00, pages 2–10,
//!   table 1 and figures 1–7. SHA-256
//!   `8dd9daa725f0d5243cf05606e3b2f45bd40cb2bcfd67cd08fccca5683f357a2e`.
//!   <https://web.archive.org/web/2002id_/http://www.xicor.com/pdf_files/x76f100.pdf>
//! - \[2] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/devices/machine/x76f100.cpp:273–285,473–502: image order and
//!   overflow at the eighth attempt.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_enum, pod_struct};

#[cfg(test)]
mod tests;

/// Pin levels accepted by [`X76F100::drive`]. CS is active low.
pub const SDA: u8 = 1 << 0;
pub const SCL: u8 = 1 << 1;
pub const CS: u8 = 1 << 2;
pub const RST: u8 = 1 << 3;
const PINS: u8 = SDA | SCL | CS | RST;

/// Response to reset, write password, read password and array.
pub const IMAGE_LEN: usize = 132;
/// The image plus the counter of wrong passwords.
pub const STORE_LEN: usize = IMAGE_LEN + 1;

const WRITE_PASSWORD: usize = 4;
const READ_PASSWORD: usize = 12;
const ARRAY: usize = 20;
const RETRIES: usize = IMAGE_LEN;

const UNIT: u8 = 8;
const SECTORS: u8 = 14;
const ARRAY_LEN: u8 = SECTORS * UNIT;
const RESPONSE_BITS: u8 = 32;
const TRIES: u8 = 8;

const WRITE_SECTOR: u8 = 0x80;
const READ_SECTOR: u8 = 0x81;
const CHANGE_WRITE_PASSWORD: u8 = 0xfc;
const CHANGE_READ_PASSWORD: u8 = 0xfe;
const POLL_PASSWORD: u8 = 0x55;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Phase {
    Idle = 0,
    Command = 1,
    Password = 2,
    DataIn = 3,
    DataOut = 4,
    Response = 5,
}
pod_enum!(Phase: u8 { Idle = 0, Command = 1, Password = 2, DataIn = 3, DataOut = 4, Response = 5 });

/// What the next password poll is entitled to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Grant {
    Nothing = 0,
    Access = 1,
    Stored = 2,
}
pod_enum!(Grant: u8 { Nothing = 0, Access = 1, Stored = 2 });

/// What the running nonvolatile cycle commits when it ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Cycle {
    Inactive = 0,
    Accept = 1,
    Reject = 2,
    Program = 3,
}
pod_enum!(Cycle: u8 { Inactive = 0, Accept = 1, Reject = 2, Program = 3 });

/// Protocol logic. The store is a separate memory block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    phase: Phase,
    grant: Grant,
    cycle: Cycle,
    pins: u8,
    /// Ninth clock: the part acknowledges, or in a read the host did.
    ack: bool,
    bits: u8,
    shift: u8,
    /// Byte within the password or data, array address, or response bit.
    index: u8,
    command: u8,
    buffer: [u8; 8],
    deadline: Option<u64>,
}

pod_struct!(State {
    1 => phase: Phase,
    2 => grant: Grant,
    3 => cycle: Cycle,
    4 => pins: u8 => 0..16,
    5 => ack: bool,
    6 => bits: u8 => 0..9,
    7 => shift: u8,
    8 => index: u8 => 0..112,
    9 => command: u8,
    10 => buffer: [u8; 8],
    11 => deadline: Option<u64>,
});

const fn sector(command: u8) -> u8 {
    (command >> 1) & 0x0f
}

const fn reads(command: u8) -> bool {
    command & 0xe1 == READ_SECTOR
}

const fn changes_password(command: u8) -> bool {
    matches!(command, CHANGE_WRITE_PASSWORD | CHANGE_READ_PASSWORD)
}

const fn supported(command: u8) -> bool {
    changes_password(command) || (command & 0xe0 == WRITE_SECTOR && sector(command) < SECTORS)
}

impl State {
    /// Power-on state with the part deselected.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            phase: Phase::Idle,
            grant: Grant::Nothing,
            cycle: Cycle::Inactive,
            pins: CS,
            ack: false,
            bits: 0,
            shift: 0,
            index: 0,
            command: WRITE_SECTOR,
            buffer: [0; 8],
            deadline: None,
        }
    }

    /// Levels last driven, for a board that keeps them in a latch of its own.
    #[must_use]
    pub const fn pins(&self) -> u8 {
        self.pins
    }

    /// End of the running nonvolatile cycle.
    #[must_use]
    pub const fn busy_until(&self) -> Option<u64> {
        self.deadline
    }

    /// Return to standby. A nonvolatile cycle keeps running.
    const fn standby(&mut self) {
        self.phase = Phase::Idle;
        self.ack = false;
        self.bits = 0;
        self.index = 0;
    }

    const fn abort(&mut self) {
        self.standby();
        self.grant = Grant::Nothing;
    }

    const fn driving(&self) -> bool {
        self.ack || matches!(self.phase, Phase::DataOut | Phase::Response)
    }

    fn sample(&mut self, level: bool) {
        match self.phase {
            Phase::Command | Phase::Password | Phase::DataIn if !self.ack && self.bits < UNIT => {
                self.shift = (self.shift << 1) | u8::from(level);
                self.bits += 1;
            }
            Phase::DataOut if self.bits == UNIT => {
                if level {
                    self.standby();
                } else {
                    self.ack = true;
                }
            }
            _ => {}
        }
    }

    /// Take the byte that just completed and choose the acknowledge level.
    fn receive(&mut self) {
        match self.phase {
            Phase::Command => {
                if !self.accept_command() {
                    self.standby();
                    return;
                }
            }
            Phase::Password | Phase::DataIn => {
                if let Some(byte) = self.buffer.get_mut(usize::from(self.index)) {
                    *byte = self.shift;
                }
                // Nine stands for any number of bytes above eight.
                self.index = (self.index + 1).min(UNIT + 1);
            }
            Phase::Idle | Phase::DataOut | Phase::Response => return,
        }
        self.ack = true;
    }

    fn accept_command(&mut self) -> bool {
        if self.deadline.is_some() {
            return false;
        }
        if self.shift == POLL_PASSWORD {
            return self.grant != Grant::Nothing;
        }
        self.grant = Grant::Nothing;
        if supported(self.shift) {
            self.command = self.shift;
            return true;
        }
        false
    }

    fn valid(&self) -> bool {
        let busy = self.deadline.is_some();
        let standby = self.bits == 0 && self.index == 0 && !self.ack;
        let phase = match self.phase {
            Phase::Idle => standby,
            Phase::Command => self.index == 0,
            Phase::Password => self.index < UNIT || (self.index == UNIT && self.ack),
            Phase::DataIn => self.index <= UNIT + 1 && !reads(self.command),
            Phase::DataOut => reads(self.command),
            Phase::Response => self.bits == 0 && self.index < RESPONSE_BITS && !self.ack,
        };
        phase
            && supported(self.command)
            && busy == (self.cycle != Cycle::Inactive)
            && (!busy || (!self.ack && matches!(self.phase, Phase::Idle | Phase::Command)))
            && (self.cycle != Cycle::Program || !reads(self.command))
            && (!self.ack || self.bits == UNIT)
            && (self.pins & CS == 0 || (standby && self.phase == Phase::Idle))
    }
}

/// One fitted part.
pub struct X76F100 {
    state: State,
    write_cycle: u64,
    store: MemBlock,
}

impl X76F100 {
    /// Fit a part with its persisted store. `write_cycle` is the length of a
    /// nonvolatile cycle in the ticks of the pin timestamps.
    #[must_use]
    pub fn new(id: MemId, write_cycle: u64, bytes: &[u8; STORE_LEN]) -> Self {
        let mut store = MemBlock::new(id, MemClass::Durable, STORE_LEN);
        let written = store.write(0, bytes);
        debug_assert!(written);
        Self {
            state: State::reset(),
            write_cycle,
            store,
        }
    }

    /// Store of a part read out by its owner, with no wrong password counted.
    #[must_use]
    pub fn store_from_image(image: &[u8; IMAGE_LEN]) -> [u8; STORE_LEN] {
        let mut store = [0; STORE_LEN];
        store[..IMAGE_LEN].copy_from_slice(image);
        store
    }

    /// Bytes to persist.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.store.bytes()
    }

    #[must_use]
    pub const fn busy_until(&self) -> Option<u64> {
        self.state.busy_until()
    }

    /// Level the part leaves on SDA: false when it pulls the line low. A
    /// board that ties both directions together combines it with its own.
    #[must_use]
    pub fn data_out(&self) -> bool {
        let state = &self.state;
        let bytes = self.store.bytes();
        let index = usize::from(state.index);
        match state.phase {
            Phase::DataOut if state.bits < UNIT => bytes[ARRAY + index] & (0x80 >> state.bits) != 0,
            Phase::Response if state.pins & RST == 0 => bytes[index / 8] & (1 << (index % 8)) != 0,
            Phase::DataOut | Phase::Response => true,
            Phase::Idle | Phase::Command | Phase::Password | Phase::DataIn => !state.ack,
        }
    }

    /// Commit a nonvolatile cycle that is due.
    pub fn advance(&mut self, now: u64) {
        if self.state.deadline.is_none_or(|end| now < end) {
            return;
        }
        self.state.deadline = None;
        let written = match core::mem::replace(&mut self.state.cycle, Cycle::Inactive) {
            Cycle::Inactive => true,
            Cycle::Accept => self.store.set(RETRIES, 0),
            Cycle::Reject => {
                let tries = self.store.bytes()[RETRIES].saturating_add(1);
                if tries < TRIES {
                    self.store.set(RETRIES, tries)
                } else {
                    self.store
                        .write(WRITE_PASSWORD, &[0; STORE_LEN - WRITE_PASSWORD])
                }
            }
            Cycle::Program => {
                let at = match self.state.command {
                    CHANGE_WRITE_PASSWORD => WRITE_PASSWORD,
                    CHANGE_READ_PASSWORD => READ_PASSWORD,
                    command => ARRAY + usize::from(sector(command) * UNIT),
                };
                self.store.write(at, &self.state.buffer)
            }
        };
        debug_assert!(written);
    }

    /// Apply simultaneous pin levels at monotonically increasing board times.
    pub fn drive(&mut self, now: u64, pins: u8) {
        self.advance(now);
        let pins = pins & PINS;
        let old = core::mem::replace(&mut self.state.pins, pins);
        if pins & CS != 0 {
            self.state.abort();
            return;
        }
        if pins & !old & RST != 0 {
            self.reset_pulse();
            return;
        }
        // RST and CS edges never overlap a clock in a valid sequence.
        if (old | pins) & RST != 0 || old & CS != 0 {
            return;
        }
        let changed = old ^ pins;
        let high = pins & SDA != 0;
        if changed & SCL != 0 {
            if pins & SCL != 0 {
                self.state.sample(high);
            } else {
                self.clock_low(now);
            }
        } else if changed & SDA != 0 && pins & SCL != 0 && !self.state.driving() {
            if high {
                self.stop(now);
            } else {
                self.state.standby();
                self.state.phase = Phase::Command;
            }
        }
    }

    fn reset_pulse(&mut self) {
        let state = &mut self.state;
        if state.deadline.is_some() {
            return;
        }
        let interrupted = state.phase == Phase::Response && state.index != 0;
        state.abort();
        if !interrupted {
            state.phase = Phase::Response;
        }
    }

    fn clock_low(&mut self, now: u64) {
        let state = &mut self.state;
        match state.phase {
            Phase::Idle => {}
            Phase::Response => state.index = (state.index + 1) % RESPONSE_BITS,
            Phase::DataOut => {
                if state.ack {
                    state.ack = false;
                    state.bits = 0;
                    state.index = (state.index + 1) % ARRAY_LEN;
                } else if state.bits < UNIT {
                    state.bits += 1;
                }
            }
            Phase::Command | Phase::Password | Phase::DataIn => {
                if state.ack {
                    state.ack = false;
                    state.bits = 0;
                    self.acknowledged(now);
                } else if state.bits == UNIT {
                    state.receive();
                }
            }
        }
    }

    /// Move to what follows a byte once its acknowledge clock ends.
    fn acknowledged(&mut self, now: u64) {
        let state = &mut self.state;
        match state.phase {
            Phase::Command => match core::mem::replace(&mut state.grant, Grant::Nothing) {
                Grant::Nothing => state.phase = Phase::Password,
                Grant::Access if reads(state.command) => {
                    state.phase = Phase::DataOut;
                    state.index = sector(state.command) * UNIT;
                }
                Grant::Access => state.phase = Phase::DataIn,
                Grant::Stored => state.standby(),
            },
            Phase::Password if state.index == UNIT => {
                let at = if reads(state.command) {
                    READ_PASSWORD
                } else {
                    WRITE_PASSWORD
                };
                let matched = self.store.bytes()[at..at + 8] == state.buffer;
                state.standby();
                if matched {
                    state.grant = Grant::Access;
                    self.begin(now, Cycle::Accept);
                } else {
                    self.begin(now, Cycle::Reject);
                }
            }
            _ => {}
        }
    }

    fn stop(&mut self, now: u64) {
        let state = &mut self.state;
        if state.deadline.is_some() || state.phase == Phase::Idle {
            return;
        }
        // The clock that carries the stop has already shifted one bit in.
        let complete = state.phase == Phase::DataIn && state.index == UNIT && state.bits == 1;
        state.abort();
        if complete {
            if changes_password(state.command) {
                state.grant = Grant::Stored;
            }
            self.begin(now, Cycle::Program);
        }
    }

    fn begin(&mut self, now: u64, cycle: Cycle) {
        self.state.cycle = cycle;
        self.state.deadline = Some(now.saturating_add(self.write_cycle));
        self.advance(now);
    }
}

impl Stateful for X76F100 {
    type Scalars = State;
    type Config = ();
    const CHUNK: [u8; 4] = *b"X76F";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }
    fn load_scalars(&mut self, state: &State) {
        self.state = *state;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        visit(&self.store);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        visit(&mut self.store);
    }
}
