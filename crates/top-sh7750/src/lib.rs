// SPDX-License-Identifier: MPL-2.0
//! Hitachi SH7750 series (SH-4) — the Dreamcast main processor.
//!
//! # Used in
//!
//! Sega Dreamcast. The console part is marked SH7091; it is an SH7750-series
//! SH-4 in a Sega-specific package (\[3], medium confidence that there is no
//! functional difference from the SH7750 beyond packaging and the version
//! register value, see U-5203). Nothing else in TopEmu uses this core yet.
//!
//! # Status
//!
//! The whole chip as an exact interpreter ([`chip::Sh7750`]). A step counts the
//! issue rates of the manual ([`timing`]); the caches have no lines
//! ([`cache`]). [`cpu::Cpu::step`]
//! runs the integer, transfer, branch, system control and FPU instructions
//! with delay slots, exceptions and interrupt acceptance, against the
//! [`bus::Bus`] trait; [`chip`] is the memory system behind it, with the
//! address map, the TLBs ([`mmu`]) and the on-chip modules. The parts are the register model ([`regs`]), the
//! exception model ([`exception`]), the decode table ([`mod@decode`]), the
//! register-only effects ([`isa`]), the memory effects ([`mem`]) and the FPU
//! arithmetic ([`fpu`]). [`peripherals`] is the on-chip register map; each
//! block in it but the H-UDI has a module here. [`disasm`] prints
//! instructions. The next steps are listed at the end of this header.
//!
//! # Overview
//!
//! Evidence convention: \[1] is the Hitachi/Renesas SH-4 Software Manual
//! (programming manual: registers, exception handling, instruction
//! descriptions), \[2] the SH7750 Series Hardware Manual (on-chip modules,
//! register addresses, exception tables), \[3] public Dreamcast hardware
//! documentation (developer documentation and hardware wikis; see
//! `docs/research/dc/`). Every claim names its key and a confidence. All text
//! here was written from the manuals in our own words; no emulator source,
//! vendor source or firmware disassembly was consulted.
//!
//! The SH-4 is a 32-bit RISC processor with fixed 16-bit instructions, a
//! five-stage two-way superscalar pipeline, sixteen general registers of
//! which R0–R7 are banked, an on-chip FPU with single and double precision
//! and four-element vector instructions, an MMU with a 64-entry unified TLB
//! and a 4-entry instruction TLB, separate instruction (8 KiB) and operand
//! (16 KiB) caches, two 32-byte store queues, and on-chip peripherals: CPG,
//! WDT, RTC, TMU (three timers), BSC, DMAC (four channels), SCI, SCIF, INTC,
//! UBC and H-UDI (**Official · \[2] §1 overview; high**).
//!
//! In the Dreamcast the core clock is 199.5 MHz, the bus clock half and the
//! peripheral clock a quarter of it (**measured; medium**, U-5280: documents
//! print 200, 100 and 50 MHz. The value belongs to the board crate, not here). The
//! console runs the processor little-endian (**\[3]; high**); the endian is a
//! pin-strapped property (**Official · \[2] §1; high**) and the core must take
//! it as configuration.
//!
//! # What is shared with the SH-2 core (`top-sh7604`), and what is not
//!
//! Shared via the zero-dependency `top-sh-int` library crate (Decision D2,
//! SH4-26), verified behaviour- and speed-neutral for `top-sh7604`:
//!
//! 1. **Instruction word field extractors.** `rn`, `rm`, `imm8`, and `simm8`
//!    (plus `disp4` and `simm12`, currently used by SH-4 while `top-sh7604`
//!    retains its local inline extractions), and the shared SR bit constants
//!    (`T`, `S`, `Q`, `M`).
//! 2. **Pure SuperH integer semantics.** `SWAP.B`, `SWAP.W`, `XTRCT`,
//!    `EXTS.B/W`, `EXTU.B/W`, `ADDC`, `ADDV`, `SUBC`, `SUBV`, `NEG`, `NEGC`,
//!    `DT`, `CMP/EQ`, `CMP/HS`, `CMP/HI`, `CMP/GE`, `CMP/GT`, `CMP/PZ`,
//!    `CMP/PL`, `CMP/STR`, `TST`, `TAS.B` byte update, fixed shifts and
//!    rotates (`SHLL`, `SHAL`, `SHLR`, `SHAR`, `ROTL`, `ROTR`, `ROTCL`,
//!    `ROTCR`, `SHLL2/8/16`, `SHLR2/8/16`), `DIV0U`, `DIV0S`, core `DIV1`
//!    step arithmetic, `MULU.W`, `MULS.W`, `MUL.L`, `DMULU.L`, `DMULS.L`,
//!    unsaturated `MAC.W` and `MAC.L`, and the 32-bit saturating accumulate
//!    and overflow detection of `MAC.W`.
//!
//! Kept intentionally separate:
//!
//! 1. **Subtle integer edge differences.**
//!    - `DIV1` with aliased operands (`m == n`): `top-sh7604` shifts `Rn`
//!      before reading the divisor per the SH-1/SH-2 manual (§6.19) and calls
//!      `top_sh_int::div1_step`; `top-sh7750` reads `Rm` before the shift via
//!      `top_sh_int::div1`.
//!    - `MAC.W` saturation `MACH` bit 0: `top-sh7604` conditionally sets
//!      `MACH |= 1` under `IsaHypotheses::macw_overflow_flag` (U-0182);
//!      `top-sh7750` leaves `MACH` unchanged (U-5206).
//!    - `MAC.L` with `SR.S = 1`: `top-sh7604` saturates the full 64-bit
//!      `MACH:MACL` into `[-2^47, 2^47 - 1]`; `top-sh7750` sign-extends the
//!      low 48 bits first before saturating (U-5206).
//!    - SH-4-only integer forms (`SHAD`, `SHLD`, `CLRS`, `SETS`).
//! 2. **Decode tables.** `top-sh7604::decode` classifies into contiguous
//!    ranges tuned for `quiet_run`; this crate carries the SH-4 table as data
//!    in [`decode::ENTRIES`].
//! 3. **Pipeline and timing.** SH-2 is a five-stage scalar pipeline that
//!    `top-sh7604` models at stage level; SH-4 is two-way superscalar with
//!    instruction groups and parallel-execution rules (\[1] pipelining
//!    chapter). Cycle counts differ per instruction.
//! 4. **Exception model.** SH-2 pushes SR and PC on the stack and reads a
//!    vector table through VBR; SH-4 saves to SSR/SPC/SGR, sets MD/RB/BL and
//!    jumps to one of three fixed offsets from VBR with a cause code in
//!    EXPEVT or INTEVT ([`exception`]).
//! 5. **Privileged state:** SR.MD, register banks, SSR, SPC, SGR, DBR, and
//!    the privileged forms of LDC/STC.
//! 6. **FPU, MMU and store queues,** which the SH7604 does not have.
//! 7. **Cache and on-chip peripherals** (different organisation and control
//!    registers; the SH7604 DIVU, FRT and its DMAC/SCI register layouts do
//!    not exist here).
//!
//! # Register / port map
//!
//! CPU registers are in [`regs`]. The on-chip module registers sit in the P4
//! area and are listed in [`peripherals`]:
//!
//! ```text
//! FF000000–3F  CCN  (PTEH PTEL TTB TEA MMUCR BASRA BASRB CCR TRA EXPEVT INTEVT PTEA QACR0 QACR1)
//! FF200000–23  UBC  (BARA BAMRA BBRA BARB BAMRB BBRB BDRB BDMRB BRCR)
//! FF800000–4B  BSC  (BCR1 BCR2 WCR1–3 MCR PCR RTCSR RTCNT RTCOR RFCR PCTRA PDTRA PCTRB PDTRB GPIOIC)
//! FFA00000–43  DMAC (SARn DARn DMATCRn CHCRn, n = 0..3; DMAOR)
//! FFC00000–13  CPG  (FRQCR STBCR WTCNT WTCSR STBCR2)
//! FFC80000–3F  RTC
//! FFD00000–0F  INTC (ICR IPRA IPRB IPRC)
//! FFD80000–2F  TMU  (TOCR TSTR; TCORn TCNTn TCRn, n = 0..2; TCPR2)
//! FFE00000–1F  SCI
//! FFE80000–27  SCIF
//! FFF00000–0B  H-UDI
//! E0000000–E3FFFFFF  store queues SQ0 / SQ1
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Register banks (Official · \[1] §2 registers; high).** R0–R7 exist
//!    twice. In privileged mode with SR.RB = 1 the instructions see bank 1 and
//!    `LDC/STC Rn_BANK` reach bank 0; otherwise (user mode, or RB = 0) the
//!    instructions see bank 0 and `Rn_BANK` reaches bank 1. Every exception
//!    entry sets RB = 1, so a handler starts on bank 1.
//! 2. **FPU banks (Official · \[1] §2 and FPU chapter; high).** Thirty-two
//!    32-bit cells in two banks of sixteen. FPSCR.FR selects which bank is
//!    FR0–FR15; the other is XF0–XF15. DRn is the pair FR(2n):FR(2n+1) with
//!    the even register holding the high word; XDn pairs XF the same way.
//!    FRCHG toggles FR, FSCHG toggles SZ.
//! 3. **FPSCR.PR and FPSCR.SZ change the meaning of an encoding at run time
//!    (Official · \[1] FPU chapter; high).** The same word is FADD single or
//!    FADD double depending on PR; FMOV moves 32 or 64 bits depending on SZ.
//!    The decode table therefore names the encoding, not the precision, and a
//!    cached or recompiled engine must key blocks on PR and SZ.
//! 4. **Power-on values (Official · \[1] §2, \[2] reset state tables; high).**
//!    SR = `0x700000F0` (MD, RB, BL set; IMASK = 15), VBR = 0, PC =
//!    `0xA0000000`, FPSCR = `0x00040001`. Other registers are undefined; this
//!    crate zeroes them and says so in [`regs::Registers::power_on`].
//! 5. **Exception entry does not touch the stack (Official · \[1] exception
//!    chapter; high).** See [`exception`]. SR.IMASK is not changed by
//!    interrupt acceptance, unlike the SH-2.
//! 6. **Delay slots (Official · \[1] exception chapter, slot illegal
//!    instruction; high for the list, medium for completeness).** A branch,
//!    TRAPA, a write of SR by LDC, a PC-relative MOV or MOVA, an undefined
//!    word, or a privileged instruction in user mode raises the slot illegal
//!    instruction exception when it sits in a delay slot. SPC then holds the
//!    address of the delayed branch, not of the slot.
//! 7. **Store queues (Official · \[2] cache chapter, store queues; high).**
//!    Longword writes to `0xE0000000–0xE3FFFFFF` fill SQ0 or SQ1 (address bit
//!    5 selects the queue, bits 4:2 the longword). PREF on such an address
//!    writes the 32 bytes of the selected queue to external memory. With the
//!    MMU off the target is `QACRn.AREA` in address bits 28:26, the PREF
//!    address bits 25:5 below it and five zero bits. With the MMU on the
//!    upper bits come from the UTLB entry that maps the queue address. See
//!    [`peripherals::store_queue_target`].
//! 8. **Address space (Official · \[2] MMU chapter; high).** P0/U0
//!    `0x00000000–0x7FFFFFFF`, P1 `0x80000000` (cached, untranslated), P2
//!    `0xA0000000` (uncached, untranslated), P3 `0xC0000000` (translated), P4
//!    `0xE0000000` (store queues, cache/TLB arrays, on-chip registers). The
//!    external address is the low 29 bits.
//! 9. **FSCA and FSRRA (\[3] and later Renesas SH-4 manuals; medium).** The
//!    sine/cosine table instruction and the reciprocal square root
//!    approximation exist on the Dreamcast part although the first SH7750
//!    manual revisions do not list them. Their exact result bits are U-5201.
//!
//! # Known unknowns
//!
//! - U-5200 — what the registers hold after an exception is raised while
//!   SR.BL = 1.
//! - U-5201 — the exact result bits of FSCA and FSRRA.
//! - U-5202 — behaviour of the undefined FPU encodings and their interaction
//!   with SR.FD.
//! - U-5203 — the processor version register of the SH7091 and any
//!   functional difference from the SH7750.
//! - U-5205 — FPU denormal results and the vector instructions.
//! - U-5206 — MACH after a saturated MAC.W or MAC.L.
//! - U-5208 — the operand ranges that trap before the result is known.
//! - U-5204 — which timing details a program can see.
//! - U-5210 — details of the TLB replacement.
//! - U-5211 — accesses that the manual does not define.
//!
//! # Next steps
//!
//! The cached interpreter and the recompilers are foundation work and stay
//! outside this crate's exact reference.
//!
//! # References
//!
//! 1. Hitachi/Renesas, *SH-4 Software Manual* (SH7750 programming manual):
//!    §2 programming model (registers, SR, FPSCR), the exception handling
//!    chapter (vector addresses, exception codes, priorities, slot illegal
//!    instruction), the instruction set summary tables and individual
//!    instruction descriptions, the FPU chapter.
//! 2. Hitachi/Renesas, *SH7750 Series Hardware Manual* (SH7750, SH7750S,
//!    SH7750R): §1 overview, the MMU chapter (address spaces, PTEH/PTEL/
//!    MMUCR), the cache chapter (CCR, QACR, store queues), exception and
//!    interrupt controller chapters (INTEVT codes, ICR, IPRA–IPRC), BSC,
//!    DMAC, CPG, RTC, TMU, SCI, SCIF and UBC chapters, and the register
//!    address appendix. The on-chip modules and the interrupt order were read
//!    in the Renesas edition R01UH0456EJ0702 (2013), chapters 9 to 11, 13 to
//!    16, 18 and 20 and table 19.5.
//! 3. Dreamcast research notes in this repository, `docs/research/dc/`.
//! 4. "Renesas SH Instruction Set Summary",
//!    <https://shared-ptr.com/sh_insns.html>: encodings, operations, exceptions
//!    and issue rates of every SH family member. `tests/decode.rs` holds its
//!    SH-4 encodings and checks the decode table word by word.
//! 5. STMicroelectronics, *SH-4, ST40 System Architecture, Volume 1: System*
//!    (ADCS 7153464G): the manual of a licensed SH-4. Its core modules (INTC,
//!    TMU, RTC, CPG, WDT, SCIF, UBC) are those of the SH7750 with the same
//!    register layout; its IRL pins have the opposite polarity and its DMAC is
//!    a different block.

