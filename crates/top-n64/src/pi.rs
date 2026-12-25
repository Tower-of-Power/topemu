// SPDX-License-Identifier: MPL-2.0
//! Peripheral interface: the cartridge bus (`doc-verified` \[5]). Registers
//! start at `0x0460_0000`, four bytes apart, in the order of [`Register`].
//!
//! # Transfers from the bus to main memory
//!
//! The rules below reproduce every one of the 24 512 transfers recorded on a
//! console by \[8] (`hardware-verified`): 64 memory addresses in the last 128
//! bytes of a page, 383 lengths each, with the bytes written, both address
//! registers, the length register, and a second transfer that continues from
//! the registers.
//!
//! 1. A transfer is cut into blocks. A block ends after 128 bytes, at the end
//!    of a 2 KiB page of main memory, or with the transfer.
//! 2. The internal buffer holds 128 bytes and is filled from the index that
//!    equals the misalignment `m` of the memory address (its low three
//!    bits), so the first block has at most `128 - m` bytes. When the page
//!    ends less than 8 bytes after the address, the second block has that
//!    limit too, although its own address is aligned.
//! 3. The bus moves 16-bit words, so an odd block reads one byte more. Every
//!    block after the first writes that byte.
//! 4. The first block writes `m` bytes less than its length, because the
//!    count starts at the start of the buffer. An odd length is exact here.
//! 5. A first block that fills the buffer to its last two bytes, or that ends
//!    at the page end, writes the extra byte of rule 3 as well.
//! 6. The memory address then moves past the bytes written and up to the
//!    next multiple of 8. The bus address moves past the words read.

use top_state::pod_struct;

use crate::mi::Interrupt;
use crate::ram::Ram;

/// Register index: the offset from the base divided by four.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    DramAddr = 0,
    CartAddr = 1,
    /// Length minus one of a transfer from main memory to the cartridge bus.
    RdLen = 2,
    /// Length minus one of a transfer from the cartridge bus to main memory.
    WrLen = 3,
    Status = 4,
    Dom1Lat = 5,
    Dom1Pwd = 6,
    Dom1Pgs = 7,
    Dom1Rls = 8,
    Dom2Lat = 9,
    Dom2Pwd = 10,
    Dom2Pgs = 11,
    Dom2Rls = 12,
}

/// Writable bits of the memory address: 24 bits, even
/// (`hardware-verified` \[7], `cart_memory/dma.rs`).
pub const DRAM_ADDRESS_MASK: u32 = 0x00ff_fffe;

/// Writable bits of the bus address: even (`hardware-verified` \[7]).
pub const CART_ADDRESS_MASK: u32 = 0xffff_fffe;

/// Writable bits of the length registers.
pub const LENGTH_MASK: u32 = 0x00ff_ffff;

/// Status register bits as read.
pub mod status {
    pub const DMA_BUSY: u32 = 1 << 0;
    /// A processor write is still on the bus.
    pub const IO_BUSY: u32 = 1 << 1;
    /// A register was written during a transfer.
    pub const DMA_ERROR: u32 = 1 << 2;
    pub const INTERRUPT: u32 = 1 << 3;
    /// As written: stops the interface.
    pub const RESET: u32 = 1 << 0;
    /// As written: acknowledges the interrupt.
    pub const CLEAR_INTERRUPT: u32 = 1 << 1;
}

/// RCP cycles that a block costs besides its bus words and addresses:
/// `derived` from the times recorded by \[8], where each further block adds
/// about that much. Those times are taken by a polling processor, so the
/// constant is good to a few cycles only.
const BLOCK_CYCLES: u32 = 25;

/// Devices on the cartridge bus. Addresses are even.
pub trait CartridgeBus {
    /// The interface puts an address on the bus: at the start of a burst and
    /// again at every page of the domain. Between two of these a device
    /// counts by itself, and [`crate::flash`] counts differently from the
    /// interface. The other calls carry the address that the interface has
    /// reached.
    fn latch(&mut self, _address: u32) {}

    fn read(&mut self, address: u32) -> u16;
    fn write(&mut self, address: u32, value: u16);
}

