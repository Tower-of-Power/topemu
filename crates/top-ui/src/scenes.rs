// SPDX-License-Identifier: MPL-2.0
//! The painter scenes that every backend's conformance test runs (frontend
//! plan F8a and F8b). Each scene runs the same way on the backend and on
//! [`top_gfx::reference::Reference`], and the caller compares the two
//! read-backs within its backend's tolerance.
use crate::{Painter, install_fonts, test_page};
use egui::{Context, RawInput, TextureId};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, SurfaceEvent, Vsync};

/// The target [`test_page`] is drawn on, in physical pixels: 100 by 70
/// points at 1.5 pixels per point.
pub const PAGE_SIZE: [u32; 2] = [150, 105];

const OFFSCREEN: PresentRequest = PresentRequest { vsync: Vsync::Off };

/// One UI context and its painter, drawing [`test_page`].
struct Page {
    ctx: Context,
    painter: Painter,
}

impl Page {
    /// Lays out and paints one pass. `atlas` is what the pass's font delta
    /// must hold: `Some(true)` a full upload, `Some(false)` only partial
    /// ones, `None` no font delta at all.
    fn render(
        &mut self,
        backend: &mut dyn GfxBackend,
        second: bool,
        atlas: Option<bool>,
        step: &str,
    ) -> Result<Vec<u8>, String> {
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(100., 70.),
            )),
            ..RawInput::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&input.viewport_id) {
            viewport.native_pixels_per_point = Some(1.5);
        }
        let output = self.ctx.run_ui(input, |ui| test_page(ui, second));
        let delta = output.textures_delta;
        let full = delta
            .set
            .get(&TextureId::default())
            .map(|updates| updates.iter().any(|d| d.pos.is_none()));
        if full != atlas {
            return Err(format!(
                "{step}: font atlas delta {full:?}, expected {atlas:?}"
            ));
        }
        let scale = output.pixels_per_point;
        let primitives = self.ctx.tessellate(output.shapes, scale);
        let mut frame = backend
            .begin_frame()
            .map_err(|e| format!("{step}: begin_frame: {e:?}"))?;
        let mut logged = Vec::new();
        self.painter
            .paint(backend, &mut frame, scale, delta, &primitives, |msg| {
                logged.push(msg.to_owned());
            })
            .map_err(|e| format!("{step}: paint: {e}"))?;
        if !logged.is_empty() {
            return Err(format!("{step}: painter logged {logged:?}"));
        }
        backend
            .end_frame(frame, OFFSCREEN)
            .map_err(|e| format!("{step}: end_frame: {e:?}"))?;
        let [w, h] = PAGE_SIZE;
        let mut image = vec![0; w as usize * h as usize * 4];
        let info = backend
            .read_back(ReadTarget::Composed, &mut image)
            .map_err(|e| format!("{step}: read_back: {e}"))?;
        if info.size != PAGE_SIZE {
            return Err(format!("{step}: read back {:?}", info.size));
        }
        Ok(image)
    }
}

/// The painter page through a surface retirement and a device loss
/// (frontend plan 8.1, Q29). Returns the read-back of each of four passes:
///
/// 1. the first page, which uploads the whole font atlas;
/// 2. the second page, whose new glyphs update the atlas in part;
/// 3. the second page on a new surface after `retire_surface`, with no
///    upload: a retired surface keeps the textures;
/// 4. the second page after `lose`, [`Painter::reset_device`] and a new
///    `configure_surface`, which uploads the whole atlas again.
///
/// Passes 3 and 4 must equal pass 2 exactly.
///
/// `lose` must leave the backend so that its next `begin_frame` reports
/// [`SurfaceEvent::DeviceLost`]: the reference's `invalidate(Loss::Device)`,
/// or a real or injected reset on a device backend.
///
/// # Errors
/// Names the first step whose result is not the one the scene expects. A
/// backend passes when the scene succeeds and every pass matches the
/// reference's within the backend's tolerance.
pub fn painter_device_loss<B: GfxBackend>(
    backend: &mut B,
    lose: impl FnOnce(&mut B),
) -> Result<[Vec<u8>; 4], String> {
    painter_device_loss_with_reattach(backend, |_| {}, lose)
}

/// Run the same scene on a backend that needs a fresh attachment after
/// retiring its surface.
///
/// # Errors
/// Returns the first failed scene assertion or rendering step.
pub fn painter_device_loss_with_reattach<B: GfxBackend>(
    backend: &mut B,
    reattach: impl FnOnce(&mut B),
    lose: impl FnOnce(&mut B),
) -> Result<[Vec<u8>; 4], String> {
    let mut page = Page {
        ctx: Context::default(),
        painter: Painter::default(),
    };
    install_fonts(&page.ctx);
    let config = SurfaceConfig { size: PAGE_SIZE };
    backend
        .configure_surface(&config)
        .map_err(|e| format!("configure: {e}"))?;
    let first = page.render(backend, false, Some(true), "first page")?;
    let second = page.render(backend, true, Some(false), "second page")?;

    backend.retire_surface();
    match backend.begin_frame() {
        Err(SurfaceEvent::Lost) => {}
        other => return Err(format!("begin_frame after retire: {other:?}")),
    }
    reattach(backend);
    backend
        .configure_surface(&config)
        .map_err(|e| format!("configure after retire: {e}"))?;
    let retired = page.render(backend, true, None, "after retire")?;

    lose(backend);
    match backend.begin_frame() {
        Err(SurfaceEvent::DeviceLost) => {}
        other => return Err(format!("begin_frame after device loss: {other:?}")),
    }
    page.painter.reset_device(&page.ctx);
    backend
        .configure_surface(&config)
        .map_err(|e| format!("configure after device loss: {e}"))?;
    let recovered = page.render(backend, true, Some(true), "after device loss")?;
    // The same page on the same backend is the same picture.
    for (image, step) in [
        (&retired, "after retire"),
        (&recovered, "after device loss"),
    ] {
        if *image != second {
            return Err(format!("{step}: differs from the second page"));
        }
    }
    Ok([first, second, retired, recovered])
}