#![no_std]
#![forbid(unsafe_code)]
#![allow(clippy::doc_markdown)]

extern crate alloc;

pub mod bsc;
pub mod bus;
pub mod cache;
pub mod chip;
pub mod cpg;
pub mod cpu;
pub mod decode;
pub mod disasm;
pub mod dmac;
pub mod exception;
pub mod fpu;
pub mod geometry;
pub mod intc;
pub mod isa;
pub mod mem;
pub mod mmu;
pub mod peripherals;
pub mod play;
pub mod port;
pub mod regs;
pub mod rtc;
pub mod sci;
pub mod scif;
pub mod timing;
pub mod tmu;
pub mod ubc;

pub use bus::{Bus, CacheOp, Fault};
pub use chip::{External, OnChip, Sh7750};
pub use cpu::{Cpu, Event};
pub use decode::{Entry, Op, decode};
pub use disasm::{Disassembly, FpuMode};
pub use dmac::Dmac;
pub use exception::{Exception, Interrupt, Vector};
pub use intc::Intc;
pub use play::{
    FastBusBridge, FastMemTable, FastMemoryBus, FastMemoryConfig, FastMemoryStats, FastRamMap,
    Sh4BlockExecutor, Sh4FastBlockExecutor, Sh4PlayConfig, Sh4PlayEngine, Sh4PlayStats,
};
pub use regs::Registers;
pub use scif::Scif;
pub use tmu::Tmu;
pub use ubc::Ubc;

/// Evidence confidence level for hardware data tables (see
/// `docs/process/CLEAN-ROOM.md`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confidence {
    /// Stated in Renesas SH7750 / SH-4 manuals.
    Official,
    /// Derived directly from manual rules (for example, local numeric tie
    /// ranks encoding an official priority order).
    InferredHigh,
    /// Undocumented in the checked manual editions (tracked in
    /// `docs/unknowns/`).
    Unknown,
}
