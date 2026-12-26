// SPDX-License-Identifier: MPL-2.0
#![cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
//! SDL3 presentation on a shell-owned window or an in-memory software surface.
//! Create and drive the backend on the SDL main thread.
//!
//! [`SdlBackend::default`] draws into a surface in memory and never
//! creates a window or initialises an SDL subsystem. A backend that has been
//! given a window with [`SdlBackend::attach_window`] draws there and nowhere
//! else: once that window's surface is retired, the backend refuses to
//! configure a surface until it is given a canvas again.
//!
//! For Auto HDR call [`SdlBackend::sync_hdr`] on the main thread between
//! frames, before [`SdlBackend::prepare_vsync`]. The HDR device claims the
//! same window after releasing its canvas. An offscreen renderer preserves
//! encoded SDR blending, using target alpha for UI coverage. Opaque shell
//! pixels stay at paper white. Translucent edges attenuate expansion of the
//! blended colour. Only the final GPU pass writes extended linear or PQ.
//! [`SdlBackend::hdr_status`] reports what was negotiated. Software surfaces
//! and unsupported displays stay SDR. The separate GL presenter owns its
//! Slang presets and must be given the window with the HDR device retired.
//!
//! What SDL's `software` renderer does differently from the reference
//! rasteriser (frontend plan 8.1, Q36):
//!
//! - It has no sub-pixel coverage. Mesh vertices are moved to the pixel
//!   whose centre the reference would cover first, so an axis-aligned
//!   rectangle covers the reference's pixels and a feathered edge becomes
//!   a whole pixel of the fringe colour.
//! - It filters only an axis-aligned quad of one colour with clamped UVs
//!   inside the texture. Any other triangle is point-sampled, whatever the
//!   sampler says.
//! - `draw_source` picks the reference's texel where the scale is a whole
//!   multiple. At other scales a pixel whose centre lies on, or within a
//!   few thousandths of, a texel edge may take the neighbouring texel.
#![deny(unsafe_code)]
mod device;
mod hdr;
pub use hdr::HdrStatus;

use device::{Device, Texture};
use sdl3::render::WindowCanvas;
use sdl3_sys::everything::{
    SDL_BLENDMODE_BLEND_PREMULTIPLIED, SDL_BLENDMODE_MUL, SDL_BLENDMODE_NONE, SDL_FColor,
    SDL_FPoint, SDL_FRect, SDL_PIXELFORMAT_RGB565, SDL_PIXELFORMAT_RGBA32,
    SDL_PIXELFORMAT_XRGB1555, SDL_PIXELFORMAT_XRGB8888, SDL_TEXTUREACCESS_STATIC,
    SDL_TEXTUREACCESS_TARGET, SDL_Vertex,
};
use std::{collections::HashMap, rc::Rc};
use top_gfx::{
    Affinity, BackendCaps, Blend, Content, Filter, FrameCtx, FrameParams, FrameRef, GfxBackend,
    GfxError, HwLease, ImageInfo, Loss, PixelFormat, PresentFeedback, PresentRequest, ReadTarget,
    Rect, Rotation, Sampler, ShaderChain, SourceRef, SurfaceConfig, SurfaceEvent, SurfaceRetired,
    TexDesc, TexId, Vertex2D, Vsync, Wrap, dither::Dither,
};

struct Atlas {
    desc: TexDesc,
    pixels: Vec<[u8; 4]>,
    uploaded: Option<Texture>,
}

impl Atlas {
    fn upload(&self, device: &Rc<Device>) -> Result<Texture, GfxError> {
        let [w, h] = self.desc.size;
        let mut tile = Vec::new();
        let (size, pixels) = if self.desc.sampler.wrap == Wrap::Mirror {
            let size = [
                w.checked_mul(2).ok_or(GfxError::InvalidRegion)?,
                h.checked_mul(2).ok_or(GfxError::InvalidRegion)?,
            ];
            pitch(size[0], 4)?;
            tile.try_reserve_exact(area(full(size))?)
                .map_err(|_| GfxError::InvalidRegion)?;
            for y in 0..size[1] {
                let row = y.min(size[1] - 1 - y) as usize * w as usize;
                let row = &self.pixels[row..row + w as usize];
                tile.extend_from_slice(row);
                tile.extend(row.iter().rev().copied());
            }
            (size, tile.as_slice())
        } else {
            (self.desc.size, self.pixels.as_slice())
        };
        let tex = device.texture(size, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STATIC)?;
        tex.upload(full(size), pixels.as_flattened(), pitch(size[0], 4)?)?;
        Ok(tex)
    }
}

