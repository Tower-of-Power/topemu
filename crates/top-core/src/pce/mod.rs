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

mod cpu_bus;
mod debug;
mod decode;
mod expansion;
mod input;
mod mapper;
mod profile;
mod run;
mod sound;
mod state;
mod video;

pub use board::{Machine, Pce, PceError, PceHostInput};
pub use debug::{PceCpuView, PcePeek, PceSpaceInfo};
pub use decode::PceSpace;
pub use input::PceButtons;
pub use profile::{PceBase, PceLinear, PceProfile, PceRevision};
pub use state::{PceFileTools, pce_chunk_layouts};
pub use video::PCE_BLANK;

#[cfg(test)]
mod tests;
