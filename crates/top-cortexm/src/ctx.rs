// SPDX-License-Identifier: MPL-2.0
//! The execution context of one instruction: a working copy of the state, the bus and the
//! helpers that read registers, write flags, access memory and charge cycles.
//!
//! The copy is the reason a stopped instruction changes nothing: the decoder works on `st`, and
//! the step commits it only after the instruction completed without a [`Stop`].

use crate::alu::{C, N, Q, V, Z};
use crate::bus::{Bus, Stop};
use crate::state::{NO_LOAD, State};

/// Refill cycles after a change of PC in the `M4` profile (header, "Timing").
pub(crate) const PIPE: u32 = 3;

/// Marks "no index register" for the load pipelining test.
pub(crate) const NO_REG: u32 = 0xFF;

pub(crate) struct Ctx<'a, B: Bus> {
    pub st: State,
    pub bus: &'a mut B,
    /// Address of the instruction.
    pub addr: u32,
    /// The encoding for `Stop::Undefined`.
    pub op: u32,
    /// Where execution continues (default: the next instruction).
    pub next: u32,
    /// Cycles of the instruction in the `M4` profile.
    pub cy: u32,
    /// Set by a single load that a following access can pipeline behind.
    pub load_dest: u8,
    /// The instruction runs inside an IT block (ITSTATE low nibble non-zero before it).
    pub in_it: bool,
}

