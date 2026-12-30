// SPDX-License-Identifier: MPL-2.0
//! IDT 79R4600 (Orion), 64-bit MIPS III processor.
//!
//! # Used in
//!
//! Rare / Midway Killer Instinct, Killer Instinct 2 and the conversion kit.
//!
//! # Overview
//!
//! The KI profile runs the five-stage core at 100 MHz from a 50 MHz
//! reference, with little-endian boot straps (`Config.BE` clear). Its 64-bit
//! `SysAD` interface carries 36 physical address bits. Compared with the
//! VR4300, the joint TLB grows from 32 to 48 pairs and both primary caches
//! are two-way, 16 KiB, with 32-byte lines. No console bus is involved.
//! See \[1] (official), \[3] (single-source board profile) and \[4].
//!
//! # Register / port map
//!
//! ```text
//! GPR 0..31 (zero hardwired), HI, LO, PC and delayed branch destination
//! CP0  0 Index/P      1 Random       2,3 EntryLo0/1 (PFN,C,D,V,G)
//!      4 Context      5 PageMask     6 Wired          8 BadVAddr
//!      9 Count       10 EntryHi (R,VPN2,ASID)        11 Compare
//!     12 Status (CU,FR,RE,BEV,IM,KX,SX,UX,KSU,ERL,EXL,IE)
//!     13 Cause (BD,CE,IP,ExcCode)   14 EPC           15 PRId
//!     16 Config (BE,K0)             17 LLAddr        18,19 reserved
//!     20 XContext    26 ECC         27 CacheErr      28,29 TagLo/Hi
//!     30 ErrorEPC
//! CP1 F0..31, FCR0 revision, FCR31 FS, condition, causes, enables, flags, RM
//! Pins IP2..7, cold/soft reset, NMI, request ready and response valid
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Word results sign extend. Branches delay one instruction. A false
//!    likely condition annuls it even if fetching it would fault. A restart
//!    skips an annulled slot but replays the branch for a real delay slot.
//!    BD points EPC back to the branch. ERET selects `ErrorEPC` under ERL and breaks
//!    the linked-load reservation. Official \[2], chapters 2, 4 and 5.
//! 2. A joint entry covers two pages of 4 KiB through 16 MiB. Both G bits
//!    must be set to ignore ASID. A matched invalid page uses the general
//!    vector. Index operations select the way with VA13 and the set with
//!    VA12:5. A D hit leaves FIFO order intact. D restarts on the requested
//!    doubleword whereas I waits for all four. Official \[1] pp. 5–8,11–13.
//! 3. Count ticks at half core rate. Compare acknowledges only the timer
//!    contribution to IP7. `PRId` and FCR0 assume revision 2.0 (0x2020).
//!    Single-source \[3]. IDT omits `WatchLo`, `WatchHi` and Watch exceptions
//!    despite the generic MIPS register assignments, official \[1] table 10.
//! 4. FR selects packed or independent registers. MIPS III uses the older
//!    inverted signalling NaN bit. ABS and NEG signal invalid operation
//!    on signalling NaNs. Enabled exceptions suppress destination writes.
//!    Compare results take three cycles and integer-to-float conversions
//!    take six. Multiply and divide share execution resources with CP1.
//!    Official \[1] pp. 3–4,12–13 and \[2] chapter 6.
//!
//! # Known unknowns
//!
//! - U-6300 — board mode stream, revision and residual CP0 masks.
//! - U-6301 — peripheral lanes and grant/return waits.
//! - U-6303 — exceptional CP1 operands and interlock boundaries.
//!
//! # References
//!
//! 1. IDT, *IDT79R4600 Fourth Generation 64-bit RISC Microprocessor*,
//!    DSC 9075/1, March 1994, pp. 1–9,11–14, tables 1–3,5–10.
//!    <http://www.sgistuff.net/hardware/other/documents/R4600_Prod_OV.pdf>
//! 2. MIPS Technologies, *MIPS R4000 Microprocessor User's Manual*,
//!    second edition, chapters 2–6 and appendix A (MIPS III ISA).
//! 3. MAME contributors, <https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f/src>,
//!    `mame/rare/kinst.cpp:95,699–713,752–753` and `devices/cpu/mips/`
//!    `mips3com.cpp:120–138,195–219,246–293,302–319,353–398`.
//! 4. TopEmu hardware study, `docs/research/killer-instinct/README.md:69–113`,
//!    including the VR4300 comparison and source key.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "MIPS register lanes and signed instructions reinterpret fixed-width bits"
)]

mod bus;
mod cache;
pub mod cp0;
mod cpu;
mod fpu;
mod integer;
mod memory;
mod regs;
mod state;
#[cfg(test)]
mod tests;
mod tlb;

pub use bus::{Pins, R4600Bus, Request, Reset};
pub use cp0::Cp0;
pub use cpu::{Cpu, RESET_VECTOR, Step};
pub use fpu::Fpu;
pub use regs::Registers;
pub use tlb::{Entry, Tlb};