/// Texture footprint of one physical pixel, from affine triangle derivatives.
fn minifying(vertices: &[Vertex2D], tri: &[u32], size: [u32; 2]) -> bool {
    let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| vertices[i as usize]);
    let delta = |p: [f32; 2], q: [f32; 2]| {
        [
            f64::from(p[0]) - f64::from(q[0]),
            f64::from(p[1]) - f64::from(q[1]),
        ]
    };
    let [bx, by] = delta(b.pos, a.pos);
    let [cx, cy] = delta(c.pos, a.pos);
    let det = (bx * cy - cx * by).abs();
    let [bu, bv] = delta(b.uv, a.uv);
    let [cu, cv] = delta(c.uv, a.uv);
    let [width, height] = size.map(f64::from);
    ((bu * cy - cu * by) * width).hypot((bv * cy - cv * by) * height) > det
        || ((cu * bx - bu * cx) * width).hypot((cv * bx - bv * cx) * height) > det
}

/// Everything that decides the texels of an uploaded source.
#[derive(Clone, Copy, PartialEq, Eq)]
struct UploadKey {
    content: Content,
    size: [u32; 2],
    pitch: u32,
    format: PixelFormat,
    rotation: Rotation,
    dither: Dither,
}

struct SourceTexture {
    size: [u32; 2],
    format: PixelFormat,
    texture: Texture,
    /// What the texture holds. `None` when the source had no identity or
    /// the upload did not finish.
    uploaded: Option<UploadKey>,
    /// The source's bytes, in debug builds only.
    digest: Option<u64>,
}

/// The visible bytes of a source, without the padding of its rows.
fn digest(src: FrameRef<'_>) -> u64 {
    use std::hash::{DefaultHasher, Hasher as _};
    let bpp = if src.format == PixelFormat::Xrgb8888 {
        4
    } else {
        2
    };
    let row = src.width as usize * bpp;
    let mut hasher = DefaultHasher::new();
    for line in src
        .pixels
        .chunks((src.pitch as usize).max(1))
        .take(src.height as usize)
    {
        hasher.write(&line[..line.len().min(row)]);
    }
    hasher.finish()
}

/// CPU atlas copies survive surface replacement. SDL textures belong to one
/// renderer and are rebuilt lazily on the next draw after a resize or loss.
#[derive(Default)]
pub struct SdlBackend {
    device: Option<Rc<Device>>,
    /// Set by `attach_window`, for good.
    windowed: bool,
    /// Also suppresses repeated claims after a device loss on this output.
    hdr_attempt: Option<(u32, top_gfx::hdr::HdrSettings)>,
    composed: Option<Texture>,
    /// One texture for each source of a frame, in drawing order, so the two
    /// pictures of a compare view do not evict each other.
    sources: [Option<SourceTexture>; 2],
    /// Sources drawn since `begin_frame`.
    drawn: usize,
    source_uploads: u64,
    /// Scratch for the packed copy of a rotated source.
    rotated: Vec<u8>,
    dither: top_gfx::dither::Filter,
    #[cfg(test)]
    source_allocations: usize,
    size: Option<[u32; 2]>,
    loss: Option<SurfaceEvent>,
    textures: HashMap<TexId, Atlas>,
    next_id: u64,
    vertices: Vec<SDL_Vertex>,
    vsync_request: u32,
    vsync_swaps: Option<(i32, u32)>,
    active_vsync: i32,
    /// The swap plan of the last presentation, if it was synchronized.
    synced: Option<top_gfx::SyncedPresent>,
    timing_enabled: bool,
    timing: Option<top_gfx::PresentTiming>,
}
impl SdlBackend {
    /// Attach the shell's canvas. A default backend instead creates an SDL
    /// software surface at the configured size.
    ///
    /// From here on the backend draws on a window only. `retire_surface`
    /// and an unrecoverable device loss both end with a new canvas given
    /// here, before the surface is configured again.
    pub fn attach_window(&mut self, canvas: WindowCanvas) {
        self.retire_surface();
        self.windowed = true;
        self.device = Some(Rc::new(Device::Window(canvas)));
    }
    /// Select how many refreshes a synchronized presentation occupies.
    /// On renderers that only support interval one, submit the same picture
    /// on the intervening vblanks.
    pub fn prepare_vsync(&mut self, interval: u32) -> bool {
        if self.vsync_request != interval {
            self.vsync_request = interval;
            self.vsync_swaps = self.device.as_deref().and_then(|device| {
                let interval = i32::try_from(interval).ok()?;
                if interval == 0 || !device.window_vsync() {
                    return None;
                }
                if device.set_vsync(interval) {
                    self.active_vsync = interval;
                    Some((interval, 1))
                } else if device.set_vsync(1) {
                    self.active_vsync = 1;
                    Some((1, u32::try_from(interval).ok()?))
                } else {
                    let _ = device.set_vsync(0);
                    self.active_vsync = 0;
                    None
                }
            });
        }
        self.vsync_swaps.is_some()
    }

    /// SDL's name for the renderer that draws the current surface:
    /// `software` for the surface in memory. `None` between surfaces.
    #[must_use]
    pub fn renderer_name(&self) -> Option<&str> {
        self.device.as_deref().map(Device::name)
    }
    /// How many times a source's pixels were sent to the renderer.
    #[must_use]
    pub const fn source_uploads(&self) -> u64 {
        self.source_uploads
    }

