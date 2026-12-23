// SPDX-License-Identifier: MPL-2.0
//! Peripheral interface: the cartridge bus (`doc-verified` \[5]). Registers
//! start at `0x0460_0000`, four bytes apart, in the order of [`Register`].

use top_state::pod_struct;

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

/// Bus timing of one domain. Times are in RCP clocks minus one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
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
}

/// Interface state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pi {
    /// Main-memory address; bit 0 is fixed at zero.
    pub dram_address: u32,
    pub cart_address: u32,
    pub status: u32,
    pub domain1: Domain,
    pub domain2: Domain,
}

pod_struct!(Domain { 1 => latch: u8, 2 => pulse: u8, 3 => page: u8, 4 => release: u8 });
pod_struct!(Pi {
    1 => dram_address: u32, 2 => cart_address: u32, 3 => status: u32, 4 => domain1: Domain,
    5 => domain2: Domain,
});
