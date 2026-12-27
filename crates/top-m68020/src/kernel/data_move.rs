// SPDX-License-Identifier: MPL-2.0
//! Data movement operations for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. `MOVE`, `MOVEQ`, `CLR`, `SWAP`, `EXT`, and `EXTB` preserve `X`, clear
//!    `V` and `C`, and update `N` and `Z` from the result width (`32` bits
//!    for `MOVEQ`, `SWAP`, `EXT.L`, and `EXTB.L`; `16` bits for `EXT.W`;
//!    the operand size for `MOVE` and `CLR`). Byte and word writes to a data
//!    register preserve the upper unwritten bits. (Official \[2], pp. 4-69,
//!    4-103, 4-104, 4-116, 4-131, 4-184.)
//! 2. `MOVEA`, `EXG`, `LEA`, `PEA`, `MOVEM`, and `MOVEP` leave all condition
//!    codes unchanged. `MOVEA.W` and `MOVEM.W` memory-to-register loads
//!    sign-extend every 16-bit word to 32 bits for both data and address
//!    registers. (Official \[2], pp. 4-101, 4-114, 4-121, 4-126, 4-129,
//!    4-160.)
//! 3. `MOVEM` register order is `D0..D7, A0..A7` (bit 0 = `D0`) for control
//!    and postincrement modes, moving to ascending addresses. For
//!    predecrement mode (`-(An)`), the mask is reversed (bit 0 = `A7`,
//!    bit 15 = `D0`) and transfers run `A7..A0, D7..D0` to descending
//!    addresses. (Official \[2], p. 4-126.)
//! 4. **68020 predecrement self-reference:** when `MOVEM <list>, -(An)`
//!    includes the base register `An` in `<list>`, the value written to
//!    memory for `An` is the initial value of `An` decremented by the
//!    operand size (2 for `.W`, 4 for `.L`). The 68000 and 68010 wrote the
//!    initial unmodified value instead. After all transfers, `An` holds
//!    `An_initial - count * size`. (Official \[2], p. 4-126.)
//! 5. **Postincrement self-reference:** when `MOVEM (An)+, <list>` includes
//!    `An` in `<list>`, the value read from memory for `An` is ignored and
//!    `An` holds `An_initial + count * size`. (Official \[2], p. 4-126.)
//! 6. `MOVEP` transfers bytes most significant first at addresses separated
//!    by a stride of 2. `MOVEP.W` from memory preserves the upper 16 bits of
//!    the destination data register. (Official \[2], pp. 4-129 to 4-130.)
//!
//! # References
//!
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::ea::{Size, sign_extend_word};
use crate::state::{CCR_N, CCR_X, CCR_Z, Registers};

/// Replaces the low bits of `existing` selected by `size`, keeping upper bits.
#[must_use]
pub const fn write_sized(existing: u32, value: u32, size: Size) -> u32 {
    let mask = size.mask();
    (existing & !mask) | (value & mask)
}

/// Computes `MOVE`-style condition codes: keeps `X`, clears `V`/`C`, sets `N`/`Z`.
#[must_use]
pub const fn nz_flags(value: u32, size: Size, ccr: u16) -> u16 {
    let masked = value & size.mask();
    let status = if masked == 0 {
        CCR_Z
    } else if masked & size.sign_bit() != 0 {
        CCR_N
    } else {
        0
    };
    (ccr & CCR_X) | status
}

/// `MOVE.B/W/L` onto a data register value or memory slot.
#[must_use]
pub const fn move_value(dst: u32, value: u32, size: Size, ccr: u16) -> (u32, u16) {
    (write_sized(dst, value, size), nz_flags(value, size, ccr))
}

/// `MOVEA.W/L`: sign-extends `.W` to 32 bits; caller preserves all flags.
#[must_use]
pub const fn movea_value(value: u32, size: Size) -> u32 {
    match size {
        Size::Word => {
            let [_, _, high, low] = value.to_be_bytes();
            sign_extend_word(u16::from_be_bytes([high, low]))
        }
        Size::Byte | Size::Long => value,
    }
}

/// `MOVEQ #imm8, Dn`: sign-extends the byte to 32 bits and updates flags.
#[must_use]
pub const fn moveq(imm: u8, ccr: u16) -> (u32, u16) {
    let fill = if imm & 0x80 != 0 { 0xFF } else { 0 };
    let value = u32::from_be_bytes([fill, fill, fill, imm]);
    (value, nz_flags(value, Size::Long, ccr))
}