    /// Filter, rotate and send `src` to the texture of `slot`.
    fn upload_source(
        &mut self,
        slot: usize,
        src: FrameRef<'_>,
        dither: Dither,
        rotation: Rotation,
        key: Option<UploadKey>,
    ) -> Result<(), GfxError> {
        let digest = (cfg!(debug_assertions) && key.is_some()).then(|| digest(src));
        let src = self.dither.apply(src, dither)?;
        let device = self.device.as_ref().ok_or(GfxError::InvalidFrame)?;
        let (format, bpp) = match src.format {
            PixelFormat::Xrgb8888 => (SDL_PIXELFORMAT_XRGB8888, 4),
            PixelFormat::Rgb565 => (SDL_PIXELFORMAT_RGB565, 2),
            PixelFormat::Rgb1555 => (SDL_PIXELFORMAT_XRGB1555, 2),
        };
        let row = u64::from(src.width) * u64::from(bpp);
        if src.width == 0
            || src.height == 0
            || u64::from(src.pitch) < row
            || u64::from(src.height - 1) * u64::from(src.pitch) + row > src.pixels.len() as u64
        {
            return Err(GfxError::InvalidFrame);
        }
        let sideways = matches!(rotation, Rotation::R90 | Rotation::R270);
        let size = if sideways {
            [src.height, src.width]
        } else {
            [src.width, src.height]
        };
        let entry = &mut self.sources[slot];
        if entry
            .as_ref()
            .is_none_or(|cached| cached.size != size || cached.format != src.format)
        {
            *entry = Some(SourceTexture {
                size,
                format: src.format,
                texture: device.texture(size, format, SDL_TEXTUREACCESS_STATIC)?,
                uploaded: None,
                digest: None,
            });
            #[cfg(test)]
            {
                self.source_allocations += 1;
            }
        }
        let cached = entry.as_mut().ok_or(GfxError::InvalidFrame)?;
        // An upload that fails leaves texels nobody can name.
        cached.uploaded = None;
        self.source_uploads += 1;
        if rotation == Rotation::R0 {
            cached.texture.upload(
                full(size),
                src.pixels,
                i32::try_from(src.pitch).map_err(|_| GfxError::InvalidFrame)?,
            )?;
        } else {
            // Rotate the packed source before scaling. This keeps odd-sized
            // quarter turns aligned to texel edges on SDL's software driver.
            self.rotated.clear();
            self.rotated.reserve(area(full(size))? * bpp as usize);
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let (sx, sy) = match rotation {
                        Rotation::R90 => (src.width - 1 - y, x),
                        Rotation::R180 => (src.width - 1 - x, src.height - 1 - y),
                        Rotation::R270 => (y, src.height - 1 - x),
                        Rotation::R0 => unreachable!(),
                    };
                    let start = sy as usize * src.pitch as usize + sx as usize * bpp as usize;
                    self.rotated
                        .extend_from_slice(&src.pixels[start..start + bpp as usize]);
                }
            }
            cached
                .texture
                .upload(full(size), &self.rotated, pitch(size[0], bpp)?)?;
        }
        cached.uploaded = key;
        cached.digest = digest;
        Ok(())
    }

    /// Called by the shell for SDL surface or device invalidations.
    pub fn invalidate(&mut self, loss: Loss) {
        let window = self
            .device
            .as_ref()
            .filter(|d| !matches!(d.as_ref(), Device::Surface(_)))
            .cloned();
        self.retire_surface();
        self.device = window;
        self.loss = Some(match loss {
            Loss::Surface => SurfaceEvent::Lost,
            Loss::Device => {
                self.textures.clear();
                SurfaceEvent::DeviceLost
            }
        });
    }
}
fn full([width, height]: [u32; 2]) -> Rect {
    Rect {
        x: 0,
        y: 0,
        width,
        height,
    }
}
fn pitch(width: u32, bpp: u32) -> Result<i32, GfxError> {
    width
        .checked_mul(bpp)
        .and_then(|n| i32::try_from(n).ok())
        .ok_or(GfxError::InvalidRegion)
}
fn area(r: Rect) -> Result<usize, GfxError> {
    (r.width as usize)
        .checked_mul(r.height as usize)
        .ok_or(GfxError::InvalidRegion)
}
impl GfxBackend for SdlBackend {
    fn set_timing_enabled(&mut self, enabled: bool) {
        self.timing_enabled = enabled;
    }
    fn present_timing(&self) -> Option<top_gfx::PresentTiming> {
        self.timing
    }
    fn synced_present(&self) -> Option<top_gfx::SyncedPresent> {
        self.synced
    }

