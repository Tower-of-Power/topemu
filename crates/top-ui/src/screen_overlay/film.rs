// SPDX-License-Identifier: MPL-2.0
//! Drawing a sheet over a picture (ADR-0074 §6 to §8).
use std::sync::Arc;

use egui::{Color32, ColorImage};
use top_gfx::{
    Blend, Filter, FrameCtx, GfxBackend, GfxError, Rect, Sampler, TexDesc, TexId, Vertex2D, Wrap,
};

use super::Look;

const SAMPLER: Sampler = Sampler {
    min: Filter::Linear,
    mag: Filter::Linear,
    wrap: Wrap::Clamp,
};

/// A sheet to draw: the image and how it is shown.
#[derive(Clone)]
pub struct Sheet {
    pub image: Arc<ColorImage>,
    pub look: Look,
}

/// A sheet's texture on one graphics backend.
#[derive(Default)]
pub struct Film {
    uploaded: Option<Uploaded>,
}

struct Uploaded {
    /// Kept, so that no other image can take its address.
    image: Arc<ColorImage>,
    /// How many times each axis was halved.
    halved: [u32; 2],
    texture: TexId,
}

impl Film {
    /// Draw a sheet over the picture in this rectangle, or free the texture
    /// when there is none. Call it after the picture and before the interface.
    ///
    /// # Errors
    /// Returns what the backend refused.
    pub fn paint(
        &mut self,
        backend: &mut impl GfxBackend,
        frame: &mut FrameCtx,
        shown: Option<(Rect, &Sheet)>,
    ) -> Result<(), GfxError> {
        let Some((picture, sheet)) = shown.filter(|(_, sheet)| !sheet.image.size.contains(&0))
        else {
            self.free(backend);
            return Ok(());
        };
        let corners = corners(picture, sheet.look);
        let [[left, top], .., [right, bottom]] = corners;
        if sheet.look.opacity == 0 || right <= left || bottom <= top {
            return Ok(());
        }
        let halved = [
            halvings(sheet.image.size[0], right - left),
            halvings(sheet.image.size[1], bottom - top),
        ];
        let drawn = self.draw(backend, frame, picture, sheet, corners, halved);
        if drawn != Err(GfxError::UnknownTexture) {
            return drawn;
        }
        // The device was lost with every texture.
        self.uploaded = None;
        self.draw(backend, frame, picture, sheet, corners, halved)
    }

    fn free(&mut self, backend: &mut impl GfxBackend) {
        if let Some(old) = self.uploaded.take() {
            backend.tex_free(old.texture);
        }
    }

    fn draw(
        &mut self,
        backend: &mut impl GfxBackend,
        frame: &mut FrameCtx,
        picture: Rect,
        sheet: &Sheet,
        corners: [[f32; 2]; 4],
        halved: [u32; 2],
    ) -> Result<(), GfxError> {
        let texture = self.texture(backend, &sheet.image, halved)?;
        let level = |percent: u32| u8::try_from((percent * 255 + 5000) / 10_000).unwrap_or(255);
        let opacity = u32::from(sheet.look.opacity);
        let through = level(opacity * 100);
        let lit = level(opacity * u32::from(sheet.look.room));
        for (blend, color) in [
            (Blend::Multiply, [through; 4]),
            // No alpha, so this adds.
            (Blend::Premultiplied, [lit, lit, lit, 0]),
        ] {
            if color == [0; 4] {
                continue;
            }
            // The corners are top left, top right, bottom left, bottom right.
            let uvs = [[0., 0.], [1., 0.], [0., 1.], [1., 1.]];
            let vertices: [Vertex2D; 4] = std::array::from_fn(|corner| Vertex2D {
                pos: corners[corner],
                uv: uvs[corner],
                color,
            });
            backend.draw_mesh(
                frame,
                texture,
                &vertices,
                &[0, 1, 3, 0, 3, 2],
                picture,
                blend,
            )?;
        }
        Ok(())
    }

    fn texture(
        &mut self,
        backend: &mut impl GfxBackend,
        image: &Arc<ColorImage>,
        halved: [u32; 2],
    ) -> Result<TexId, GfxError> {
        if let Some(uploaded) = &self.uploaded
            && Arc::ptr_eq(&uploaded.image, image)
            && uploaded.halved == halved
        {
            return Ok(uploaded.texture);
        }
        self.free(backend);
        let (size, pixels) = shrunk(image, halved);
        let size = [
            u32::try_from(size[0]).map_err(|_| GfxError::InvalidRegion)?,
            u32::try_from(size[1]).map_err(|_| GfxError::InvalidRegion)?,
        ];
        let texture = backend.tex_create(&TexDesc {
            size,
            sampler: SAMPLER,
        })?;
        let all = Rect {
            x: 0,
            y: 0,
            width: size[0],
            height: size[1],
        };
        if let Err(error) = backend.tex_update(texture, all, &pixels, SAMPLER) {
            backend.tex_free(texture);
            return Err(error);
        }
        self.uploaded = Some(Uploaded {
            image: Arc::clone(image),
            halved,
            texture,
        });
        Ok(texture)
    }
}

