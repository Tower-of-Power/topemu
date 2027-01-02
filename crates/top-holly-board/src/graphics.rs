// SPDX-License-Identifier: MPL-2.0
//! # Graphics bridge: geometry-aware Holly registers, `PowerVR2` snapshots and readout
//!
//! ## Overview
//!
//! Connects `top-holly` (`CoreRegs`, `vo::Picture`) with `top-pvr2`
//! (`scene::Snapshot`, `frame::render_with`, `series::Series`,
//! `readout::read_line_with`) across both 8 MiB (`VramGeometry::DREAMCAST`)
//! and 16 MiB (`VramGeometry::NAOMI`) CLX2 VRAM populations without letting
//! either chip crate depend on the other (`docs/research/atomiswave/plan.md`
//! §2.3 R1, `docs/research/naomi/plan.md` §2.2).
//!
//! ## Behaviour and quirks
//!
//! 1. **Frozen render input.** A render runs from the register image and VRAM
//!    bytes captured at `STARTRENDER` (U-5241).
//! 2. **Geometry propagation.** [`snapshot`], [`render`], [`render_into_block`],
//!    [`picture`] and [`read_line`] forward [`VramGeometry`] explicitly so
//!    NAOMI 16 MiB textures, display lists, frame buffers and scanout above
//!    8 MiB never alias into the lower half (U-5841).
//! 3. **Who draws does not matter.** [`render_into_block`] divides the tiles of
//!    a render into jobs for the executor of the caller (ADR-0068 §3.1) and
//!    stores them in the order of the region array after each batch. A job
//!    reads the frozen input and writes its own tiles, so neither the number
//!    of jobs nor the order in which they end changes a byte.
//!
//! ## Known unknowns
//!
//! - `U-5241`: mid-render VRAM or register mutation visibility.
//! - `U-5841`: 16 MiB NAOMI narrow-view page/bank bit assignment.
//!
//! ## References
//!
//! - \[1] `docs/research/atomiswave/plan.md` §2.1, §2.3 R1.
//! - \[2] `docs/research/naomi/plan.md` §2.2.

use core::array;

use top_bus::work::{Job, Workers};
use top_holly::core_regs::{self as reg, CoreRegs};
use top_holly::vo::Picture;
use top_pvr2::frame;
use top_pvr2::readout::{self, Output};
use top_pvr2::scene::{Registers, Snapshot, SubPixel};
use top_pvr2::series::{Canvas, Series};
use top_pvr2_format::VramGeometry;
use top_state::MemBlock;

/// Tiles that one render job draws, and the most jobs in a batch. The result
/// does not depend on either (note 3).
const JOB_TILES: usize = 4;
const JOBS: usize = 16;

/// Canvases for the largest batch of [`render_into_block`].
pub const CANVASES: usize = JOBS * JOB_TILES;

/// Projects the CORE registers consumed by `PowerVR2` rendering.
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

/// Builds a geometry-bounded render [`Snapshot`] from `regs` and `memory`.
///
/// # Panics
///
/// Panics when `memory.len() < geometry.bytes_usize()`.
#[must_use]
pub fn snapshot<'a>(regs: &'a CoreRegs, memory: &'a [u8], geometry: VramGeometry) -> Snapshot<'a> {
    Snapshot::with_geometry(
        memory,
        regs.palette(),
        regs.fog_table(),
        registers(regs),
        geometry,
    )
}

/// Renders all tiles described by `regs` and `source_vram` into `dest_vram`
/// under an explicit `geometry`.
///
/// # Panics
///
/// Panics when `source_vram` or `dest_vram` is shorter than `geometry.bytes()`.
pub fn render(regs: &CoreRegs, source_vram: &[u8], dest_vram: &mut [u8], geometry: VramGeometry) {
    let input = snapshot(regs, source_vram, geometry);
    frame::render_with(&input, dest_vram, geometry);
}

/// Renders all tiles described by `regs` from `frozen_vram` directly into a
/// tracked [`MemBlock`] under an explicit `geometry`, updating only the pages
/// touched by rendered tiles. `workers` draws into `canvases`, which are scratch:
/// [`CANVASES`] of them are enough for any executor.
///
/// # Panics
///
/// Panics when `frozen_vram` or `vram` is shorter than `geometry.bytes()`, or
/// when `canvases` is empty.
pub fn render_into_block(
    regs: &CoreRegs,
    frozen_vram: &[u8],
    vram: &mut MemBlock,
    geometry: VramGeometry,
    canvases: &mut [Canvas],
    workers: &dyn Workers,
) {
    assert!(
        vram.len() >= geometry.bytes_usize(),
        "VRAM MemBlock shorter than geometry"
    );
    assert!(!canvases.is_empty(), "no canvas to draw on");
    let input = snapshot(regs, frozen_vram, geometry);
    let mut series = Series::new_with(&input.registers, geometry);
    let most = workers.width().clamp(1, JOBS) * JOB_TILES;
    let most = most.min(canvases.len());
    loop {
        let tiles = series.deal(&input, &mut canvases[..most]);
        if tiles.is_empty() {
            break;
        }
        draw(&input, tiles, workers);
        series.collect_with(&input, tiles, &mut |at, bytes| {
            let _ = vram.write(at, bytes);
        });
    }
}

/// Draws tiles in jobs of [`JOB_TILES`].
fn draw(input: &Snapshot<'_>, tiles: &mut [Canvas], workers: &dyn Workers) {
    let mut parts = tiles.chunks_mut(JOB_TILES);
    let count = parts.len();
    let mut jobs: [_; JOBS] = array::from_fn(|_| {
        let part = parts.next().unwrap_or_default();
        move || {
            for tile in &mut *part {
                tile.draw(input);
            }
        }
    });
    let mut jobs = jobs.each_mut().map(|job| job as &mut Job<'_>);
    workers.run(&mut jobs[..count]);
}

/// Computes the video output [`Picture`] window wrapped to `geometry`.
#[must_use]
pub fn picture(regs: &CoreRegs, field2: bool, geometry: VramGeometry) -> Picture {
    Picture::new_with(regs, field2, geometry)
}

/// Reads the display pixels for raster `line` of `picture` into `pixels` under
/// an explicit `geometry`. Returns `false` without modifying `pixels` when
/// `line` lies outside the active picture window.
///
/// # Panics
///
/// Panics when `memory.len() < geometry.bytes_usize()`.
pub fn read_line(
    regs: &CoreRegs,
    memory: &[u8],
    picture: &Picture,
    line: u32,
    geometry: VramGeometry,
    pixels: &mut [Output],
) -> bool {
    let Some(address) = picture.line_start_with(line, geometry) else {
        return false;
    };
    readout::read_line_with(memory, regs.read(reg::FB_R_CTRL), address, pixels, geometry);
    true
}
