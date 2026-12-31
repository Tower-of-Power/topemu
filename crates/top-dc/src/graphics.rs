// SPDX-License-Identifier: MPL-2.0
//! # Graphics: from Holly's registers to the renderer and back
//!
//! ## Overview
//!
//! Holly is two crates here. `top-holly` has the registers, the tile
//! accelerator and the video timing, `top-pvr2` the renderer and the frame
//! buffer formats. Neither knows the other, so the board connects them:
//!
//! 1. [`snapshot`] collects what a render reads when `STARTRENDER` is written;
//! 2. [`read_line`] turns a line of the shown picture into colours.
//!
//! ## Behaviour and quirks
//!
//! 1. A render works from the state at its start. What the chip does when the
//!    program changes texture memory or registers later is not known (U-5241).
//!
//! ## References
//!
//! See the crate root.

use top_holly::core_regs as reg;
use top_holly::core_regs::CoreRegs;
use top_holly::vo::Picture;
use top_pvr2::readout::{self, Output};
use top_pvr2::scene::{Registers, Snapshot, SubPixel};

/// The registers that a render reads.
#[must_use]
pub fn registers(regs: &CoreRegs) -> Registers {
    Registers {
        param_base: regs.read(reg::PARAM_BASE),
        region_base: regs.read(reg::REGION_BASE),
        shadow_scale: regs.read(reg::FPU_SHAD_SCALE),
        cull: regs.read(reg::FPU_CULL_VAL),
        param_config: regs.read(reg::FPU_PARAM_CFG),
        half_offset: regs.read(reg::HALF_OFFSET),
        background_depth: regs.read(reg::ISP_BACKGND_D),
        background_tag: regs.read(reg::ISP_BACKGND_T),
        feed_config: regs.read(reg::ISP_FEED_CFG),
        texture_control: regs.read(reg::TEXT_CONTROL),
        palette_control: regs.read(reg::PAL_RAM_CTRL),
        fog_table_colour: regs.read(reg::FOG_COL_RAM),
        fog_vertex_colour: regs.read(reg::FOG_COL_VERT),
        fog_density: regs.read(reg::FOG_DENSITY),
        clamp_max: regs.read(reg::FOG_CLAMP_MAX),
        clamp_min: regs.read(reg::FOG_CLAMP_MIN),
        alpha_reference: regs.read(reg::PT_ALPHA_REF),
        write_control: regs.read(reg::FB_W_CTRL),
        write_stride: regs.read(reg::FB_W_LINESTRIDE),
        write_start: [reg::FB_W_SOF1, reg::FB_W_SOF2].map(|register| regs.read(register)),
        clip_x: regs.read(reg::FB_X_CLIP),
        clip_y: regs.read(reg::FB_Y_CLIP),
        scaler: regs.read(reg::SCALER_CTL),
        y_coeff: regs.read(reg::Y_COEFF),
        sub_pixel: SubPixel::WHOLE,
    }
}

/// The input of a render that starts now. `memory` is the texture memory.
#[must_use]
pub fn snapshot<'a>(regs: &'a CoreRegs, memory: &'a [u8]) -> Snapshot<'a> {
    Snapshot {
        memory,
        palette: regs.palette(),
        fog_table: regs.fog_table(),
        registers: registers(regs),
    }
}

/// Reads the pixels of `picture` that raster line `line` of the field shows,
/// one for each element of `pixels`. Returns false, and reads nothing, when the
/// line is outside the picture.
///
/// # Panics
///
/// When `memory`, the texture memory, is shorter than 8 MiB.
pub fn read_line(
    regs: &CoreRegs,
    memory: &[u8],
    picture: &Picture,
    line: u32,
    pixels: &mut [Output],
) -> bool {
    let Some(address) = picture.line_start(line) else {
        return false;
    };
    readout::read_line(memory, regs.read(reg::FB_R_CTRL), address, pixels);
    true
}
