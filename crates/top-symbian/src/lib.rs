// SPDX-License-Identifier: MPL-2.0
//! Symbian OS personality: the re-implemented kernel boundary of a first-generation (EKA1)
//! Symbian OS 6.1 phone. This file is the dispatch skeleton only.
//!
//! # Used in
//!
//! - Nokia N-Gage and N-Gage QD. Family `ngage`, plan `docs/research/ngage/plan.md`,
//!   decisions D2 to D6, tickets K-07 and K-31.
//!
//! # Overview
//!
//! The machine runs the game and the phone's own user-side libraries as ARM code on the
//! exact interpreter. Two things leave that code and arrive here:
//!
//! 1. **Executive calls.** The user library enters the kernel with a software interrupt.
//!    The machine takes the trap before the processor fetches the vector, reads the number
//!    from the instruction and calls [`exec::ExecTable::dispatch`].
//! 2. **Overrides.** A small table replaces chosen library functions, identified by the
//!    library's third UID and an ordinal, with native handlers (plan decision D3). The loader
//!    consults [`overrides::OverrideTable`] when it resolves an import.
//!
//! Everything in this crate is deterministic machine state (plan decision D4): no host
//! clock, no host threads, no host files. The crate has a personality version
//! ([`PERSONALITY_VERSION`], plan decision D5) that is bumped on any behaviour change, like
//! a chip epoch.
//!
//! # Call map
//!
//! ```text
//! entry                where the number comes from              table
//! software interrupt   instruction comment field (assumed)      exec::ExecTable   (empty)
//! imported function    (library third UID, ordinal)             overrides::OverrideTable (empty)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A software interrupt instruction carries a comment field: bits 23:0 in ARM state,
//!    bits 7:0 in Thumb state \[1] (`official`).
//! 2. That the first-generation kernel encodes the executive call number in that field, and
//!    which number means what, is **not documented publicly** \[2]. U-5340 asks. Until a
//!    research agent supplies the table, [`exec::EKA1_CALLS`] is empty and every call
//!    reports [`exec::Outcome::Unimplemented`] with the number found, which is itself the
//!    evidence the research needs.
//! 3. The argument and return conventions of an executive call are not known either
//!    (U-5340). A handler therefore receives the whole register frame and edits it; no
//!    convention is baked into the dispatch.
//! 4. The kernel timer tick is 64 Hz: timers on this kernel generation are accurate to
//!    1/64 s \[3] (`official`).
//! 5. No operating-system behaviour is implemented in this file: no objects, no handles, no
//!    scheduler, no servers. Each needs a sourced specification first (plan tickets R-02 to
//!    R-06).
//!
//! # Known unknowns
//!
//! - U-5340: executive call numbers, where the number is encoded, argument conventions.
//!
//! # References
//!
//! 1. ARM Ltd, "ARM Architecture Reference Manual", ARM DDI 0100E, software interrupt
//!    instruction (ARM and Thumb encodings).
//! 2. `docs/research/ngage/README.md`, sections 3 and 5.2.
//! 3. Nokia, "Tip of the Month: Timer Issues and Tips", v1.0, 15 June 2005.

#![no_std]
#![forbid(unsafe_code)]

pub mod exec;
pub mod overrides;

/// Version of the personality's behaviour (plan decision D5). Part of the savestate identity
/// and of replay headers once the machine exists. Zero: nothing is implemented.
pub const PERSONALITY_VERSION: u32 = 0;

/// Kernel timer ticks per second (crate header, quirk 4).
pub const TICK_HZ: u32 = 64;

/// Length of one kernel timer tick in microseconds: 1,000,000 / 64.
pub const TICK_MICROSECONDS: u32 = 15_625;
