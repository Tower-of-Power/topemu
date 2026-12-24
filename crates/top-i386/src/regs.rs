// SPDX-License-Identifier: MPL-2.0
//! Register file, flag word and reset state \[1, chapters 2, 4 and 10].

use top_state::Pod;

/// Carry.
pub const CF: u32 = 1 << 0;
/// Parity of the low result byte (set when even).
pub const PF: u32 = 1 << 2;
/// Auxiliary carry out of bit 3.
pub const AF: u32 = 1 << 4;
/// Zero.
pub const ZF: u32 = 1 << 6;
/// Sign.
pub const SF: u32 = 1 << 7;
/// Single step.
pub const TF: u32 = 1 << 8;
/// Interrupt enable.
pub const IF: u32 = 1 << 9;
/// Direction: string instructions count down when set.
pub const DF: u32 = 1 << 10;
/// Overflow.
pub const OF: u32 = 1 << 11;
/// I/O privilege level, two bits.
pub const IOPL: u32 = 3 << 12;
/// Nested task.
pub const NT: u32 = 1 << 14;
/// Resume: suppresses instruction breakpoints for one instruction.
pub const RF: u32 = 1 << 16;
/// Virtual 8086 mode.
pub const VM: u32 = 1 << 17;

/// Bit 1 always reads as one.
pub const FLAGS_ONES: u32 = 1 << 1;
/// Flag bits that hold a value. All others read as zero, except bit 1.
pub const FLAGS_DEFINED: u32 = CF | PF | AF | ZF | SF | TF | IF | DF | OF | IOPL | NT | RF | VM;

/// Protection enable.
pub const CR0_PE: u32 = 1 << 0;
/// Monitor coprocessor: `WAIT` also tests the task-switched bit.
pub const CR0_MP: u32 = 1 << 1;
/// Emulate coprocessor: every escape opcode raises exception 7.
pub const CR0_EM: u32 = 1 << 2;
/// Task switched.
pub const CR0_TS: u32 = 1 << 3;
/// Extension type: the coprocessor is an 80387.
pub const CR0_ET: u32 = 1 << 4;
/// Paging enable.
pub const CR0_PG: u32 = 1 << 31;

/// `MOV` with a debug register while `DR7_GD` is set, in `DR6`.
pub const DR6_BD: u32 = 1 << 13;
/// Single step, in `DR6`.
pub const DR6_BS: u32 = 1 << 14;
/// Arrival in a task whose T bit is set, in `DR6`.
pub const DR6_BT: u32 = 1 << 15;

/// Enables in `DR7` that a task switch clears: `L0` to `L3` and `LE`.
pub const DR7_LOCAL: u32 = 0x0155;
/// Enables `L0`, `G0` to `L3`, `G3`, in `DR7`.
pub const DR7_ENABLES: u32 = 0x00ff;
/// General detect, in `DR7`: `MOV` with a debug register faults.
pub const DR7_GD: u32 = 1 << 13;

/// Bits of `DR6` that hold a value. The others stay zero (`inferred`, U-4736).
pub const DR6_DEFINED: u32 = 0x000f | DR6_BD | DR6_BS | DR6_BT;
/// Bits of `DR7` that hold a value, likewise.
pub const DR7_DEFINED: u32 = 0xffff_03ff | DR7_GD;

/// Mask of a physical address on the SX: 24 bits \[2].
pub const ADDRESS_MASK: u32 = 0x00ff_ffff;
/// `EDX` after reset: component 23h (386SX), revision 08h, steppings C
/// to E \[2, table 5.7]. That the console has one of them is
/// `single-source (Geartowns)` \[4].
pub const EDX_RESET: u32 = 0x2308;

/// Indices of the general registers, in encoding order.
pub mod gpr {
    /// Accumulator.
    pub const EAX: usize = 0;
    /// Count.
    pub const ECX: usize = 1;
    /// Data.
    pub const EDX: usize = 2;
    /// Base.
    pub const EBX: usize = 3;
    /// Stack pointer.
    pub const ESP: usize = 4;
    /// Frame pointer.
    pub const EBP: usize = 5;
    /// Source index.
    pub const ESI: usize = 6;
    /// Destination index.
    pub const EDI: usize = 7;
}

/// Segment registers, in encoding order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Seg {
    /// Extra.
    Es = 0,
    /// Code.
    Cs = 1,
    /// Stack.
    Ss = 2,
    /// Data.
    Ds = 3,
    /// Second extra.
    Fs = 4,
    /// Third extra.
    Gs = 5,
}

