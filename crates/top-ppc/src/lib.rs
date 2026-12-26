// SPDX-License-Identifier: MPL-2.0
//! # PowerPC 603 (MPC603 / PPC603), 32-bit `PowerPC` core
//!
//! `top-ppc` is the shared 32-bit `PowerPC` processor crate. The `PowerPC` 603
//! is its first variant; later processors of the family are added as
//! parameters of the same core, not as copies (plan decision D1 in
//! `docs/research/pippin/plan.md`).
//!
//! The instructions, the exception conditions and the `FPSCR` rules were
//! checked against the manuals \[1] \[2] \[3]; "Not verified" below lists
//! what the manuals do not settle. The opcode numbers, the special-purpose
//! register numbers and the `MSR` bits are also checked against public
//! tools \[4] \[5]. What the executor does not implement it reports as
//! [`Step::Unimplemented`]; it never guesses. The disassembler prints base
//! and simplified mnemonics (\[2] appendix F).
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
//! four cycles of the bus clock \[1] p. 2-6 (the bus clock of each board is
//! a board fact, see U-5020). Bit 0 of the decrementer going from 0 to 1
//! requests its exception, by counting or by `mtspr` \[2] p. 6-32.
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
//! TBL, TBU     SPR 268, 269 read, user; 284, 285 write, supervisor
//! SPRG0-3      SPR 272-275 supervisor
//! EAR          SPR 282  supervisor   E (bit 0), RID (bits 28-31); the rest read 0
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
//!    `MSR[TGPR]` and records the access kind and the way to replace in
//!    `SRR1` \[1] p. 4-11. The protection key in `SRR1` came with the 603e
//!    \[1] p. C-15. The way is the least recently used one \[1] p. 5-28.
//! 2. **Changed bit.** A store through a TLB entry whose changed bit is
//!    clear raises the data-store miss exception, so that software sets the
//!    bit in the page table and reloads the entry \[1] p. 5-24.
//! 3. **`tlbld` and `tlbli`** load the data or instruction TLB entry for
//!    the effective address in `rB` from `DCMP`/`ICMP` and `RPA`, into the
//!    way named by `SRR1[WAY]` \[1] ch. 5.
//! 4. **Exception entry** saves the resume address in `SRR0`, a mix of
//!    `MSR` bits and cause bits in `SRR1`, clears most of `MSR` and jumps to
//!    the vector, at prefix `0x000` or `0xFFF` by `MSR[IP]` \[2] ch. 6.
//! 5. **Optional instructions.** The 603 implements `fres`, `frsqrte`,
//!    `fsel`, `stfiwx`, `eciwx` and `ecowx`. It does not implement the
//!    square-root instructions \[1] ch. 2. `tlbia` is illegal \[1] p. 2-44,
//!    5-17; the decoder keeps it for the disassembler. `mftb` and `mfspr`
//!    are the same instruction \[1] p. 2-38.
//! 6. **Reservation.** `lwarx` reserves the 32-byte block of its physical
//!    address. `stwcx.` stores if any reservation exists, whatever its own
//!    address, and clears it. A write into the block by another device
//!    clears it too ([`Cpu::snoop_write`]) \[1] p. 2-37, 2-38.
//! 7. **Reset and interrupt inputs.** Hard reset sets `MSR` to
//!    `0x00000040` and starts execution at `0xFFF00100` \[1] p. 4-19.
//!    A falling edge on `SRESET` requests a recoverable system reset. The
//!    current instruction can complete or fault first. At the boundary the
//!    reset takes precedence over `SMI`, `INT` and the decrementer even with
//!    `MSR[EE]` clear. Those three need `EE` and rank in that order. `SMI`
//!    and `INT` are levels \[8] table 4-3, §§4.1.2, 7.2.9.1–2 and 7.2.9.6.2.
//!    Soft reset saves the next PC and machine state as in note 4 and
//!    disables the instruction cache (`HID0[ICE]` clears). The reset-specific
//!    table 4-10 and §§4.5.1 and 8.7.3 of \[8] preserve `IP` for soft reset.
//!    The generic table 4-8 shows the high prefix for all resets. Confidence
//!    is `official` for the 603e, inferred for the 603 as described below.
//! 8. **Alignment.** Integer loads and stores accept any address. `lmw`,
//!    `stmw`, `lwarx`, `stwcx.` and the floating-point loads and stores need
//!    a word-aligned one, and `dcbz` needs memory that the unlocked data
//!    cache can hold \[1] p. 4-26 to 4-29, 5-16.
//! 9. **Bus errors.** A data access takes the machine check, with bit 13 of
//!    `SRR1` set \[1] p. 4-11, 4-22. An instruction fetch stops the
//!    processor \[3] p. C-21.
//! 10. **External control.** `eciwx` and `ecowx` raise DSI while `EAR[E]` is
//!     clear \[1] p. 5-17.
//!
//! ## Known unknowns
//!
//! - U-5001: revision half of `PVR` on the consoles.
//! - U-5002: a public per-instruction test vector set.
//! - U-5003: whether loading a TLB entry counts as a use of its way.
//! - U-5006: reserved instruction bits. U-5009: undefined quotients.
//! - U-5008: the bus protocol of direct-store segments.
//! - U-5010: stores that cross a page boundary.
//! - U-5011: undefined halves after `mffs` and `fctiw`. U-5012: denormal
//!   operands and status bits in `NI` mode.
//! - U-5013: what `fres` and `frsqrte` return. U-5014: single
//!   products of operands wider than binary32.
//! - U-5015: clocks of a multiply by operand.
//! - U-5020: bus clock of the board (time base and decrementer rate).
//!
//! ## Not verified
//!
//! UNVERIFIED: the manual of the plain 603 was not found. \[1] and \[3]
//! describe the 603e and list the differences of the 603 in appendix C, so
//! a difference missing from that list is missing here. The manuals leave
//! these points open or contradict themselves:
//!
//! 1. `lwarx` and `stwcx.` to write-through memory: \[1] p. 2-38 says no
//!    exception, table 5-4 (p. 5-16) says DSI. This core raises none.
//! 2. \[3] p. C-19 can be read as DSI for the reservation instructions
//!    whenever `MSR[DR]` is clear, and p. C-17 as direct-store segments
//!    applying then too. Here `MSR[DR]` = 0 is real mode for all.
//! 3. A halfword or word that crosses a page "can" raise the alignment
//!    exception \[1] p. 4-26. This core splits the access (U-5010).
//! 4. `dcbz` with a locked cache: \[1] p. 5-16 also names the lock bit of
//!    the instruction cache. Only `HID0[DLOCK]` is used.
//! 5. A fetch that is both guarded and protected: the order of the two
//!    causes is not given. A block reports the protection, a page the
//!    guard.
//! 6. An unknown special-purpose register in supervisor state is "illegal
//!    or boundedly undefined". This core raises the illegal cause.
//! 7. `FPSCR[FR]` after an overflow with its exception disabled is
//!    undefined.
//! 8. Writes to `HASH1`, `HASH2`, `DMISS`, `IMISS` and `PVR`: the effect is
//!    not described.
//!
//! Described by the manuals and not modelled: little-endian mode, the soft
//! stop of the test port, and `HID0[NOOPTI]`.
//!
//! ## References
//!
//! Page numbers are the printed ones.
//!
//! - \[1] Motorola / IBM, *`PowerPC` 603e RISC Microprocessor User's Manual*
//!   (MPC603EUM/AD, 1995): registers p. 2-1 to 2-8, floating-point modes
//!   p. 2-24, reservation p. 2-37, 2-38, `tlbia` p. 2-44, exception
//!   priorities p. 4-8, `SRR1` p. 4-11, reset p. 4-19, machine check
//!   p. 4-22, alignment p. 4-26 to 4-29, translation exceptions p. 5-15 to
//!   5-17, trace and breakpoint p. 4-32 to 4-36, instruction latencies
//!   p. 6-21 to 6-28 and, for the 603, C-19 and C-20, cache instructions and page history p. 5-22 to 5-24, TLB
//!   p. 5-28, differences of the 603 p. C-15.
//! - \[2] Motorola / IBM, *`PowerPC` Microprocessor Family: The Programming
//!   Environments for 32-Bit Microprocessors* (MPCFPE32B, Rev. 2, 2001;
//!   ch. 3 also in Rev. 1, 1997): `FPSCR` ch. 2 and 3 (non-IEEE mode
//!   p. 3-31), ISI p. 6-23, alignment `DSISR` p. 6-28, program p. 6-30,
//!   decrementer p. 6-32, translation ch. 7, instructions ch. 8, opcode
//!   tables app. A, conversions p. D-9 to D-16, simplified mnemonics app. F.
//! - \[3] Motorola, *`MPC603e` & `EC603e` RISC Microprocessors User's Manual*
//!   (Rev. 1, 1997): differences of the 603, direct-store segments p. C-16
//!   to C-19, bus errors p. C-21.
//! - \[4] LLVM 23.1.5 `llvm-mc` for the encodings in `tests/encodings.txt`,
//!   and GNU binutils `opcodes/ppc-opc.c` for the instructions LLVM does
//!   not encode for the 603 and for the special-purpose register numbers.
//! - \[5] Linux 6.1 `arch/powerpc/include/asm/reg.h`: `MSR` bits and
//!   special-purpose register numbers.
//! - \[6] A. Church, `ppc750cl.s` (2019; libbinrec `7323ae79`), a
//!   self-checking program validated on a 750CL-compatible processor.
//!   Evidence for a later part of the family, not for the 603.
//! - \[7] `DingusPPC` `82aa59be`: the proposed reference emulator
//!   (`cpu/ppc/ppcopcodes.cpp:489-557`, `cpu/ppc/ppcfpopcodes.cpp:604-632`,
//!   `958-1013`, `1227-1234`) and its instruction vectors (`cpu/ppc/test`),
//!   whose origin is not stated.
//! - \[8] Motorola / Freescale, [*`MPC603e` RISC Microprocessor User's
//!   Manual*](https://www.nxp.com/docs/en/reference-manual/MPC603EUM.pdf)
//!   (MPC603EUM/AD, Rev. 3, 2002). `HID0` table 2-2, priority pp. 4-7 to
//!   4-9, reset pp. 4-17 to 4-19 and 8-41, inputs pp. 7-23 to 7-26.
//!
//! `tests/corpus.rs` runs \[6] and the vectors of \[7]. It lists the rows
//! whose result depends on the model, with the value this core gives.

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
pub mod observe;
pub mod reg;
pub mod state;
pub mod timing;

pub use bus::{Access, Bus, BusFault, Size};
pub use decode::{Insn, Op, decode};
pub use disasm::{disassemble, disassemble_base};
pub use exception::{Exception, Fault, ProgramCause, TlbMiss};
pub use exec::{Cpu, Lines, Step, Transfer};
pub use mmu::{Tlb, TlbEntry};
pub use observe::Observer;
pub use reg::Registers;
pub use state::CpuState;
pub use timing::{Cost, cost};

#[cfg(test)]
mod tests;
