// SPDX-License-Identifier: MPL-2.0
//! Interface registers (`doc-recalled` \[1], section "RDP interface").

use top_state::pod_struct;

/// `DP_STATUS` bits as read.
pub mod status {
    /// Commands are read from the signal processor's data memory.
    pub const XBUS: u32 = 1 << 0;
    pub const FREEZE: u32 = 1 << 1;
    pub const FLUSH: u32 = 1 << 2;
    pub const START_GCLK: u32 = 1 << 3;
    pub const TMEM_BUSY: u32 = 1 << 4;
    pub const PIPE_BUSY: u32 = 1 << 5;
    pub const COMMAND_BUSY: u32 = 1 << 6;
    pub const COMMAND_BUFFER_READY: u32 = 1 << 7;
    pub const DMA_BUSY: u32 = 1 << 8;
    pub const END_PENDING: u32 = 1 << 9;
    pub const START_PENDING: u32 = 1 << 10;
}

/// `DP_STATUS` bits as written.
pub mod command {
    pub const CLEAR_XBUS: u32 = 1 << 0;
    pub const SET_XBUS: u32 = 1 << 1;
    pub const CLEAR_FREEZE: u32 = 1 << 2;
    pub const SET_FREEZE: u32 = 1 << 3;
    pub const CLEAR_FLUSH: u32 = 1 << 4;
    pub const SET_FLUSH: u32 = 1 << 5;
    pub const CLEAR_TMEM_BUSY: u32 = 1 << 6;
    pub const CLEAR_PIPE_BUSY: u32 = 1 << 7;
    pub const CLEAR_COMMAND_BUSY: u32 = 1 << 8;
    pub const CLEAR_CLOCK: u32 = 1 << 9;
}

/// Writable bits of `DP_START` and `DP_END`: 24 bits, 8-byte aligned.
pub const ADDRESS_MASK: u32 = 0x00ff_fff8;

/// Interface register state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Dp {
    pub start: u32,
    pub end: u32,
    pub current: u32,
    pub status: u32,
    pub clock: u32,
}

/// Applies one clear/set command pair to `flag`. Both bits together leave the
/// flag unchanged.
const fn apply(current: u32, value: u32, clear: u32, set: u32, flag: u32) -> u32 {
    match (value & clear != 0, value & set != 0) {
        (true, false) => current & !flag,
        (false, true) => current | flag,
        _ => current,
    }
}

impl Dp {
    /// A write to `DP_START`. While a start address is pending, a further
    /// write is ignored (`doc-recalled` \[1]; re-read by ticket RDP-01).
    pub fn write_start(&mut self, value: u32) {
        if self.status & status::START_PENDING == 0 {
            self.start = value & ADDRESS_MASK;
            self.status |= status::START_PENDING;
        }
    }

    /// A write to `DP_END`. A pending start address becomes the current
    /// address first.
    pub fn write_end(&mut self, value: u32) {
        self.end = value & ADDRESS_MASK;
        if self.status & status::START_PENDING != 0 {
            self.current = self.start;
            self.status &= !status::START_PENDING;
        }
    }

    /// Bytes of command list between the current and the end address.
    #[must_use]
    pub const fn pending_bytes(&self) -> u32 {
        self.end.saturating_sub(self.current)
    }

    /// A write to `DP_STATUS`. The busy counters live with the rasteriser;
    /// its owner inspects the same `value` for their three clear bits.
    pub fn write_status(&mut self, value: u32) {
        let mut next = self.status;
        next = apply(
            next,
            value,
            command::CLEAR_XBUS,
            command::SET_XBUS,
            status::XBUS,
        );
        next = apply(
            next,
            value,
            command::CLEAR_FREEZE,
            command::SET_FREEZE,
            status::FREEZE,
        );
        next = apply(
            next,
            value,
            command::CLEAR_FLUSH,
            command::SET_FLUSH,
            status::FLUSH,
        );
        self.status = next;
        if value & command::CLEAR_CLOCK != 0 {
            self.clock = 0;
        }
    }
}

pod_struct!(Dp {
    1 => start: u32, 2 => end: u32, 3 => current: u32, 4 => status: u32, 5 => clock: u32,
});
