// SPDX-License-Identifier: MPL-2.0
//! The physical bus the core drives.
//!
//! The core translates effective addresses itself (`mmu`) and presents
//! physical addresses. Values are big-endian: a byte is in bits 7:0 of the
//! value, a halfword in bits 15:0, a word in bits 31:0 and a doubleword in
//! all 64 bits, with the byte at the lowest address most significant.
//!
//! A bus can end a transfer with an error. The processor turns that into a
//! machine check exception (`exception::Exception::MachineCheck`). This is
//! the fault result the shared bus interfaces lack today (KERNEL-GAP K3 of
//! the Pippin plan); it is local to this crate until the kernel has one.

/// Transfer width in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Size {
    Byte = 1,
    Half = 2,
    Word = 4,
    /// A floating-point double moved in one 64-bit beat.
    Double = 8,
}

impl Size {
    /// Number of bytes moved.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        self as u32
    }
}

/// Why the processor makes the transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// Instruction fetch.
    Fetch,
    /// Data load.
    Read,
    /// Data store.
    Write,
}

/// The bus ended the transfer with an error (the transfer-error
/// acknowledge input).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusFault;

/// The memory system seen by the processor.
pub trait Bus {
    /// Read `size` bytes at the physical `address`. `access` is
    /// [`Access::Fetch`] or [`Access::Read`].
    ///
    /// # Errors
    /// [`BusFault`] when the bus signals a transfer error.
    fn read(&mut self, address: u32, size: Size, access: Access) -> Result<u64, BusFault>;

    /// Write the low `size` bytes of `value` at the physical `address`.
    ///
    /// # Errors
    /// [`BusFault`] when the bus signals a transfer error.
    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault>;
}

impl<B: Bus + ?Sized> Bus for &mut B {
    fn read(&mut self, address: u32, size: Size, access: Access) -> Result<u64, BusFault> {
        (**self).read(address, size, access)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        (**self).write(address, size, value)
    }
}
