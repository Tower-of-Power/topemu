// SPDX-License-Identifier: MPL-2.0
//! What an SCC68070 bus or address error stacks: the long frame (P2 of the
//! design).
//!
//! | Offset | Word | Contents here |
//! |---|---|---|
//! | `0x00` | status register | before the exception |
//! | `0x02` | program counter, two words | the prefetch position |
//! | `0x06` | format `F` and vector | |
//! | `0x08` | special status word | below |
//! | `0x0A` | `MOVEM` mask | registers still to move; 0 in other instructions |
//! | `0x0C` | internal, two words | 0 ([U-4600]) |
//! | `0x10` | write data, two words | the value of the refused write |
//! | `0x14` | fault address, two words | all 32 bits |
//! | `0x18` | data already read, two words | the high word, if the low half of a long read was refused |
//! | `0x1C` | instruction register | |
//! | `0x1E` | prefetched word | |
//! | `0x20` | internal | 0 ([U-4600]) |
//!
//! The manual names the words and no more. These are choices: the order of the
//! writes (the short frame's four, then upward from `0x08`; [U-4601]), the PC,
//! and an unused data field as 0. The MC68000's corrections of the PC by
//! instruction and access (`../group0.rs`) were measured on that processor, and
//! nothing says that they hold here.
//!
//! # Special status word
//!
//! | Bit | Name | Set for |
//! |---|---|---|
//! | 15 | `RR` | never; a handler sets it to ask for no rerun |
//! | 13 | `IF` | an instruction fetch, extension words too |
//! | 12 | `DF` | a read of data, relative to the PC too (a choice) |
//! | 11 | `RM` | either cycle of `TAS` |
//! | 10 | `HB` | a byte on the high half of the bus (even address) |
//! | 9 | `BY` | a byte |
//! | 8 | `RW` | a read; the polarity is a choice ([U-4600]) |
//! | 7 | `HW` | the high word of a long operand |
//! | 6 | `LC` | either word of a long operand |
//! | 5 | `BM` | a fault raised by the on-chip MMU |
//! | 2–0 | `FC` | function code |
//!
//! The bus says that the MMU raised the fault with bit 0 of `Cycle::data` on a
//! bus error.
//!
//! # References
//!
//! Philips Semiconductors, *SCC68070 Product specification*, April 1993, §5.9,
//! Fig. 14 and Table 4, by way of `docs/research/cdi/scc68070.md`.
//!
//! [U-4600]: ../../../../docs/unknowns/U-4600-cdi-scc68070-long-frame-internals.md
//! [U-4601]: ../../../../docs/unknowns/U-4601-cdi-scc68070-bus-cycle-placement.md

use top_bus::{CycleKind, CycleReq, Size};

use super::actions::{FORMAT_OFFSET, LONG_FORMAT};
use super::tables::{Act, Cond};
use crate::{Kind, Scalars, Uop, UopFlags};

/// Bytes of the long frame.
pub(super) const LONG_FRAME: u32 = 34;
/// Offset of the special status word.
pub(super) const SPECIAL_OFFSET: u32 = 8;
/// `RR`: do not run the refused cycle again.
pub(super) const NO_RERUN: u16 = 1 << 15;

/// Runs before the engine enters the exception, which clears the working
/// latches. The entry keeps the bus latches until `open_long_frame`,
/// and `fault_ir` is free here because the frame has the opcode from `ird`.
pub(super) fn capture(state: &mut Scalars, req: CycleReq, uop: Uop<Act>, data: u32) {
    let s = state;
    let target = uop.flags.contains(UopFlags::ADDR_T);
    s.frame_pc = if s.exception && target {
        u32::from(s.vector) * 4
    } else if target {
        s.target
    } else if uop.flags.contains(UopFlags::ADDR_AU) {
        s.au
    } else {
        s.au.wrapping_sub(2)
    };
    let write = req.kind.is_write();
    // Only a fetch takes its address from the address unit or the target. The
    // discarded one of a taken `TRAPV` has a kind of its own.
    let fetch = target || uop.flags.contains(UopFlags::ADDR_AU);
    let byte = req.size == Size::Byte;
    let locked = [CycleKind::RmwRead, CycleKind::RmwWrite].contains(&req.kind);
    let (high, low) = halves(uop.kind);
    let bit = |set: bool, at: u16| u16::from(set) << at;
    s.fault_ssw = bit(fetch, 13)
        | bit(!write && !fetch, 12)
        | bit(locked, 11)
        | bit(byte && req.addr & 1 == 0, 10)
        | bit(byte, 9)
        | bit(!write, 8)
        | bit(high, 7)
        | bit(high || low, 6)
        | bit(data & 1 != 0, 5)
        | u16::from(req.fc);
    s.fault_ir = s.mask;
    s.out = match (write, high) {
        (false, _) => 0,
        (true, false) => req.data,
        (true, true) => req.data << 16,
    };
    // The cycle before was the read of the high word.
    s.data = if low && !write { s.data << 16 } else { 0 };
}