/// The sheet's corners on the target. Its edges lie on whole pixels, so that
/// every backend covers the same ones.
#[allow(clippy::cast_precision_loss)] // A target is a few thousand pixels wide.
fn corners(picture: Rect, look: Look) -> [[f32; 2]; 4] {
    let axis = |start: u32, length: u32, first: i16, extent: i16| {
        let at = |thousandths: i32| {
            let offset = i64::from(length) * i64::from(thousandths);
            (i64::from(start) + (offset + 500).div_euclid(1000)) as f32
        };
        [at(first.into()), at(i32::from(first) + i32::from(extent))]
    };
    let place = look.place;
    let [left, right] = axis(picture.x, picture.width, place.left, place.width);
    let [top, bottom] = axis(picture.y, picture.height, place.top, place.height);
    [[left, top], [right, top], [left, bottom], [right, bottom]]
}

/// How often to halve an axis of the image so that a target pixel covers no
/// more than two texels. A backend reads two texels for one pixel, so a
/// larger image would lose its thin lines.
#[allow(clippy::cast_precision_loss)] // An image is a few thousand pixels wide.
fn halvings(texels: usize, pixels: f32) -> u32 {
    let mut halvings = 0;
    let mut texels = texels as f32;
    while texels > 2. * pixels && texels > 1. {
        texels /= 2.;
        halvings += 1;
    }
    halvings
}