/// What a read returns where no device drives the bus: the low half of the
/// address, which is still on the shared lines (`doc-verified`).
#[must_use]
pub const fn open_bus(address: u32) -> u16 {
    let [_, _, high, low] = address.to_be_bytes();
    u16::from_be_bytes([high, low])
}

/// Bus timing of one domain. Times are in RCP clocks minus one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Domain {
    /// Time between the address and the first strobe.
    pub latch: u8,
    /// Time the read or write strobe stays low.
    pub pulse: u8,
    /// Page size code: a page is `2^(code + 2)` bytes.
    pub page: u8,
    /// Time between 16-bit words.
    pub release: u8,
}

impl Default for Domain {
    fn default() -> Self {
        Self::blank()
    }
}

impl Domain {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            latch: 0,
            pulse: 0,
            page: 0,
            release: 0,
        }
    }
}

/// The values retail cartridges program for domain 1 (`doc-verified` \[5]).
pub const RETAIL_DOMAIN1: Domain = Domain {
    latch: 64,
    pulse: 18,
    page: 7,
    release: 3,
};

impl Domain {
    /// Page size in bytes.
    #[must_use]
    pub fn page_bytes(self) -> u32 {
        1 << (u32::from(self.page) + 2)
    }

    /// Whether an address inside a burst is sent on the bus.
    #[must_use]
    pub fn sends(self, address: u32) -> bool {
        address & (self.page_bytes() - 1) == 0
    }

    /// RCP cycles that `words` 16-bit words from `address` on take on the
    /// bus. The address is sent at the start and again at every page. A
    /// burst that `continues` an earlier one sends none until the next page.
    #[must_use]
    pub fn cycles(self, address: u32, words: u32, continues: bool) -> u32 {
        let page = self.page_bytes();
        let offset = address & (page - 1);
        let mut pages = (offset + 2 * words).div_ceil(page);
        if continues && offset != 0 {
            pages -= 1;
        }
        let word = u32::from(self.pulse) + u32::from(self.release) + 2;
        pages * (u32::from(self.latch) + 1) + words * word
    }

    const fn read(self, index: u32) -> u32 {
        (match index {
            0 => self.latch,
            1 => self.pulse,
            2 => self.page,
            _ => self.release,
        }) as u32
    }

    const fn write(&mut self, index: u32, value: u32) {
        let byte = value.to_le_bytes()[0];
        match index {
            0 => self.latch = byte,
            1 => self.pulse = byte,
            2 => self.page = byte & 0xf,
            _ => self.release = byte & 3,
        }
    }
}

/// Interface state.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the flags are independent bits of the hardware"
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pi {
    /// Main-memory address; bit 0 is fixed at zero.
    pub dram_address: u32,
    pub cart_address: u32,
    pub error: bool,
    pub domain1: Domain,
    pub domain2: Domain,
    /// Bytes left of the transfer in progress; 0 when there is none.
    pub remaining: u32,
    /// The transfer goes from main memory to the bus.
    pub to_bus: bool,
    /// No block of the transfer has moved yet.
    pub first: bool,
    /// Bytes that the buffer takes in the next block.
    pub limit: u32,
    /// What the length registers read.
    pub length: u32,
    /// A processor write is on the bus, with this word.
    pub io_busy: bool,
    pub io_word: u32,
}

impl Default for Pi {
    fn default() -> Self {
        Self::blank()
    }
}

impl Pi {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            dram_address: 0,
            cart_address: 0,
            error: false,
            domain1: Domain::blank(),
            domain2: Domain::blank(),
            remaining: 0,
            to_bus: false,
            first: false,
            limit: 0,
            length: 0,
            io_busy: false,
            io_word: 0,
        }
    }
}

impl Pi {
    /// The bus domain of an address (`doc-verified`): the disk drive
    /// registers and the save memory are in domain 2.
    #[must_use]
    pub const fn domain(&self, address: u32) -> Domain {
        match address >> 24 {
            0x05 | 0x08..=0x0f => self.domain2,
            _ => self.domain1,
        }
    }