    fn caps(&self) -> BackendCaps {
        BackendCaps {
            affinity: Affinity::Main,
            present: true,
            ui: true,
            shaders: false,
            vsync: if self.device.as_deref().is_some_and(Device::window_vsync) {
                &[Vsync::Off, Vsync::On]
            } else {
                &[Vsync::Off]
            },
            vrr: false,
            tearing: false,
            low_latency_swap: false,
            gpu_sync: false,
            timing: false,
            hdr: matches!(self.device.as_deref(), Some(Device::Hdr(_))),
        }
    }
    fn configure_surface(&mut self, cfg: &SurfaceConfig) -> Result<(), GfxError> {
        let size = cfg.size;
        if self.windowed && self.device.is_none() {
            return Err(GfxError::InvalidFrame);
        }
        if !size.contains(&0) {
            if let Some(device) = self
                .device
                .as_ref()
                .filter(|d| !matches!(d.as_ref(), Device::Surface(_)))
            {
                let composed =
                    device.texture(size, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_TARGET)?;
                composed.blend(SDL_BLENDMODE_NONE)?;
                composed.target()?;
                self.composed = Some(composed);
            } else {
                let device = Device::surface(size)?;
                self.sources = [None, None];
                for atlas in self.textures.values_mut() {
                    atlas.uploaded = None;
                }
                self.device = Some(Rc::new(device));
            }
        }
        self.size = Some(size);
        self.loss = None;
        Ok(())
    }
    fn retire_surface(&mut self) -> SurfaceRetired {
        self.vsync_request = 0;
        self.vsync_swaps = None;
        if self.active_vsync != 0 {
            if let Some(device) = &self.device {
                let _ = device.set_vsync(0);
            }
            self.active_vsync = 0;
        }
        for atlas in self.textures.values_mut() {
            atlas.uploaded = None;
        }
        self.composed = None;
        self.sources = [None, None];
        self.device = None;
        self.size = None;
        self.loss = None;
        SurfaceRetired
    }
    fn tex_create(&mut self, desc: &TexDesc) -> Result<TexId, GfxError> {
        if desc.size.contains(&0) {
            return Err(GfxError::InvalidRegion);
        }
        pitch(desc.size[0], 4)?;
        let len = area(full(desc.size))?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(len)
            .map_err(|_| GfxError::InvalidRegion)?;
        pixels.resize(len, [0; 4]);
        self.next_id += 1;
        let id = TexId(self.next_id);
        self.textures.insert(
            id,
            Atlas {
                desc: *desc,
                pixels,
                uploaded: None,
            },
        );
        Ok(id)
    }
    fn tex_update(
        &mut self,
        id: TexId,
        r: Rect,
        pixels: &[[u8; 4]],
        sampler: Sampler,
    ) -> Result<(), GfxError> {
        let atlas = self.textures.get_mut(&id).ok_or(GfxError::UnknownTexture)?;
        let [w, h] = atlas.desc.size;
        if r.x > w || r.y > h || r.width > w - r.x || r.height > h - r.y || pixels.len() != area(r)?
        {
            return Err(GfxError::InvalidRegion);
        }
        // Mirrored repeat uses a reflected tile because SDL has no mirror mode.
        if (atlas.desc.sampler.wrap == Wrap::Mirror) != (sampler.wrap == Wrap::Mirror)
            || (sampler.wrap == Wrap::Mirror && !pixels.is_empty())
        {
            atlas.uploaded = None;
        }
        if !pixels.is_empty() {
            if let Some(tex) = &atlas.uploaded {
                tex.upload(r, pixels.as_flattened(), pitch(r.width, 4)?)?;
            }
            for (y, row) in (r.y..r.y + r.height).zip(pixels.chunks_exact(r.width as usize)) {
                let i = y as usize * w as usize + r.x as usize;
                atlas.pixels[i..i + row.len()].copy_from_slice(row);
            }
        }
        atlas.desc.sampler = sampler;
        Ok(())
    }
    fn tex_free(&mut self, id: TexId) {
        self.textures.remove(&id);
    }
    fn hw_release(&mut self, _: HwLease) {}
    fn begin_frame(&mut self) -> Result<FrameCtx, SurfaceEvent> {
        let size = self.size.ok_or(self.loss.unwrap_or(SurfaceEvent::Lost))?;
        if size.contains(&0) {
            return Err(SurfaceEvent::Occluded);
        }
        self.device
            .as_ref()
            .ok_or(SurfaceEvent::Lost)?
            .clear()
            .map_err(|_| SurfaceEvent::Lost)?;
        self.drawn = 0;
        Ok(FrameCtx { size })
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
        let dither = params.dither.for_cpu(src.width, src.height);
        let key = params.content.map(|content| UploadKey {
            content,
            size: [src.width, src.height],
            pitch: src.pitch,
            format: src.format,
            rotation: params.rotation,
            dither,
        });
        let slot = self.drawn.min(self.sources.len() - 1);
        self.drawn += 1;
        match &self.sources[slot] {
            Some(cached) if key.is_some() && cached.uploaded == key => {
                // The identity comes from the caller. Tests and debug builds
                // check it, so a caller that reuses one for other pixels
                // fails here instead of showing an old picture.
                if cfg!(debug_assertions) {
                    assert_eq!(
                        cached.digest,
                        Some(digest(src)),
                        "the source changed but kept its content identity"
                    );
                }
            }
            _ => self.upload_source(slot, src, dither, params.rotation, key)?,
        }
        let texture = &self.sources[slot]
            .as_ref()
            .ok_or(GfxError::InvalidFrame)?
            .texture;
        texture.filter(Filter::Nearest)?;
        texture.blend(SDL_BLENDMODE_NONE)?;
        texture.mark_game()?;
        #[allow(clippy::cast_precision_loss)]
        texture.copy(Some(SDL_FRect {
            x: dst.x as f32,
            y: dst.y as f32,
            w: dst.width as f32,
            h: dst.height as f32,
        }))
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
        let device = self.device.as_ref().ok_or(GfxError::InvalidFrame)?;
        let atlas = self.textures.get_mut(&id).ok_or(GfxError::UnknownTexture)?;
        // SDL's software renderer converts both to integers in C, where a
        // value that is not finite has no defined result.
        if indices.len() % 3 != 0
            || indices.iter().any(|&i| i as usize >= verts.len())
            || verts
                .iter()
                .any(|v| !v.pos.iter().chain(&v.uv).all(|n| n.is_finite()))
        {
            return Err(GfxError::InvalidFrame);
        }
        if atlas.uploaded.is_none() {
            atlas.uploaded = Some(atlas.upload(device)?);
        }
        let tex = atlas.uploaded.as_ref().unwrap();
        tex.blend(match blend {
            Blend::Premultiplied => SDL_BLENDMODE_BLEND_PREMULTIPLIED,
            Blend::Multiply => SDL_BLENDMODE_MUL,
        })?;
        let sampler = atlas.desc.sampler;
        let uv_scale = if sampler.wrap == Wrap::Mirror {
            0.5
        } else {
            1.
        };
        // The software renderer truncates a position to an integer. Hand it
        // the first pixel whose centre the reference covers instead: the
        // edge of an axis-aligned rectangle then lands where the reference
        // puts it, and a glyph quad a rounding error below a whole pixel is
        // not drawn one pixel early.
        let snap = device.software();
        let place = |p: f32| if snap { (p - 0.5).ceil() } else { p };
        // The same renderer truncates a texel coordinate toward zero, so
        // the texel below zero repeats texel 0. Repeat has period one: lift
        // the mesh by whole periods until no coordinate is negative.
        let lift = |axis: usize| {
            if sampler.wrap == Wrap::Repeat {
                -verts.iter().map(|v| v.uv[axis]).fold(0., f32::min).floor()
            } else {
                0.
            }
        };
        let lift = [lift(0), lift(1)];
        self.vertices.clear();
        self.vertices.extend(verts.iter().map(|v| {
            let [r, g, b, a] = v.color.map(|c| f32::from(c) / 255.);
            SDL_Vertex {
                position: SDL_FPoint {
                    x: place(v.pos[0]),
                    y: place(v.pos[1]),
                },
                color: SDL_FColor { r, g, b, a },
                tex_coord: SDL_FPoint {
                    x: (v.uv[0] + lift[0]) * uv_scale,
                    y: (v.uv[1] + lift[1]) * uv_scale,
                },
            }
        }));
        // SDL has one scale mode. Keep adjacent triangles in submission order
        // and split only where a distinct minification filter takes effect.
        let mut pending = indices;
        while !pending.is_empty() {
            let filter_for = |tri: &[u32]| {
                if sampler.min != sampler.mag && minifying(verts, tri, atlas.desc.size) {
                    sampler.min
                } else {
                    sampler.mag
                }
            };
            let filter = filter_for(&pending[..3]);
            // SDL 3.4's software quad shortcut turns a zero-width or
            // zero-height UV rectangle into an untextured straight-alpha
            // fill. Submit these triangles singly to retain atlas modulation
            // and premultiplied/additive colours.
            let constant_axis = |tri: &[u32]| {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| verts[i as usize].uv);
                (0..2).any(|axis| {
                    a[axis].to_bits() == b[axis].to_bits() && a[axis].to_bits() == c[axis].to_bits()
                })
            };
            let end = if constant_axis(&pending[..3]) {
                3
            } else {
                pending
                    .chunks_exact(3)
                    .position(|tri| constant_axis(tri) || filter_for(tri) != filter)
                    .map_or(pending.len(), |i| i * 3)
            };
            tex.filter(filter)?;
            tex.mesh(&self.vertices, &pending[..end], clip, sampler.wrap)?;
            pending = &pending[end..];
        }
        Ok(())
    }
    fn end_frame(
        &mut self,
        _: FrameCtx,
        request: PresentRequest,
    ) -> Result<PresentFeedback, SurfaceEvent> {
        // Said again only by a presentation that ends synchronized.
        self.synced = None;
        if request.vsync == Vsync::On && self.vsync_request == 0 {
            self.prepare_vsync(1);
        }
        // The second picture is gone once a compare view closes. The first
        // one stays: a pass without it is usually a menu over the game.
        for unused in self.sources.iter_mut().skip(self.drawn.max(1)) {
            *unused = None;
        }
        let device = self.device.as_ref().ok_or(SurfaceEvent::Lost)?;
        let (interval, swaps) = if request.vsync == Vsync::On {
            self.vsync_swaps.ok_or(SurfaceEvent::Lost)?
        } else {
            (0, 1)
        };
        if self.active_vsync != interval {
            if !device.set_vsync(interval) {
                return Err(SurfaceEvent::Lost);
            }
            self.active_vsync = interval;
        }
        let mut timing = self.timing_enabled.then(top_gfx::PresentTiming::default);
        let mut drawable_available = true;
        if let (Device::Hdr(hdr), Some(tex)) = (device.as_ref(), &self.composed) {
            let start = self.timing_enabled.then(std::time::Instant::now);
            let presented = hdr.present(tex, swaps)?;
            if let Some(start) = start {
                timing.as_mut().unwrap().submit += start.elapsed();
            }
            if !presented {
                self.timing = timing;
                return Ok(PresentFeedback::default());
            }
        } else if let Some(tex) = &self.composed {
            let start = self.timing_enabled.then(std::time::Instant::now);
            device.backbuffer().map_err(|_| SurfaceEvent::Lost)?;
            if let Some(start) = start {
                timing.as_mut().unwrap().encode += start.elapsed();
            }
            for _ in 0..swaps {
                // SDL's Metal encoder acquisition is the only public boundary
                // exposing next-drawable blocking. Do not invent a pure GPU wait.
                if self.timing_enabled && device.name() == "metal" {
                    record_drawable(
                        timing.as_mut().unwrap(),
                        &mut drawable_available,
                        device.acquire_drawable(),
                    );
                }
                let start = self.timing_enabled.then(std::time::Instant::now);
                tex.copy(None).map_err(|_| SurfaceEvent::Lost)?;
                if self.timing_enabled && !device.probe_flush() {
                    // A probe cannot declare surface loss. The normal present
                    // below remains responsible for reporting renderer errors.
                    record_drawable(timing.as_mut().unwrap(), &mut drawable_available, None);
                }
                if let Some(start) = start {
                    timing.as_mut().unwrap().encode += start.elapsed();
                }
                let start = self.timing_enabled.then(std::time::Instant::now);
                device.present().map_err(|_| SurfaceEvent::Lost)?;
                if let Some(start) = start {
                    timing.as_mut().unwrap().submit += start.elapsed();
                }
            }
            let start = self.timing_enabled.then(std::time::Instant::now);
            tex.target().map_err(|_| SurfaceEvent::Lost)?;
            if let Some(start) = start {
                timing.as_mut().unwrap().encode += start.elapsed();
            }
        } else {
            let start = self.timing_enabled.then(std::time::Instant::now);
            device.present().map_err(|_| SurfaceEvent::Lost)?;
            if let Some(start) = start {
                timing.as_mut().unwrap().submit += start.elapsed();
            }
        }
        self.timing = timing;
        // The plan alone: SDL has no presentation timestamp, and a return
        // from `SDL_RenderPresent` is not a scanout time (issue 1011). The
        // shell validates a cadence from it before it estimates anything.
        self.synced = u32::try_from(interval)
            .ok()
            .filter(|interval| *interval != 0)
            .map(|interval| top_gfx::SyncedPresent { interval, swaps });
        Ok(PresentFeedback::default())
    }
    fn read_back(&mut self, target: ReadTarget<'_>, out: &mut [u8]) -> Result<ImageInfo, GfxError> {
        if !matches!(target, ReadTarget::Composed) {
            return Err(GfxError::Unsupported);
        }
        let size = self
            .size
            .filter(|s| !s.contains(&0))
            .ok_or(GfxError::InvalidFrame)?;
        self.device
            .as_ref()
            .ok_or(GfxError::InvalidFrame)?
            .read(size, out)?;
        Ok(ImageInfo { size })
    }
}

