// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo Entertainment System / Super Famicom (`snes`) — board composition.
//!
//! Native family root for M-SNES (epic #651, binding decision D2). Stage 1
//! hardware specifications live in module headers rather than standalone
//! Markdown files:
//!
//! - [`sys`] — board rows, regions, CIC profile, controller ports, peripherals,
//!   expansion port, and reset versus power-cycle semantics (#865).
//! - Sibling Stage 1 specifications in this epic cover S-CPU/5A22 (`#778`),
//!   S-PPU1/S-PPU2 (`#808`), S-SMP/S-DSP (`#852`), and cartridges/MSU-1
//!   (`#859`), followed by the family ADR (`#869`).

pub mod board;
pub mod cart;
pub mod sys;

mod apu;
mod audio;
mod chips;
mod debug;
mod dma;
mod fault_probe;
mod io;
mod ipl;
mod machine;
mod math;
mod ppu;
mod scheduler;
mod state;
mod video;

pub mod witness;
pub use chips::sa1::Sa1Cycle;
pub use dma::DmaChannel;
pub use fault_probe::{FaultCell, FaultEvent, FaultProbe};

#[cfg(test)]
mod apu_tests;
#[cfg(test)]
mod ppu_tests;
#[cfg(test)]
mod tests;

pub use debug::{
    Beam, Memory, SnesAddressMap, SnesLogicalTarget, SnesMemoryChange, SnesMemoryWrite,
    SnesMutationError, logical_access,
};
pub use ipl::{BootMode, IplError, IplIdentity, IplRequest};
pub use machine::{BusBeat, Machine, Scalars};
pub use scheduler::{
    DebugObserver, DebugRequest, DebugStop, Resume, SNES_VIDEO_SOURCE, StopOutcome, StopReasons,
};
pub use state::BootError;
pub use sys::Board;
pub use top_audio::SnesSample;
pub use top_bus::av::{PixelCode, Span};
pub use top_gsu::GsuScalars;
pub use top_sdsp::SampleStems;
pub use top_spc700::{
    Cycle as SpcCycle, CycleRole as SpcCycleRole, Halt as SpcHalt, Registers as SpcRegisters,
    disassemble as spc_disassemble,
};
pub use top_sppu::{
    BgLayerView, EvaluatedSpritesView, PixelAspectRatio, SNES_HIRES_PIXEL_ASPECT_RATIO,
    SNES_MAX_INTERLACED_HEIGHT, SNES_MAX_PROGRESSIVE_HEIGHT, SNES_PIXEL_ASPECT_RATIO,
    SNES_PRESENT_WIDTH, SpriteEntryView, TileBpp, TilemapEntry,
};
pub use top_w65c816::{
    CycleKind as CpuCycleKind, CycleProposal as CpuCycleProposal, Dormant as CpuDormant,
    Registers as CpuRegisters,
    disassemble::{Instruction as CpuInstruction, WidthFlags as CpuWidthFlags},
};
pub use video::{
    SNES_VIDEO_CODES_CAP, SNES_VIDEO_LINES_CAP, SNES_VIDEO_SPANS_CAP, SnesAvPrefix, SnesAvStage,
    SnesField, SnesPresentBuffer, SnesPresentationInfo, SnesPublishedField,
};

/// Native SNES family marker for [`crate::System`].
pub struct Snes;