impl Seg {
    /// Segment register of a 3-bit field; 6 and 7 name none.
    #[must_use]
    pub const fn from_field(field: u8) -> Option<Self> {
        match field {
            0 => Some(Self::Es),
            1 => Some(Self::Cs),
            2 => Some(Self::Ss),
            3 => Some(Self::Ds),
            4 => Some(Self::Fs),
            5 => Some(Self::Gs),
            _ => None,
        }
    }
}

/// A segment register with its hidden part. The processor uses only the hidden
/// part to form addresses; it changes when the register is loaded, not when
/// the table in memory changes \[1, section 5.1.4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Segment {
    /// Linear base address.
    #[id(1)]
    pub base: u32,
    /// Last offset, already scaled to bytes. For an expand-down segment, the
    /// last offset *outside* the segment.
    #[id(2)]
    pub limit: u32,
    /// Visible selector.
    #[id(3)]
    pub selector: u16,
    /// Access byte of the descriptor: present, level, type.
    #[id(4)]
    pub access: u8,
    /// D/B bit: 32-bit operands and addresses for code, `ESP` for a stack.
    #[id(5)]
    pub big: bool,
}

impl Segment {
    /// Nothing loaded: every field is zero.
    pub const EMPTY: Self = Self {
        base: 0,
        limit: 0,
        selector: 0,
        access: 0,
        big: false,
    };

    /// Segment as real mode and virtual 8086 mode load it: the base is the
    /// selector times 16 and the limit is 64 KiB.
    #[must_use]
    pub const fn real(selector: u16, access: u8) -> Self {
        Self {
            base: (selector as u32) << 4,
            limit: 0xffff,
            selector,
            access,
            big: false,
        }
    }

    /// Load a null selector. Nothing can use the segment then; the rest of the
    /// hidden part stays.
    pub const fn clear(&mut self) {
        self.selector = 0;
        self.access = 0;
    }
}

/// `GDTR` or `IDTR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct TableRegister {
    /// Linear base address.
    #[id(1)]
    pub base: u32,
    /// Offset of the last byte of the table.
    #[id(2)]
    pub limit: u16,
}

/// All programmer-visible state plus the hidden segment parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    /// General registers, indexed by [`gpr`].
    #[id(1)]
    pub gpr: [u32; 8],
    /// Instruction pointer.
    #[id(2)]
    pub eip: u32,
    /// Flags.
    #[id(3)]
    pub eflags: u32,
    /// Segment registers, indexed by [`Seg`].
    #[id(4)]
    pub seg: [Segment; 6],
    /// Local descriptor table.
    #[id(5)]
    pub ldtr: Segment,
    /// Task register.
    #[id(6)]
    pub tr: Segment,
    /// Global descriptor table.
    #[id(7)]
    pub gdtr: TableRegister,
    /// Interrupt descriptor table.
    #[id(8)]
    pub idtr: TableRegister,
    /// Machine control.
    #[id(9)]
    pub cr0: u32,
    /// Linear address of the last page fault.
    #[id(10)]
    pub cr2: u32,
    /// Physical address of the page directory.
    #[id(11)]
    pub cr3: u32,
    /// Breakpoint addresses `DR0`-`DR3`.
    #[id(12)]
    pub breakpoint: [u32; 4],
    /// Breakpoint status, `DR6`.
    #[id(13)]
    pub dr6: u32,
    /// Breakpoint control, `DR7`.
    #[id(14)]
    pub dr7: u32,
    /// Translation cache test command, `TR6`.
    #[id(15)]
    pub tr6: u32,
    /// Translation cache test data, `TR7`.
    #[id(16)]
    pub tr7: u32,
    /// Privilege level of the running code in protected mode. It is state of
    /// its own: far transfers and task switches set it with `CS`, before the
    /// stack segment is checked, and entering protected mode leaves it 0
    /// whatever the selector holds.
    #[id(17)]
    pub level: u8,
}

/// Access byte the hidden parts get at reset and in real mode: present, level
/// 0, writable data, accessed. `inferred`.
pub const REAL_ACCESS: u8 = 0x93;

/// Access byte the hidden parts get in virtual 8086 mode: the same at level 3.
/// `inferred`; no program can read it.
pub const VIRTUAL_ACCESS: u8 = 0xf3;

