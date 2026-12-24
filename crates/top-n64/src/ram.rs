// SPDX-License-Identifier: MPL-2.0
//! Main memory as the interface transfers see it, and the word the
//! processor drives for a narrow write.

/// Access to RDRAM by the transfer engines of the interfaces. Addresses are
/// physical and reach at most 24 bits; the implementor decides what an
/// address without memory does.
pub trait Ram {
    fn read(&mut self, address: u32, bytes: &mut [u8]);
    fn write(&mut self, address: u32, bytes: &[u8]);
}

/// The 32-bit word on the bus when the processor stores the low `bytes`
/// bytes of `register` at `address`, for `bytes` of 1, 2 or 4.
///
/// The processor puts the register on the bus, shifted so that the stored
/// bytes sit on their lanes. The cartridge bus and PIF RAM ignore the size
/// and take the whole word, with the neighbouring register bits above it and
/// zeroes below (`hardware-verified` \[7], `cart_memory/write.rs` and
/// `pif_memory/mod.rs`). A 64-bit store delivers its upper half.
#[must_use]
pub const fn bus_word(address: u32, register: u32, bytes: u32) -> u32 {
    register << (8 * (4 - bytes - (address & (4 - bytes))))
}
