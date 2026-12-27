// SPDX-License-Identifier: MPL-2.0
//! SDL handles stay on the creating thread. Every texture retains its renderer.
//! All pointers passed to SDL borrow checked slices for the duration of a call.
#![allow(unsafe_code)]
mod hdr;
pub(crate) use hdr::mapping;
use sdl3::{
    pixels::PixelFormat,
    render::{Canvas, WindowCanvas},
    surface::Surface,
    sys::everything::{
        SDL_BlendMode, SDL_CreateTexture, SDL_DestroyTexture, SDL_FRect, SDL_PixelFormat, SDL_Rect,
        SDL_RenderClear, SDL_RenderGeometryRaw, SDL_RenderPresent, SDL_RenderReadPixels,
        SDL_RenderTexture, SDL_Renderer, SDL_SCALEMODE_LINEAR, SDL_SCALEMODE_NEAREST,
        SDL_SetRenderClipRect, SDL_SetRenderDrawColor, SDL_SetRenderTarget,
        SDL_SetRenderTextureAddressMode, SDL_SetTextureBlendMode, SDL_SetTextureScaleMode,
        SDL_TEXTURE_ADDRESS_CLAMP, SDL_TEXTURE_ADDRESS_WRAP, SDL_Texture, SDL_TextureAccess,
        SDL_UpdateTexture, SDL_Vertex,
    },
};
use std::{
    ptr::{self, NonNull},
    rc::Rc,
};
use top_gfx::{Blend, Filter, GfxError, Rect, Wrap};

/// On the HDR target alpha is a binary game marker. Keep SDL's exact RGB
/// equations but erase the marker under every mesh fragment, even additive
/// colour (zero source alpha) and the film's multiply pass.
pub(crate) fn mesh_blend(blend: Blend, hdr: bool) -> SDL_BlendMode {
    use sdl3_sys::everything::{
        SDL_BLENDFACTOR_DST_COLOR, SDL_BLENDFACTOR_ONE, SDL_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
        SDL_BLENDFACTOR_ZERO, SDL_BLENDMODE_BLEND_PREMULTIPLIED, SDL_BLENDMODE_MUL,
        SDL_BLENDOPERATION_ADD, SDL_ComposeCustomBlendMode,
    };
    if !hdr {
        return match blend {
            Blend::Premultiplied => SDL_BLENDMODE_BLEND_PREMULTIPLIED,
            Blend::Multiply => SDL_BLENDMODE_MUL,
        };
    }
    SDL_ComposeCustomBlendMode(
        match blend {
            Blend::Premultiplied => SDL_BLENDFACTOR_ONE,
            Blend::Multiply => SDL_BLENDFACTOR_DST_COLOR,
        },
        SDL_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
        SDL_BLENDOPERATION_ADD,
        SDL_BLENDFACTOR_ZERO,
        SDL_BLENDFACTOR_ZERO,
        SDL_BLENDOPERATION_ADD,
    )
}

pub(crate) enum Device {
    Surface(Canvas<Surface<'static>>),
    Window(WindowCanvas),
    Hdr(Box<hdr::HdrDevice>),
}
type Result<T> = std::result::Result<T, GfxError>;
fn success(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(GfxError::InvalidFrame)
}
fn int(n: u32) -> Result<i32> {
    n.try_into().map_err(|_| GfxError::InvalidRegion)
}
fn rect(r: Rect) -> Result<SDL_Rect> {
    Ok(SDL_Rect {
        x: int(r.x)?,
        y: int(r.y)?,
        w: int(r.width)?,
        h: int(r.height)?,
    })
}
impl Device {
    pub fn window_vsync(&self) -> bool {
        match self {
            Self::Window(canvas) => canvas.window().subsystem().current_video_driver() != "dummy",
            Self::Hdr(_) => true,
            Self::Surface(_) => false,
        }
    }

    pub fn set_vsync(&self, interval: i32) -> bool {
        if let Self::Hdr(hdr) = self {
            return hdr.set_vsync(interval);
        }
        // The live renderer belongs to this main thread.
        unsafe { sdl3::sys::render::SDL_SetRenderVSync(self.raw(), interval) }
    }