impl Registers {
    /// State after the reset input \[1, section 10.1]\[2, table 2.8]. The code segment base
    /// is not the selector times 16 until the first far transfer, so the first
    /// fetch is at physical `FFFFF0h` on the 24-bit bus.
    ///
    /// Registers that the manual leaves undefined start at zero. The
    /// undefined bits of `CR0` are U-4719.
    #[must_use]
    pub const fn reset() -> Self {
        let data = Segment::real(0, REAL_ACCESS);
        let mut code = Segment::real(0xf000, REAL_ACCESS);
        code.base = 0xffff_0000;
        let empty = Segment {
            base: 0,
            limit: 0,
            selector: 0,
            access: 0,
            big: false,
        };
        let mut general = [0; 8];
        general[gpr::EDX] = EDX_RESET;
        Self {
            gpr: general,
            eip: 0xfff0,
            eflags: FLAGS_ONES,
            seg: [data, code, data, data, data, data],
            ldtr: empty,
            tr: empty,
            gdtr: TableRegister { base: 0, limit: 0 },
            idtr: TableRegister {
                base: 0,
                limit: 0x03ff,
            },
            cr0: CR0_ET,
            cr2: 0,
            cr3: 0,
            breakpoint: [0; 4],
            dr6: 0,
            dr7: 0,
            tr6: 0,
            tr7: 0,
            level: 0,
        }
    }

    /// Whether every field holds a value that the processor can reach, for a
    /// check after a state load.
    #[must_use]
    pub const fn valid(&self) -> bool {
        const CR0_DEFINED: u32 = CR0_PE | CR0_MP | CR0_EM | CR0_TS | CR0_ET | CR0_PG;
        self.eflags & !FLAGS_DEFINED == FLAGS_ONES
            && self.cr0 & !CR0_DEFINED == 0
            && (self.cr0 & CR0_PG == 0 || self.cr0 & CR0_PE != 0)
            && self.dr6 & !DR6_DEFINED == 0
            && self.dr7 & !DR7_DEFINED == 0
            && self.level <= 3
    }

    /// Whether a flag is set.
    #[must_use]
    pub const fn flag(&self, flag: u32) -> bool {
        self.eflags & flag != 0
    }

    /// Operating mode, from `CR0.PE` and the VM flag.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        if self.cr0 & CR0_PE == 0 {
            Mode::Real
        } else if self.eflags & VM != 0 {
            Mode::Virtual8086
        } else {
            Mode::Protected
        }
    }

    /// Current privilege level. Real mode acts as level 0 and virtual 8086
    /// mode as level 3.
    #[must_use]
    pub const fn cpl(&self) -> u8 {
        match self.mode() {
            Mode::Real => 0,
            Mode::Virtual8086 => 3,
            Mode::Protected => self.level,
        }
    }

    /// I/O privilege level.
    #[must_use]
    pub const fn iopl(&self) -> u8 {
        ((self.eflags & IOPL) >> 12) as u8
    }

    /// Low byte registers are 0-3 (`AL CL DL BL`), high ones 4-7
    /// (`AH CH DH BH`).
    #[must_use]
    pub const fn byte(&self, field: u8) -> u8 {
        let field = field & 7;
        let word = self.gpr[(field & 3) as usize];
        if field < 4 {
            word as u8
        } else {
            (word >> 8) as u8
        }
    }

    /// Write a byte register; the other three bytes stay.
    pub const fn set_byte(&mut self, field: u8, value: u8) {
        let field = field & 7;
        let shift = if field < 4 { 0 } else { 8 };
        let word = &mut self.gpr[(field & 3) as usize];
        *word = (*word & !(0xff << shift)) | ((value as u32) << shift);
    }

    /// Write the low word of a register; the high word stays.
    pub const fn set_word(&mut self, index: usize, value: u16) {
        self.gpr[index] = (self.gpr[index] & 0xffff_0000) | value as u32;
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::reset()
    }
}

/// Operating mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Real-address mode.
    Real,
    /// Protected mode.
    Protected,
    /// A virtual 8086 task inside protected mode.
    Virtual8086,
}

/// Flags that `POPF` may change: `IOPL` only at level 0, `IF` only at a level
/// at least as privileged as `IOPL`, never `RF` or `VM`. A denied bit is left
/// alone without an exception. In virtual 8086 mode the instruction faults
/// before this applies unless `IOPL` is 3 \[1, `POPF`].
#[must_use]
pub const fn popf_writable(cpl: u8, iopl: u8, operand32: bool) -> u32 {
    let mut mask = FLAGS_DEFINED & !(RF | VM | IOPL | IF);
    if cpl == 0 {
        mask |= IOPL;
    }
    if cpl <= iopl {
        mask |= IF;
    }
    if operand32 { mask } else { mask & 0xffff }
}