/// `CLR.B/W/L`: clears the sized bits of `dst`, sets `Z`, clears `N`/`V`/`C`.
#[must_use]
pub const fn clr(dst: u32, size: Size, ccr: u16) -> (u32, u16) {
    (write_sized(dst, 0, size), (ccr & CCR_X) | CCR_Z)
}

/// `SWAP Dn`: exchanges the 16-bit halves and sets flags over all 32 bits.
#[must_use]
pub const fn swap(value: u32, ccr: u16) -> (u32, u16) {
    let swapped = value.rotate_left(16);
    (swapped, nz_flags(swapped, Size::Long, ccr))
}

/// `EXT.W Dn`: sign-extends byte to word, keeping the upper 16 bits.
#[must_use]
pub const fn ext_w(dst: u32, ccr: u16) -> (u32, u16) {
    let [_, _, _, low] = dst.to_be_bytes();
    let fill = if low & 0x80 != 0 { 0xFF } else { 0 };
    let extended = u32::from_be_bytes([0, 0, fill, low]);
    (
        write_sized(dst, extended, Size::Word),
        nz_flags(extended, Size::Word, ccr),
    )
}

/// `EXT.L Dn`: sign-extends word to long.
#[must_use]
pub const fn ext_l(dst: u32, ccr: u16) -> (u32, u16) {
    let [_, _, high, low] = dst.to_be_bytes();
    let extended = sign_extend_word(u16::from_be_bytes([high, low]));
    (extended, nz_flags(extended, Size::Long, ccr))
}

/// `EXTB.L Dn`: sign-extends byte directly to long (68020+).
#[must_use]
pub const fn extb_l(dst: u32, ccr: u16) -> (u32, u16) {
    let [_, _, _, low] = dst.to_be_bytes();
    let fill = if low & 0x80 != 0 { 0xFF } else { 0 };
    let extended = u32::from_be_bytes([fill, fill, fill, low]);
    (extended, nz_flags(extended, Size::Long, ccr))
}

/// `EXG Rx, Ry`: swaps two 32-bit values without touching flags.
#[must_use]
pub const fn exg(lhs: u32, rhs: u32) -> (u32, u32) {
    (rhs, lhs)
}

/// `LEA <ea>, An`: returns the effective address without touching flags.
#[must_use]
pub const fn lea(address: u32) -> u32 {
    address
}

/// `PEA <ea>`: returns `(new_a7, value_to_push)` without touching flags.
#[must_use]
pub const fn pea(a7: u32, address: u32) -> (u32, u32) {
    (a7.wrapping_sub(4), address)
}

/// One register transfer planned for `MOVEM`.
///
/// `reg_index` is `0..=7` for `D0..D7` and `8..=15` for `A0..A7`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovemStep {
    /// Register index (`0..=7` = `Dn`, `8..=15` = `An`).
    pub reg_index: u8,
    /// Effective memory address for this transfer.
    pub address: u32,
    /// Right-aligned value written on a store (zero on a load plan).
    pub value: u32,
}

/// Fixed-capacity sequence of transfers for one `MOVEM` instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovemPlan {
    /// Active entries sit in `steps[..count]`.
    pub steps: [MovemStep; 16],
    /// Number of bits set in the register mask.
    pub count: usize,
    /// Address register value after all transfers complete.
    pub final_base: u32,
}

impl MovemStep {
    /// Consume one mask bit and advance the separate address cursor. The
    /// bus sequencer saves both across grants. The full plans below use
    /// the same operation without any bus waits.
    pub(crate) fn next(
        mask: &mut u16,
        cursor: &mut u32,
        size: Size,
        descending: bool,
    ) -> Option<Self> {
        if *mask == 0 {
            return None;
        }
        let [bit, ..] = mask.trailing_zeros().to_le_bytes();
        *mask &= *mask - 1;
        let (reg_index, address) = if descending {
            *cursor = cursor.wrapping_sub(size.bytes());
            (15 - bit, *cursor)
        } else {
            let address = *cursor;
            *cursor = cursor.wrapping_add(size.bytes());
            (bit, address)
        };
        Some(Self {
            reg_index,
            address,
            value: 0,
        })
    }

