// SPDX-License-Identifier: MPL-2.0
//! The architectural state of the core, as one `Pod` value (header, "Architectural state" and
//! "Test strategy", determinism and savestate).

use top_state::{Pod, StateError};

use crate::alu::{C, N, Q, V, Z};

/// The timing profile the cartridge picks (header, "Timing").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    /// Every instruction costs one cycle.
    Unit,
    /// The Cortex-M4 table with a zero-wait-state memory and `P` = 3.
    M4,
}

/// Value of [`State::last_load`] when the previous instruction was not a pipelinable load.
pub const NO_LOAD: u8 = 0xFF;

/// The `xPSR` bits that hold the flags and the GE field.
pub(crate) const APSR_MASK: u32 = N | Z | C | V | Q | 0x000F_0000;

/// The complete state at an instruction boundary. A restore of a saved copy at any boundary
/// continues exactly as the original run would.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
pub struct State {
    /// R0..R12, SP (R13, the main stack pointer), LR (R14) and the address of the next
    /// instruction (R15, bit 0 clear).
    #[id(1)]
    pub r: [u32; 16],
    /// The flags N, Z, C, V, Q (bits 31..27) and the GE field (bits 19..16). Other bits are zero.
    #[id(2)]
    pub apsr: u32,
    /// The IT state (`firstcond:mask`), zero outside an IT block.
    #[id(3)]
    pub itstate: u8,
    /// The process stack pointer register, stored and read back by `MRS`/`MSR`.
    #[id(4)]
    pub psp: u32,
    /// `PRIMASK` (bit 0).
    #[id(5)]
    pub primask: u32,
    /// `BASEPRI` (8 bits).
    #[id(6)]
    pub basepri: u32,
    /// `FAULTMASK` (bit 0).
    #[id(7)]
    pub faultmask: u32,
    /// `CONTROL` (bits 1..0), stored; `SPSEL` selects nothing.
    #[id(8)]
    pub control: u32,
    /// Whether the exclusive monitor is armed.
    #[id(9)]
    pub excl_valid: bool,
    /// The address the exclusive monitor tracks.
    #[id(10)]
    pub excl_addr: u32,
    /// Destination register of the previous instruction when it was a single load that the
    /// next single access can pipeline behind, otherwise [`NO_LOAD`].
    #[id(11)]
    pub last_load: u8,
    /// Retired cycles.
    #[id(12)]
    pub cycles: u64,
}

impl State {
    /// The reset state: everything zero (`T` is implied).
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            r: [0; 16],
            apsr: 0,
            itstate: 0,
            psp: 0,
            primask: 0,
            basepri: 0,
            faultmask: 0,
            control: 0,
            excl_valid: false,
            excl_addr: 0,
            last_load: NO_LOAD,
            cycles: 0,
        }
    }

    /// The composite `xPSR` as a debugger would show it: flags, GE, IT bits and the `T` bit.
    #[must_use]
    pub fn xpsr(&self) -> u32 {
        let it = u32::from(self.itstate);
        self.apsr | (it & 3) << 25 | (it >> 2) << 10 | 1 << 24
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// [`StateError::InvalidScalar`] when a field holds a value the core never produces.
    pub fn validate(&self) -> Result<(), StateError> {
        let it = self.itstate;
        let ok = self.r[15] & 1 == 0
            && self.apsr & !APSR_MASK == 0
            && (it & 0xF != 0 || it == 0)
            && self.primask <= 1
            && self.basepri <= 0xFF
            && self.faultmask <= 1
            && self.control <= 3
            && (self.last_load == NO_LOAD || self.last_load <= 14);
        if ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::reset()
    }
}