/// The image with each axis halved so many times: every texel is the mean of
/// the ones it covers, on the premultiplied values.
fn shrunk(image: &ColorImage, halved: [u32; 2]) -> ([usize; 2], Vec<[u8; 4]>) {
    let step = halved.map(|times| 1_usize << times);
    let size: [usize; 2] = std::array::from_fn(|axis| image.size[axis].div_ceil(step[axis]));
    if halved == [0; 2] {
        return (size, image.pixels.iter().map(Color32::to_array).collect());
    }
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for rows in image.pixels.chunks(image.size[0] * step[1]) {
        for column in (0..image.size[0]).step_by(step[0]) {
            let mut sums = [0_u32; 4];
            let mut count = 0;
            for row in rows.chunks(image.size[0]) {
                for texel in &row[column..(column + step[0]).min(row.len())] {
                    for (sum, level) in sums.iter_mut().zip(texel.to_array()) {
                        *sum += u32::from(level);
                    }
                    count += 1;
                }
            }
            pixels.push(sums.map(|sum| u8::try_from((sum + count / 2) / count).unwrap_or(255)));
        }
    }
    (size, pixels)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_gfx::{
        FrameParams, FrameRef, PixelFormat, PresentRequest, Ratio, ReadTarget, Rotation, Scaling,
        SourceRef, SurfaceConfig, Vsync, reference::Reference, scenes::Loss, viewport,
    };

    use super::super::Place;
    use super::*;

    const RED: Color32 = Color32::from_rgb(255, 0, 0);

    fn sheet(image: ColorImage, look: Look) -> Sheet {
        Sheet {
            image: image.into(),
            look,
        }
    }

    /// Draw a source of `levels`, one row of greys, and a sheet over it.
    fn compose(
        backend: &mut Reference,
        film: &mut Film,
        target: [u32; 2],
        picture: Rect,
        levels: &[u8],
        rotation: Rotation,
        sheet: Option<&Sheet>,
    ) -> Vec<[u8; 4]> {
        let pixels: Vec<u8> = levels
            .iter()
            .flat_map(|&level| [level, level, level, 0])
            .collect();
        let width = u32::try_from(levels.len()).unwrap();
        let source = FrameRef {
            pixels: &pixels,
            width,
            height: 1,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        backend
            .configure_surface(&SurfaceConfig { size: target })
            .unwrap();
        let mut frame = backend.begin_frame().unwrap();
        backend
            .draw_source(
                &mut frame,
                SourceRef::Software(source),
                picture,
                None,
                &FrameParams {
                    rotation,
                    ..FrameParams::default()
                },
            )
            .unwrap();
        film.paint(backend, &mut frame, sheet.map(|sheet| (picture, sheet)))
            .unwrap();
        backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut out = vec![[0; 4]; (target[0] * target[1]) as usize];
        backend
            .read_back(ReadTarget::Composed, out.as_flattened_mut())
            .unwrap();
        out
    }

    /// The acceptance test of ADR-0074: the playing field shows on a black
    /// screen, and a white shape shines through it in its colour.
    #[test]
    fn a_red_area_shows_on_black_and_tints_white() {
        let picture = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 6,
        };
        let red = sheet(ColorImage::filled([4, 4], RED), Look::default());
        let out = compose(
            &mut Reference::default(),
            &mut Film::default(),
            [8, 6],
            picture,
            &[0, 255],
            Rotation::R0,
            Some(&red),
        );
        assert_eq!(out[0], [89, 0, 0, 255]);
        assert_eq!(out[7], [255, 0, 0, 255]);
    }

    /// The sheet covers its part of the picture and nothing beside it, for
    /// every scaling, for a turned picture and away from the corner.
    #[test]
    fn a_sheet_follows_the_picture() {
        let aspect = Ratio {
            numerator: 4,
            denominator: NonZeroU64::new(3).unwrap(),
        };
        let look = Look {
            place: Place {
                left: 500,
                top: 250,
                width: 1000,
                height: 500,
            },
            opacity: 100,
            room: 100,
        };
        let red = sheet(ColorImage::filled([3, 5], RED), look);
        for target in [[90, 40], [64, 48], [50, 90]] {
            for scaling in [Scaling::Fit, Scaling::IntegerLines(7)] {
                for rotation in [Rotation::R0, Rotation::R90] {
                    let picture = viewport(target, aspect, rotation, scaling);
                    let out = compose(
                        &mut Reference::default(),
                        &mut Film::default(),
                        target,
                        picture,
                        &[0],
                        rotation,
                        Some(&red),
                    );
                    let half = |length: u32| (length + 1) / 2;
                    let left = picture.x + half(picture.width);
                    let top = picture.y + (picture.height * 250 + 500) / 1000;
                    let bottom = picture.y + (picture.height * 750 + 500) / 1000;
                    for (index, pixel) in (0..).zip(&out) {
                        let (x, y) = (index % target[0], index / target[0]);
                        let inside = (left..picture.x + picture.width).contains(&x)
                            && (top..bottom).contains(&y);
                        let expected = [if inside { 255 } else { 0 }, 0, 0, 255];
                        assert_eq!(*pixel, expected, "{picture:?} at {x}, {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn no_sheet_or_a_clear_one_changes_nothing() {
        let picture = Rect {
            x: 1,
            y: 1,
            width: 8,
            height: 6,
        };
        let mut plain = |sheet: Option<&Sheet>| {
            compose(
                &mut Reference::default(),
                &mut Film::default(),
                [10, 8],
                picture,
                &[0, 64, 255, 7],
                Rotation::R0,
                sheet,
            )
        };
        let without = plain(None);
        let clear = sheet(
            ColorImage::filled([2, 2], Color32::TRANSPARENT),
            Look::default(),
        );
        assert_eq!(plain(Some(&clear)), without);
        let off = Look {
            opacity: 0,
            ..Look::default()
        };
        assert_eq!(
            plain(Some(&sheet(ColorImage::filled([2, 2], RED), off))),
            without
        );
    }

    #[test]
    fn a_sheet_comes_back_after_a_lost_device() {
        let picture = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 6,
        };
        let (mut backend, mut film) = (Reference::default(), Film::default());
        let red = sheet(ColorImage::filled([2, 2], RED), Look::default());
        let mut draw = |backend: &mut Reference, film: &mut Film| {
            compose(
                backend,
                film,
                [8, 6],
                picture,
                &[0],
                Rotation::R0,
                Some(&red),
            )
        };
        let before = draw(&mut backend, &mut film);
        backend.invalidate(Loss::Device);
        assert_eq!(draw(&mut backend, &mut film), before);
    }

    #[test]
    fn a_large_scan_is_averaged_and_not_skipped() {
        assert_eq!(halvings(4096, 1024.), 1);
        assert_eq!(halvings(4096, 2048.), 0);
        assert_eq!(halvings(1, 0.1), 0);
        // One white column in four, with a column left over.
        let mut image = ColorImage::filled([5, 2], Color32::BLACK);
        for row in 0..2 {
            image.pixels[row * 5] = Color32::WHITE;
            image.pixels[row * 5 + 4] = Color32::WHITE;
        }
        let (size, pixels) = shrunk(&image, [2, 1]);
        assert_eq!(size, [2, 1]);
        assert_eq!(pixels, [[64, 64, 64, 255], [255; 4]]);
    }
}