    /// The base register retains its initial value until the list ends.
    pub(crate) fn store_value(self, regs: &Registers, size: Size, predec: Option<u8>) -> u32 {
        let reg = usize::from(self.reg_index & 7);
        let raw = if self.reg_index < 8 {
            regs.d[reg]
        } else if predec == Some(self.reg_index - 8) {
            regs.a[reg].wrapping_sub(size.bytes())
        } else {
            regs.a[reg]
        };
        raw & size.mask()
    }
}

/// Plans `MOVEM.W/L <list>, <ea>`.
///
/// Pass `predec = Some(n)` for `-(An)` (starting from `regs.a[n]`, using the
/// reversed mask and storing `regs.a[n] - size` if `An` is in `mask`).
/// Pass `predec = None` for control alterable modes starting at `base_address`.
#[must_use]
pub fn movem_store_plan(
    mask: u16,
    base_address: u32,
    size: Size,
    predec: Option<u8>,
    regs: &Registers,
) -> MovemPlan {
    let predec = predec.map(|reg| reg & 7);
    let start = predec.map_or(base_address, |an| regs.a[usize::from(an)]);
    let mut plan = movem_plan(mask, start, size, predec.is_some());
    for step in &mut plan.steps[..plan.count] {
        step.value = step.store_value(regs, size, predec);
    }
    plan
}

/// Plans `MOVEM.W/L <ea>, <list>` addresses in ascending `D0..D7, A0..A7` order.
#[must_use]
pub fn movem_load_plan(mask: u16, base_address: u32, size: Size) -> MovemPlan {
    movem_plan(mask, base_address, size, false)
}

fn movem_plan(mut mask: u16, mut cursor: u32, size: Size, descending: bool) -> MovemPlan {
    let mut steps = [MovemStep {
        reg_index: 0,
        address: 0,
        value: 0,
    }; 16];
    let mut count = 0;
    while let Some(step) = MovemStep::next(&mut mask, &mut cursor, size, descending) {
        steps[count] = step;
        count += 1;
    }
    MovemPlan {
        steps,
        count,
        final_base: cursor,
    }
}

/// Sign-extends a loaded `MOVEM.W` word to 32 bits; passes `.L` through.
#[must_use]
pub const fn movem_load_value(raw: u32, size: Size) -> u32 {
    movea_value(raw, size)
}

/// Applies loaded `MOVEM` values to `regs`.
///
/// If `postinc = Some(n)` is given, `An` is forced to the final postincremented
/// address even when `An` appeared in `mask` (matching official \[2], p. 4-126).
#[must_use]
pub fn movem_apply_load(
    regs: &mut Registers,
    mask: u16,
    base_address: u32,
    size: Size,
    postinc: Option<u8>,
    values: &[u32],
) -> u32 {
    let start = postinc.map_or(base_address, |an| regs.a[usize::from(an & 7)]);
    let plan = movem_load_plan(mask, start, size);
    for (step, &raw) in plan.steps[..plan.count].iter().zip(values) {
        let extended = movem_load_value(raw, size);
        if step.reg_index < 8 {
            regs.d[usize::from(step.reg_index)] = extended;
        } else {
            regs.a[usize::from(step.reg_index - 8)] = extended;
        }
    }
    if let Some(an) = postinc {
        regs.a[usize::from(an & 7)] = plan.final_base;
    }
    plan.final_base
}

/// Splits a register value into big-endian bytes for `MOVEP` to memory.
///
/// Returns `(bytes, len)`. Write `bytes[i]` to `ea + 2 * i`.
#[must_use]
pub const fn movep_bytes(value: u32, size: Size) -> ([u8; 4], usize) {
    let [b0, b1, b2, b3] = value.to_be_bytes();
    match size {
        Size::Byte => ([b3, 0, 0, 0], 1),
        Size::Word => ([b2, b3, 0, 0], 2),
        Size::Long => ([b0, b1, b2, b3], 4),
    }
}

/// Assembles big-endian `MOVEP` bytes read from alternating addresses into `dst`.
///
/// Preserves the upper 16 bits of `dst` for `.W`.
#[must_use]
pub const fn movep_assemble(dst: u32, bytes: [u8; 4], size: Size) -> u32 {
    match size {
        Size::Byte => write_sized(dst, u32::from_be_bytes([0, 0, 0, bytes[0]]), Size::Byte),
        Size::Word => write_sized(
            dst,
            u32::from_be_bytes([0, 0, bytes[0], bytes[1]]),
            Size::Word,
        ),
        Size::Long => u32::from_be_bytes(bytes),
    }
}

#[cfg(test)]
mod tests;
