// SPDX-License-Identifier: MPL-2.0
//! CPU readback oracle. Coordinates denote texel edges; samples are at pixel centres.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
use crate::{
    Affinity, BackendCaps, Blend, Filter, FrameCtx, FrameParams, GfxBackend, GfxError, HwLease,
    ImageInfo, PresentFeedback, PresentRequest, ReadTarget, Rect, Rotation, Sampler, ShaderChain,
    SourceRef, SurfaceConfig, SurfaceEvent, SurfaceRetired, TexDesc, TexId, Vertex2D, Wrap,
};
use std::collections::HashMap;
use top_host_api::{FrameRef, PixelFormat};

type Color = [u8; 4];
struct Image {
    size: [u32; 2],
    pixels: Vec<Color>,
}
impl Image {
    fn new(size: [u32; 2]) -> Result<Self, GfxError> {
        let len = usize::try_from(u64::from(size[0]) * u64::from(size[1]))
            .map_err(|_| GfxError::InvalidRegion)?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(len)
            .map_err(|_| GfxError::InvalidRegion)?;
        pixels.resize(len, [0; 4]);
        Ok(Self { size, pixels })
    }
    fn offset(&self, x: u32, y: u32) -> usize {
        y as usize * self.size[0] as usize + x as usize
    }
}
struct Texture {
    image: Image,
    sampler: Sampler,
}
impl Texture {
    fn texel(&self, x: i64, y: i64) -> [f64; 4] {
        let wrap = |v: i64, n: u32| {
            let n = i64::from(n);
            (match self.sampler.wrap {
                Wrap::Clamp => v.clamp(0, n - 1),
                Wrap::Repeat => v.rem_euclid(n),
                Wrap::Mirror => {
                    let i = v.rem_euclid(2 * n);
                    i.min(2 * n - 1 - i)
                }
            }) as u32
        };
        let [w, h] = self.image.size;
        self.image.pixels[self.image.offset(wrap(x, w), wrap(y, h))].map(f64::from)
    }
    fn sample(&self, uv: [f64; 2], filter: Filter) -> [f64; 4] {
        let [x, y] = std::array::from_fn(|i| uv[i] * f64::from(self.image.size[i]));
        if filter == Filter::Nearest {
            return self.texel(x.floor() as i64, y.floor() as i64);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (dx, dy) = (x - x.floor(), y - y.floor());
        let (x, y) = (x.floor() as i64, y.floor() as i64);
        let [upper_left, upper_right, lower_left, lower_right] = [
            self.texel(x, y),
            self.texel(x.saturating_add(1), y),
            self.texel(x, y.saturating_add(1)),
            self.texel(x.saturating_add(1), y.saturating_add(1)),
        ];
        std::array::from_fn(|i| {
            (upper_left[i] * (1. - dx) + upper_right[i] * dx) * (1. - dy)
                + (lower_left[i] * (1. - dx) + lower_right[i] * dx) * dy
        })
    }
}

#[derive(Default)]
pub struct Reference {
    target: Option<Image>,
    loss: Option<SurfaceEvent>,
    textures: HashMap<TexId, Texture>,
    next_id: u64,
}
impl Reference {
    /// Model a surface or device invalidation for the lifecycle scenes.
    /// Surface loss preserves uploaded images. Device loss retires them.
    pub fn invalidate(&mut self, loss: crate::scenes::Loss) {
        use crate::scenes::Loss;
        self.target = None;
        self.loss = Some(match loss {
            Loss::Surface => SurfaceEvent::Lost,
            Loss::Device => {
                self.textures.clear();
                SurfaceEvent::DeviceLost
            }
        });
    }
}
fn edge(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
#[allow(clippy::float_cmp)] // Exact equality implements shared-edge ownership.
fn raster(target: &mut Image, tex: &Texture, mut v: [Vertex2D; 3], clip: Rect, blend: Blend) {
    let mut p = v.map(|v| v.pos.map(f64::from));
    let mut area = edge(p[0], p[1], p[2]);
    if area == 0. || !area.is_finite() {
        return;
    }
    if area < 0. {
        v.swap(1, 2);
        p.swap(1, 2);
        area = -area;
    }
    let edges = [(1, 2), (2, 0), (0, 1)];
    let inclusive =
        edges.map(|(i, j)| p[j][1] < p[i][1] || (p[j][1] == p[i][1] && p[j][0] > p[i][0]));
    let bounds = |i: usize, start: u32, len: u32| {
        let [first, second, third] = p.map(|pt| pt[i]);
        start.max(first.min(second).min(third).floor() as u32)
            ..target.size[i]
                .min(start.saturating_add(len))
                .min(first.max(second).max(third).ceil() as u32)
    };
    let xs = bounds(0, clip.x, clip.width);
    let ys = bounds(1, clip.y, clip.height);
    // Affine UV derivatives give the footprint of one physical pixel.
    let derivative = |axis: usize, coord: usize| {
        edges
            .iter()
            .enumerate()
            .map(|(k, &(i, j))| {
                let d = if axis == 0 {
                    p[i][1] - p[j][1]
                } else {
                    p[j][0] - p[i][0]
                };
                d * f64::from(v[k].uv[coord]) * f64::from(tex.image.size[coord]) / area
            })
            .sum::<f64>()
    };
    let minifying = (0..2).any(|axis| derivative(axis, 0).hypot(derivative(axis, 1)) > 1.);
    let filter = if minifying {
        tex.sampler.min
    } else {
        tex.sampler.mag
    };
    for y in ys {
        for x in xs.clone() {
            let sample = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            let weights = edges.map(|(i, j)| edge(p[i], p[j], sample));
            if (0..3).any(|i| weights[i] < 0. || (weights[i] == 0. && !inclusive[i])) {
                continue;
            }
            let interp =
                |values: [f64; 3]| (0..3).map(|i| weights[i] * values[i]).sum::<f64>() / area;
            let uv = std::array::from_fn(|i| interp(v.map(|v| f64::from(v.uv[i]))));
            let sample = tex.sample(uv, filter);
            let src: [f64; 4] = std::array::from_fn(|i| {
                sample[i] * interp(v.map(|v| f64::from(v.color[i]))) / 255.
            });
            let index = target.offset(x, y);
            let dst = target.pixels[index];
            let film = 1. - src[3] / 255.;
            target.pixels[index] = std::array::from_fn(|i| {
                let under = f64::from(dst[i]);
                match blend {
                    Blend::Premultiplied => (src[i] + under * film).round() as u8,
                    Blend::Multiply if i == 3 => dst[i],
                    Blend::Multiply => (under * (src[i] / 255. + film)).round() as u8,
                }
            });
        }
    }
}
pub(crate) fn unpack(format: PixelFormat, bytes: &[u8]) -> Color {
    if format == PixelFormat::Xrgb8888 {
        let [b, g, r, _] =
            u32::from_ne_bytes(bytes.try_into().expect("validated pixel")).to_le_bytes();
        return [r, g, b, 255];
    }
    let word = u16::from_ne_bytes(bytes.try_into().expect("validated pixel"));
    let five = |x: u16| ((x & 31) << 3 | (x & 31) >> 2) as u8;
    let (r, g) = if format == PixelFormat::Rgb565 {
        (
            word >> 11,
            (((word >> 5 & 63) << 2) | (word >> 9 & 3)) as u8,
        )
    } else {
        (word >> 10, five(word >> 5))
    };
    [five(r), g, five(word), 255]
}
fn blit(target: &mut Image, src: FrameRef<'_>, dst: Rect, rot: Rotation) -> Result<(), GfxError> {
    let bpp = if src.format == PixelFormat::Xrgb8888 {
        4
    } else {
        2
    };
    let row = u64::from(src.width) * bpp;
    if src.width == 0
        || src.height == 0
        || u64::from(src.pitch) < row
        || u64::from(src.height - 1) * u64::from(src.pitch) + row > src.pixels.len() as u64
    {
        return Err(GfxError::InvalidFrame);
    }
    for y in dst.y..dst.y.saturating_add(dst.height).min(target.size[1]) {
        for x in dst.x..dst.x.saturating_add(dst.width).min(target.size[0]) {
            let u = (f64::from(x - dst.x) + 0.5) / f64::from(dst.width);
            let v = (f64::from(y - dst.y) + 0.5) / f64::from(dst.height);
            let (u, v) = match rot {
                Rotation::R0 => (u, v),
                // Counter-clockwise: the source's right edge becomes the top.
                Rotation::R90 => (1. - v, u),
                Rotation::R180 => (1. - u, 1. - v),
                Rotation::R270 => (v, 1. - u),
            };
            let off = (v * f64::from(src.height)) as usize * src.pitch as usize
                + (u * f64::from(src.width)) as usize * bpp as usize;
            let index = target.offset(x, y);
            target.pixels[index] = unpack(src.format, &src.pixels[off..off + bpp as usize]);
        }
    }
    Ok(())
}
impl GfxBackend for Reference {
    fn caps(&self) -> BackendCaps {
        BackendCaps {
            affinity: Affinity::Free,
            present: false,
            ui: true,
            shaders: false,
            vsync: &[],
            vrr: false,
            tearing: false,
            low_latency_swap: false,
            gpu_sync: false,
            timing: false,
            hdr: false,
        }
    }
    fn configure_surface(&mut self, cfg: &SurfaceConfig) -> Result<(), GfxError> {
        self.target = Some(Image::new(cfg.size)?);
        self.loss = None;
        Ok(())
    }
    fn retire_surface(&mut self) -> SurfaceRetired {
        self.target = None;
        self.loss = None;
        SurfaceRetired
    }
    fn tex_create(&mut self, desc: &TexDesc) -> Result<TexId, GfxError> {
        if desc.size.contains(&0) {
            return Err(GfxError::InvalidRegion);
        }
        let texture = Texture {
            image: Image::new(desc.size)?,
            sampler: desc.sampler,
        };
        self.next_id += 1;
        let id = TexId(self.next_id);
        self.textures.insert(id, texture);
        Ok(id)
    }
    fn tex_update(
        &mut self,
        id: TexId,
        r: Rect,
        pixels: &[Color],
        sampler: Sampler,
    ) -> Result<(), GfxError> {
        let t = self.textures.get_mut(&id).ok_or(GfxError::UnknownTexture)?;
        let [w, h] = t.image.size;
        if r.x > w
            || r.y > h
            || r.width > w - r.x
            || r.height > h - r.y
            || u64::from(r.width) * u64::from(r.height) != pixels.len() as u64
        {
            return Err(GfxError::InvalidRegion);
        }
        if r.width > 0 {
            for (y, row) in (r.y..r.y + r.height).zip(pixels.chunks_exact(r.width as usize)) {
                let offset = t.image.offset(r.x, y);
                t.image.pixels[offset..offset + row.len()].copy_from_slice(row);
            }
        }
        t.sampler = sampler;
        Ok(())
    }
    fn tex_free(&mut self, id: TexId) {
        self.textures.remove(&id);
    }
    fn hw_release(&mut self, _: HwLease) {}
    fn begin_frame(&mut self) -> Result<FrameCtx, SurfaceEvent> {
        let t = self
            .target
            .as_mut()
            .ok_or(self.loss.unwrap_or(SurfaceEvent::Lost))?;
        if t.size.contains(&0) {
            return Err(SurfaceEvent::Occluded);
        }
        t.pixels.fill([0, 0, 0, 255]);
        Ok(FrameCtx { size: t.size })
    }
    fn draw_source(
        &mut self,
        _: &mut FrameCtx,
        src: SourceRef<'_>,
        dst: Rect,
        chain: Option<&mut dyn ShaderChain>,
        params: &FrameParams,
    ) -> Result<(), GfxError> {
        let SourceRef::Software(src) = src else {
            return Err(GfxError::Unsupported);
        };
        if chain.is_some() {
            return Err(GfxError::Unsupported);
        }
        let mut filter = crate::dither::Filter::default();
        let src = filter.apply(src, params.dither.for_cpu(src.width, src.height))?;
        blit(
            self.target.as_mut().ok_or(GfxError::InvalidFrame)?,
            src,
            dst,
            params.rotation,
        )
    }
    fn draw_mesh(
        &mut self,
        _: &mut FrameCtx,
        id: TexId,
        verts: &[Vertex2D],
        indices: &[u32],
        clip: Rect,
        blend: Blend,
    ) -> Result<(), GfxError> {
        let t = self.textures.get(&id).ok_or(GfxError::UnknownTexture)?;
        let target = self.target.as_mut().ok_or(GfxError::InvalidFrame)?;
        if indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= verts.len()) {
            return Err(GfxError::InvalidFrame);
        }
        for tri in indices.chunks_exact(3) {
            raster(
                target,
                t,
                [
                    verts[tri[0] as usize],
                    verts[tri[1] as usize],
                    verts[tri[2] as usize],
                ],
                clip,
                blend,
            );
        }
        Ok(())
    }
    fn end_frame(
        &mut self,
        _: FrameCtx,
        _: PresentRequest,
    ) -> Result<PresentFeedback, SurfaceEvent> {
        Ok(PresentFeedback::default())
    }
    fn read_back(&mut self, target: ReadTarget<'_>, out: &mut [u8]) -> Result<ImageInfo, GfxError> {
        if !matches!(target, ReadTarget::Composed) {
            return Err(GfxError::Unsupported);
        }
        let t = self.target.as_ref().ok_or(GfxError::InvalidFrame)?;
        let bytes = t.pixels.as_flattened();
        out.get_mut(..bytes.len())
            .ok_or(GfxError::InvalidRegion)?
            .copy_from_slice(bytes);
        Ok(ImageInfo { size: t.size })
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;
    use top_host_api::Ratio;

    /// The pointer names the source pixel that is drawn under it.
    #[test]
    fn a_pointer_reads_back_the_pixel_that_the_turned_picture_shows() {
        const SOURCE: [u32; 2] = [7, 5];
        let pixels: Vec<u8> = (0..SOURCE[1])
            .flat_map(|y| (0..SOURCE[0]).flat_map(move |x| (x << 16 | y << 8).to_ne_bytes()))
            .collect();
        let frame = FrameRef {
            pixels: &pixels,
            width: SOURCE[0],
            height: SOURCE[1],
            pitch: SOURCE[0] * 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 4,
                denominator: core::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        for (rotation, [width, height]) in [
            (Rotation::R0, [21, 10]),
            (Rotation::R90, [10, 21]),
            (Rotation::R180, [21, 10]),
            (Rotation::R270, [10, 21]),
        ] {
            let mut target = Image::new([30, 30]).unwrap();
            let image = Rect {
                x: 4,
                y: 6,
                width,
                height,
            };
            blit(&mut target, frame, image, rotation).unwrap();
            for y in image.y..image.y + height {
                for x in image.x..image.x + width {
                    let [red, green, ..] = target.pixels[target.offset(x, y)];
                    assert_eq!(
                        crate::picture_pixel([x, y].map(f64::from), image, rotation, SOURCE),
                        Some([red, green].map(u32::from)),
                        "{rotation:?} at {x}, {y}"
                    );
                }
            }
        }
    }
}
