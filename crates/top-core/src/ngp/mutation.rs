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
//! The K2GE aperture takes byte edits that follow the chip's own access classes
//! ([`top_k2ge::access`]): a write the chip would store is stored, one it would lose is
//! refused with the class that says why (`docs/debug-mutation.md` §4.3.2). The cartridge
//! flash array takes raw cell edits that bypass the command bus under the admission rules of
//! §4.3.3, and a first flash edit freezes the durable images so that nothing the debugger
//! wrote reaches a save file. The I/O page and the BIOS are refused.

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use top_cart::ngp::{Busy, FlashSave, WINDOW};
use top_k2ge::{APERTURE, Access, Kge};
use top_tlcs900::{DebugPokeError, DebugRegister};

use super::{ConsoleProfile, KEY, Machine, Ngp, System};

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

/// Admitted debugger edits of a Pocket machine and the storage views they address.
pub trait NgpEditExt: Sized {
    /// The count of admitted debugger mutations and loads, for stale-history checks.
    #[must_use]
    fn ngp_debug_epoch(&self) -> u64;

    /// One writable view, read directly from storage.
    #[must_use]
    fn ngp_memory(&self, space: NgpMemory) -> &[u8];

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
    fn ngp_debug_write(
        &mut self,
        writes: &[NgpMemoryWrite],
    ) -> Result<Vec<NgpMemoryChange>, NgpMutationError>;

    /// The projected value of one TLCS-900/H register.
    #[must_use]
    fn ngp_debug_register(&self, register: DebugRegister) -> u32;

    /// Whether registers may change at this cut.
    #[must_use]
    fn ngp_debug_quiescent(&self) -> bool;

    /// Poke TLCS-900/H registers. A register named twice takes its last value.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `Unavailable` unless the CPU stands between
    /// instructions with nothing in flight, `InvalidTarget` for a value wider than its
    /// register. Nothing is applied on error.
    fn ngp_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<NgpRegisterChange>, NgpMutationError>;

    /// The projected value of one sound Z80 register, or `None` for an internal latch
    /// (`WZ`, `Q`, `EI`, `P`), which the projection does not expose.
    #[must_use]
    fn ngp_sound_debug_register(&self, register: top_z80::DebugRegister) -> Option<u64>;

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
    fn ngp_sound_debug_poke(
        &mut self,
        pokes: &[(top_z80::DebugRegister, u64)],
    ) -> Result<Vec<(top_z80::DebugRegister, u64, u64)>, NgpMutationError>;

    /// Write byte ranges of the K2GE aperture as the chip would accept them from the main
    /// bus (`docs/debug-mutation.md` §4.3.2). The chip's own classification decides each
    /// byte ([`top_k2ge::access`]), its normalisation fixes the stored value, and the
    /// raster catches up to the cut first, so columns already drawn keep their pixels and
    /// latched registers take effect at the next line.
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside the aperture
    /// or two writes that touch the same byte, `Refused` naming the first byte the chip would
    /// not store. Nothing is applied on error.
    fn ngp_debug_write_video(
        &mut self,
        writes: &[NgpVideoWrite],
    ) -> Result<Vec<NgpVideoChange>, NgpVideoError>;

    /// Put back stored images a video change recorded. Each byte must be one the chip stores
    /// as submitted, at the offset submitted, or the call is `Unavailable` and applies nothing.
    ///
    /// # Errors
    /// As [`Self::ngp_debug_write_video`], and `Unavailable` as above.
    fn ngp_debug_restore_video(
        &mut self,
        writes: &[NgpVideoWrite],
    ) -> Result<Vec<NgpVideoChange>, NgpVideoError>;

    /// The array of one fitted flash chip, as stored (no command mode, no repeat).
    #[must_use]
    fn ngp_flash_array(&self, select: usize) -> Option<&[u8]>;

    /// The chip select and array cell the guest reads at a logical address through the
    /// chip-select decode as programmed now. A smaller array repeats through its window, so
    /// every repeat names the same cell.
    #[must_use]
    fn ngp_flash_locate(&self, address: u32) -> Option<(usize, u64)>;

