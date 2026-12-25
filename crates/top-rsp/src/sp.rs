// SPDX-License-Identifier: MPL-2.0
//! Interface registers and the transfer engine. Both processors see them: the
//! main one in its address space, the core as coprocessor 0 registers 0 to 7.
//!
//! Rules marked (S) are `hardware-verified` \[2] (`src/tests/sp_memory`); the
//! others are `doc-verified` \[3].
//!
//! # Transfers
//!
//! - A write to a length register starts a transfer with the addresses
//!   written before it. The read length moves data into the core's memories,
//!   the write length moves it out.
//! - Addresses, row length and skip are multiples of 8 bytes; low bits are
//!   ignored. The length field holds the bytes of a row minus 1, so 0 to 7
//!   move 8 bytes (S).
//! - The core's side runs linearly over all rows and wraps inside the memory
//!   that bit 12 of its address selects (S). The skip applies to main memory
//!   only, between rows.
//! - One more transfer can wait behind the active one. Written addresses are
//!   not visible until their transfer starts.
//! - After a transfer both address registers point behind the last byte and
//!   both length registers read `0xFF8` plus the skip (S).
//! - Halting the core does not stop a transfer.
//!
//! The board decides when a transfer happens: [`Sp::transfer`] moves all of
//! it at once. The rate is part of U-5122.

use top_state::pod_struct;

use crate::transfer::{self, Memory};

/// `SP_STATUS` bits as read.
pub mod status {
    pub const HALT: u32 = 1 << 0;
    pub const BROKE: u32 = 1 << 1;
    pub const DMA_BUSY: u32 = 1 << 2;
    pub const DMA_FULL: u32 = 1 << 3;
    pub const IO_BUSY: u32 = 1 << 4;
    pub const SINGLE_STEP: u32 = 1 << 5;
    pub const INTERRUPT_ON_BREAK: u32 = 1 << 6;
    /// The first of eight software signal bits, 7 to 14.
    pub const SIGNAL0: u32 = 1 << 7;
}

/// `SP_STATUS` bits as written. Each flag has a clear bit and a set bit.
pub mod command {
    pub const CLEAR_HALT: u32 = 1 << 0;
    pub const SET_HALT: u32 = 1 << 1;
    pub const CLEAR_BROKE: u32 = 1 << 2;
    pub const CLEAR_INTERRUPT: u32 = 1 << 3;
    pub const SET_INTERRUPT: u32 = 1 << 4;
    pub const CLEAR_SINGLE_STEP: u32 = 1 << 5;
    pub const SET_SINGLE_STEP: u32 = 1 << 6;
    pub const CLEAR_INTERRUPT_ON_BREAK: u32 = 1 << 7;
    pub const SET_INTERRUPT_ON_BREAK: u32 = 1 << 8;
    /// Clear bit of signal 0; signal `n` uses bits `9 + 2n` and `10 + 2n`.
    pub const CLEAR_SIGNAL0: u32 = 1 << 9;
    pub const SET_SIGNAL0: u32 = 1 << 10;
}

/// Bit 12 of `SP_DMA_SPADDR`: the transfer addresses instruction memory.
pub const SPADDR_INSTRUCTION: u32 = 1 << 12;
/// Writable bits of `SP_DMA_SPADDR`: memory select and an 8-byte aligned
/// offset.
pub const SPADDR_MASK: u32 = 0x1ff8;
/// Writable bits of `SP_DMA_RAMADDR`: 24 bits, 8-byte aligned.
pub const RAMADDR_MASK: u32 = 0x00ff_fff8;
/// Bits of the length registers that exist: skip, rows, bytes.
pub const LENGTH_MASK: u32 = 0xff8f_fff8;
/// The bytes field after a transfer: it counts down by 8 past zero.
const LENGTH_DONE: u32 = 0xff8;

/// Main memory as the transfer engine sees it.
pub trait Ram {
    /// Reads 8 bytes at an address that is a multiple of 8.
    fn read(&mut self, address: u32) -> [u8; 8];
    /// Writes 8 bytes at an address that is a multiple of 8.
    fn write(&mut self, address: u32, value: [u8; 8]);
}

/// One programmed transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transfer {
    /// `SP_DMA_SPADDR`.
    pub core: u32,
    /// `SP_DMA_RAMADDR`.
    pub ram: u32,
    /// `SP_DMA_RDLEN` or `SP_DMA_WRLEN`.
    pub length: u32,
    /// From the core to main memory.
    pub to_ram: bool,
}

impl Default for Transfer {
    fn default() -> Self {
        Self::blank()
    }
}

impl Transfer {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            core: 0,
            ram: 0,
            length: 0,
            to_ram: false,
        }
    }
}

impl Transfer {
    /// Bytes per row, a multiple of 8.
    #[must_use]
    pub const fn row_bytes(self) -> u32 {
        (self.length & 0xff8) + 8
    }

    #[must_use]
    pub const fn rows(self) -> u32 {
        (self.length >> 12 & 0xff) + 1
    }

    /// Bytes skipped in main memory between rows.
    #[must_use]
    pub const fn skip(self) -> u32 {
        self.length >> 20 & 0xff8
    }
}

/// What a status write asks of the interrupt line towards the main
/// processor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Interrupt {
    #[default]
    Unchanged,
    Raise,
    Clear,
}

/// Interface register state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sp {
    pub status: u32,
    /// The transfer that runs or the last one that ran; what reads show.
    pub active: Transfer,
    /// The transfer that waits, or the addresses written so far.
    pub pending: Transfer,
    pub semaphore: bool,
}