    fn raw(&self) -> *mut SDL_Renderer {
        match self {
            Self::Surface(c) => c.raw(),
            Self::Window(c) => c.raw(),
            Self::Hdr(hdr) => hdr.renderer(),
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Surface(c) => &c.renderer_name,
            Self::Window(c) => &c.renderer_name,
            Self::Hdr(_) => "gpu",
        }
    }
    /// SDL's CPU rasteriser, which works in whole pixels and whole texels.
    pub fn software(&self) -> bool {
        self.name() == "software"
    }
    pub fn surface(size: [u32; 2]) -> Result<Self> {
        int(size[0])?;
        int(size[1])?;
        Surface::new(size[0], size[1], PixelFormat::RGBA32)
            .and_then(Surface::into_canvas)
            .map(Self::Surface)
            .map_err(|_| GfxError::InvalidRegion)
    }
    pub fn texture(
        self: &Rc<Self>,
        size: [u32; 2],
        format: SDL_PixelFormat,
        access: SDL_TextureAccess,
    ) -> Result<Texture> {
        let handle =
            unsafe { SDL_CreateTexture(self.raw(), format, access, int(size[0])?, int(size[1])?) };
        Ok(Texture {
            handle: NonNull::new(handle).ok_or(GfxError::InvalidRegion)?,
            device: self.clone(),
            pixel_bytes: usize::from(sdl3_sys::pixels::SDL_BYTESPERPIXEL(format)),
        })
    }
    pub fn clear(&self) -> Result<()> {
        // Only an unblended opaque source copy can set the HDR game marker.
        let alpha = if matches!(self, Self::Hdr(_)) { 0 } else { 255 };
        unsafe {
            success(
                SDL_SetRenderClipRect(self.raw(), ptr::null())
                    && SDL_SetRenderDrawColor(self.raw(), 0, 0, 0, alpha)
                    && SDL_RenderClear(self.raw()),
            )
        }
    }
    pub fn backbuffer(&self) -> Result<()> {
        unsafe { success(SDL_SetRenderTarget(self.raw(), ptr::null_mut())) }
    }
    /// The documented SDL Metal interop boundary obtains the current
    /// backbuffer encoder (and drawable), before copying into that backbuffer.
    pub fn acquire_drawable(&self) -> Option<std::time::Duration> {
        let start = std::time::Instant::now();
        let encoder = unsafe { sdl3::sys::render::SDL_GetRenderMetalCommandEncoder(self.raw()) };
        (!encoder.is_null()).then(|| start.elapsed())
    }
    /// A timing-only flush must not change the renderer recovery policy.
    pub fn probe_flush(&self) -> bool {
        unsafe { sdl3::sys::render::SDL_FlushRenderer(self.raw()) }
    }
    pub fn present(&self) -> Result<()> {
        unsafe {
            success(match self {
                Self::Window(_) => SDL_RenderPresent(self.raw()),
                Self::Surface(_) => sdl3::sys::render::SDL_FlushRenderer(self.raw()),
                Self::Hdr(_) => false, // Needs the composed texture and a swapchain pass.
            })
        }
    }
    pub fn read(&self, size: [u32; 2], out: &mut [u8]) -> Result<()> {
        let row = size[0] as usize * 4;
        let len = row
            .checked_mul(size[1] as usize)
            .ok_or(GfxError::InvalidRegion)?;
        let dst = out.get_mut(..len).ok_or(GfxError::InvalidRegion)?;
        let raw = unsafe { SDL_RenderReadPixels(self.raw(), ptr::null()) };
        let raw = NonNull::new(raw).ok_or(GfxError::InvalidFrame)?;
        // SDL_RenderReadPixels transfers ownership of a new surface.
        let surface = unsafe { Surface::from_ll(raw.as_ptr()) };
        if surface.size() != (size[0], size[1]) {
            return Err(GfxError::InvalidFrame);
        }
        let rgba = surface
            .convert_format(PixelFormat::RGBA32)
            .map_err(|_| GfxError::InvalidFrame)?;
        rgba.with_lock(|bytes| {
            for (dest, src) in dst
                .chunks_exact_mut(row)
                .zip(bytes.chunks_exact(rgba.pitch() as usize))
            {
                dest.copy_from_slice(&src[..row]);
            }
        });
        if matches!(self, Self::Hdr(_)) {
            // The game marker is internal. Read-backs remain opaque SDR.
            for pixel in dst.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        Ok(())
    }
}
pub(crate) struct Texture {
    handle: NonNull<SDL_Texture>,
    device: Rc<Device>,
    pixel_bytes: usize,
}
impl Drop for Texture {
    fn drop(&mut self) {
        unsafe {
            SDL_DestroyTexture(self.handle.as_ptr());
        }
    }
}
impl Texture {
    pub fn target(&self) -> Result<()> {
        unsafe { success(SDL_SetRenderTarget(self.device.raw(), self.handle.as_ptr())) }
    }
    pub fn blend(&self, mode: SDL_BlendMode) -> Result<()> {
        unsafe { success(SDL_SetTextureBlendMode(self.handle.as_ptr(), mode)) }
    }
    pub fn filter(&self, mode: Filter) -> Result<()> {
        let mode = match mode {
            Filter::Nearest => SDL_SCALEMODE_NEAREST,
            Filter::Linear => SDL_SCALEMODE_LINEAR,
        };
        unsafe { success(SDL_SetTextureScaleMode(self.handle.as_ptr(), mode)) }
    }
    // Callers supply tightly validated rows in the texture's native format.
    pub fn upload(&self, region: Rect, bytes: &[u8], pitch: i32) -> Result<()> {
        if region.width == 0 || region.height == 0 {
            return Ok(());
        }
        let pitch_usize = usize::try_from(pitch).map_err(|_| GfxError::InvalidFrame)?;
        let row = region.width as usize * self.pixel_bytes;
        if pitch_usize < row
            || (region.height as usize - 1)
                .checked_mul(pitch_usize)
                .and_then(|n| n.checked_add(row))
                .is_none_or(|n| n > bytes.len())
        {
            return Err(GfxError::InvalidFrame);
        }
        let area = rect(region)?;
        unsafe {
            success(SDL_UpdateTexture(
                self.handle.as_ptr(),
                &raw const area,
                bytes.as_ptr().cast(),
                pitch,
            ))
        }
    }
    pub fn copy(&self, dst: Option<SDL_FRect>) -> Result<()> {
        unsafe {
            success(
                SDL_SetRenderClipRect(self.device.raw(), ptr::null())
                    && SDL_RenderTexture(
                        self.device.raw(),
                        self.handle.as_ptr(),
                        ptr::null(),
                        dst.as_ref().map_or(ptr::null(), ptr::from_ref),
                    ),
            )
        }
    }
    pub fn mesh(
        &self,
        verts: &[SDL_Vertex],
        indices: &[u32],
        clip: Rect,
        wrap: Wrap,
    ) -> Result<()> {
        if indices.is_empty() || clip.width == 0 || clip.height == 0 {
            return Ok(());
        }
        let count = i32::try_from(verts.len()).map_err(|_| GfxError::InvalidFrame)?;
        let n = i32::try_from(indices.len()).map_err(|_| GfxError::InvalidFrame)?;
        let address = match wrap {
            Wrap::Clamp => SDL_TEXTURE_ADDRESS_CLAMP,
            Wrap::Repeat | Wrap::Mirror => SDL_TEXTURE_ADDRESS_WRAP,
        };
        let clip = rect(clip)?;
        let stride = i32::try_from(size_of::<SDL_Vertex>()).unwrap();
        unsafe {
            success(
                SDL_SetRenderClipRect(self.device.raw(), &raw const clip)
                    && SDL_SetRenderTextureAddressMode(self.device.raw(), address, address)
                    && SDL_RenderGeometryRaw(
                        self.device.raw(),
                        self.handle.as_ptr(),
                        &raw const verts[0].position.x,
                        stride,
                        &raw const verts[0].color,
                        stride,
                        &raw const verts[0].tex_coord.x,
                        stride,
                        count,
                        indices.as_ptr().cast(),
                        n,
                        4,
                    ),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_metal_encoder_is_unavailable_without_losing_the_device() {
        // Software renderers return NULL from the real SDL encoder query on
        // every host, exercising the same result as an unavailable drawable.
        let device = Device::surface([2, 2]).unwrap();
        assert_eq!(device.acquire_drawable(), None);
        device.clear().unwrap();
        assert!(device.probe_flush());
        device.present().unwrap();
    }
}