    /// Whether a flash edit froze the durable images. Once set it stays set for the life of
    /// the machine: [`Self::ngp_flash_save`] and [`Self::ngp_capture`] answer with the
    /// images of the cut of the first edit.
    #[must_use]
    fn ngp_flash_held(&self) -> bool;

    /// Write byte ranges into the cartridge flash arrays, cell by cell, without the command
    /// bus (`docs/debug-mutation.md` §4.3.3). Command state, locks and busy flags are never
    /// touched, and no cell is reached through the device protocol, so bits can rise.
    /// Bytes that alias the code queue are patched in place under the rule of the RAM edits.
    /// The first admitted change freezes the durable images ([`Self::ngp_flash_held`]).
    ///
    /// # Errors
    /// `Provisional` at a provisional cut, `InvalidTarget` for a range outside its array or
    /// overlapping writes, `Absent` for a select with no chip, `ReadOnly` for a chip without a
    /// supported profile, `Protected` when a changed byte lies in a locked block, `Busy` while
    /// a timed operation owns the chip, `Queue` for an aliased code byte with a fetch in
    /// flight. Nothing is applied on error. A write that changes no byte is admitted.
    ///
    /// # Panics
    /// Panics only if a range validated above is inconsistent with its storage block.
    fn ngp_debug_write_flash(
        &mut self,
        writes: &[NgpFlashWrite],
    ) -> Result<Vec<NgpFlashChange>, NgpFlashError>;
}

impl NgpEditExt for System<Ngp> {
    fn ngp_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn ngp_memory(&self, space: NgpMemory) -> &[u8] {
        self.machine().view(space)
    }

    fn ngp_debug_write(
        &mut self,
        writes: &[NgpMemoryWrite],
    ) -> Result<Vec<NgpMemoryChange>, NgpMutationError> {
        self.access(&KEY).edit_with(
            |_| NgpMutationError::Provisional,
            |m| m.write_memory(writes).map(changed),
        )
    }

    fn ngp_debug_register(&self, register: DebugRegister) -> u32 {
        self.machine().cpu.debug_register(register)
    }

    fn ngp_debug_quiescent(&self) -> bool {
        self.state().canonical().is_ok() && self.machine().cpu.debug_quiescent()
    }

    fn ngp_debug_poke(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<NgpRegisterChange>, NgpMutationError> {
        self.access(&KEY).edit_with(
            |_| NgpMutationError::Provisional,
            |m| m.poke_main(pokes).map(changed),
        )
    }

    fn ngp_sound_debug_register(&self, register: top_z80::DebugRegister) -> Option<u64> {
        sound_value(&self.machine().sound.state().regs, register)
    }

    fn ngp_sound_debug_poke(
        &mut self,
        pokes: &[(top_z80::DebugRegister, u64)],
    ) -> Result<Vec<(top_z80::DebugRegister, u64, u64)>, NgpMutationError> {
        self.access(&KEY).edit_with(
            |_| NgpMutationError::Provisional,
            |m| m.poke_sound(pokes).map(changed),
        )
    }

    fn ngp_debug_write_video(
        &mut self,
        writes: &[NgpVideoWrite],
    ) -> Result<Vec<NgpVideoChange>, NgpVideoError> {
        let at = self.cut().edge;
        self.access(&KEY).edit_with(
            |_| NgpVideoError::Provisional,
            |m| m.apply_video(writes, false, at).map(changed),
        )
    }

    fn ngp_debug_restore_video(
        &mut self,
        writes: &[NgpVideoWrite],
    ) -> Result<Vec<NgpVideoChange>, NgpVideoError> {
        let at = self.cut().edge;
        self.access(&KEY).edit_with(
            |_| NgpVideoError::Provisional,
            |m| m.apply_video(writes, true, at).map(changed),
        )
    }

    fn ngp_flash_array(&self, select: usize) -> Option<&[u8]> {
        self.machine().flash_array(select)
    }

    fn ngp_flash_locate(&self, address: u32) -> Option<(usize, u64)> {
        self.machine().flash_locate(address)
    }

    fn ngp_flash_held(&self) -> bool {
        self.machine().held.is_some()
    }

    fn ngp_debug_write_flash(
        &mut self,
        writes: &[NgpFlashWrite],
    ) -> Result<Vec<NgpFlashChange>, NgpFlashError> {
        let at = self.cut().edge;
        self.access(&KEY).edit_with(
            |_| NgpFlashError::Provisional,
            |m| m.write_flash(writes, at).map(changed),
        )
    }
}

/// An edit's change list, with whether it counts as a debugger mutation.
fn changed<T>(changes: Vec<T>) -> (Vec<T>, bool) {
    let any = !changes.is_empty();
    (changes, any)
}

/// The edits themselves. Each validates its whole batch before it writes, because the
/// kernel's edit transaction does not roll back.
impl Machine {
    fn view(&self, space: NgpMemory) -> &[u8] {
        let memory = &self.memory;
        match space {
            NgpMemory::Work => memory.work.bytes(),
            NgpMemory::Shared => memory.shared.bytes(),
        }
    }

