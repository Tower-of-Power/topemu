// SPDX-License-Identifier: MPL-2.0
//! Coprocessor 0: status, cause and the exception entry rules
//! (specification register map and notes 7 to 9).

use crate::decode::Word;
use crate::state::Snapshot;

/// `SR` bit 0: interrupts enabled in the current mode.
pub const SR_IEC: u32 = 1;
/// `SR` bit 1: the current mode is user mode.
pub const SR_KUC: u32 = 1 << 1;
/// `SR` bits 15..8: interrupt mask.
pub const SR_IM: u32 = 0xff00;
/// `SR` bit 16: data accesses go to the instruction cache.
pub const SR_ISC: u32 = 1 << 16;
/// `SR` bit 22: exception vectors are in the firmware ROM.
pub const SR_BEV: u32 = 1 << 22;
/// `SR` bit 28: coprocessor 0 is usable in user mode.
pub const SR_CU0: u32 = 1 << 28;
/// `SR` bit 30: coprocessor 2 is usable.
pub const SR_CU2: u32 = 1 << 30;
/// Bits of `SR` that the register map defines. Which of them the core
/// really stores is U-4500; this mask keeps all of them.
pub const SR_DEFINED: u32 = 0xf27f_ff3f;

/// `CAUSE` bits 9..8: software interrupt requests, the only writable bits.
pub const CAUSE_SOFTWARE: u32 = 0x0300;
/// `CAUSE` bit 10: the external interrupt line of the board.
pub const CAUSE_LINE: u32 = 1 << 10;
/// `CAUSE` bit 30: the branch before the faulting delay slot was taken.
pub const CAUSE_BRANCH_TAKEN: u32 = 1 << 30;
/// `CAUSE` bit 31: the exception happened in a branch delay slot.
pub const CAUSE_BRANCH_DELAY: u32 = 1 << 31;

/// `PRID` value of the `CXD8606CQ` \[1]; other revisions are U-4500.
pub const PRID: u32 = 0x0000_0002;

/// General exception vector with `BEV` clear \[2].
pub const VECTOR_RAM: u32 = 0x8000_0080;
/// General exception vector with `BEV` set \[2].
pub const VECTOR_ROM: u32 = 0xbfc0_0180;

/// Exception codes of `CAUSE` bits 6..2 that this core raises \[2].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Excode {
    Interrupt = 0,
    AddressLoad = 4,
    AddressStore = 5,
    BusFetch = 6,
    BusData = 7,
    Syscall = 8,
    Breakpoint = 9,
    Reserved = 10,
    CoprocessorUnusable = 11,
    Overflow = 12,
}

impl Excode {
    /// The code as stored in `CAUSE` bits 6..2.
    #[must_use]
    pub const fn value(self) -> u32 {
        self as u32
    }
}

/// The handler address for a general exception.
#[must_use]
pub const fn vector(sr: u32) -> u32 {
    if sr & SR_BEV != 0 {
        VECTOR_ROM
    } else {
        VECTOR_RAM
    }
}

/// `SR` after exception entry: the mode stack shifts left by two.
#[must_use]
pub const fn push_mode(sr: u32) -> u32 {
    (sr & !0x3f) | ((sr << 2) & 0x3f)
}

/// `SR` after `RFE`: the mode stack shifts right by two; bits 5..4 stay.
#[must_use]
pub const fn pop_mode(sr: u32) -> u32 {
    (sr & !0x0f) | ((sr >> 2) & 0x0f)
}

/// `CAUSE` after exception entry, raised by the instruction `word` (zero for
/// a failed fetch). The software request bits survive.
#[must_use]
pub const fn cause_on_entry(
    cause: u32,
    code: Excode,
    word: Word,
    in_delay_slot: bool,
    branch_taken: bool,
) -> u32 {
    let mut value = (cause & CAUSE_SOFTWARE) | (code.value() << 2);
    value |= ((word.0 >> 26) & 3) << 28;
    if in_delay_slot {
        value |= CAUSE_BRANCH_DELAY;
        if branch_taken {
            value |= CAUSE_BRANCH_TAKEN;
        }
    }
    value
}

/// `CAUSE` as software reads it: the stored bits plus the live line.
#[must_use]
pub const fn cause(snapshot: &Snapshot) -> u32 {
    if snapshot.irq_line {
        snapshot.cause | CAUSE_LINE
    } else {
        snapshot.cause
    }
}

/// Whether an interrupt is taken before the next instruction (note 7).
#[must_use]
#[inline]
pub const fn interrupt_pending(snapshot: &Snapshot) -> bool {
    interrupt_pending_at(snapshot, snapshot.irq_line)
}

/// The same with the external line at `line`.
#[inline]
pub(crate) const fn interrupt_pending_at(snapshot: &Snapshot, line: bool) -> bool {
    let cause = snapshot.cause | if line { CAUSE_LINE } else { 0 };
    snapshot.sr & SR_IEC != 0 && snapshot.sr & cause & SR_IM != 0
}

/// Reads a coprocessor-0 register. `None` means the move raises reserved
/// instruction. Registers 16 to 31 read zero here (U-4500).
#[must_use]
pub const fn read(snapshot: &Snapshot, index: u8) -> Option<u32> {
    match index {
        3 => Some(snapshot.bpc),
        5 => Some(snapshot.bda),
        6 => Some(snapshot.tar),
        7 => Some(snapshot.dcic),
        8 => Some(snapshot.badvaddr),
        9 => Some(snapshot.bdam),
        11 => Some(snapshot.bpcm),
        12 => Some(snapshot.sr),
        13 => Some(cause(snapshot)),
        14 => Some(snapshot.epc),
        15 => Some(PRID),
        0..=2 | 4 | 10 => None,
        _ => Some(0),
    }
}

/// Writes a coprocessor-0 register. Read-only and absent registers ignore
/// the write; whether absent ones trap instead is U-4500.
pub const fn write(snapshot: &mut Snapshot, index: u8, value: u32) {
    match index {
        3 => snapshot.bpc = value,
        5 => snapshot.bda = value,
        7 => snapshot.dcic = value,
        9 => snapshot.bdam = value,
        11 => snapshot.bpcm = value,
        12 => snapshot.sr = value & SR_DEFINED,
        13 => snapshot.cause = (snapshot.cause & !CAUSE_SOFTWARE) | (value & CAUSE_SOFTWARE),
        _ => {}
    }
}
