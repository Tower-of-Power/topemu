// SPDX-License-Identifier: MPL-2.0
//! Interface registers (`doc-verified` \[3]). Clear/set pairs written
//! together leave the flag alone, as in the signal processor's status
//! register; for this one it is not documented (U-5142).

use top_state::pod_struct;

use crate::command::{MAX_WORDS, Opcode};

/// `DP_STATUS` bits as read.
pub mod status {
    /// Commands are read from the signal processor's data memory.
    pub const XBUS: u32 = 1 << 0;
    pub const FREEZE: u32 = 1 << 1;
    pub const FLUSH: u32 = 1 << 2;
    /// The pipeline clock runs: clear while waiting for main memory.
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

/// Mask of the four 24-bit counters.
pub const COUNTER_MASK: u32 = 0x00ff_ffff;

/// Index of the status register.
pub const STATUS: u32 = 3;
/// Index of the clock counter.
pub const CLOCK: u32 = 4;

/// Interface register state.
///
/// One transfer can run while another waits. `start` and `end` hold the last
/// written values, which is what they read as; `current` and `limit` belong
/// to the running transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dp {
    pub start: u32,
    pub end: u32,
    pub current: u32,
    /// End of the running transfer. Not readable.
    pub limit: u32,
    pub status: u32,
    /// Free-running clock counter, or its value at the last clear if the board
    /// counts by itself.
    pub clock: u32,
    /// Clocks with a command in the queue.
    pub command_busy: u32,
    /// Clocks from the first command to the end of `SyncFull`.
    pub pipe_busy: u32,
    /// Clocks spent loading texture memory.
    pub tmem_busy: u32,
}

impl Default for Dp {
    fn default() -> Self {
        Self::blank()
    }
}

impl Dp {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            start: 0,
            end: 0,
            current: 0,
            limit: 0,
            status: 0,
            clock: 0,
            command_busy: 0,
            pipe_busy: 0,
            tmem_busy: 0,
        }
    }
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

/// Where commands come from: main memory, or the signal processor's data
/// memory when `data` is set.
pub trait CommandSource {
    /// The 64-bit word at a multiple of 8. Data memory repeats every 4 KiB.
    fn word(&mut self, data: bool, address: u32) -> u64;
}

/// The command that is being fetched. A command may be cut anywhere by the
/// end of a transfer; the rest then comes with the next one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandBuffer {
    pub words: [u64; MAX_WORDS],
    pub count: u8,
}

impl Default for CommandBuffer {
    fn default() -> Self {
        Self::blank()
    }
}

impl CommandBuffer {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            words: [0; MAX_WORDS],
            count: 0,
        }
    }
}

impl CommandBuffer {
    /// Fetches words until a command is complete, and returns it with its
    /// opcode. Returns `None` when the interface has no more words to give.
    pub fn next(
        &mut self,
        dp: &mut Dp,
        source: &mut impl CommandSource,
    ) -> Option<(Opcode, &[u64])> {
        while let Some(address) = dp.next_fetch() {
            let data = dp.status & status::XBUS != 0;
            self.words[usize::from(self.count)] = source.word(data, address);
            dp.fetched();
            self.count += 1;
            let opcode = Opcode::decode(self.words[0]);
            let length = opcode.words();
            if usize::from(self.count) == length {
                self.count = 0;
                return Some((opcode, &self.words[..length]));
            }
        }
        None
    }

    /// Whether a run can leave this state: words wait only for the rest of
    /// their command. A saved state is checked with this.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.count == 0 || usize::from(self.count) < Opcode::decode(self.words[0]).words()
    }
}

impl Dp {
    /// Reads a register by its index: the offset from `0x0410_0000` divided
    /// by four. The registers repeat every 32 bytes.
    #[must_use]
    pub const fn read(&self, index: u32) -> u32 {
        match index & 7 {
            0 => self.start,
            1 => self.end,
            2 => self.current,
            3 => self.status,
            4 => self.clock & COUNTER_MASK,
            5 => self.command_busy & COUNTER_MASK,
            6 => self.pipe_busy & COUNTER_MASK,
            _ => self.tmem_busy & COUNTER_MASK,
        }
    }

    /// Writes a register by its index. The current address and the counters
    /// are read only.
    pub fn write(&mut self, index: u32, value: u32) {
        match index & 7 {
            0 => self.write_start(value),
            1 => self.write_end(value),
            3 => self.write_status(value),
            _ => {}
        }
    }

    /// A write to `DP_START`: the address waits for a write to `DP_END`. A
    /// further write replaces it.
    pub const fn write_start(&mut self, value: u32) {
        self.start = value & ADDRESS_MASK;
        self.status |= status::START_PENDING;
    }

    /// A write to `DP_END`. Without a waiting start address it extends the
    /// last transfer, finished or not. With one, the new transfer starts at
    /// once, or waits when another still runs.
    pub const fn write_end(&mut self, value: u32) {
        self.end = value & ADDRESS_MASK;
        if self.status & status::START_PENDING == 0 {
            self.limit = self.end;
        } else if self.running() {
            self.status |= status::END_PENDING;
        } else {
            self.begin();
        }
        self.apply_flush();
    }

    /// While the flush flag is set, the running transfer ends where it is.
    const fn apply_flush(&mut self) {
        if self.status & status::FLUSH != 0 {
            self.limit = self.current;
        }
    }

    /// Starts the transfer the two address registers describe.
    const fn begin(&mut self) {
        self.current = self.start;
        self.limit = self.end;
        self.status &= !(status::START_PENDING | status::END_PENDING);
    }

    /// Whether the running transfer has bytes left.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.current != self.limit
    }

    /// Address of the next command word to fetch, or `None` when no
    /// transfer runs or the interface is frozen.
    #[must_use]
    pub const fn next_fetch(&self) -> Option<u32> {
        if self.running() && self.status & status::FREEZE == 0 {
            Some(self.current)
        } else {
            None
        }
    }

    /// One command word was fetched. At the end of a transfer the waiting
    /// one starts.
    pub const fn fetched(&mut self) {
        self.current = (self.current + 8) & ADDRESS_MASK;
        if !self.running() && self.status & status::END_PENDING != 0 {
            self.begin();
        }
    }

    /// A write to `DP_STATUS`. While the flush flag is set no transfer
    /// makes progress: the running one ends where it is. What happens to a
    /// waiting one is U-5139; it is kept here.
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
        self.apply_flush();
        if value & command::CLEAR_CLOCK != 0 {
            self.clock = 0;
        }
        if value & command::CLEAR_COMMAND_BUSY != 0 {
            self.command_busy = 0;
        }
        if value & command::CLEAR_PIPE_BUSY != 0 {
            self.pipe_busy = 0;
        }
        if value & command::CLEAR_TMEM_BUSY != 0 {
            self.tmem_busy = 0;
        }
    }
}

pod_struct!(Dp {
    1 => start: u32, 2 => end: u32, 3 => current: u32, 4 => status: u32, 5 => clock: u32,
    6 => limit: u32, 7 => command_busy: u32, 8 => pipe_busy: u32, 9 => tmem_busy: u32,
});
pod_struct!(CommandBuffer { 1 => words: [u64; MAX_WORDS], 2 => count: u8 });