impl Default for Sp {
    /// The core is halted after reset (`reference` \[6]; \[3] lists zero for
    /// the bit, U-5123).
    fn default() -> Self {
        Self {
            status: status::HALT,
            active: Transfer::default(),
            pending: Transfer::default(),
            semaphore: false,
        }
    }
}

/// Applies one clear/set command pair to `flag` (quirk 4).
const fn apply(current: u32, value: u32, clear: u32, set: u32, flag: u32) -> u32 {
    match (value & clear != 0, value & set != 0) {
        (true, false) => current & !flag,
        (false, true) => current | flag,
        _ => current,
    }
}

impl Sp {
    /// A write to `SP_STATUS` (quirk 4).
    pub fn write_status(&mut self, value: u32) -> Interrupt {
        let mut next = self.status;
        next = apply(
            next,
            value,
            command::CLEAR_HALT,
            command::SET_HALT,
            status::HALT,
        );
        if value & command::CLEAR_BROKE != 0 {
            next &= !status::BROKE;
        }
        next = apply(
            next,
            value,
            command::CLEAR_SINGLE_STEP,
            command::SET_SINGLE_STEP,
            status::SINGLE_STEP,
        );
        next = apply(
            next,
            value,
            command::CLEAR_INTERRUPT_ON_BREAK,
            command::SET_INTERRUPT_ON_BREAK,
            status::INTERRUPT_ON_BREAK,
        );
        for signal in 0..8u32 {
            next = apply(
                next,
                value,
                command::CLEAR_SIGNAL0 << (2 * signal),
                command::SET_SIGNAL0 << (2 * signal),
                status::SIGNAL0 << signal,
            );
        }
        self.status = next;
        match (
            value & command::CLEAR_INTERRUPT != 0,
            value & command::SET_INTERRUPT != 0,
        ) {
            (true, false) => Interrupt::Clear,
            (false, true) => Interrupt::Raise,
            _ => Interrupt::Unchanged,
        }
    }

    /// The core executed `BREAK`: it halts and reports whether the
    /// interrupt line is raised.
    pub fn on_break(&mut self) -> bool {
        self.status |= status::HALT | status::BROKE;
        self.status & status::INTERRUPT_ON_BREAK != 0
    }

    /// Reads register `index`, 0 to 7. Reading the semaphore sets it.
    pub fn read(&mut self, index: u32) -> u32 {
        match index & 7 {
            0 => self.active.core,
            1 => self.active.ram,
            2 | 3 => self.active.length,
            4 => self.status,
            5 => u32::from(self.status & status::DMA_FULL != 0),
            6 => u32::from(self.status & status::DMA_BUSY != 0),
            _ => u32::from(core::mem::replace(&mut self.semaphore, true)),
        }
    }

    /// Writes register `index`, 0 to 7. A write to a length register sets
    /// [`status::DMA_BUSY`], or [`status::DMA_FULL`] behind an active
    /// transfer; the board then calls [`Self::transfer`] in its own time.
    pub fn write(&mut self, index: u32, value: u32) -> Interrupt {
        match index & 7 {
            0 => self.pending.core = value & SPADDR_MASK,
            1 => self.pending.ram = value & RAMADDR_MASK,
            row @ (2 | 3) => {
                self.pending.length = value & LENGTH_MASK;
                self.pending.to_ram = row == 3;
                if self.status & status::DMA_BUSY == 0 {
                    self.active = self.pending;
                    self.status |= status::DMA_BUSY;
                } else {
                    self.status |= status::DMA_FULL;
                }
            }
            4 => return self.write_status(value),
            // Any value releases the semaphore (S).
            7 => self.semaphore = false,
            _ => {}
        }
        Interrupt::Unchanged
    }

    /// Moves the bytes of the active transfer and starts the one that waits.
    /// Returns whether a transfer is active afterwards. Does nothing when
    /// none is.
    pub fn transfer(
        &mut self,
        data: &mut Memory,
        instructions: &mut Memory,
        ram: &mut impl Ram,
    ) -> bool {
        if self.status & status::DMA_BUSY == 0 {
            return false;
        }
        let active = &mut self.active;
        let bank = active.core & SPADDR_INSTRUCTION;
        let memory = if bank == 0 { data } else { instructions };
        for row in 0..active.rows() {
            if row != 0 {
                active.ram = active.ram.wrapping_add(active.skip()) & RAMADDR_MASK;
            }
            for _ in 0..active.row_bytes() / 8 {
                if active.to_ram {
                    ram.write(active.ram, transfer::read(memory, active.core & 0xfff));
                } else {
                    transfer::write(memory, active.core & 0xfff, ram.read(active.ram));
                }
                active.core = bank | (active.core + 8) & 0xfff;
                active.ram = (active.ram + 8) & RAMADDR_MASK;
            }
        }
        active.length = active.length & 0xff80_0000 | LENGTH_DONE;
        if self.status & status::DMA_FULL == 0 {
            self.status &= !status::DMA_BUSY;
            return false;
        }
        self.status &= !status::DMA_FULL;
        self.active = self.pending;
        true
    }
}

pod_struct!(Transfer { 1 => core: u32, 2 => ram: u32, 3 => length: u32, 4 => to_ram: bool });
pod_struct!(Sp {
    1 => status: u32, 2 => active: Transfer, 3 => pending: Transfer, 4 => semaphore: bool,
});
