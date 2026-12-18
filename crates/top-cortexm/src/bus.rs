// SPDX-License-Identifier: MPL-2.0
//! The memory interface of the core, the stop reasons and the host context (header, "Memory
//! system"). The core owns no memory: every fetch, load and store goes through a [`Bus`].

/// What the core was doing when the bus refused an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// An instruction fetch.
    Fetch,
    /// A data read.
    Read,
    /// A data write.
    Write,
}

/// The single non-instruction result of a step (header, "Memory system" note 3).
///
/// Every variant except [`Stop::Blocked`] leaves the architectural state exactly as it was
/// before the instruction, so the debugger sees the faulting instruction. [`Stop::Blocked`]
/// additionally leaves the retired-cycle counter alone and the next step retries the same
/// instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The fetch or access could not complete yet. Retry with another step.
    Blocked,
    /// The bus refused `address` for the given kind of access.
    Fault {
        /// The address the bus refused (an aligned piece of a split unaligned access).
        address: u32,
        /// The kind of access.
        access: Access,
    },
    /// An undefined, unpredictable or unimplemented encoding (`UDF` included).
    Undefined {
        /// Address of the instruction.
        pc: u32,
        /// The encoding: the halfword, or the first halfword in bits 31..16 and the second in
        /// bits 15..0 of a 32-bit instruction.
        op: u32,
    },
    /// A branch that would switch to Arm state (bit 0 of the target clear), or an attempt to
    /// clear the `T` bit.
    InvalidState {
        /// The target address as the instruction produced it.
        target: u32,
    },
    /// A load or store that needs natural alignment and got an unaligned address.
    Unaligned {
        /// The unaligned address.
        address: u32,
    },
    /// `SVC` with its immediate.
    Svc(u8),
    /// `BKPT` with its immediate.
    Bkpt(u8),
}

/// Access to the register file and the retired-cycle counter during a fetch. The cartridge
/// implements host calls at the fetch of a stub address: it reads R0..R3, writes R0 and returns
/// the encoding of `BX LR` as the fetched halfword (header, "Memory system" note 2).
pub struct HostContext<'a> {
    regs: &'a mut [u32; 16],
    cycles: u64,
}

impl<'a> HostContext<'a> {
    pub(crate) fn new(regs: &'a mut [u32; 16], cycles: u64) -> Self {
        Self { regs, cycles }
    }

    /// Register `n` (0..=15). R15 reads as the address of the instruction being fetched.
    #[must_use]
    pub fn reg(&self, n: usize) -> u32 {
        self.regs[n & 15]
    }

    /// Writes R0..R14. A write to R15 is ignored: a host call returns through `BX LR`.
    pub fn set_reg(&mut self, n: usize, value: u32) {
        if n < 15 {
            self.regs[n] = value;
        }
    }

    /// Cycles retired so far, not counting the instruction being fetched.
    #[must_use]
    pub fn cycles(&self) -> u64 {
        self.cycles
    }
}

/// The memory system the core runs on. Addresses handed to `fetch16`, `read16`, `read32`,
/// `write16` and `write32` are always naturally aligned: the core splits an unaligned single
/// access into aligned pieces (little endian, lowest address first) before calling the bus.
pub trait Bus {
    /// Fetches the halfword at the even `address`. A 32-bit instruction is two calls.
    ///
    /// # Errors
    /// [`Stop::Blocked`] to retry later, [`Stop::Fault`] to refuse the address.
    fn fetch16(&mut self, ctx: &mut HostContext<'_>, address: u32) -> Result<u16, Stop>;

    /// Reads a byte.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn read8(&mut self, address: u32) -> Result<u8, Stop>;

    /// Reads a halfword at an even address.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn read16(&mut self, address: u32) -> Result<u16, Stop>;

    /// Reads a word at a multiple-of-four address.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn read32(&mut self, address: u32) -> Result<u32, Stop>;

    /// Writes a byte.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn write8(&mut self, address: u32, value: u8) -> Result<(), Stop>;

    /// Writes a halfword at an even address.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn write16(&mut self, address: u32, value: u16) -> Result<(), Stop>;

    /// Writes a word at a multiple-of-four address.
    ///
    /// # Errors
    /// [`Stop::Blocked`] or [`Stop::Fault`].
    fn write32(&mut self, address: u32, value: u32) -> Result<(), Stop>;
}
