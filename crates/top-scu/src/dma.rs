// SPDX-License-Identifier: MPL-2.0
//! The three DMA levels, moved one transfer unit at a time.
//!
//! Page numbers are the printed ones of the SCU User's Manual, reference 1
//! of the crate header; items are those of the *SCU Final Specifications*,
//! reference 2.
//!
//! ## Rules
//!
//! 1. **Start.** A start factor starts every enabled level that selects it
//!    (item 21). A start while the level runs is held once and runs after the
//!    end (item 22).
//! 2. **Priority.** Level 2 is the highest. A higher level interrupts a lower
//!    one, which goes on when the higher one has ended (pp. 47, 48).
//! 3. **Unit.** The SCU moves 32 bits. The B-bus takes them as two 16-bit
//!    writes and the write address add value is applied after each of them
//!    (pp. 43 to 45, and the example of p. 25).
//! 4. **Direct mode** moves the byte count of the registers once (p. 18). An
//!    address register keeps its value or takes the address after the last
//!    unit, by its update bit (p. 22).
//! 5. **Indirect mode** reads entries of three long words from the address
//!    in `DnW`: count, write address, read address. Bit 31 of the read
//!    address marks the last entry (item 25). With the write address update
//!    bit `DnW` moves to the entry after the last one (p. 25).
//! 6. **End.** The level raises its DMA end interrupt.
//!
//! ## Choices the documents leave open (U-4830)
//!
//! - A count that is not a multiple of 4 ends with a short unit. The manual
//!   uses such counts in its examples but does not describe them.
//! - A read address inside a long word reads both long words it touches, so
//!   the bytes stay in order. A B-bus write ignores address bit 0.
//! - Outside the B-bus every write add code other than 0 adds 4.
//! - An entry count uses the width of the level, and 0 is the maximum, as in
//!   the count register.
//! - A forced stop ends every level without an interrupt or an address
//!   update. Item 14 withdraws the function.
//! - No setup raises the DMA illegal interrupt.

use super::{
    DMA_ADDRESS_MASK, DMA_LEVELS, DmaLevel, Scu, ScuState, Source, StartFactor, dma_status,
};
use top_state::pod_struct;

/// The level runs or waits for its turn.
const ACTIVE: u32 = 1;
/// The level has used the bus since it started.
const BEGUN: u32 = 1 << 1;
/// A start came while the level was running.
const HELD: u32 = 1 << 2;
/// Indirect mode, as it was at the start.
const INDIRECT: u32 = 1 << 3;
/// The current table entry is the last one.
const LAST_ENTRY: u32 = 1 << 4;
const FLAGS: u32 = ACTIVE | BEGUN | HELD | INDIRECT | LAST_ENTRY;

/// Bytes in one table entry.
const ENTRY_BYTES: u32 = 12;
/// Bit 31 of the read address of an entry.
const END_CODE: u32 = 1 << 31;

/// Progress of one level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaRun {
    flags: u32,
    read: u32,
    write: u32,
    /// Bytes left in the transfer or table entry.
    remaining: u32,
    /// Address of the next table entry.
    table: u32,
}

pod_struct!(DmaRun {
    1 => flags: u32,
    2 => read: u32,
    3 => write: u32,
    4 => remaining: u32,
    5 => table: u32,
});

/// The buses as a transfer sees them. Addresses have 27 bits.
pub trait DmaBus {
    /// Read the long word at `address`, a multiple of four.
    fn read(&mut self, address: u32) -> u32;
    /// Write 1 to 4 bytes from `address` up: at most 2 on the B-bus.
    fn write(&mut self, address: u32, bytes: &[u8]);
}

/// The address is on the A-bus.
#[must_use]
pub const fn on_a_bus(address: u32) -> bool {
    matches!(address, 0x0200_0000..=0x059F_FFFF)
}

/// The address is on the B-bus: SCSP, VDP1 or VDP2.
#[must_use]
pub const fn on_b_bus(address: u32) -> bool {
    matches!(address, 0x05A0_0000..=0x05FD_FFFF)
}