// Missing probes invalidate the entire frame, including an earlier successful
// swap. Later probes must not turn a partial duration into a complete one.
fn record_drawable(
    timing: &mut top_gfx::PresentTiming,
    available: &mut bool,
    observed: Option<std::time::Duration>,
) {
    *available &= observed.is_some();
    timing.drawable = if *available {
        Some(timing.drawable.unwrap_or_default() + observed.unwrap_or_default())
    } else {
        None
    };
}

#[cfg(test)]
mod timing_tests {
    #[test]
    fn failed_probe_after_a_successful_swap_keeps_frame_timing_unavailable() {
        let mut timing = top_gfx::PresentTiming::default();
        let mut available = true;
        let elapsed = std::time::Duration::from_millis(4);
        super::record_drawable(&mut timing, &mut available, Some(elapsed));
        assert_eq!(timing.drawable, Some(elapsed));
        super::record_drawable(&mut timing, &mut available, None);
        assert_eq!(timing.drawable, None);
        super::record_drawable(&mut timing, &mut available, Some(elapsed));
        assert_eq!(timing.drawable, None);
    }
}

#[cfg(test)]
mod source_reuse_tests {
    use super::*;
    use top_gfx::Picture;

    /// A surface in memory has no display to wait for. No interval is
    /// granted and a presentation reports no swap plan, so a shell
    /// validates no cadence from it and keeps its timer (issue 1011).
    #[test]
    fn a_surface_in_memory_reports_no_swap_plan() {
        let mut backend = SdlBackend::default();
        backend
            .configure_surface(&SurfaceConfig { size: [2, 2] })
            .unwrap();
        assert!(!backend.caps().vsync.contains(&Vsync::On));
        assert!(!backend.prepare_vsync(1));
        assert_eq!(backend.synced_present(), None);
        let frame = backend.begin_frame().unwrap();
        backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        assert_eq!(backend.synced_present(), None);
    }