/// Whether a step moves the high or the low word of a long operand.
const fn halves(kind: Kind) -> (bool, bool) {
    match kind {
        Kind::ReadHigh | Kind::WriteHigh | Kind::ProgramHigh => (true, false),
        Kind::ReadLow | Kind::WriteLow | Kind::ProgramLow => (false, true),
        Kind::Idle
        | Kind::Pin
        | Kind::StopEnter
        | Kind::Fetch
        | Kind::SupervisorFetch
        | Kind::ReadByte
        | Kind::ReadWord
        | Kind::WriteByte
        | Kind::WriteWord
        | Kind::ProgramByte
        | Kind::ProgramWord
        | Kind::SupervisorReadWord
        | Kind::FramePcLow
        | Kind::FrameSr
        | Kind::FramePcHigh
        | Kind::FrameIr
        | Kind::FrameAddrLow
        | Kind::FrameSsw
        | Kind::FrameAddrHigh
        | Kind::VectorHigh
        | Kind::VectorLow
        | Kind::ResetVector
        | Kind::Iack
        | Kind::RmwRead
        | Kind::RmwIdle
        | Kind::RmwWrite => (false, false),
    }
}

impl Scalars {
    /// The first idle of the entry.
    pub(super) fn enter_bus_error(&mut self) -> Cond {
        self.open_long_frame(2)
    }

    pub(super) fn enter_address_error(&mut self) -> Cond {
        self.open_long_frame(3)
    }

    fn open_long_frame(&mut self, vector: u8) -> Cond {
        self.temp = self.out;
        self.operand = self.data;
        self.prepare_exception(vector, self.frame_pc, true, false);
        self.ea = self.a[7].wrapping_sub(LONG_FRAME);
        Cond::Next
    }

    fn stack_word(&mut self, offset: u32, word: u16) -> Cond {
        self.addr = self.ea.wrapping_add(offset);
        self.out = word.into();
        Cond::Next
    }

    /// The special status word. The stack pointer moves with it.
    pub(super) fn stack_special(&mut self) -> Cond {
        self.a[7] = self.ea;
        self.stack_word(SPECIAL_OFFSET, self.fault_ssw)
    }

    pub(super) fn stack_sr(&mut self) -> Cond {
        self.stack_word(0x00, self.frame_sr)
    }

    pub(super) fn stack_pc_high(&mut self) -> Cond {
        self.stack_word(0x02, high(self.frame_pc))
    }

    pub(super) fn stack_pc_low(&mut self) -> Cond {
        self.stack_word(0x04, low(self.frame_pc))
    }

    pub(super) fn stack_format(&mut self) -> Cond {
        self.stack_word(FORMAT_OFFSET, LONG_FORMAT | u16::from(self.vector) << 2)
    }

    pub(super) fn stack_mask(&mut self) -> Cond {
        self.stack_word(0x0a, self.fault_ir)
    }

    pub(super) fn stack_internal_a(&mut self) -> Cond {
        self.stack_word(0x0c, 0)
    }

    pub(super) fn stack_internal_b(&mut self) -> Cond {
        self.stack_word(0x0e, 0)
    }

    pub(super) fn stack_write_high(&mut self) -> Cond {
        self.stack_word(0x10, high(self.temp))
    }

    pub(super) fn stack_write_low(&mut self) -> Cond {
        self.stack_word(0x12, low(self.temp))
    }

    pub(super) fn stack_address_high(&mut self) -> Cond {
        self.stack_word(0x14, high(self.fault_addr))
    }

    pub(super) fn stack_address_low(&mut self) -> Cond {
        self.stack_word(0x16, low(self.fault_addr))
    }

    pub(super) fn stack_read_high(&mut self) -> Cond {
        self.stack_word(0x18, high(self.operand))
    }

    pub(super) fn stack_read_low(&mut self) -> Cond {
        self.stack_word(0x1a, low(self.operand))
    }

    pub(super) fn stack_opcode(&mut self) -> Cond {
        self.stack_word(0x1c, self.ird)
    }

    pub(super) fn stack_queue(&mut self) -> Cond {
        self.stack_word(0x1e, self.irc)
    }

    pub(super) fn stack_internal_c(&mut self) -> Cond {
        self.stack_word(0x20, 0)
    }
}

const fn high(long: u32) -> u16 {
    (long >> 16) as u16
}

#[allow(clippy::cast_possible_truncation)]
const fn low(long: u32) -> u16 {
    long as u16
}