impl<B: Bus> Ctx<'_, B> {
    pub fn undef(&self) -> Stop {
        Stop::Undefined {
            pc: self.addr,
            op: self.op,
        }
    }

    /// Value of register `n` as the instruction sees it: R15 reads the instruction address
    /// plus four.
    pub fn reg(&self, n: u32) -> u32 {
        if n == 15 {
            self.addr.wrapping_add(4)
        } else {
            self.st.r[n as usize]
        }
    }

    /// Writes R0..R14. R15 is written through [`Ctx::branch`] and friends only.
    pub fn set(&mut self, n: u32, value: u32) {
        debug_assert!(n < 15);
        self.st.r[n as usize] = value;
    }

    /// `Align(PC, 4)` as `ADR` and the literal loads use it.
    pub fn pc_aligned(&self) -> u32 {
        self.addr.wrapping_add(4) & !3
    }

    pub fn flag_c(&self) -> bool {
        self.st.apsr & C != 0
    }

    pub fn set_nz(&mut self, value: u32) {
        self.st.apsr &= !(N | Z);
        if value >> 31 != 0 {
            self.st.apsr |= N;
        }
        if value == 0 {
            self.st.apsr |= Z;
        }
    }

    pub fn set_c(&mut self, carry: bool) {
        self.st.apsr = (self.st.apsr & !C) | if carry { C } else { 0 };
    }

    /// N, Z, C and V from an `AddWithCarry` result.
    pub fn set_nzcv(&mut self, value: u32, carry: bool, overflow: bool) {
        self.set_nz(value);
        self.st.apsr &= !(C | V);
        if carry {
            self.st.apsr |= C;
        }
        if overflow {
            self.st.apsr |= V;
        }
    }

    pub fn set_q(&mut self) {
        self.st.apsr |= Q;
    }

    /// The condition of the last instruction of the IT block: `ITSTATE[3:0] == 1000`.
    pub fn last_in_it(&self) -> bool {
        self.st.itstate & 0xF == 0x8
    }

    /// `BranchWritePC`: ordinary branch, bit 0 of the target is ignored.
    pub fn branch(&mut self, target: u32) {
        self.next = target & !1;
        self.cy += PIPE;
    }

    /// `BXWritePC`: interworking branch. A clear bit 0 asks for Arm state, which does not exist.
    pub fn bx(&mut self, target: u32) -> Result<(), Stop> {
        if target & 1 == 0 {
            return Err(Stop::InvalidState { target });
        }
        self.branch(target);
        Ok(())
    }

    /// A branch instruction in an IT block must be the last one.
    pub fn check_branch_in_it(&self) -> Result<(), Stop> {
        if self.in_it && !self.last_in_it() {
            Err(self.undef())
        } else {
            Ok(())
        }
    }

    /// Cost of a single load or store: two cycles, one less when it follows a single load whose
    /// destination is not used in this access's address (header, "Timing" note 1).
    pub fn single_cost(&mut self, base: u32, index: u32) {
        let last = u32::from(self.st.last_load);
        self.cy = if self.st.last_load != NO_LOAD && last != base && last != index {
            1
        } else {
            2
        };
    }

    // --- memory ---

    /// A load of 1, 2 or 4 bytes at any alignment, split into aligned bus accesses. An
    /// unaligned access costs one or two extra cycles.
    pub fn load(&mut self, a: u32, bytes: u32) -> Result<u32, Stop> {
        match bytes {
            1 => self.bus.read8(a).map(u32::from),
            2 => {
                if a & 1 == 0 {
                    self.bus.read16(a).map(u32::from)
                } else {
                    let lo = self.bus.read8(a)?;
                    let hi = self.bus.read8(a.wrapping_add(1))?;
                    self.cy += 1;
                    Ok(u32::from(lo) | u32::from(hi) << 8)
                }
            }
            _ => match a & 3 {
                0 => self.bus.read32(a),
                2 => {
                    let lo = self.bus.read16(a)?;
                    let hi = self.bus.read16(a.wrapping_add(2))?;
                    self.cy += 1;
                    Ok(u32::from(lo) | u32::from(hi) << 16)
                }
                _ => {
                    let b0 = self.bus.read8(a)?;
                    let mid = self.bus.read16(a.wrapping_add(1))?;
                    let b3 = self.bus.read8(a.wrapping_add(3))?;
                    self.cy += 2;
                    Ok(u32::from(b0) | u32::from(mid) << 8 | u32::from(b3) << 24)
                }
            },
        }
    }

    /// A store of 1, 2 or 4 bytes at any alignment, split like [`Ctx::load`]. Every store
    /// disarms the exclusive monitor.
    pub fn store(&mut self, a: u32, bytes: u32, value: u32) -> Result<(), Stop> {
        self.st.excl_valid = false;
        match bytes {
            1 => self.bus.write8(a, value as u8),
            2 => {
                if a & 1 == 0 {
                    self.bus.write16(a, value as u16)
                } else {
                    self.bus.write8(a, value as u8)?;
                    self.bus.write8(a.wrapping_add(1), (value >> 8) as u8)?;
                    self.cy += 1;
                    Ok(())
                }
            }
            _ => match a & 3 {
                0 => self.bus.write32(a, value),
                2 => {
                    self.bus.write16(a, value as u16)?;
                    self.bus.write16(a.wrapping_add(2), (value >> 16) as u16)?;
                    self.cy += 1;
                    Ok(())
                }
                _ => {
                    self.bus.write8(a, value as u8)?;
                    self.bus.write16(a.wrapping_add(1), (value >> 8) as u16)?;
                    self.bus.write8(a.wrapping_add(3), (value >> 24) as u8)?;
                    self.cy += 2;
                    Ok(())
                }
            },
        }
    }

    /// A load that needs natural alignment (`LDM`, `POP`, `LDRD`, exclusives).
    pub fn load_aligned(&mut self, a: u32, bytes: u32) -> Result<u32, Stop> {
        Self::require_aligned(a, bytes)?;
        self.load(a, bytes)
    }

    pub fn require_aligned(a: u32, bytes: u32) -> Result<(), Stop> {
        if a & (bytes - 1) == 0 {
            Ok(())
        } else {
            Err(Stop::Unaligned { address: a })
        }
    }
}

/// Sign-extends the low `bits` bits of `value`.
pub(crate) fn sign_extend(value: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    (((value << shift) as i32) >> shift) as u32
}
