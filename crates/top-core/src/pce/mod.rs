// SPDX-License-Identifier: MPL-2.0
//! NEC PC Engine family.
//!
//! [`ld`] holds the `LaserActive` NEC PAC (LD-ROM²) contract.

pub mod board;
pub mod cd;
pub mod ld;

pub use top_huc6280::{
    Mode as CpuMode, Opcode as CpuOpcode, opcode as cpu_opcode, translate as cpu_translate,
};
