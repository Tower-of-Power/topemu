// SPDX-License-Identifier: MPL-2.0
//! Interface registers shared with the main processor (`doc-recalled` \[1],
//! section "RSP interface").

use top_state::pod_struct;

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
    pub dma_spaddr: u32,
    pub dma_ramaddr: u32,
    /// Last value written to the read or write length register.
    pub dma_length: u32,
    pub semaphore: bool,
}

impl Default for Sp {
    /// The core is halted after reset (`doc-recalled` \[1]).
    fn default() -> Self {
        Self {
            status: status::HALT,
            dma_spaddr: 0,
            dma_ramaddr: 0,
            dma_length: 0,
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

    /// A read of `SP_SEMAPHORE`: returns the old value and sets it.
    pub fn read_semaphore(&mut self) -> bool {
        core::mem::replace(&mut self.semaphore, true)
    }

    /// Bytes per row of the last programmed transfer (field + 1).
    #[must_use]
    pub const fn dma_row_bytes(&self) -> u32 {
        (self.dma_length & 0xfff) + 1
    }

    /// Rows of the last programmed transfer (field + 1).
    #[must_use]
    pub const fn dma_rows(&self) -> u32 {
        ((self.dma_length >> 12) & 0xff) + 1
    }

    /// Bytes skipped in main memory after each row.
    #[must_use]
    pub const fn dma_skip(&self) -> u32 {
        self.dma_length >> 20
    }
}

pod_struct!(Sp {
    1 => status: u32, 2 => dma_spaddr: u32, 3 => dma_ramaddr: u32, 4 => dma_length: u32,
    5 => semaphore: bool,
});