    fn flash_array(&self, select: usize) -> Option<&[u8]> {
        let block = self.memory.flash.get(select)?.as_ref()?;
        Some(block.bytes())
    }

    fn flash_locate(&self, address: u32) -> Option<(usize, u64)> {
        let address = address & 0xff_ffff;
        let select = self.board.flash_select(&self.config, address)?;
        let len = self.flash_array(select)?.len().max(1) as u64;
        Some((select, u64::from(address & (WINDOW - 1)) % len))
    }

    // Every offset is validated below the 12 KiB view, so the narrowing casts are exact.
    #[allow(clippy::cast_possible_truncation)]
    fn write_memory(
        &mut self,
        writes: &[NgpMemoryWrite],
    ) -> Result<Vec<NgpMemoryChange>, NgpMutationError> {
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
        let cpu = &self.cpu;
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
            let current = &self.view(write.space)[start..start + write.bytes.len()];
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
        for change in &changes {
            let block = match change.space {
                NgpMemory::Work => &mut self.memory.work,
                NgpMemory::Shared => &mut self.memory.shared,
            };
            assert!(block.write(change.offset as usize, &change.after));
        }
        for (address, byte) in patches {
            self.cpu.debug_patch_queue(address, byte);
        }
        Ok(changes)
    }

    fn poke_main(
        &mut self,
        pokes: &[(DebugRegister, u32)],
    ) -> Result<Vec<NgpRegisterChange>, NgpMutationError> {
        let cpu = &self.cpu;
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
        let cpu = &mut self.cpu;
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
        Ok(changes)
    }

    fn poke_sound(
        &mut self,
        pokes: &[(top_z80::DebugRegister, u64)],
    ) -> Result<Vec<(top_z80::DebugRegister, u64, u64)>, NgpMutationError> {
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
        self.sound.debug_validate_registers(&plan)?;
        if !self.board.enabled {
            return Err(NgpMutationError::Unavailable);
        }
        let before: Vec<Option<u64>> = plan
            .iter()
            .map(|&(r, _)| sound_value(&self.sound.state().regs, r))
            .collect();
        self.sound.debug_apply_registers(&plan);
        let changes: Vec<(top_z80::DebugRegister, u64, u64)> = plan
            .iter()
            .zip(before)
            .filter_map(|(&(register, _), before)| {
                let after = sound_value(&self.sound.state().regs, register)?;
                (before? != after).then_some((register, before?, after))
            })
            .collect();
        Ok(changes)
    }

