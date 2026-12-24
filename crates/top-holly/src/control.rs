// SPDX-License-Identifier: MPL-2.0
//! # Holly system bus block: bus settings and chip version
//!
//! ## Overview
//!
//! The registers of the system bus block that belong to no interrupt and to
//! no DMA unit: four settings that divide the time on the buses, the free
//! space of the FIFOs, and the version of the block. The names and offsets
//! are in `sb.rs`. (official \[1] §8.4.1.1, confidence high)
//!
//! ## Behaviour and quirks
//!
//! 1. The settings only change how long transfers take. They are kept and
//!    read back; nothing uses them yet. (U-5226, U-5244)
//! 2. All FIFOs are always empty here, because every write is done at once.
//!    `SB_TFREM` counts free units of 32 bytes and an empty FIFO has eight.
//! 3. The version is `0B`, the newest that \[1] §1.4 lists next to the value
//!    `0011` of the register `REVISION`.
//! 4. `SB_SFRES` is not here: it concerns the whole console.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999.

use top_state::Pod;

use crate::sb::{
    SB_BAVLWC, SB_C2DMAXL, SB_C2DPRYC, SB_DBREQM, SB_FFST, SB_RBSPLT, SB_SBREV, SB_TFREM,
};

/// `SB_SBREV` (quirk 3).
pub const VERSION: u32 = 0x0B;
/// `SB_TFREM` of an empty FIFO.
const EMPTY_FIFO: u32 = 8;

/// The settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Control {
    /// `SB_DBREQM`.
    #[id(1)]
    request_mask: u32,
    /// `SB_BAVLWC`.
    #[id(2)]
    bus_wait: u32,
    /// `SB_C2DPRYC`.
    #[id(3)]
    priority: u32,
    /// `SB_C2DMAXL`.
    #[id(4)]
    burst: u32,
    /// `SB_RBSPLT`.
    #[id(5)]
    split: u32,
}

impl Default for Control {
    /// After a reset.
    fn default() -> Self {
        Self {
            request_mask: 0,
            bus_wait: 0,
            priority: 0,
            burst: 1,
            split: 0,
        }
    }
}

impl Control {
    /// Reads a register; `None` when `offset` belongs to another part of the
    /// system bus block.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        Some(match offset {
            SB_DBREQM => self.request_mask,
            SB_BAVLWC => self.bus_wait,
            SB_C2DPRYC => self.priority,
            SB_C2DMAXL => self.burst,
            SB_RBSPLT => self.split,
            SB_TFREM => EMPTY_FIFO,
            SB_FFST => 0,
            SB_SBREV => VERSION,
            _ => return None,
        })
    }

    /// Applies a program write. Other offsets ignore it.
    pub const fn write(&mut self, offset: u32, value: u32) {
        match offset {
            SB_DBREQM => self.request_mask = value & 1,
            SB_BAVLWC => self.bus_wait = value & 0x1F,
            SB_C2DPRYC => self.priority = value & 0xF,
            SB_C2DMAXL => self.burst = value & 3,
            SB_RBSPLT => self.split = value & (1 << 31),
            _ => {}
        }
    }
}
