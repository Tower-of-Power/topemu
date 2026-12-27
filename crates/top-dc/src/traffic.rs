// SPDX-License-Identifier: MPL-2.0
//! # Peripheral journals and processor traces (DBG-05, DBG-06)
//!
//! ## Overview
//!
//! These optional journals observe instructions and exchanges on the live board.
//! The machine supplies the tick and the session retains only committed work.
//! No journal participates in device decisions or saved state.
//!
//! ## Register and port map
//!
//! | Physical address | Observation |
//! |---|---|
//! | `005F6C04`, `005F6C18` | Maple table and start. Ports 0–3 exchange frames by DMA. |
//! | `005F7080` | Drive Data, six little-endian words for one packet |
//! | `005F7084`, `005F7088`, `005F7090/94` | Features, Sector Count, Byte Count |
//! | `005F709C` | ATA Command on writes. A read acknowledges the drive interrupt. |
//!
//! ## Behaviour and quirks
//!
//! 1. Maple transmits a header followed by the descriptor's payload. The
//!    header has its own word count. A reply reverses the two addresses and
//!    can advertise occupied sockets in its sender byte. (official \[1]\[2], high)
//! 2. At request end the machine dispatches the frame and stores any reply.
//!    The two records share that tick in bus order. Silence has its own later
//!    timeout tick. A protected receive address suppresses the store only.
//!    The log preserves the header even when routing or length checks reject
//!    the frame before the payload is read. (model \[4], high)
//! 3. Record an ATA write even when busy, with the drive's admission decision.
//!    An accepted A0 asks for a packet. Only the sixth word in the packet
//!    phase submits it. Ordinary PIO data and polling add no commands.
//!    Keep the task file as it was immediately before each submission, since
//!    a reset can replace it. (official \[3], high, busy exceptions per \[4])
//! 4. The SH-4 issues a word at a time, including a separate delay slot.
//!    Only a new fetch reaches its bus when a step resumes. The ARM issues
//!    the first word of its pipeline after the interrupt check. Instructions
//!    run in order at the tick of the sound sample. (model \[5], high)
//!
//! ## Known unknowns
//!
//! Timing follows U-5204, U-5250, U-5261 and U-5271. Protected replies and malformed requests
//! follow the existing model (U-5273, U-5274).
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, §§5.1.1, 8.4.1.2, 8.4.4.
//! 2. Sega, *Maple Bus 1.0 Standard Specification*, rev. 0.82, §3.2.
//! 3. Sega, *GD-ROM Protocol SPI Specifications*, v1.30, §§3.2–3.4, 5, 7.
//! 4. `TopEmu` at `4821198c543754697e6865d3f2aa6d2aeae57b8e`,
//!    `crates/top-machine-dc/src/maple.rs:60–185`,
//!    `crates/top-holly/src/maple.rs:372–413`,
//!    `crates/top-gdrom/src/drive.rs:352–406,476–484,609–636`.
//! 5. `TopEmu` at `a26a85a13742783f953901aeb85ffaaf7246885d`,
//!    `crates/top-sh7750/src/cpu.rs:294–383,540–581`,
//!    `crates/top-arm/src/armv3/core.rs:633–669,773–808,1255–1300`,
//!    `crates/top-machine-dc/src/events.rs:21–31`.

use alloc::{boxed::Box, collections::VecDeque};

pub use top_gdrom::Submission;
use top_gdrom::{GdRom, Register};

/// One instruction in a processor's own issue order.
#[derive(Debug)]
pub struct Instruction {
    pub tick: u64,
    pub pc: u32,
    pub opcode: u32,
}

#[derive(Debug)]
pub struct DriveCommand {
    pub tick: u64,
    pub command: Submission,
    pub status: u8,
    pub features: u8,
    pub sector_count: u8,
    pub byte_count: u16,
}

#[derive(Debug)]
pub struct MapleEvent {
    pub tick: u64,
    pub port: u8,
    pub address: u32,
    pub reply: Option<u32>,
    pub transfer: MapleTransfer,
}

#[derive(Debug)]
pub enum MapleTransfer {
    Request {
        header: u32,
        /// Descriptor count including the header.
        words: u32,
        /// Absent when the machine rejected the header before fetching data.
        payload: Option<Box<[u32]>>,
    },
    Reply {
        header: u32,
        payload: Box<[u32]>,
    },
    Timeout,
}

/// A disabled log allocates nothing. Once enabled the newest records win.
#[derive(Debug)]
pub struct Log<T> {
    capacity: usize,
    dropped: u64,
    entries: VecDeque<T>,
}

impl<T> Default for Log<T> {
    fn default() -> Self {
        Self {
            capacity: 0,
            dropped: 0,
            entries: VecDeque::new(),
        }
    }
}

impl<T> Log<T> {
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    #[must_use]
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &T> {
        self.entries.iter()
    }

    /// Start a new history. Zero disables capture.
    pub fn reset(&mut self, capacity: usize) {
        self.entries.clear();
        self.dropped = 0;
        if capacity != self.capacity {
            self.entries = VecDeque::with_capacity(capacity);
            self.capacity = capacity;
        }
    }

    pub fn record(&mut self, make: impl FnOnce() -> T) {
        if self.capacity != 0 {
            if self.entries.len() == self.capacity {
                self.entries.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.entries.push_back(make());
        }
    }

    fn append(&mut self, pass: &mut Self) {
        self.dropped = self
            .dropped
            .saturating_add(core::mem::take(&mut pass.dropped));
        for entry in pass.entries.drain(..) {
            self.record(|| entry);
        }
    }
}

/// The board holds a temporary journal during a recorded run. The session
/// keeps a separate history so rollback cannot evict older entries.
#[derive(Debug, Default)]
pub struct Traffic {
    pub maple: Log<MapleEvent>,
    pub gdrom: Log<DriveCommand>,
    pub sh4: Log<Instruction>,
    pub arm: Log<Instruction>,
    /// Current tick in the owner's time domain.
    pub tick: u64,
}

impl Traffic {
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.maple.capacity() != 0
            || self.gdrom.capacity() != 0
            || self.sh4.capacity() != 0
            || self.arm.capacity() != 0
    }

    /// Begin an empty pass with the same limits as the retained history.
    pub fn begin(&mut self, history: &Self) {
        self.maple.reset(history.maple.capacity());
        self.gdrom.reset(history.gdrom.capacity());
        self.sh4.reset(history.sh4.capacity());
        self.arm.reset(history.arm.capacity());
    }

    pub fn clear(&mut self) {
        self.maple.reset(self.maple.capacity());
        self.gdrom.reset(self.gdrom.capacity());
        self.sh4.reset(self.sh4.capacity());
        self.arm.reset(self.arm.capacity());
    }

    /// Append the retained pass, including any evictions within that pass.
    pub fn append(&mut self, pass: &mut Self) {
        self.maple.append(&mut pass.maple);
        self.gdrom.append(&mut pass.gdrom);
        self.sh4.append(&mut pass.sh4);
        self.arm.append(&mut pass.arm);
    }

    pub(crate) fn write(&mut self, drive: &mut GdRom, register: Register, value: u16) {
        if self.gdrom.capacity() == 0 {
            drive.write(register, value);
            return;
        }
        let before = drive.state().regs;
        if let Some(command) = drive.write_observed(register, value) {
            self.gdrom.record(|| DriveCommand {
                tick: self.tick,
                command,
                status: before.status,
                features: before.features,
                sector_count: before.sector_count,
                byte_count: before.byte_count,
            });
        }
    }
}
