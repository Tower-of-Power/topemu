// SPDX-License-Identifier: MPL-2.0
//! ARM920T: what the cached ARM9 macrocell adds to the `ARMv4T` core of `top-arm`.
//!
//! # Used in
//!
//! - Nokia N-Gage and N-Gage QD (104 MHz). Family `ngage`, plan
//!   `docs/research/ngage/plan.md`, tickets A-01 and A-06 to A-13. \[3]
//!
//! # Overview
//!
//! The ARM920T is an ARM9TDMI core (same `ARMv4T` instruction set as the ARM7TDMI, five-stage
//! pipeline) with a system control coprocessor (CP15), a memory management unit, separate
//! instruction and data caches of 16 KiB each, separate 64-entry translation buffers and a
//! write buffer \[1].
//!
//! `ArmCore<Arm920T>` runs the shared ARM and Thumb interpreter. The machine owns
//! [`cp15::Registers`] behind [`Bus::coprocessor`](crate::Bus::coprocessor) and decides
//! whether to take a synchronous exception through [`Bus::trap`](crate::Bus::trap).
//! The standalone `A920` chunk saves the CPU's registers, pipeline and refused fetches. \[4]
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
//! 1. The shared [`CoprocessorCall`](crate::CoprocessorCall) decodes MRC and MCR
//!    fields \[2] (official, high confidence). CP15 is privileged \[3]. The model
//!    accepts the table above with operation 1 zero and `CRm` zero, except that
//!    c7 and c8 pass the raw `CRm` and operation 2 to the machine. Other forms
//!    are refused. Register details await U-5310.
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
//! 6. This level uses the existing `ARMv4T` bus transfers. ARM9 instruction timing
//!    and the load-use interlock await plan tickets A-02 and A-03. \[3]
//! 7. The machine can use the table walk for a privileged guest. The planned
//!    product kernel manages its own page map. Neither translation nor cache
//!    maintenance runs implicitly on an instruction fetch. \[3]\[4]
//!
//! # Known unknowns
//!
//! - U-5310: first-hand check of every recalled value, the reserved permission encoding and
//!   the cache replacement sequence.
//! - U-5303: the cache-miss penalty on the N-Gage.
//! - U-5340: the executive call convention behind a software interrupt.
//!
//! # References
//!
//! 1. ARM Ltd, "ARM920T Technical Reference Manual", ARM DDI 0151C: ch. 2 (programmer's
//!    model, CP15), ch. 3 (MMU), ch. 4 (caches and write buffer).
//! 2. ARM Ltd, "ARM Architecture Reference Manual", ARM DDI 0100E: part A (coprocessor
//!    instructions), part B (system control coprocessor, memory management unit).
//! 3. `docs/research/ngage/README.md:50,301-316` (processor identification by
//!    consensus, timing and register details recalled), plan D9 and D10.
//! 4. ADR-0072 §§2, 3, 5 and 8 (machine contract). Coprocessor dispatch in
//!    `crates/top-arm/src/arm.rs:240-282`.

pub mod cache;
pub mod cp15;
pub mod mmu;
mod state;

pub use state::Arm920State;

#[cfg(test)]
mod tests;