/// Combine a popped flag image with the old flags under a write mask.
#[must_use]
pub const fn merge_flags(old: u32, image: u32, writable: u32) -> u32 {
    (old & !writable) | (image & writable) | FLAGS_ONES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_fetch_is_sixteen_bytes_below_the_top() {
        let r = Registers::reset();
        let linear = r.seg[Seg::Cs as usize].base.wrapping_add(r.eip);
        assert_eq!(linear & ADDRESS_MASK, 0x00ff_fff0);
        assert_eq!(r.mode(), Mode::Real);
        assert_eq!(r.cpl(), 0);
        assert_eq!(r.cr0 & 0xff, 0x10);
    }

    #[test]
    fn reset_state() {
        let r = Registers::reset();
        assert!(r.valid());
        assert_eq!((r.eflags, r.eip, r.cr0), (2, 0xfff0, CR0_ET));
        assert_eq!(r.gpr[gpr::EDX] >> 8, 0x23);
        assert_eq!((r.idtr.base, r.idtr.limit), (0, 0x03ff));
        for (index, s) in r.seg.iter().enumerate() {
            let code = index == Seg::Cs as usize;
            assert_eq!(s.selector, if code { 0xf000 } else { 0 });
            assert_eq!(s.base, if code { 0xffff_0000 } else { 0 });
            assert_eq!((s.limit, s.big), (0xffff, false));
        }
    }

    #[test]
    fn state_round_trip() {
        struct Buffer<'a>(&'a mut [u8]);
        impl top_state::Put for Buffer<'_> {
            fn put(&mut self, bytes: &[u8]) {
                let (to, rest) = core::mem::take(&mut self.0).split_at_mut(bytes.len());
                to.copy_from_slice(bytes);
                self.0 = rest;
            }
        }

        let mut r = Registers::reset();
        for (index, value) in r.gpr.iter_mut().enumerate() {
            *value = 0x0101_0101 * (index as u32 + 1);
        }
        r.eflags |= VM | IOPL | CF;
        r.cr0 |= CR0_PE | CR0_PG;
        r.seg[Seg::Gs as usize].limit = u32::MAX;
        r.seg[Seg::Gs as usize].big = true;
        r.breakpoint[3] = 0x1234_5678;
        r.level = 3;

        let mut bytes = [0; Registers::FILE_LEN];
        r.put_file(&mut Buffer(&mut bytes));
        let mut restored = Registers::reset();
        restored.get_file(&mut bytes.as_slice()).unwrap();
        assert_eq!(restored, r);
        assert!(restored.valid());
    }

    #[test]
    fn unreachable_states_are_refused() {
        let change = |f: fn(&mut Registers)| {
            let mut r = Registers::reset();
            f(&mut r);
            r.valid()
        };
        assert!(!change(|r| r.eflags = 0));
        assert!(!change(|r| r.eflags |= 1 << 15));
        assert!(!change(|r| r.cr0 |= CR0_PG));
        assert!(!change(|r| r.level = 4));
    }

    #[test]
    fn byte_registers_alias_the_low_word() {
        let mut r = Registers::reset();
        r.gpr[gpr::EBX] = 0x1122_3344;
        assert_eq!((r.byte(3), r.byte(7)), (0x44, 0x33));
        r.set_byte(7, 0xaa);
        r.set_byte(3, 0xbb);
        assert_eq!(r.gpr[gpr::EBX], 0x1122_aabb);
        r.set_word(gpr::EBX, 0x5566);
        assert_eq!(r.gpr[gpr::EBX], 0x1122_5566);
    }

    #[test]
    fn popf_respects_the_privilege_level() {
        assert_ne!(popf_writable(0, 0, true) & IOPL, 0);
        assert_eq!(popf_writable(3, 0, true) & (IOPL | IF), 0);
        assert_eq!(popf_writable(3, 3, true) & (IOPL | IF), IF);
        assert_eq!(popf_writable(0, 0, true) & (RF | VM), 0);
        assert_eq!(
            merge_flags(IF | FLAGS_ONES, 0, popf_writable(3, 0, true)),
            IF | FLAGS_ONES
        );
    }
}