    /// The classification and the stored image of a video batch, with the line catch-up
    /// the chip performs for each store applied to a copy of its scalar state. Nothing in
    /// the machine changes. With `exact`, a byte the chip would store differently, or at
    /// another offset, is `Unavailable`.
    // Every offset is validated below the 16 KiB aperture.
    #[allow(clippy::cast_possible_truncation)]
    fn video_plan(
        &self,
        writes: &[NgpVideoWrite],
        exact: bool,
        at: u64,
    ) -> Result<(Kge, Stored), NgpVideoError> {
        let kind = self.config.model.kind();
        let mut touched: Vec<(u64, u64)> = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            let end = write
                .offset
                .checked_add(write.bytes.len() as u64)
                .filter(|&end| end <= APERTURE as u64)
                .ok_or(NgpVideoError::InvalidTarget)?;
            if touched.iter().any(|&(a, b)| write.offset < b && a < end) {
                return Err(NgpVideoError::InvalidTarget);
            }
            touched.push((write.offset, end));
        }
        // Classify every byte before any is stored, so a refusal applies nothing.
        for write in writes {
            for n in 0..write.bytes.len() as u64 {
                let offset = write.offset + n;
                let class = top_k2ge::access(kind, offset as usize);
                if class != Access::Storage {
                    return Err(NgpVideoError::Refused {
                        offset,
                        access: class,
                    });
                }
            }
        }
        let vram = self.memory.video.bytes();
        let mut probe = self.board.kge;
        let mut stored = Stored::new();
        for write in writes {
            for (n, &byte) in write.bytes.iter().enumerate() {
                let offset = write.offset as usize + n;
                let (at_offset, value) = probe.debug_store(kind, vram, offset, byte, at).ok_or(
                    NgpVideoError::Refused {
                        offset: offset as u64,
                        access: Access::Absent,
                    },
                )?;
                if exact && (at_offset != offset || value != byte) {
                    return Err(NgpVideoError::Unavailable);
                }
                stored
                    .entry(at_offset)
                    .or_insert((vram[at_offset], vram[at_offset]))
                    .1 = value;
            }
        }
        Ok((probe, stored))
    }

