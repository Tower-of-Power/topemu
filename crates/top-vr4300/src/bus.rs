// SPDX-License-Identifier: MPL-2.0
//! The system interface: what the processor asks of the companion chip.
//!
//! The processor makes a request when an access is not cached, when a cache
//! line has to be filled and when one is written back. Data moves over a
//! 32-bit bus, one word for each beat (`official` \[1] ch. 12).
//!
//! The processor does not know how long memory takes. The machine answers
//! that with [`Bus::clocks`], and the answer is part of what
//! [`crate::Cpu::step`] returns. The manual gives the processor's own share
//! of the stall of a line fill, in processor clocks around the memory time:
//! 7 or 8 for a data line and 13 or 14 for an instruction line (`official`
//! \[1] tables 11-1 and 11-2). The memory time on this board is U-5103.
//!
//! [`crate::Cpu::part`] makes at most one request, so that other devices can
//! use memory between two requests of one instruction.

/// Bytes of an instruction cache line (`official` \[1] ch. 11).
pub const INSTRUCTION_LINE: u32 = 32;
/// Bytes of a data cache line (`official` \[1] ch. 11).
pub const DATA_LINE: u32 = 16;

/// One request on the system interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// An instruction word that is not cached.
    Fetch,
    /// A load that is not cached, with its size in bytes.
    Read(u32),
    /// A store that is not cached, with its size in bytes.
    Write(u32),
    /// A line for the instruction cache.
    InstructionFill,
    /// A line for the data cache.
    DataFill,
    /// A line from the instruction cache.
    InstructionWriteBack,
    /// A line from the data cache.
    DataWriteBack,
}

impl Access {
    /// Data words on the bus. A store of up to four bytes is one beat, and
    /// the unaligned forms with five to seven bytes are two.
    #[must_use]
    pub const fn beats(self) -> u32 {
        let bytes = match self {
            Self::Fetch => 4,
            Self::Read(bytes) | Self::Write(bytes) => bytes,
            Self::InstructionFill | Self::InstructionWriteBack => INSTRUCTION_LINE,
            Self::DataFill | Self::DataWriteBack => DATA_LINE,
        };
        bytes.div_ceil(4)
    }
}

/// Physical memory as the processor sees it. Data is big-endian: the first
/// byte in memory is the most significant of the `bytes` that are used.
pub trait Bus {
    /// Reads 1, 2, 4 or 8 bytes at an aligned physical address into the low
    /// bits of the result.
    fn read(&mut self, physical: u32, bytes: u32) -> u64;

    /// Writes the low `bytes` bytes of `value`, 1 to 8. The unaligned store
    /// forms use the odd sizes; a write never crosses 8 bytes.
    fn write(&mut self, physical: u32, bytes: u32, value: u64);

    /// Reads a cache line: two or four doublewords at an address that is
    /// aligned to the size of the line.
    fn read_line(&mut self, physical: u32, line: &mut [u64]) {
        for (index, value) in (0..).zip(line) {
            *value = self.read(physical.wrapping_add(8 * index), 8);
        }
    }

    /// Writes a cache line.
    fn write_line(&mut self, physical: u32, line: &[u64]) {
        for (index, value) in (0..).zip(line) {
            self.write(physical.wrapping_add(8 * index), 8, *value);
        }
    }

    /// Processor clocks the pipeline waits for a request that was just made.
    fn clocks(&mut self, access: Access, physical: u32) -> u32 {
        let _ = (access, physical);
        0
    }
}

/// What a part contributes to the timing and interlocks at retirement.
#[derive(Default)]
pub(crate) struct Timing {
    pub clocks: u32,
    /// The step used the data cache.
    pub data_cache: bool,
    /// The step wrote to the data cache.
    pub stored: bool,
}

/// The bus during one part of an instruction.
pub(crate) struct Port<'a, B> {
    bus: &'a mut B,
    /// The one request of this part was made.
    pub used: bool,
    pub timing: Timing,
}

impl<'a, B: Bus> Port<'a, B> {
    pub fn new(bus: &'a mut B) -> Self {
        Self {
            bus,
            used: false,
            timing: Timing::default(),
        }
    }

    fn spend(&mut self, access: Access, physical: u32) {
        debug_assert!(!self.used, "a part makes one request");
        self.used = true;
        self.timing.clocks = self
            .timing
            .clocks
            .saturating_add(self.bus.clocks(access, physical));
    }

    pub fn fetch(&mut self, physical: u32) -> u32 {
        let value = self.bus.read(physical, 4) as u32;
        self.spend(Access::Fetch, physical);
        value
    }

    pub fn read(&mut self, physical: u32, bytes: u32) -> u64 {
        let value = self.bus.read(physical, bytes);
        self.spend(Access::Read(bytes), physical);
        value
    }

    pub fn write(&mut self, physical: u32, bytes: u32, value: u64) {
        self.bus.write(physical, bytes, value);
        self.spend(Access::Write(bytes), physical);
    }

    pub fn fill(&mut self, access: Access, physical: u32, line: &mut [u64]) {
        self.bus.read_line(physical, line);
        self.spend(access, physical);
    }

    pub fn write_back(&mut self, access: Access, physical: u32, line: &[u64]) {
        self.bus.write_line(physical, line);
        self.spend(access, physical);
    }
}
