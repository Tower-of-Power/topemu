// SPDX-License-Identifier: MPL-2.0
//! # Intel 80386SX
//!
//! Used in: Fujitsu FM Towns Marty (80386SX at 16 MHz, no coprocessor).
//!
//! **Staged.** This crate is not a workspace member yet. It holds the data
//! model and the decoder; execution arrives with the CPU tickets of
//! `docs/research/marty/plan.md`.
//!
//! # Overview
//!
//! The 80386 is a 32-bit processor with segmentation, four privilege levels,
//! hardware tasks and two-level paging. The SX form is the same processor
//! behind a 16-bit data bus and a 24-bit address bus \[2]: software sees no
//! other difference than the component number at reset. The crate knows no
//! console: the board supplies memory, ports, interrupts and wait states
//! through [`Bus`].
//!
//! # Modules
//!
//! | Module | Content |
//! |---|---|
//! | [`regs`] | registers, hidden segment parts, flags, reset state |
//! | [`descriptor`] | selectors, descriptors, gates, limit check |
//! | [`paging`] | table addresses, permissions, page fault codes |
//! | [`exception`] | vectors, error codes, double-fault rule |
//! | [`table`] | form of every opcode, register field and `LOCK` rules |
//! | [`decode`] | instruction decoder |
//!
//! # Register map
//!
//! | Register | Content |
//! |---|---|
//! | `EAX ECX EDX EBX ESP EBP ESI EDI` | general, in encoding order; the low four also as `AL`-`BL` and `AH`-`BH` |
//! | `EIP`, `EFLAGS` | instruction pointer; flags in bits 0, 2, 4, 6-14, 16, 17; bit 1 reads one |
//! | `ES CS SS DS FS GS` | selectors, each with a hidden base, limit and access byte |
//! | `GDTR IDTR LDTR TR` | descriptor tables and current task |
//! | `CR0` | bit 0 PE, 1 MP, 2 EM, 3 TS, 4 ET, 31 PG |
//! | `CR2`, `CR3` | page fault address; page directory address |
//! | `DR0`-`DR3`, `DR6`, `DR7` | breakpoint addresses, status, control |
//! | `TR6`, `TR7` | translation cache test |
//!
//! # Behaviour and quirks
//!
//! Rules are `official` from \[1] at the section named, unless marked.
//!
//! 1. **Reset** \[1, 10.1]: `EFLAGS` 2, `EIP` `FFF0h`, `CS` selector `F000h`
//!    with a base of `FFFF0000h`, data segments 0, `IDTR` base 0 and limit
//!    `3FFh`. `EDX` names the part. The first fetch is at physical `FFFFF0h`.
//!    The online copy of the manual prints the selector as `000H`; `F000h` is
//!    `inferred` from the first fetch address.
//! 2. **Hidden segment parts** \[1, 5.1.4]: address formation uses only them.
//!    They survive a mode switch until the segment register is loaded again.
//! 3. **Limits** \[1, 6.3.1]: an operand must lie wholly inside the segment.
//!    An expand-down segment holds the offsets above its limit.
//! 4. **Page rights** \[1, 6.4]: the stricter of the two levels applies to
//!    level 3. Levels 0-2 ignore both bits, for writes too.
//! 5. **Double fault** \[1, 9.8.8]: a contributory fault during a
//!    contributory fault or a page fault, or a page fault during a page fault.
//!    A page fault during a contributory fault is delivered normally. Any
//!    exception during the delivery of a double fault stops the processor.
//! 6. **Undefined opcodes**: blank cells of the opcode maps, blank group
//!    entries, a register where only memory is allowed, and `LOCK` before an
//!    instruction outside its list or with a register destination.
//! 7. **Length** \[1, 9.8.13]: at most 15 bytes with prefixes, else exception
//!    13. Only redundant prefixes can reach it.
//! 8. **`MOV` with control, debug and test registers** \[1, `MOV`]: the operand
//!    is always a 32-bit register. The decoder ignores the mode field, which
//!    the manual says is always 11 (`inferred` for other values, U-4720).
//! 9. **`SS` is the default segment** when `BP`, `EBP` or `ESP` is the base
//!    \[1, 17.2.1]. An index in `EBP` does not count.
//! 10. **`POPF`** \[1, `POPF`]: protected bits stay as they are, without an
//!     exception.
//! 11. **Bus** \[2]: operands at an odd address take one more cycle than
//!     aligned ones.
//!
//! # Known unknowns
//!
//! - U-4700: which features the console's software uses.
//! - U-4719: the undefined bits of `CR0` after reset.
//! - U-4720: encodings that the manual leaves blank.
//! - U-4721: order of the bus cycles of an operand at an odd address.
//!
//! # References
//!
//! 1. Intel, *80386 Programmer's Reference Manual*, 1986. Read in the online
//!    copy at <https://pdos.csail.mit.edu/6.828/2018/readings/i386/toc.htm>.
//! 2. Intel, *386 SX Microprocessor* data sheet.
//! 3. `SingleStepTests/80386`, commit `96d4dca7`: instruction vectors, for the
//!    execution tickets.
//! 4. Geartowns, commit `c2fcd462`: reset value of `EDX`. Read for
//!    behaviour; no code is taken from it.
//!
//! The project research with the wider context is
//! `docs/research/marty/README.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::match_same_arms,
    clippy::struct_excessive_bools,
    clippy::too_many_lines,
    reason = "register and descriptor fields are fixed bit patterns, and the decoder is one pass"
)]

mod bus;
pub mod decode;
pub mod descriptor;
pub mod exception;
pub mod paging;
pub mod regs;
pub mod table;

pub use bus::{Bus, Cycle, Purpose, Reply, cycles};
pub use decode::{Instruction, Source, Stop, decode};
pub use exception::Exception;
pub use regs::{Mode, Registers, Seg, Segment};
