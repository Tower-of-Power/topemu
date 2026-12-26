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
//!    address marks the last entry (item 25). Every level loads a 20-bit byte
//!    count from the entry and expands zero to `100000h` bytes (R-07
//!    consensus, reference 5 of the crate header). Descriptor fetches step by
//!    the level's read add value (0 or 4 bytes) from the word-aligned table
//!    pointer. With the write address update bit `DnW` moves to the entry
//!    after the last one (p. 25).
//! 6. **Legality.** Direct mode validates both 27-bit endpoints against the
//!    A (`0200_0000..=058F_FFFF`), B (`05A0_0000..=05FB_FFFF`) and C
//!    (`0600_0000..=07FF_FFFF`) buses. Same-bus requests or endpoints outside
//!    those buses reject the transfer before any payload access, leave
//!    address registers unchanged and raise [`Source::DmaIllegal`] (vector
//!    `4Ch`, level 3, IST bit 12; R-07 consensus). Indirect mode never raises
//!    [`Source::DmaIllegal`] (item 24): an undecodable table pointer or a bad
//!    first entry declines silently without a normal end, a bad middle entry
//!    skips its payload and a bad last entry ends without a normal end.
//! 7. **End.** A completed transfer raises its DMA end interrupt.
//!
//! ## Choices the documents leave open (U-4830)
//!
//! - A count that is not a multiple of 4 ends with a short unit. The manual
//!   uses such counts in its examples but does not describe them.
//! - A read address inside a long word reads both long words it touches, so
//!   the bytes stay in order. A B-bus write ignores address bit 0.
//! - Outside the B-bus every write add code other than 0 adds 4.
//! - Cross-bus B→C (including VDP2) and B/C→A direct routes pass the bus
//!   check; device effects on those software-forbidden routes remain U-4830.
//! - A forced stop ends every level without an interrupt or an address
//!   update. Item 14 withdraws the function.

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

/// Bit 31 of the read address of an entry.
const END_CODE: u32 = 1 << 31;
/// Byte count mask of an indirect table entry on every level (20 bits, R-07).
pub const INDIRECT_COUNT_MASK: u32 = 0x000F_FFFF;

/// Outcome of attempting to start a DMA level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StartOutcome {
    /// Level activated, or a retrigger was queued while already active.
    Started,
    /// Direct route failed the bus check and raised [`Source::DmaIllegal`].
    Illegal,
    /// Indirect table pointer was undecodable; declined silently (item 24).
    Ignored,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EndpointBus {
    A,
    B,
    C,
}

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

/// The address is on the A-bus (`0200_0000..=058F_FFFF`, R-07 M1/Y1).
#[must_use]
pub const fn on_a_bus(address: u32) -> bool {
    matches!(address, 0x0200_0000..=0x058F_FFFF)
}

/// The address is on the B-bus: SCSP, VDP1 or VDP2 (`05A0_0000..=05FB_FFFF`, R-07 M1/Y1).
#[must_use]
pub const fn on_b_bus(address: u32) -> bool {
    matches!(address, 0x05A0_0000..=0x05FB_FFFF)
}

/// The address is on the C-bus: high work RAM (`0600_0000..=07FF_FFFF`, R-07 M1/Y1).
#[must_use]
pub const fn on_c_bus(address: u32) -> bool {
    matches!(address, 0x0600_0000..=0x07FF_FFFF)
}

const fn endpoint_bus(address: u32) -> Option<EndpointBus> {
    if on_a_bus(address) {
        Some(EndpointBus::A)
    } else if on_b_bus(address) {
        Some(EndpointBus::B)
    } else if on_c_bus(address) {
        Some(EndpointBus::C)
    } else {
        None
    }
}

