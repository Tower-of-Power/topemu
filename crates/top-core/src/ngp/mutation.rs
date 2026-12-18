// SPDX-License-Identifier: MPL-2.0
//! Admitted debugger mutation of the Pocket (`docs/debug-mutation.md` §4.3).
//!
//! Two kinds of change reach the machine between runs: bytes of the main work RAM and
//! of the shared RAM, and registers of either CPU at an instruction boundary. Each call
//! validates the whole batch first and applies it second, so a refusal changes nothing.
//! A changing call bumps the debug epoch once. Nothing here is a bus access: no beat,
//! strobe or interrupt is produced.
//!
//! The sound Z80 takes the register table of the Z80 (`docs/debug-mutation.md` §4.2): its
//! own admission rules decide where a poke is admitted, and a poke never sets the latches
//! of the delayed `EI` or the internal temporaries. One more rule is the board's: while the
//! sound gate holds the CPU off, a poke is `Unavailable`, because the gate rebuilds the CPU
//! from its power-on image the moment it is written again and would discard the change.
//! A shared-RAM byte the Z80 is about to fetch needs no queue patch: the Z80 reads its
//! opcode and operand bytes from storage at the edge of each bus cycle, so a write between
//! cycles is what the next cycle reads.
//!
//! The video aperture, the I/O page, the BIOS and the cartridge are refused. Cartridge
//! flash writes need admission, integrity and undo rules that no cut has specified yet.

use alloc::vec::Vec;
use top_tlcs900::{DebugPokeError, DebugRegister};

use super::{Ngp, System};

/// A writable physical storage view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpMemory {
    /// 12 KiB of work RAM, logical `$4000..=$6FFF`.
    Work,
    /// 4 KiB shared with the sound CPU, logical `$7000..=$7FFF`.
    Shared,
}

impl NgpMemory {
    /// The logical address of the first byte.
    #[must_use]
    pub const fn base(self) -> u32 {
        match self {
            Self::Work => 0x4000,
            Self::Shared => 0x7000,
        }
    }

    /// The size in bytes.
    #[must_use]
    pub const fn len(self) -> usize {
        match self {
            Self::Work => 0x3000,
            Self::Shared => 0x1000,
        }
    }

    /// Always false: both views hold storage.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        false
    }

    /// The view and offset of a logical address, when it lies in a writable view.
    #[must_use]
    pub const fn locate(address: u32) -> Option<(Self, u64)> {
        match address {
            0x4000..=0x6fff => Some((Self::Work, (address - 0x4000) as u64)),
            0x7000..=0x7fff => Some((Self::Shared, (address - 0x7000) as u64)),
            _ => None,
        }
    }
}

/// One submitted byte range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpMemoryWrite {
    pub space: NgpMemory,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch, with the stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpMemoryChange {
    pub space: NgpMemory,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgpRegisterChange {
    pub register: DebugRegister,
    pub before: u32,
    pub after: u32,
}

/// Why a mutation was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpMutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// The target is outside the writable views or overlaps another write of the batch.
    InvalidTarget,
    /// Instruction work is outstanding, so the register or aliased code byte cannot change.
    Unavailable,
    /// The target is an internal latch of the sound Z80, which no poke may name.
    Refused,
}

impl From<top_z80::DebugPokeError> for NgpMutationError {
    fn from(error: top_z80::DebugPokeError) -> Self {
        match error {
            top_z80::DebugPokeError::Unavailable => Self::Unavailable,
            top_z80::DebugPokeError::Refused => Self::Refused,
            top_z80::DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}

impl From<DebugPokeError> for NgpMutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}

impl System<Ngp> {
    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    pub const fn ngp_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// One writable view, read directly from storage.
    #[must_use]
    pub fn ngp_memory(&self, space: NgpMemory) -> &[u8] {
        let memory = &self.machine.sys.memory;
        match space {
            NgpMemory::Work => memory.work.bytes(),
            NgpMemory::Shared => memory.shared.bytes(),
        }
    }