impl DmaRun {
    pub(super) const IDLE: Self = Self {
        flags: 0,
        read: 0,
        write: 0,
        remaining: 0,
        table: 0,
    };

    const fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    fn start(registers: &DmaLevel, level: usize) -> Self {
        let mut run = Self {
            flags: ACTIVE,
            ..Self::IDLE
        };
        if registers.indirect() {
            run.flags |= INDIRECT;
            run.table = registers.write_address;
        } else {
            run.read = registers.read_address;
            run.write = registers.write_address;
            run.remaining = registers.bytes(level);
        }
        run
    }

    /// Whether a savestate may hold this value for `level`.
    pub(super) const fn fits(&self, level: usize) -> bool {
        let known = self.flags & !FLAGS == 0
            && self.read & !DMA_ADDRESS_MASK == 0
            && self.write & !DMA_ADDRESS_MASK == 0
            && self.table & !DMA_ADDRESS_MASK == 0
            && self.remaining <= DmaLevel::count_mask(level) + 1;
        // Only an indirect level between two entries has nothing left.
        let resumable =
            !self.has(ACTIVE) || self.remaining != 0 || self.has(INDIRECT) && !self.has(LAST_ENTRY);
        known && resumable
    }

    fn load_entry(&mut self, level: usize, bus: &mut impl DmaBus) {
        let [count, write, read] = [0, 4, 8].map(|at| bus.read((self.table + at) & !3));
        self.table = (self.table + ENTRY_BYTES) & DMA_ADDRESS_MASK;
        let mask = DmaLevel::count_mask(level);
        self.remaining = if count & mask == 0 {
            mask + 1
        } else {
            count & mask
        };
        self.write = write & DMA_ADDRESS_MASK;
        self.read = read & DMA_ADDRESS_MASK;
        if read & END_CODE != 0 {
            self.flags |= LAST_ENTRY;
        }
    }

    fn move_unit(&mut self, registers: &DmaLevel, bus: &mut impl DmaBus) {
        let first = bus.read(self.read & !3);
        let shift = (self.read & 3) * 8;
        let word = if shift == 0 {
            first
        } else {
            let second = bus.read((self.read & !3).wrapping_add(4) & DMA_ADDRESS_MASK);
            first << shift | second >> (32 - shift)
        };
        let bytes = word.to_be_bytes();
        let count = self.remaining.min(4);
        let unit = &bytes[..count as usize];
        if on_b_bus(self.write) {
            for half in unit.chunks(2) {
                bus.write(self.write & !1, half);
                self.write = (self.write + registers.write_add()) & DMA_ADDRESS_MASK;
            }
        } else {
            bus.write(self.write, unit);
            let add = if registers.write_add() == 0 { 0 } else { count };
            self.write = (self.write + add) & DMA_ADDRESS_MASK;
        }
        let add = if registers.read_add() == 0 { 0 } else { count };
        self.read = (self.read + add) & DMA_ADDRESS_MASK;
        self.remaining -= count;
    }
}

impl ScuState {
    /// The level that has the bus.
    fn running_level(&self) -> Option<usize> {
        (0..DMA_LEVELS)
            .rev()
            .find(|level| self.runs[*level].has(ACTIVE))
    }

    /// Whether some level has work to do.
    #[must_use]
    pub fn dma_active(&self) -> bool {
        self.running_level().is_some()
    }

    pub(super) fn start_level(&mut self, level: usize) {
        let run = &mut self.runs[level];
        if run.has(ACTIVE) {
            run.flags |= HELD;
        } else {
            *run = DmaRun::start(&self.dma[level], level);
        }
    }

    pub(super) fn stop_dma(&mut self) {
        self.runs = [DmaRun::IDLE; DMA_LEVELS];
    }