    fn apply_video(
        &mut self,
        writes: &[NgpVideoWrite],
        exact: bool,
        at: u64,
    ) -> Result<Vec<NgpVideoChange>, NgpVideoError> {
        let (probe, stored) = self.video_plan(writes, exact, at)?;
        let mut changes: Vec<NgpVideoChange> = Vec::new();
        let mut cells: Vec<(usize, u8)> = Vec::new();
        for (offset, (before, after)) in stored {
            if before == after {
                continue;
            }
            cells.push((offset, after));
            match changes.last_mut() {
                Some(last) if last.offset + last.after.len() as u64 == offset as u64 => {
                    last.before.push(before);
                    last.after.push(after);
                }
                _ => changes.push(NgpVideoChange {
                    offset: offset as u64,
                    before: alloc::vec![before],
                    after: alloc::vec![after],
                }),
            }
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        self.board.kge = probe;
        for (offset, value) in cells {
            assert!(self.memory.video.write(offset, &[value]));
        }
        Ok(changes)
    }

    // Every offset is validated below the array length, at most 2 MiB.
    #[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
    fn write_flash(
        &mut self,
        writes: &[NgpFlashWrite],
        at: u64,
    ) -> Result<Vec<NgpFlashChange>, NgpFlashError> {
        let mut touched: Vec<(usize, u64, u64)> = Vec::new();
        let mut changes: Vec<NgpFlashChange> = Vec::new();
        for write in writes {
            if write.bytes.is_empty() {
                continue;
            }
            if write.select > 1 {
                return Err(NgpFlashError::InvalidTarget);
            }
            let (Some(chip), Some(array)) = (
                self.config.profile.chip(write.select),
                self.flash_array(write.select),
            ) else {
                return Err(NgpFlashError::Absent);
            };
            if !chip.writable {
                return Err(NgpFlashError::ReadOnly);
            }
            let end = write
                .offset
                .checked_add(write.bytes.len() as u64)
                .filter(|&end| end <= array.len() as u64)
                .ok_or(NgpFlashError::InvalidTarget)?;
            if touched
                .iter()
                .any(|&(s, a, b)| s == write.select && write.offset < b && a < end)
            {
                return Err(NgpFlashError::InvalidTarget);
            }
            touched.push((write.select, write.offset, end));
            let current = &array[write.offset as usize..end as usize];
            if current != write.bytes.as_slice() {
                changes.push(NgpFlashChange {
                    select: write.select,
                    offset: write.offset,
                    before: current.to_vec(),
                    after: write.bytes.clone(),
                });
            }
        }
        if changes.is_empty() {
            return Ok(changes);
        }
        for change in &changes {
            let Some(chip) = self.config.profile.chip(change.select) else {
                return Err(NgpFlashError::Absent);
            };
            if self.flash.busy(change.select) {
                return Err(NgpFlashError::Busy);
            }
            // Only a byte that changes needs its block unlocked.
            let locks = self.flash.locks(change.select);
            for (n, (&old, &new)) in change.before.iter().zip(&change.after).enumerate() {
                if old == new {
                    continue;
                }
                let cell = u32::try_from(change.offset + n as u64).unwrap_or(u32::MAX);
                let Some(block) = chip.density.block_of(cell) else {
                    return Err(NgpFlashError::InvalidTarget);
                };
                if locks >> block & 1 != 0 {
                    return Err(NgpFlashError::Protected);
                }
            }
        }
        // The queue holds bytes the CPU read from the bus. A byte is the array's only when the
        // chip answers reads from its array, so a chip in autoselect keeps its queued bytes.
        let (head, queued) = self.cpu.debug_queue();
        let mut patches: Vec<(u32, u8)> = Vec::new();
        let mut near_fetch = false;
        for change in &changes {
            let array_mode = self
                .flash
                .chip_view(&self.config.profile, change.select)
                .is_some_and(|view| {
                    !view.autoselect && !view.acknowledge && view.busy == Busy::Idle
                });
            for (n, (&old, &byte)) in change.before.iter().zip(&change.after).enumerate() {
                // A byte that does not change never counts as aliased.
                if old == byte {
                    continue;
                }
                let cell = change.offset + n as u64;
                for i in 0..4_u32 {
                    let address = head.wrapping_add(i) & 0xff_ffff;
                    if self.flash_locate(address) == Some((change.select, cell)) {
                        near_fetch = true;
                        if i < u32::from(queued) && array_mode {
                            patches.push((address, byte));
                        }
                    }
                }
            }
        }
        if near_fetch && self.cpu.debug_fetch_in_flight() {
            return Err(NgpFlashError::Queue);
        }
        if self.held.is_none() {
            let frozen = Held {
                profile: self.console_profile(at),
                flash: self.flash_save(),
            };
            self.held = Some(Box::new(frozen));
        }
        for change in &changes {
            let block = self.memory.flash[change.select]
                .as_mut()
                .expect("the array was found above");
            assert!(block.write(change.offset as usize, &change.after));
        }
        for (address, byte) in patches {
            self.cpu.debug_patch_queue(address, byte);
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

/// One submitted byte range of the K2GE aperture. `offset` is relative to `$8000`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpVideoWrite {
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted video batch, with the stored before and after images.
/// `offset` is where the chip stored the bytes, which differs from the submitted offset for
/// a K2GE sprite-selector repeat address.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpVideoChange {
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// Why a video batch was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpVideoError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// A range leaves the 16 KiB aperture, or two writes of the batch touch the same byte.
    InvalidTarget,
    /// The chip would not store the byte at `offset`.
    Refused { offset: u64, access: Access },
    /// An exact restore found the chip would store something else.
    Unavailable,
}

/// One submitted byte range of a cartridge flash array. `offset` is chip-relative.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpFlashWrite {
    pub select: usize,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted flash batch, with the stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgpFlashChange {
    pub select: usize,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// Why a flash batch was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgpFlashError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// A range leaves its array, names a select above 1, or overlaps another write.
    InvalidTarget,
    /// No chip is fitted at that select.
    Absent,
    /// The chip has no supported profile, so its array is read-only (Flash §2).
    ReadOnly,
    /// A changed byte lies in a protected block.
    Protected,
    /// A timed program or erase owns the chip.
    Busy,
    /// An edited byte lies in the code lookahead while an instruction fetch is in flight.
    Queue,
}

/// The durable images a first flash edit freezes: the console profile and the flash save of
/// that cut (§4.3.3). Taken from the machine as it stood before the edit.
pub(super) struct Held {
    pub profile: ConsoleProfile,
    pub flash: Option<FlashSave>,
}

/// The stored `(before, after)` byte of each aperture cell a video batch reaches.
type Stored = BTreeMap<usize, (u8, u8)>;