    /// Write byte ranges into work and shared RAM.
    ///
    /// Bytes that alias the instruction queue are patched in place. The patch needs the
    /// CPU to hold no instruction fetch in flight, because an in-flight fetch has already
    /// sampled its bytes.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its view
    /// or two writes of one batch that touch the same byte, `Unavailable` when an aliased
    /// code byte cannot be patched. Nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    // Every offset is validated below the 12 KiB view, so the narrowing casts are exact.
    #[allow(clippy::cast_possible_truncation)]
    pub fn ngp_debug_write(
        &mut self,
        writes: &[NgpMemoryWrite],
    ) -> Result<Vec<NgpMemoryChange>, NgpMutationError> {
        if self.machine.canonical().is_err() {
            return Err(NgpMutationError::Provisional);
        }
        let mut touched: Vec<(u32, u32)> = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let start =
                usize::try_from(write.offset).map_err(|_| NgpMutationError::InvalidTarget)?;
            let end = start
                .checked_add(write.bytes.len())
                .filter(|&end| end <= write.space.len())
                .ok_or(NgpMutationError::InvalidTarget)?;
            let base = write.space.base();
            let range = (base + start as u32, base + end as u32);
            if touched.iter().any(|&(a, b)| range.0 < b && a < range.1) {
                return Err(NgpMutationError::InvalidTarget);
            }
            touched.push(range);
        }
        let cpu = &self.machine.sys.cpu;
        let (head, queued) = cpu.debug_queue();
        let window = |address: u32| address.wrapping_sub(head) & 0xff_ffff;
        let mut changes = Vec::new();
        let mut patches: Vec<(u32, u8)> = Vec::new();
        let mut near_fetch = false;
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let start = write.offset as usize;
            let current = &self.ngp_memory(write.space)[start..start + write.bytes.len()];
            if current == write.bytes.as_slice() {
                continue;
            }
            let base = write.space.base() + write.offset as u32;
            for (n, &byte) in write.bytes.iter().enumerate() {
                let address = base + n as u32;
                if current[n] == byte {
                    continue;
                }
                near_fetch |= window(address) < 4;
                if window(address) < u32::from(queued) {
                    patches.push((address, byte));
                }
            }
            changes.push(NgpMemoryChange {
                space: write.space,
                offset: write.offset,
                before: current.to_vec(),
                after: write.bytes.clone(),
            });
        }
        if near_fetch && cpu.debug_fetch_in_flight() {
            return Err(NgpMutationError::Unavailable);
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        let sys = &mut self.machine.sys;
        for change in &changes {
            let block = match change.space {
                NgpMemory::Work => &mut sys.memory.work,
                NgpMemory::Shared => &mut sys.memory.shared,
            };
            assert!(block.write(change.offset as usize, &change.after));
        }
        for (address, byte) in patches {
            sys.cpu.debug_patch_queue(address, byte);
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(changes)
    }

    /// The projected value of one TLCS-900/H register.
    #[must_use]
    pub fn ngp_debug_register(&self, register: DebugRegister) -> u32 {
        self.machine.sys.cpu.debug_register(register)
    }

    /// Whether registers may change at this cut.
    #[must_use]
    pub fn ngp_debug_quiescent(&self) -> bool {
        self.machine.canonical().is_ok() && self.machine.sys.cpu.debug_quiescent()
    }

    /// Poke TLCS-900/H registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the CPU stands between
    /// instructions with nothing in flight, `InvalidTarget` for a value wider than its
    /// register. Nothing is applied on error.
    pub fn ngp_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<NgpRegisterChange>, NgpMutationError> {
        if self.machine.canonical().is_err() {
            return Err(NgpMutationError::Provisional);
        }
        let cpu = &self.machine.sys.cpu;
        if !cpu.debug_quiescent() {
            return Err(NgpMutationError::Unavailable);
        }
        let mut plan: Vec<(DebugRegister, u32)> = Vec::with_capacity(pokes.len());
        for &(register, value) in pokes {
            let value = register.masked(value)?;
            match plan.iter_mut().find(|(r, _)| *r == register) {
                Some(entry) => entry.1 = value,
                None => plan.push((register, value)),
            }
        }
        // An RFP poke and an SR poke name the same bits, so one batch may not carry both.
        let names = |wanted| plan.iter().any(|&(register, _)| register == wanted);
        if names(DebugRegister::Sr) && names(DebugRegister::Rfp) {
            return Err(NgpMutationError::InvalidTarget);
        }
        let before: Vec<u32> = plan.iter().map(|&(r, _)| cpu.debug_register(r)).collect();
        let cpu = &mut self.machine.sys.cpu;
        let mut changes = Vec::new();
        for (&(register, value), before) in plan.iter().zip(before) {
            // An unchanged register is no change, and a PC poke would flush the queue.
            if value == before {
                continue;
            }
            cpu.debug_poke(register, value)?;
            changes.push(NgpRegisterChange {
                register,
                before,
                after: cpu.debug_register(register),
            });
        }
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}

/// The projected value of one sound Z80 register, `None` for an internal latch.
fn sound_value(regs: &top_z80::Registers, register: top_z80::DebugRegister) -> Option<u64> {
    use top_z80::DebugRegister as R;
    Some(match register {
        R::A => regs.a.into(),
        R::F => regs.f.into(),
        R::Bc => regs.bc.into(),
        R::De => regs.de.into(),
        R::Hl => regs.hl.into(),
        R::AfAlt => regs.af_alt.into(),
        R::BcAlt => regs.bc_alt.into(),
        R::DeAlt => regs.de_alt.into(),
        R::HlAlt => regs.hl_alt.into(),
        R::Ix => regs.ix.into(),
        R::Iy => regs.iy.into(),
        R::Sp => regs.sp.into(),
        R::Pc => regs.pc.into(),
        R::I => regs.i.into(),
        R::R => regs.r.into(),
        R::Im => regs.im.into(),
        R::Iff1 => regs.iff1.into(),
        R::Iff2 => regs.iff2.into(),
        R::Wz | R::Q | R::Ei | R::P => return None,
    })
}

/// The widest value a register takes, or `None` for a latch no poke may name.
const fn sound_width(register: top_z80::DebugRegister) -> Option<u64> {
    use top_z80::DebugRegister as R;
    match register {
        R::A | R::F | R::I | R::R | R::Im => Some(0xff),
        R::Iff1 | R::Iff2 => Some(1),
        R::Bc
        | R::De
        | R::Hl
        | R::AfAlt
        | R::BcAlt
        | R::DeAlt
        | R::HlAlt
        | R::Ix
        | R::Iy
        | R::Sp
        | R::Pc => Some(0xffff),
        R::Wz | R::Q | R::Ei | R::P => None,
    }
}

impl System<Ngp> {
    /// The projected value of one sound Z80 register, or `None` for an internal latch
    /// (`WZ`, `Q`, `EI`, `P`), which the projection does not expose.
    #[must_use]
    pub fn ngp_sound_debug_register(&self, register: top_z80::DebugRegister) -> Option<u64> {
        sound_value(&self.machine.sys.sound.state().regs, register)
    }

    /// Poke sound Z80 registers. A register named twice takes its last value. Each change
    /// comes back as the register with its value before and after.
    ///
    /// The admission is the Z80's (`docs/debug-mutation.md` §4.2) plus the board's: the
    /// sound gate must have the CPU running. A PC poke writes the fetch pointer and nothing
    /// else, and an `IFF1` poke never sets the delayed-`EI` latch.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` while the sound gate holds the CPU
    /// off or unless the Z80 stands between instructions (or halted), `Refused` for an
    /// internal latch, `InvalidTarget` for a value wider than its register or `IM` above 2.
    /// Nothing is applied on error.
    pub fn ngp_sound_debug_poke(
        &mut self,
        pokes: &[(top_z80::DebugRegister, u64)],
    ) -> Result<Vec<(top_z80::DebugRegister, u64, u64)>, NgpMutationError> {
        if self.machine.canonical().is_err() {
            return Err(NgpMutationError::Provisional);
        }
        let mut plan: Vec<(top_z80::DebugRegister, u64)> = Vec::with_capacity(pokes.len());
        for &(register, value) in pokes {
            let Some(width) = sound_width(register) else {
                return Err(NgpMutationError::Refused);
            };
            if value > width {
                return Err(NgpMutationError::InvalidTarget);
            }
            match plan.iter_mut().find(|(r, _)| *r == register) {
                Some(entry) => entry.1 = value,
                None => plan.push((register, value)),
            }
        }
        let sys = &mut self.machine.sys;
        sys.sound.debug_validate_registers(&plan)?;
        if !sys.board.enabled {
            return Err(NgpMutationError::Unavailable);
        }
        let before: Vec<Option<u64>> = plan
            .iter()
            .map(|&(r, _)| sound_value(&sys.sound.state().regs, r))
            .collect();
        sys.sound.debug_apply_registers(&plan);
        let changes: Vec<(top_z80::DebugRegister, u64, u64)> = plan
            .iter()
            .zip(before)
            .filter_map(|(&(register, _), before)| {
                let after = sound_value(&sys.sound.state().regs, register)?;
                (before? != after).then_some((register, before?, after))
            })
            .collect();
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}
