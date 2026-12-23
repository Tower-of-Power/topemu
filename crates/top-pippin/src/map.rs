// SPDX-License-Identifier: MPL-2.0
//! Physical address decode (crate header, "Memory map").

/// First address of RAM. Offsets inside RAM equal physical addresses.
pub const RAM_BASE: u32 = 0;
/// First address of the ROM.
pub const ROM_BASE: u32 = 0xFFC0_0000;
/// Size of the ROM image in bytes.
pub const ROM_BYTES: usize = 4 * 1024 * 1024;

/// The unit a physical address selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    /// RAM, with the byte offset inside it.
    Ram(u32),
    /// ROM, with the byte offset inside it.
    Rom(u32),
    /// Not established: I/O, expansion or a hole (U-5021).
    Unknown,
}

/// Decode a physical address for a machine with `ram_bytes` of RAM.
#[must_use]
pub const fn decode(address: u32, ram_bytes: u32) -> Region {
    if address < ram_bytes {
        Region::Ram(address)
    } else if address >= ROM_BASE {
        Region::Rom(address - ROM_BASE)
    } else {
        Region::Unknown
    }
}