    /// Reads a register by its index. `interrupt` is the interface's latch
    /// in the MIPS interface.
    #[must_use]
    pub const fn read(&self, index: u32, interrupt: bool) -> u32 {
        match index {
            0 => self.dram_address,
            1 => self.cart_address,
            2 | 3 => self.length,
            4 => {
                let mut value = 0;
                if self.remaining != 0 {
                    value |= status::DMA_BUSY;
                }
                if self.io_busy {
                    value |= status::IO_BUSY;
                }
                if self.error {
                    value |= status::DMA_ERROR;
                }
                if interrupt {
                    value |= status::INTERRUPT;
                }
                value
            }
            5..=8 => self.domain1.read(index - 5),
            9..=12 => self.domain2.read(index - 9),
            _ => 0,
        }
    }

    /// Writes a register by its index. A write to a length register starts a
    /// transfer, whose blocks [`Pi::block`] moves.
    ///
    /// A write other than to the status while a transfer or a processor write
    /// is on the bus changes nothing and sets the error bit (`reference`
    /// \[10]; \[5] names the bit only).
    pub fn write(&mut self, index: u32, value: u32) -> Interrupt {
        if index == Register::Status as u32 {
            if value & status::RESET != 0 {
                self.remaining = 0;
                self.io_busy = false;
                self.error = false;
            }
            return if value & status::CLEAR_INTERRUPT != 0 {
                Interrupt::Clear
            } else {
                Interrupt::Unchanged
            };
        }
        if self.remaining != 0 || self.io_busy {
            self.error = true;
            return Interrupt::Unchanged;
        }
        match index {
            0 => self.dram_address = value & DRAM_ADDRESS_MASK,
            1 => self.cart_address = value & CART_ADDRESS_MASK,
            2 | 3 => {
                self.remaining = (value & LENGTH_MASK) + 1;
                self.to_bus = index == Register::RdLen as u32;
                self.first = true;
                self.limit = 128 - (self.dram_address & 7);
            }
            5..=8 => self.domain1.write(index - 5, value),
            9..=12 => self.domain2.write(index - 9, value),
            _ => {}
        }
        Interrupt::Unchanged
    }

    /// Bytes up to the end of the memory page, and those of the next block.
    fn block_size(&self) -> (u32, u32) {
        let page = 0x800 - (self.dram_address & 0x7ff);
        (page, self.remaining.min(page).min(self.limit))
    }

    /// RCP cycles that the next block of the transfer in progress takes, or
    /// `None` when there is no transfer.
    #[must_use]
    pub fn block_cycles(&self) -> Option<u32> {
        let (_, size) = self.block_size();
        let domain = self.domain(self.cart_address);
        (size != 0)
            .then(|| domain.cycles(self.cart_address, size.div_ceil(2), !self.first) + BLOCK_CYCLES)
    }

    /// Moves one block of the transfer in progress and returns the RCP
    /// cycles that it takes. The transfer is over, and the caller raises the
    /// interrupt after those cycles, when `remaining` is zero.
    pub fn block(&mut self, bus: &mut impl CartridgeBus, ram: &mut impl Ram) -> u32 {
        let misalignment = self.dram_address & 7;
        let (page, size) = self.block_size();
        let Some(cycles) = self.block_cycles() else {
            return 0;
        };
        let words = size.div_ceil(2);
        let domain = self.domain(self.cart_address);
        if self.first && !domain.sends(self.cart_address) {
            bus.latch(self.cart_address);
        }
        let mut buffer = [0; 128];
        let bytes = &mut buffer[..2 * words as usize];
        self.length = 0x7f;
        if self.remaining <= 8 {
            self.length -= misalignment;
        }
        self.limit = 128;
        let written = if self.to_bus {
            // Not measured by [8]: whole blocks, U-5165.
            ram.read(self.dram_address, bytes);
            let mut address = self.cart_address;
            for word in bytes.chunks_exact(2) {
                if domain.sends(address) {
                    bus.latch(address);
                }
                bus.write(address, u16::from_be_bytes([word[0], word[1]]));
                address = address.wrapping_add(2);
            }
            2 * words
        } else {
            let mut address = self.cart_address;
            for word in bytes.chunks_exact_mut(2) {
                if domain.sends(address) {
                    bus.latch(address);
                }
                word.copy_from_slice(&bus.read(address).to_be_bytes());
                address = address.wrapping_add(2);
            }
            let written = if self.first {
                if page < 8 {
                    self.limit = 128 - misalignment;
                }
                let full = size == page || size + misalignment >= 126;
                let count = if full { 2 * words } else { size };
                count.saturating_sub(misalignment)
            } else {
                2 * words
            };
            ram.write(self.dram_address, &bytes[..written as usize]);
            written
        };
        self.first = false;
        self.dram_address = (self.dram_address + written).next_multiple_of(8) & DRAM_ADDRESS_MASK;
        self.cart_address = self.cart_address.wrapping_add(2 * words);
        self.remaining -= size;
        cycles
    }

