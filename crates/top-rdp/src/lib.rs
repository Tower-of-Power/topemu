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
//! This crate has the commands with their fields, the interface registers,
//! the attribute state, texture memory with its loads, and a software
//! rasteriser. The rasteriser names no host type: its input is command words
//! and memory behind the [`Dram`] trait, and its output is that memory.
//!
//! Each module has the numbered rules of its stage. In the order in which a
//! pixel meets them: `primitive`, `edge`, `coverage`, `raster` (the four
//! pipelines), `coord`, `texel`, `combine`, `depth`, `blend`, `dither`, `noise` and
//! `framebuffer`. `cost` has the time that commands take, and `capture` a file
//! format for command lists and their memory.
//!
//! Evidence labels: `doc-verified` means read in the cited page on
//! 2026-12-24; `reference` means taken from the behaviour of \[4], read on the
//! same day and described in our own words.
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
//! The eight registers repeat every 32 bytes up to 0x041F_FFFF.
//!
//! Command word: bits 61..56 opcode; see `command::Opcode`.
//! ```
//!
//! All rows are `doc-verified` \[3].
//!
//! # Behaviour and quirks
//!
//! 1. A command is one 64-bit word, except the texture rectangles (two words)
//!    and the triangles: four words of edge coefficients, plus eight for
//!    shade, eight for texture and two for depth when the opcode selects them
//!    (`doc-verified` \[2]). See [`command::Opcode::words`].
//! 2. Screen coordinates of rectangles and the scissor are unsigned 10.2
//!    fixed point; triangle heights are signed 11.2; edge positions are
//!    signed 11.16 and slopes signed 13.16 (`doc-verified` \[2]).
//! 3. The cycle type in the mode word selects one of four pipelines:
//!    one-cycle, two-cycle, copy and fill (`doc-verified` \[2]). Copy and
//!    fill bypass the combiner and blender (`doc-verified` \[5]). Right and
//!    lower rectangle bounds are exclusive in the first two and inclusive
//!    in the others (`doc-verified` \[2]).
//! 4. The frame buffer and depth buffer use the hidden ninth bit of memory
//!    bytes for coverage and for part of the depth delta, so the memory the
//!    RDP writes is wider than what the processors see (`doc-verified` \[2]).
//! 5. Opcodes without a command of their own act as one-word no-operations
//!    (`doc-verified` \[2], which asks for more tests: U-5138).
//! 6. Attribute changes take effect at a pipeline depth, which is why the
//!    list contains sync commands. Three of them are fixed waits
//!    (`doc-verified` \[2]); see [`command::Opcode::stall_clocks`].
//! 7. Transfers are double-buffered, and a write to `DP_END` alone extends
//!    the last one (`doc-verified` \[3]). See [`Dp::write_end`].
//! 8. Starting any command while `SyncFull` runs can hang the hardware
//!    (`doc-verified` \[2]). Nothing models that.
//! 9. The `load` module states how texels are stored in texture memory and
//!    how the load commands write them.
//!
//! # Known unknowns
//!
//! - U-5135: drawing and loading time, and when the busy bits clear.
//! - U-5136: texture-load edge cases.
//! - U-5137: chroma key on the console, against the reference.
//! - U-5138: whether every unnamed opcode is a no-operation.
//! - U-5139: a transfer that waits while the flush flag is set.
//! - U-5140: the noise of the dither and of the alpha comparison.
//! - U-5141: shade and depth of rectangles.
//! - U-5142: both bits of a pair in a status write.
//! - U-5143: which loads stop the chip.
//!
//! # References
//!
//! 1. N64brew wiki, *Reality Display Processor*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor>, sections "RDP
//!    interface", "RDP commands", "RDP pipeline", "RDP hazards".
//! 2. N64brew wiki, *Reality Display Processor/Commands*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor/Commands>.
//! 3. N64brew wiki, *Reality Display Processor/Interface*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor/Interface>.
//! 4. *angrylion-rdp-plus*, commit
//!    `9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc`,
//!    `src/core/n64video/rdp/`: `rasterizer.c`, `coverage.c`, `tcoord.c`,
//!    `tmem.c`, `tex.c`, `combiner.c`, `blender.c`, `zbuffer.c`, `dither.c`,
//!    `fbuffer.c`, `rdram.c`. Read for behaviour; no code was taken.
//! 5. N64brew wiki, *Reality Display Processor/Pipeline*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor/Pipeline>.
//! 6. N64brew wiki, *Reality Display Processor/Hazards*,
//!    <https://n64brew.dev/wiki/Reality_Display_Processor/Hazards>.
//! 7. *libdragon*, commit `e356bf3f56f7afbf7e5246329562f145965cfdfc`,
//!    `src/rdpq/rdpq_debug.c`: the checks of the command validator.
//! 8. RDP-Noise, <https://github.com/Thar0/RDP-Noise>, commit
//!    `e7f6c7fb36c10ecec8d83fd41570080e6894a77c`: `README.md` and the console
//!    captures in `rdp_noise_lfsr.c` (public domain).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "command fields are explicit fixed-width bit patterns"
)]

extern crate alloc;

mod batch;
mod blend;
pub mod capture;
mod combine;
pub mod command;
mod coord;
pub mod cost;
mod coverage;
mod depth;
mod dither;
pub mod dp;
mod edge;
mod framebuffer;
mod load;
mod noise;
mod pipeline;
mod primitive;
mod raster;
mod state;
mod texel;

pub use batch::{BandMemory, BatchQueue};
pub use command::Opcode;
pub use dp::Dp;
pub use edge::{Line, Walker};
pub use framebuffer::{Dram, WriteBuffer};
pub use load::TextureSource;
pub use noise::Noise;
pub use pipeline::{PIPELINE_CHUNK, PIPELINE_VERSION, Pipeline};
pub use primitive::Primitive;
pub use raster::{Prepared, Rasterizer};
pub use state::{Attributes, TILES, TMEM_BYTES, Tile, Tmem};
