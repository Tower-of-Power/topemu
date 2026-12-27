// SPDX-License-Identifier: MPL-2.0
//! # Dreamcast textures and palette RAM (DBG-04)
//!
//! ## Overview
//!
//! Read the same live scene as the polygon inspector. Decode a stored image
//! before filtering, alpha override or shading. No render job is started.
//!
//! ## Register and port map
//!
//! | Address | Contents |
//! |---|---|
//! | `005F80E4` | `TEXT_CONTROL`, stride in units of 32 texels |
//! | `005F8108` | `PAL_RAM_CTRL`, palette format in bits 1:0 |
//! | `005F9000..005F9FFC` | 1024 palette words |
//! | `04000000..047FFFFF` | texture memory in 64-bit path order |
//!
//! ## Behaviour and quirks
//!
//! 1. The texture control word addresses units of eight bytes. Object lists
//!    and parameters use the other memory path. Only textured polygons
//!    supply a material here, and both areas can name different textures.
//!    (official \[1], high, model \[2])
//! 2. A palette selector overlaps the raster and stride bits. Indexed data
//!    stays twiddled. Use the renderer's layout and code book lookup before
//!    resolving each index against the live palette. (official \[1], high)
//! 3. Level zero denotes the largest image. The smaller squares precede it
//!    in memory, down to a single texel at slot three. Raster textures have
//!    only one level. (official \[1], high, U-5222)
//!
//! ## Known unknowns
//!
//! U-5223 (colour precision) and U-5239 (bump brightness) follow the renderer.
//! Level selection here is explicit. As in the renderer, non-default bank
//! bit and big-endian code book and index modes are not modelled.
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
//!    §§2.4, 3.6, 3.7.9 and 8.4.2.
//! 2. `TopEmu` at `0623cc9eac14aa5f934bcea3c6738a48e0a70dbf`,
//!    `crates/top-pvr2/src/params.rs:189–207`, `crates/top-pvr2/src/texture.rs:90–189`,
//!    `crates/top-pvr2-format/src/texture.rs:33–55,185–195` and
//!    `crates/top-holly/src/core_regs.rs:918–943,1115–1119`.

use alloc::vec::Vec;

use top_core::dc::graphics::{
    PixelFormat, Snapshot, Texture, TextureControl, TspWord, palette_colour, reg,
};
use top_host_api::{
    DcList, DcPaletteFormat, DcPaletteView, DcTexel, DcTextureFormat, DcTextureLayout,
    DcTextureSource, DcTextureView, DebugError,
};

use super::graphics::selected;

pub(super) fn palette(scene: Snapshot<'_>) -> DcPaletteView {
    let control = scene.registers.palette_control;
    let format = match reg::PalRamCtrl(control).format() {
        reg::PaletteFormat::Argb1555 => DcPaletteFormat::Argb1555,
        reg::PaletteFormat::Rgb565 => DcPaletteFormat::Rgb565,
        reg::PaletteFormat::Argb4444 => DcPaletteFormat::Argb4444,
        reg::PaletteFormat::Argb8888 => DcPaletteFormat::Argb8888,
    };
    let entries = scene
        .palette
        .iter()
        .map(|&raw| DcTexel {
            raw,
            argb: palette_colour(control, raw),
        })
        .collect();
    DcPaletteView { format, entries }
}

fn words(
    scene: Snapshot<'_>,
    source: DcTextureSource,
) -> Result<(TspWord, TextureControl), DebugError> {
    match source {
        DcTextureSource::Words { tsp, control } => Ok((TspWord(tsp), TextureControl(control))),
        DcTextureSource::Polygon { id, area } => {
            if area > 1 || matches!(id.list, DcList::OpaqueVolume | DcList::TranslucentVolume) {
                return Err(DebugError::InvalidTarget);
            }
            let material = selected(scene, id)?.material;
            if !material.isp.texture() {
                return Err(DebugError::InvalidTarget);
            }
            Ok((material.tsp[area], material.texture[area]))
        }
    }
}

pub(super) fn view(
    scene: Snapshot<'_>,
    source: DcTextureSource,
    level: u32,
) -> Result<DcTextureView, DebugError> {
    let (tsp, control) = words(scene, source)?;
    let texture = Texture::new(&scene, tsp, control)
        .level(level)
        .ok_or(DebugError::InvalidTarget)?;
    let format = match texture.format() {
        PixelFormat::Argb1555 => DcTextureFormat::Argb1555,
        PixelFormat::Rgb565 => DcTextureFormat::Rgb565,
        PixelFormat::Argb4444 => DcTextureFormat::Argb4444,
        PixelFormat::Yuv422 => DcTextureFormat::Yuv422,
        PixelFormat::BumpMap => DcTextureFormat::BumpMap,
        PixelFormat::Palette4 => DcTextureFormat::Palette4 {
            bank: control.palette_selector4(),
        },
        PixelFormat::Palette8 => DcTextureFormat::Palette8 {
            bank: control.palette_selector8(),
        },
        PixelFormat::Reserved => DcTextureFormat::Reserved,
    };
    let layout = match texture.stride() {
        Some(stride) => DcTextureLayout::Raster { stride },
        None if control.vq() => DcTextureLayout::VectorQuantised,
        None => DcTextureLayout::Twiddled,
    };
    let size = texture.size();
    let mut texels = Vec::with_capacity((size[0] * size[1]) as usize);
    texels.extend(texture.texels().map(|(raw, argb)| DcTexel { raw, argb }));
    Ok(DcTextureView {
        address: 8 * control.address(),
        format,
        layout,
        levels: texture.levels(),
        size,
        texels,
    })
}