    /// Start the levels that wait for `source` (rule 1).
    pub(super) fn trigger(&mut self, source: Source) {
        let factor = match source {
            Source::VBlankIn => StartFactor::VBlankIn,
            Source::VBlankOut => StartFactor::VBlankOut,
            Source::HBlankIn => StartFactor::HBlankIn,
            Source::Timer0 => StartFactor::Timer0,
            Source::Timer1 => StartFactor::Timer1,
            Source::SoundRequest => StartFactor::SoundRequest,
            Source::SpriteDrawEnd => StartFactor::SpriteDrawEnd,
            Source::DspEnd
            | Source::SystemManager
            | Source::Pad
            | Source::Dma2End
            | Source::Dma1End
            | Source::Dma0End
            | Source::DmaIllegal => return,
        };
        for level in 0..DMA_LEVELS {
            if self.dma[level].enabled() && self.dma[level].factor() == factor {
                self.start_level(level);
            }
        }
    }

    /// The value of DSTA.
    pub(super) fn dma_status(&self) -> u32 {
        let running = self.running_level();
        let mut value = 0;
        for (level, run) in self.runs.iter().enumerate() {
            if !run.has(ACTIVE) {
                continue;
            }
            value |= if running == Some(level) {
                dma_status::OPERATING[level]
            } else if run.has(BEGUN) {
                dma_status::INTERRUPTED[level]
            } else {
                dma_status::WAITING[level]
            };
        }
        if let Some(level) = running {
            let run = &self.runs[level];
            if run.remaining != 0 {
                if on_a_bus(run.read) || on_a_bus(run.write) {
                    value |= dma_status::A_BUS;
                }
                if on_b_bus(run.read) || on_b_bus(run.write) {
                    value |= dma_status::B_BUS;
                }
            }
        }
        if self.dsp.transferring() {
            value |= dma_status::DSP_OPERATING | dma_status::DSP_BUS;
        }
        value
    }
}

impl Scu {
    /// Whether some level has work to do.
    #[must_use]
    pub fn dma_active(&self) -> bool {
        self.state.dma_active()
    }

    /// Whether the next step of the running level uses the bus of the
    /// processors: all but a transfer between the A-bus and the B-bus.
    #[must_use]
    pub fn dma_on_cpu_bus(&self) -> bool {
        const fn outside(address: u32) -> bool {
            on_a_bus(address) || on_b_bus(address)
        }
        let running = self.state.running_level();
        running.is_some_and(|level| {
            let run = &self.state.runs[level];
            if run.remaining == 0 {
                !outside(run.table)
            } else {
                !(outside(run.read) && outside(run.write))
            }
        })
    }

    /// Do one step of the highest running level: read a table entry or move
    /// one unit of up to 32 bits. Returns the level, or `None` when all are
    /// stopped. The board gives a step its duration (U-4831).
    pub fn step_dma(&mut self, bus: &mut impl DmaBus) -> Option<usize> {
        let level = self.state.running_level()?;
        let registers = self.state.dma[level];
        let run = &mut self.state.runs[level];
        run.flags |= BEGUN;
        if run.remaining == 0 {
            run.load_entry(level, bus);
            return Some(level);
        }
        run.move_unit(&registers, bus);
        if run.remaining == 0 && (!run.has(INDIRECT) || run.has(LAST_ENTRY)) {
            self.end_level(level);
        }
        Some(level)
    }

    fn end_level(&mut self, level: usize) {
        let run = self.state.runs[level];
        let registers = &mut self.state.dma[level];
        if run.has(INDIRECT) {
            if registers.keeps_write_address() {
                registers.write_address = run.table;
            }
        } else {
            if registers.keeps_read_address() {
                registers.read_address = run.read;
            }
            if registers.keeps_write_address() {
                registers.write_address = run.write;
            }
        }
        self.state.runs[level] = DmaRun::IDLE;
        self.raise(match level {
            0 => Source::Dma0End,
            1 => Source::Dma1End,
            _ => Source::Dma2End,
        });
        if run.has(HELD) {
            self.state.start_level(level);
        }
    }
}
