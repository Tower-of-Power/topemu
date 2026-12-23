// SPDX-License-Identifier: MPL-2.0
//! Reality Display Processor (RDP), the rasteriser half of the Nintendo 64
//! Reality Co-Processor (`RCP-NUS`).
//!
//! # Used in
//!
//! - Nintendo 64, all board revisions.
//!
//! # Overview
//!
//! The RDP reads a list of 64-bit command words from main memory or from the
//! signal processor's data memory and draws triangles and rectangles into a
//! frame buffer in main memory. Its state is a set of attribute registers
//! (modes, combiner selectors, colours, scissor, images), eight tile
//! descriptors and 4 KiB of texture memory. Pixels pass through texture
//! sampling, a colour combiner and a blender, with per-pixel coverage and an
//! optional depth test \[1].
//!
//! This crate is a skeleton: the command opcodes with their lengths, the
//! field layouts of the commands, the mode and combiner bit fields, the
//! interface registers and the attribute state. The rasteriser is plan group
//! RDP (`docs/research/n64/plan.md`); its pixel rules are written by the
//! specification ticket R-SPEC-RDP-PIPE first.
//!
//! Evidence label: `doc-recalled` means stated from knowledge of \[1], whose
//! section list was read on 2026-12-23 but whose contents were not re-read
//! while this file was written. Ticket R-SPEC-RDP-CMD re-reads every field
//! layout. Nothing here was taken from an emulator.
//!
//! # Register / port map
//!
//! ```text
//! Address       Name          Notes
//! 0x0410_0000   DP_START      24 bits, 8-byte aligned; a write arms a new list
//! 0x0410_0004   DP_END        a write starts or extends processing
//! 0x0410_0008   DP_CURRENT    read only
//! 0x0410_000C   DP_STATUS     see `dp::status` and `dp::command`
//! 0x0410_0010   DP_CLOCK      24-bit free-running counter
//! 0x0410_0014   DP_BUSY       command busy counter
//! 0x0410_0018   DP_PIPE_BUSY  pipeline busy counter
//! 0x0410_001C   DP_TMEM_BUSY  texture-memory busy counter
//!
//! Command word: bits 61..56 opcode; see `command::Opcode`.
//! ```
//!
//! All rows are `doc-recalled` \[1].
//!
//! # Behaviour and quirks
//!
//! 1. A command is one 64-bit word, except the texture rectangles (two words)
//!    and the triangles: four words of edge coefficients, plus eight for
//!    shade, eight for texture and two for depth when the opcode selects them
//!    (`doc-recalled` \[1]). See [`command::Opcode::words`].
//! 2. Screen coordinates of rectangles and the scissor are unsigned 10.2
//!    fixed point; triangle heights are signed 11.2; edge positions and
//!    slopes are signed 16.16 (`doc-recalled` \[1]).
//! 3. The cycle type in the mode word selects one of four pipelines:
//!    one-cycle, two-cycle, copy and fill. Copy and fill bypass the combiner
//!    and blender (`doc-recalled` \[1]).
//! 4. The frame buffer and depth buffer use the hidden ninth bit of memory
//!    bytes for coverage and for part of the depth delta, so the memory the
//!    RDP writes is wider than what the processors see (`doc-recalled` \[1]).
//! 5. Opcodes without a documented command are U-5138. They decode as
//!    `Opcode::Rsvd` with a length of one word, which is not asserted as
//!    hardware behaviour.
//! 6. Attribute changes take effect at a pipeline depth, which is why the
//!    list contains sync commands; their timing is U-5135.
//!
//! # Known unknowns
//!
//! - U-5135: command timing and when the busy bits clear.
//! - U-5136: texture-load edge cases.
//! - U-5137: chroma-key combiner behaviour.
//! - U-5138: reserved command opcodes.
//!
//! # References
//!
//! 1. N64brew wiki, *Reality Display Processor*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor>, sections "RDP
//!    interface", "RDP commands", "RDP pipeline", "RDP hazards".

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "command fields are explicit fixed-width bit patterns"
)]

pub mod command;
pub mod dp;
mod state;

pub use command::Opcode;
pub use dp::Dp;
pub use state::{Attributes, TILES, TMEM_BYTES, Tile, Tmem};