    /// A processor write to the bus. `word` is the whole bus word, see
    /// [`crate::ram::bus_word`]. Returns the RCP cycles until the write is
    /// over and [`Pi::finish_write`] is due, or `None` when an earlier write
    /// still holds the bus and this one is lost.
    ///
    /// Both rules are `hardware-verified` \[7], `cart_memory/write.rs`. The
    /// address is even, not a multiple of 4, as for [`Pi::read_bus`]
    /// (`doc-verified` \[1], *Memory map*).
    pub fn write_bus(
        &mut self,
        bus: &mut impl CartridgeBus,
        address: u32,
        word: u32,
    ) -> Option<u32> {
        if self.io_busy {
            return None;
        }
        let address = address & !1;
        self.io_busy = true;
        self.io_word = word;
        let [a, b, c, d] = word.to_be_bytes();
        let (domain, second) = (self.domain(address), address.wrapping_add(2));
        bus.latch(address);
        bus.write(address, u16::from_be_bytes([a, b]));
        if domain.sends(second) {
            bus.latch(second);
        }
        bus.write(second, u16::from_be_bytes([c, d]));
        self.cart_address = address.wrapping_add(4);
        Some(domain.cycles(address, 2, false))
    }

    /// Whether the buffer holds the next block. A saved state is checked with
    /// this.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.limit <= 128
    }

    /// The processor write has left the bus.
    pub const fn finish_write(&mut self) {
        self.io_busy = false;
    }

    /// A processor read of the bus: the word on the processor's bus, and the
    /// RCP cycles of the access. The interface ignores only bit 0 of the
    /// address, so for an address that is not a multiple of 4 the word is not
    /// the one that the processor expects: a halfword read at 2 gives the
    /// halfword at 4 (`hardware-verified` \[7], `cart_memory/mod.rs`).
    ///
    /// A read while a write holds the bus returns the written word whatever
    /// the address, and ends the wait (`hardware-verified` \[7]).
    pub fn read_bus(&mut self, bus: &mut impl CartridgeBus, address: u32) -> (u32, u32) {
        let address = address & !1;
        let domain = self.domain(address);
        let cycles = domain.cycles(address, 2, false);
        if self.io_busy {
            self.io_busy = false;
            return (self.io_word, cycles);
        }
        let second = address.wrapping_add(2);
        bus.latch(address);
        let high = u32::from(bus.read(address));
        if domain.sends(second) {
            bus.latch(second);
        }
        let low = u32::from(bus.read(second));
        self.cart_address = address.wrapping_add(4);
        (high << 16 | low, cycles)
    }
}

pod_struct!(Domain { 1 => latch: u8, 2 => pulse: u8, 3 => page: u8, 4 => release: u8 });
pod_struct!(Pi {
    1 => dram_address: u32, 2 => cart_address: u32, 3 => error: bool, 4 => domain1: Domain,
    5 => domain2: Domain, 6 => remaining: u32, 7 => to_bus: bool, 8 => first: bool,
    9 => limit: u32, 10 => length: u32, 11 => io_busy: bool, 12 => io_word: u32,
});
