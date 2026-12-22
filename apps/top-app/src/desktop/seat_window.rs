// SPDX-License-Identifier: MPL-2.0
//! A native window that shows one console of a linked session.

use std::io;

use top_gfx::{
    FrameParams, FrameRef, GfxBackend as _, PresentRequest, Rotation, Scaling, SourceRef,
    SurfaceConfig, SurfaceEvent, Vsync, viewport,
};
use top_gfx_sdl::SdlBackend;
use top_platform_sdl::{RenderEvent, Window, create_canvas, create_window, recover_renderer};

/// Native per-seat display window. Renderer drops before its SDL window.
pub(super) struct SeatWindow {
    backend: SdlBackend,
    window: Window,
    configured_size: [u32; 2],
}

impl Drop for SeatWindow {
    fn drop(&mut self) {
        self.backend.retire_surface();
    }
}

impl SeatWindow {
    pub(super) fn open(main: &Window, title: &str, size: [u32; 2]) -> io::Result<Self> {
        let window = create_window(main.subsystem(), title, size, false)?;
        let mut backend = SdlBackend::default();
        backend.attach_window(create_canvas(&window, None)?);
        Ok(Self {
            backend,
            window,
            configured_size: [0, 0],
        })
    }

    pub(super) fn id(&self) -> u32 {
        self.window.id()
    }

    pub(super) fn set_title(&self, title: &str) {
        let _ = self.window.set_title(title);
    }

    /// Recover the renderer after an SDL render event.
    pub(super) fn recover(&mut self, event: RenderEvent) -> Result<(), String> {
        recover_renderer(&self.window, &mut self.backend, event, None)
            .map_err(|error| error.to_string())?;
        self.configured_size = [0, 0];
        Ok(())
    }

    /// Draw one console's picture, fitted to the window.
    pub(super) fn present(&mut self, picture: FrameRef<'_>) -> Result<(), String> {
        if self.window.is_minimized() {
            return Ok(());
        }
        let (w, h) = self.window.size_in_pixels();
        let size = [w, h];
        if size.contains(&0) {
            return Ok(());
        }
        if self.configured_size != size {
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .map_err(|error| format!("Seat window surface failed: {error}"))?;
            self.configured_size = size;
        }
        let dst = viewport(size, picture.aspect, Rotation::R0, Scaling::Fit);
        let mut ctx = match self.backend.begin_frame() {
            Ok(ctx) => ctx,
            Err(SurfaceEvent::Occluded) => return Ok(()),
            Err(event) => return Err(format!("Seat window begin_frame: {event:?}")),
        };
        self.backend
            .draw_source(
                &mut ctx,
                SourceRef::Software(picture),
                dst,
                None,
                &FrameParams::default(),
            )
            .map_err(|error| format!("Seat window draw failed: {error}"))?;
        self.backend
            .end_frame(ctx, PresentRequest { vsync: Vsync::Off })
            .map_err(|event| format!("Seat window present: {event:?}"))?;
        Ok(())
    }
}
