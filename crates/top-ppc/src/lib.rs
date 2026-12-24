// SPDX-License-Identifier: MPL-2.0
//! # PowerPC 603 (MPC603 / PPC603), 32-bit `PowerPC` core
//!
//! `top-ppc` is the shared 32-bit `PowerPC` processor crate. The `PowerPC` 603
//! is its first variant; later processors of the family are added as
//! parameters of the same core, not as copies (plan decision D1 in
//! `docs/research/pippin/plan.md`).
//!
//! **State of this crate: skeleton.** The register model, the exception
//! model and the address-translation structures are written from recalled
//! manual content. The opcode numbers, the special-purpose register
//! numbers and the `MSR` bits are checked against public tools \[3] \[4]. The executor covers the integer, branch,
//! system and floating-point instructions and reports everything else as
//! [`Step::Unimplemented`]; it never guesses. The disassembler prints base
//! mnemonics.
//!
//! ## Used in
//!
//! - Apple Pippin consoles (`PowerPC` 603 at 66 MHz).
//!
//! ## Overview
//!
//! A 32-bit big-endian RISC processor with 32 general registers, 32 64-bit
//! floating-point registers, a condition register of eight 4-bit fields and
//! three privilege-related states selected by the machine state register
//! (`MSR`). Instructions are 32-bit words. The 603 adds to the base
//! architecture: software-loaded translation lookaside buffers (TLBs) with
//! three miss exceptions, four shadow general registers for the miss
//! handlers, an instruction address breakpoint and power management
//! \[1] ch. 1, \[2] ch. 1.
//!
//! The time base (64 bits) and the decrementer (32 bits) step once every
//! four cycles of the bus clock \[1] ch. 2 (divider recalled; the bus
//! clock of each board is a board fact, see U-5020).
//!
//! ## Register map
//!
//! ```text
//! register     number   access       notes
//! GPR0-31      -        user         TGPR0-3 replace GPR0-3 while MSR[TGPR]=1
//! FPR0-31      -        user         64-bit; need MSR[FP]=1
//! CR           -        user         CR0 = bits 0-3 (LT GT EQ SO)
//! FPSCR        -        user
//! XER          SPR 1    user         SO OV CA (bits 0-2), byte count (bits 25-31)
//! LR           SPR 8    user
//! CTR          SPR 9    user
//! DSISR        SPR 18   supervisor
//! DAR          SPR 19   supervisor
//! DEC          SPR 22   supervisor
//! SDR1         SPR 25   supervisor   HTABORG (bits 0-15), HTABMASK (bits 23-31)
//! SRR0, SRR1   SPR 26, 27  supervisor
//! TBL, TBU     SPR 268, 269 read (mftb); 284, 285 write (mtspr)
//! SPRG0-3      SPR 272-275 supervisor
//! EAR          SPR 282  supervisor
//! PVR          SPR 287  supervisor, read only; upper half 0x0003 on the 603
//! IBAT0U..3L   SPR 528-535 supervisor
//! DBAT0U..3L   SPR 536-543 supervisor
//! DMISS, DCMP, HASH1, HASH2, IMISS, ICMP, RPA   SPR 976-982   supervisor (603)
//! HID0         SPR 1008 supervisor (603)
//! IABR         SPR 1010 supervisor (603)
//! MSR          -        supervisor   see `reg::msr`
//! SR0-15       -        supervisor   T, Ks, Kp, N, VSID
//! ```
//!
//! Bit numbers follow the manuals: bit 0 is the most significant bit.
//!
//! ## Behaviour and quirks
//!
//! 1. **No hardware table walk.** A translation that misses both the block
//!    registers and the TLB raises an instruction miss, a data-load miss or
//!    a data-store miss exception. The processor prepares `IMISS`/`ICMP` or
//!    `DMISS`/`DCMP` and both hash addresses (`HASH1`, `HASH2`), sets
//!    `MSR[TGPR]` and records the access kind, the protection key and the
//!    way to replace in `SRR1` \[1] ch. 5 (manual, recalled).
//! 2. **Changed bit.** A store through a TLB entry whose changed bit is
//!    clear raises the data-store miss exception, so that software sets the
//!    bit in the page table and reloads the entry \[1] ch. 5 (manual,
//!    recalled).
//! 3. **`tlbld` and `tlbli`** load the data or instruction TLB entry for
//!    the effective address in `rB` from `DCMP`/`ICMP` and `RPA`, into the
//!    way named by `SRR1[WAY]` \[1] ch. 5 (manual, recalled).
//! 4. **Exception entry** saves the resume address in `SRR0`, a mix of
//!    `MSR` bits and cause bits in `SRR1`, clears most of `MSR` and jumps to
//!    the vector, at prefix `0x000` or `0xFFF` by `MSR[IP]` \[2] ch. 6.
//! 5. **Optional instructions.** The 603 implements `fres`, `frsqrte`,
//!    `fsel`, `stfiwx`, `eciwx` and `ecowx`. It does not implement the
//!    square-root instructions \[1] ch. 2 (manual, recalled). `tlbia` is
//!    decoded but its presence on the 603 is U-5004.
//! 6. **Reservation.** `lwarx` sets a reservation that `stwcx.` consumes.
//!    The granularity of the reservation address is U-5005.
//! 7. **Reset state.** `MSR` = `0x00000040` (`IP` set), execution starts at
//!    `0xFFF00100` \[1] ch. 2 (manual, recalled).
//!
//! ## Known unknowns
//!
//! - U-5001: revision half of `PVR` on the consoles.
//! - U-5002: a public per-instruction test vector set.
//! - U-5003: the exact rule that chooses the TLB way to replace.
//! - U-5004: whether `tlbia` is implemented on the 603.
//! - U-5005: reservation granularity and which events clear it.
//! - U-5011: undefined halves after `mffs` and `fctiw`. U-5012: `NI` mode.
//! - U-5013: estimate tables of `fres` and `frsqrte`.
//! - U-5020: bus clock of the board (time base and decrementer rate).
//!
//! ## References
//!
//! - \[1] Motorola / IBM, *`PowerPC` 603 RISC Microprocessor User's Manual*
//!   (MPC603UM/AD) and *`MPC603e` & `EC603e` RISC Microprocessors User's
//!   Manual*: ch. 2 registers and instruction set, ch. 4 exceptions, ch. 5
//!   memory management.
//! - \[2] Motorola / IBM, *`PowerPC` Microprocessor Family: The Programming
//!   Environments for 32-Bit Microprocessors* (MPCFPE32B/AD): ch. 2, 6, 7,
//!   8 and appendix A (opcode tables).
//!
//! - \[3] LLVM 23.1.5 `llvm-mc` for the encodings in `tests/encodings.txt`,
//!   and GNU binutils `opcodes/ppc-opc.c` for the instructions LLVM does
//!   not encode for the 603 and for the special-purpose register numbers.
//! - \[4] Linux 6.1 `arch/powerpc/include/asm/reg.h`: `MSR` bits and
//!   special-purpose register numbers.
//!
//! \[1] and \[2] were recalled, not re-read. The semantics are to be
//! checked against them by the instruction tests (plan ticket C-26).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    reason = "register arithmetic masks and reinterprets 32-bit words on purpose; \
              operand names follow the instruction formats"
)]

pub mod bus;
pub mod decode;
pub mod disasm;
pub mod exception;
pub mod exec;
pub mod fpu;
pub mod mmu;
pub mod reg;

pub use bus::{Access, Bus, BusFault, Size};
pub use decode::{Insn, Op, decode};
pub use disasm::disassemble;
pub use exception::{Exception, ProgramCause, TlbMiss};
pub use exec::{Cpu, Lines, Step};
pub use mmu::{Tlb, TlbEntry};
pub use reg::Registers;

#[cfg(test)]
mod tests;