    #[test]
    fn same_format_frames_share_the_source_texture_until_surface_retirement() {
        let mut backend = SdlBackend::default();
        let cfg = SurfaceConfig { size: [2, 2] };
        backend.configure_surface(&cfg).unwrap();
        let pixels = [0; 16];
        for (format, expected) in [
            (PixelFormat::Xrgb8888, 1),
            (PixelFormat::Xrgb8888, 1),
            (PixelFormat::Rgb565, 2),
            (PixelFormat::Rgb1555, 3),
        ] {
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(top_gfx::FrameRef {
                        pixels: &pixels,
                        width: 2,
                        height: 2,
                        pitch: 8,
                        format,
                        aspect: top_gfx::Ratio {
                            numerator: 1,
                            denominator: std::num::NonZeroU64::MIN,
                        },
                        field: None,
                    }),
                    full([2, 2]),
                    None,
                    &FrameParams {
                        rotation: Rotation::R0,
                        ..FrameParams::default()
                    },
                )
                .unwrap();
            backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            assert_eq!(backend.source_allocations, expected);
        }
        backend.retire_surface();
        assert!(backend.sources.iter().all(Option::is_none));
        backend.configure_surface(&cfg).unwrap();
        assert!(backend.begin_frame().is_ok());
    }

    /// Draw each picture with its identity, side by side, as one frame.
    fn show(backend: &mut SdlBackend, pictures: &[&Picture], rotation: Rotation) {
        let mut frame = backend.begin_frame().unwrap();
        for (x, picture) in (0..).step_by(2).zip(pictures) {
            let view = picture.as_ref().unwrap().as_frame();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(view),
                    Rect {
                        x,
                        y: 0,
                        width: 2,
                        height: 2,
                    },
                    None,
                    &FrameParams {
                        rotation,
                        content: picture.content(view),
                        ..FrameParams::default()
                    },
                )
                .unwrap();
        }
        backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
    }

    fn picture(value: u8) -> Picture {
        let mut picture = Picture::default();
        picture.set(Some(solid(&[value; 16]).into()));
        picture
    }

    fn solid(pixels: &[u8; 16]) -> FrameRef<'_> {
        FrameRef {
            pixels,
            width: 2,
            height: 2,
            pitch: 8,
            format: PixelFormat::Xrgb8888,
            aspect: top_gfx::Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        }
    }

    /// The red channel of the first texel of each 2x2 picture.
    fn shown(backend: &mut SdlBackend) -> [u8; 2] {
        let mut pixels = [0; 4 * 2 * 4];
        backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        [pixels[0], pixels[8]]
    }

    #[test]
    fn unchanged_pictures_upload_once_each_and_new_pixels_always_upload() {
        let cfg = SurfaceConfig { size: [4, 2] };
        let mut backend = SdlBackend::default();
        backend.configure_surface(&cfg).unwrap();
        let (mut one, mut two) = (picture(10), picture(20));
        for _ in 0..3 {
            show(&mut backend, &[&one, &two], Rotation::R0);
            assert_eq!(shown(&mut backend), [10, 20]);
            assert_eq!((backend.source_uploads, backend.source_allocations), (2, 2));
        }
        // The same allocation returns with other pixels.
        let mut recycled = one.set(None).unwrap();
        recycled.refill(solid(&[30; 16]));
        one.set(Some(recycled));
        show(&mut backend, &[&one, &two], Rotation::R0);
        assert_eq!(shown(&mut backend), [30, 20]);
        assert_eq!((backend.source_uploads, backend.source_allocations), (3, 2));
        two.set(Some(solid(&[40; 16]).into()));
        show(&mut backend, &[&one, &two], Rotation::R0);
        assert_eq!(shown(&mut backend), [30, 40]);
        assert_eq!(backend.source_uploads, 4);
        // The second picture closes: its texture goes, the first stays.
        show(&mut backend, &[&one], Rotation::R0);
        assert_eq!(shown(&mut backend), [30, 0]);
        assert_eq!(backend.source_uploads, 4);
        assert!(backend.sources[1].is_none());
        // A frame with no source keeps the first picture too.
        show(&mut backend, &[], Rotation::R0);
        show(&mut backend, &[&one], Rotation::R0);
        assert_eq!(shown(&mut backend), [30, 0]);
        assert_eq!(backend.source_uploads, 4);
        // A new renderer has no copy of anything.
        for loss in [Loss::Surface, Loss::Device] {
            let before = backend.source_uploads;
            backend.invalidate(loss);
            backend.configure_surface(&cfg).unwrap();
            show(&mut backend, &[&one], Rotation::R0);
            assert_eq!(shown(&mut backend), [30, 0]);
            assert_eq!(backend.source_uploads, before + 1);
        }
    }

    #[test]
    fn a_source_without_an_identity_uploads_on_every_draw() {
        let mut backend = SdlBackend::default();
        backend
            .configure_surface(&SurfaceConfig { size: [2, 2] })
            .unwrap();
        for draws in 1..=3 {
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(solid(&[5; 16])),
                    full([2, 2]),
                    None,
                    &FrameParams::default(),
                )
                .unwrap();
            assert_eq!(backend.source_uploads, draws);
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "kept its content identity")]
    fn other_pixels_under_an_old_identity_fail_instead_of_showing_the_old_picture() {
        let mut backend = SdlBackend::default();
        backend
            .configure_surface(&SurfaceConfig { size: [2, 2] })
            .unwrap();
        let stored = picture(1);
        let params = FrameParams {
            content: stored.content(stored.as_ref().unwrap().as_frame()),
            ..FrameParams::default()
        };
        for pixels in [[1; 16], [2; 16]] {
            let mut frame = backend.begin_frame().unwrap();
            backend
                .draw_source(
                    &mut frame,
                    SourceRef::Software(solid(&pixels)),
                    full([2, 2]),
                    None,
                    &params,
                )
                .unwrap();
        }
    }

    #[test]
    fn rotated_pictures_reuse_the_scratch_and_the_upload() {
        let mut backend = SdlBackend::default();
        backend
            .configure_surface(&SurfaceConfig { size: [4, 2] })
            .unwrap();
        let mut one = picture(1);
        show(&mut backend, &[&one], Rotation::R90);
        let scratch = (backend.rotated.as_ptr(), backend.rotated.capacity());
        one.set(Some(solid(&[2; 16]).into()));
        show(&mut backend, &[&one], Rotation::R90);
        assert_eq!(shown(&mut backend), [2, 0]);
        assert_eq!(backend.source_uploads, 2);
        show(&mut backend, &[&one], Rotation::R90);
        assert_eq!(backend.source_uploads, 2);
        show(&mut backend, &[&one], Rotation::R180);
        assert_eq!(backend.source_uploads, 3);
        assert_eq!(
            (backend.rotated.as_ptr(), backend.rotated.capacity()),
            scratch
        );
    }

    /// Every rotation, padded rows, odd sizes and formats of the shared
    /// scenes: a reused texture shows the reference's pixels too.
    #[test]
    fn a_reused_source_matches_the_reference_in_every_scene() {
        for scene in top_gfx::scenes::source_scenes() {
            let mut stored = Picture::default();
            stored.set(Some(scene.frame.as_frame().into()));
            let view = stored.as_ref().unwrap().as_frame();
            let render = |backend: &mut dyn GfxBackend| {
                let mut frame = backend.begin_frame().unwrap();
                backend
                    .draw_source(
                        &mut frame,
                        SourceRef::Software(view),
                        scene.destination,
                        None,
                        &FrameParams {
                            rotation: scene.rotation,
                            content: stored.content(view),
                            ..FrameParams::default()
                        },
                    )
                    .unwrap();
                backend
                    .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                    .unwrap();
                let [width, height] = scene.surface;
                let mut pixels = vec![0; (width * height * 4) as usize];
                backend
                    .read_back(ReadTarget::Composed, &mut pixels)
                    .unwrap();
                pixels
            };
            let cfg = SurfaceConfig {
                size: scene.surface,
            };
            let mut reference = top_gfx::reference::Reference::default();
            reference.configure_surface(&cfg).unwrap();
            let expected = render(&mut reference);
            let mut sdl = SdlBackend::default();
            sdl.configure_surface(&cfg).unwrap();
            for _ in 0..2 {
                assert_eq!(render(&mut sdl), expected);
                assert_eq!(sdl.source_uploads, 1);
            }
        }
    }
}