/// Whether the SCU DMA bus check accepts a payload transfer between two 27-bit
/// addresses: both endpoints must decode to A, B or C and sit on different
/// buses (R-07 consensus).
#[must_use]
pub const fn route_legal(read_address: u32, write_address: u32) -> bool {
    match (endpoint_bus(read_address), endpoint_bus(write_address)) {
        (Some(src), Some(dst)) => !matches!(
            (src, dst),
            (EndpointBus::A, EndpointBus::A)
                | (EndpointBus::B, EndpointBus::B)
                | (EndpointBus::C, EndpointBus::C)
        ),
        _ => false,
    }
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
        let max_remaining = if self.has(INDIRECT) {
            INDIRECT_COUNT_MASK + 1
        } else {
            DmaLevel::count_mask(level) + 1
        };
        let known = self.flags & !FLAGS == 0
            && self.read & !DMA_ADDRESS_MASK == 0
            && self.write & !DMA_ADDRESS_MASK == 0
            && self.table & !DMA_ADDRESS_MASK == 0
            && self.remaining <= max_remaining;
        // Only an indirect level between two entries has nothing left.
        let resumable =
            !self.has(ACTIVE) || self.remaining != 0 || self.has(INDIRECT) && !self.has(LAST_ENTRY);
        known && resumable
    }

    fn load_entry(&mut self, registers: &DmaLevel, bus: &mut impl DmaBus) {
        let step = registers.read_add();
        let base = self.table & !3;
        let [count, write, read] = [0, step, step * 2]
            .map(|offset| bus.read(base.wrapping_add(offset) & DMA_ADDRESS_MASK));
        self.table = base.wrapping_add(step * 3) & DMA_ADDRESS_MASK;
        let masked = count & INDIRECT_COUNT_MASK;
        self.remaining = if masked == 0 {
            INDIRECT_COUNT_MASK + 1
        } else {
            masked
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

    pub(super) fn start_level(&mut self, level: usize) -> StartOutcome {
        let run = &mut self.runs[level];
        if run.has(ACTIVE) {
            run.flags |= HELD;
            return StartOutcome::Started;
        }
        let registers = self.dma[level];
        if registers.indirect() {
            if endpoint_bus(registers.write_address).is_none() {
                return StartOutcome::Ignored;
            }
        } else if !route_legal(registers.read_address, registers.write_address) {
            self.status |= Source::DmaIllegal.bit();
            self.present();
            return StartOutcome::Illegal;
        }
        self.runs[level] = DmaRun::start(&registers, level);
        StartOutcome::Started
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
                let _ = self.start_level(level);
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
        let was_begun = self.state.runs[level].has(BEGUN);
        let run = &mut self.state.runs[level];
        run.flags |= BEGUN;
        if run.remaining == 0 {
            run.load_entry(&registers, bus);
            if !route_legal(run.read, run.write) {
                if !was_begun || run.has(LAST_ENTRY) {
                    let held = run.has(HELD);
                    self.state.runs[level] = DmaRun::IDLE;
                    if held {
                        let _ = self.state.start_level(level);
                    }
                } else {
                    run.remaining = 0;
                }
            }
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
            let _ = self.state.start_level(level);
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::Config;
    use top_state::Stateful;

    #[test]
    fn validate_bounds_remaining_by_mode_and_level() {
        let config = Config { version: 4 };
        for level in [1_usize, 2] {
            let mut state = ScuState::power_on();
            // Direct mode on levels 1 and 2 rejects 20-bit remaining (> 4 KiB).
            state.runs[level] = DmaRun {
                flags: ACTIVE,
                read: 0x0200_0000,
                write: 0x05C0_0000,
                remaining: 0x1004,
                table: 0,
            };
            assert!(Scu::validate(&state, &config).is_err());

            // Indirect mode on levels 1 and 2 accepts 20-bit remaining up to 1 MiB.
            for remaining in [0x1004, 0x0010_0000] {
                state.runs[level].flags = ACTIVE | INDIRECT;
                state.runs[level].remaining = remaining;
                assert!(Scu::validate(&state, &config).is_ok());
            }

            // More than 1 MiB is rejected even in indirect mode.
            state.runs[level].remaining = 0x0010_0001;
            assert!(Scu::validate(&state, &config).is_err());
        }
    }
}
