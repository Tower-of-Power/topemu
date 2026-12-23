// SPDX-License-Identifier: MPL-2.0
//! ARM920T: what the cached ARM9 macrocell adds to the `ARMv4T` core of `top-arm`.
//!
//! # Used in
//!
//! - Nokia N-Gage and N-Gage QD (104 MHz). Family `ngage`, plan
//!   `docs/research/ngage/plan.md`, tickets A-06 to A-13.
//!
//! This crate is a staging place (plan decision D9): the ARM920T is a variant of the shared
//! core, and these modules move into `top-arm` at integration. It holds structures and
//! decode only. It does not execute instructions and it is not wired to the core.
//!
//! # Overview
//!
//! The ARM920T is an ARM9TDMI core (same `ARMv4T` instruction set as the ARM7TDMI, five-stage
//! pipeline) with a system control coprocessor (CP15), a memory management unit, separate
//! instruction and data caches of 16 KiB each, separate 64-entry translation buffers and a
//! write buffer \[1].
//!
//! # Register map (CP15, reached with MRC and MCR)
//!
//! ```text
//! CRn  opcode2  register                      access
//! c0   0        ID code                       read
//! c0   1        cache type                    read
//! c1   0        control                       read / write
//! c2   0        translation table base        read / write
//! c3   0        domain access control         read / write
//! c5   0        data fault status             read / write
//! c5   1        prefetch fault status         read / write
//! c6   0        fault address                 read / write
//! c7   any      cache operations              write
//! c8   any      translation buffer operations write
//! c9   0, 1     cache lockdown (data, instr.) read / write
//! c10  0, 1     buffer lockdown (data, instr.) read / write
//! c13  0        process identifier            read / write
//! c15  any      test configuration            not modelled
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The coprocessor instruction fields (operation 1, `CRn`, `Rd`, coprocessor number,
//!    operation 2, `CRm`, direction) are those of the architecture manual \[2] (`official`).
//! 2. The translation scheme (4,096 first-level entries; sections of 1 MiB; coarse tables of
//!    256 entries and fine tables of 1,024 entries; large, small and tiny pages; sixteen
//!    domains; access permissions qualified by the S and R control bits) is the `ARMv4`
//!    architecture \[2] (`official`, recalled in this session).
//! 3. The values of the ID code and cache type registers, the control bits that read as one,
//!    and the cache geometry are **recalled** from \[1], which was not opened in the session
//!    that wrote this file. U-5310 asks for the first-hand check. They are named `RECALLED_*`
//!    or documented as recalled where they appear.
//! 4. A permission encoding with both S and R set is reserved; [`mmu::permits`] refuses it
//!    and the call site must treat that as unknown behaviour (U-5310).
//! 5. The cache replacement choice is "random" or round-robin by a control bit \[1]. The
//!    sequence of the random choice is not documented (U-5310); no cache model is written
//!    here, only the geometry.
//! 6. Instruction cycle counts of the five-stage pipeline are not in this crate: they were
//!    not sourced first-hand (plan ticket A-02).
//!
//! # Known unknowns
//!
//! - U-5310: first-hand check of every recalled value, the reserved permission encoding and
//!   the cache replacement sequence.
//! - U-5303: the cache-miss penalty on the N-Gage.
//!
//! # References
//!
//! 1. ARM Ltd, "ARM920T Technical Reference Manual", ARM DDI 0151C: ch. 2 (programmer's
//!    model, CP15), ch. 3 (MMU), ch. 4 (caches and write buffer).
//! 2. ARM Ltd, "ARM Architecture Reference Manual", ARM DDI 0100E: part A (coprocessor
//!    instructions), part B (system control coprocessor, memory management unit).

#![no_std]
#![forbid(unsafe_code)]

pub mod cache;
pub mod cp15;
pub mod mmu;
