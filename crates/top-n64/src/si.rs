// SPDX-License-Identifier: MPL-2.0
//! Serial interface: the path between main memory and PIF RAM
//! (`doc-verified`, N64brew wiki *Serial Interface*, revision 5663).
//! Registers start at `0x0480_0000`, four bytes apart.

use top_state::pod_struct;

use crate::mi::Interrupt;
use crate::ram::Ram;

/// Register index: the offset from the base divided by four.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    DramAddr = 0,
    /// A write copies the 64 bytes of PIF RAM to main memory.
    PifRead64 = 1,
    PifWrite4 = 2,
    /// A write copies 64 bytes of main memory to PIF RAM.
    PifWrite64 = 4,
    PifRead4 = 5,
    Status = 6,
}

/// Writable bits of the memory address: 24 bits, multiple of 8.
pub const ADDRESS_MASK: u32 = 0x00ff_fff8;

/// Status register bits. The states of the two internal machines (bits 11..8
/// and 7..4) and the pending-read bit 2 are not modelled and read as zero.
pub mod status {
    pub const DMA_BUSY: u32 = 1 << 0;
    /// A processor access to PIF RAM is in progress.
    pub const IO_BUSY: u32 = 1 << 1;
    /// A transfer was started during another one. Only power-on clears it.
    pub const DMA_ERROR: u32 = 1 << 3;
    pub const INTERRUPT: u32 = 1 << 12;
}

/// Work in progress. The discriminant is the saved value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Activity {
    #[default]
    Idle = 0,
    /// PIF RAM to main memory. The PIF runs the joybus frame first.
    ToMemory = 1,
    /// Main memory to PIF RAM.
    ToPif = 2,
    /// A processor write to PIF RAM.
    Write = 3,
}

impl Activity {
    /// RCP cycles that the link to the PIF needs, without the work of the PIF
    /// itself. `derived`: the link has a clock of 16 MHz from the RCP
    /// (`doc-verified` \[6], pin list), taken as a fourth of the RCP clock and
    /// as one bit each time; a packet has 11 bits before its data
    /// (`doc-verified` \[13]). The answer bits are not counted (U-5166).
    #[must_use]
    pub const fn link_cycles(self) -> u32 {
        const BIT: u32 = 4;
        BIT * match self {
            Self::Idle => 0,
            Self::ToMemory | Self::ToPif => 11 + 512,
            Self::Write => 11 + 32,
        }
    }
}

/// Interface state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Si {
    pub dram_address: u32,
    pub error: bool,
    /// See [`Si::activity`].
    pub active: u8,
}

impl Default for Si {
    fn default() -> Self {
        Self::blank()
    }
}

impl Si {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            dram_address: 0,
            error: false,
            active: 0,
        }
    }
}

impl Si {
    /// The work in progress.
    #[must_use]
    pub const fn activity(&self) -> Activity {
        match self.active {
            1 => Activity::ToMemory,
            2 => Activity::ToPif,
            3 => Activity::Write,
            _ => Activity::Idle,
        }
    }

    /// Reads a register by its index. `interrupt` is the interface's latch
    /// in the MIPS interface. What the four transfer registers read is not
    /// documented; they read as zero here.
    #[must_use]
    pub const fn read(&self, index: u32, interrupt: bool) -> u32 {
        if index == Register::DramAddr as u32 {
            return self.dram_address;
        }
        if index != Register::Status as u32 {
            return 0;
        }
        let mut value = match self.activity() {
            Activity::Idle => 0,
            Activity::ToMemory | Activity::ToPif => status::DMA_BUSY,
            Activity::Write => status::DMA_BUSY | status::IO_BUSY,
        };
        if self.error {
            value |= status::DMA_ERROR;
        }
        if interrupt {
            value |= status::INTERRUPT;
        }
        value
    }

    /// Writes a register by its index. A transfer that starts shows in
    /// [`Si::activity`]; the caller ends it with [`Si::finish`] after the time
    /// that the PIF takes (U-5166). The 4-byte transfer registers are not
    /// modelled: U-5158.
    pub fn write(&mut self, index: u32, value: u32) -> Interrupt {
        match index {
            0 => self.dram_address = value & ADDRESS_MASK,
            1 => self.begin(Activity::ToMemory),
            4 => self.begin(Activity::ToPif),
            6 => return Interrupt::Clear,
            _ => {}
        }
        Interrupt::Unchanged
    }

    const fn begin(&mut self, activity: Activity) {
        if matches!(self.activity(), Activity::Idle) {
            self.active = activity as u8;
        } else {
            self.error = true;
        }
    }

    /// A processor write of a whole bus word to PIF RAM, see
    /// [`crate::ram::bus_word`]. It raises the interrupt when it ends, as a
    /// transfer does. While other work goes on it is lost: the *Memory map*
    /// page says so of another write (`doc-verified` \[1]), and the *Serial
    /// Interface* page that writes and transfers are mostly the same to the
    /// hardware and that overlapping ones set the error bit (`doc-verified`
    /// \[13]).
    pub fn write_pif(&mut self, pif_ram: &mut [u8; 64], address: u32, word: u32) {
        if self.activity() != Activity::Idle {
            self.error = true;
            return;
        }
        let offset = (address & 0x3c) as usize;
        pif_ram[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
        self.begin(Activity::Write);
    }

    /// A processor write to an address of the PIF without memory. That it
    /// takes the time of [`Si::write_pif`] is not verified (U-5166).
    pub const fn write_nothing(&mut self) {
        self.begin(Activity::Write);
    }

    /// Ends the work in progress: moves the 64 bytes of a transfer and
    /// raises the interrupt. The memory address register keeps its value,
    /// against the one sentence about it: U-5158.
    pub fn finish(&mut self, pif_ram: &mut [u8; 64], ram: &mut impl Ram) -> Interrupt {
        match self.activity() {
            Activity::Idle => return Interrupt::Unchanged,
            Activity::ToMemory => ram.write(self.dram_address, pif_ram),
            Activity::ToPif => ram.read(self.dram_address, pif_ram),
            Activity::Write => {}
        }
        self.active = Activity::Idle as u8;
        Interrupt::Raise
    }
}

pod_struct!(Si { 1 => dram_address: u32, 2 => error: bool, 3 => active: u8 });
