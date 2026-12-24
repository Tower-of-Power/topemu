// SPDX-License-Identifier: MPL-2.0
//! Images taken from the framebuffer: `glCopyTexImage2D` and `glCopyTexSubImage2D` (§3.7.2;
//! crate header, rule 37).

use alloc::vec;
use alloc::vec::Vec;

use super::{
    COPIED_LUMINANCE, Commands, Image, Level, Texel, check_target, dimensions, level_index, record,
};
use crate::consts::{data_type, error, format};
use crate::framebuffer::Framebuffer;
use crate::output::unpack;
use crate::state::Context;

/// The rectangle of the window that is copied, and the level it goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub level: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Region {
    /// The pixels as texels of a texture of base format `base`, which take these bits.
    fn texels(
        &self,
        framebuffer: &Framebuffer,
        base: u32,
        (width, height): (usize, usize),
    ) -> (Vec<Texel>, [u8; 4]) {
        let luminance = base == format::LUMINANCE;
        let texel = |x: i64, y: i64| {
            let color = unpack(framebuffer.color_at(x, y));
            let [red, green, blue] = color.map(|value| u8::try_from(value).unwrap_or(0));
            if luminance {
                [red, red, red, u8::MAX]
            } else {
                [red, green, blue, u8::MAX]
            }
        };
        let mut texels = Vec::with_capacity(width * height);
        for (_, y) in (0..height).zip(i64::from(self.y)..) {
            texels.extend(
                (0..width)
                    .zip(i64::from(self.x)..)
                    .map(|(_, x)| texel(x, y)),
            );
        }
        (
            texels,
            if luminance {
                [5, 5, 5, 8]
            } else {
                [5, 6, 5, 8]
            },
        )
    }
}

/// The colour buffer has red, green and blue, so a texture can take these or a luminance
/// (table 3.9).
fn check_base(base: u32) -> Result<(), u32> {
    match base {
        format::RGB | format::LUMINANCE => Ok(()),
        _ => Err(error::INVALID_OPERATION),
    }
}

impl Commands<'_> {
    /// `glCopyTexImage2D`.
    pub fn copy_image(
        &mut self,
        context: &mut Context,
        framebuffer: &Framebuffer,
        target: u32,
        internal_format: u32,
        border: i32,
        region: &Region,
    ) {
        let outcome = self.set_copied_image(
            context,
            framebuffer,
            target,
            internal_format,
            border,
            region,
        );
        record(context, outcome);
    }

    fn set_copied_image(
        &mut self,
        context: &Context,
        framebuffer: &Framebuffer,
        target: u32,
        internal_format: u32,
        border: i32,
        region: &Region,
    ) -> Result<(), u32> {
        check_target(target)?;
        if !(format::ALPHA..=format::LUMINANCE_ALPHA).contains(&internal_format) || border != 0 {
            return Err(error::INVALID_VALUE);
        }
        check_base(internal_format)?;
        let level = level_index(region.level)?;
        let (width, height) = dimensions(level, region.width, region.height)?;
        let image = (width > 0 && height > 0).then(|| {
            let (texels, bits) = region.texels(framebuffer, internal_format, (width, height));
            Level::new(Image {
                width,
                height,
                internal_format,
                base: internal_format,
                bits,
                texels,
                kind: if internal_format == format::LUMINANCE {
                    COPIED_LUMINANCE
                } else {
                    data_type::UNSIGNED_SHORT_5_6_5
                },
                slot: 0,
            })
        });
        self.store(context, level, vec![image])
    }

    /// `glCopyTexSubImage2D`.
    pub fn copy_sub_image(
        &mut self,
        context: &mut Context,
        framebuffer: &Framebuffer,
        target: u32,
        offset: [i32; 2],
        region: &Region,
    ) {
        let outcome = self.set_copied_sub_image(context, framebuffer, target, offset, region);
        record(context, outcome);
    }

    fn set_copied_sub_image(
        &mut self,
        context: &Context,
        framebuffer: &Framebuffer,
        target: u32,
        offset: [i32; 2],
        region: &Region,
    ) -> Result<(), u32> {
        check_target(target)?;
        let level = level_index(region.level)?;
        let (_, _, texture) = self.textures.bound(context);
        let image = texture.levels[level]
            .as_mut()
            .ok_or(error::INVALID_OPERATION)?;
        // A compressed image has a format of its own.
        check_base(image.internal_format)?;
        let part = image.part(offset, [region.width, region.height])?;
        let (texels, bits) = region.texels(framebuffer, image.base, (part.width, part.height));
        image.replace(self.heap, &part, &texels, bits);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
