// SPDX-License-Identifier: MPL-2.0
//! Mesh-only egui integration. The presenter owns one painter per backend.
pub mod a8_keyboard;
pub mod achievements;
pub mod adjust;
mod bridge;
pub mod calibration;
pub mod clock;
pub mod console_memory;
pub mod console_panel;
pub mod debugger;
pub mod design;
pub mod events;
pub mod game_list;
pub mod hacks;
pub mod i18n;
pub mod input_roll;
pub mod jag_saves;
pub mod k2ge;
pub mod keypad;
pub mod layout_scale;
pub mod libretro_picker;
mod line_map;
mod list_focus;
pub mod living_room;
pub mod lspc;
pub mod memory_cards;
pub mod motion;
pub mod music;
pub mod neogeo_manager;
pub mod notice;
pub mod pad;
pub mod save_thumbnails;
pub mod screen_overlay;
pub mod settings;
pub mod tdo_nvram;
pub mod theme;
pub mod vdp;
pub mod xband;
pub use bridge::{MediaKey, ScrollUnit, TextInput, UiBridge, UiEvent, UiFrame, UiInput};
/// The egui types the device contract names. A shell takes them from here.
pub use egui::{
    ClippedPrimitive, CursorIcon, Key, Modifiers, OpenUrl, PointerButton, Response, TexturesDelta,
    Ui, accesskit,
};
pub use list_focus::ListFocus;
pub use living_room::Presentation;
pub use pad::{
    PadAction, PadActionEvent, PadControl, PadDeviceId, PadGlyph, PadGlyphSet, pad_actions,
    pad_glyphs,
};

/// Held modifiers as a host reports them, with egui's platform-neutral
/// `command` derived the way this platform derives it: Command (`mac_cmd`)
/// on macOS, Ctrl elsewhere. Host key events and shortcuts read back from
/// the config both go through here, so a saved shortcut matches the event
/// it was captured from on every platform.
#[must_use]
pub const fn host_modifiers(mut held: Modifiers, mac: bool) -> Modifiers {
    held.command = if mac { held.mac_cmd } else { held.ctrl };
    held
}

use egui::{
    FontFamily, TextureId,
    epaint::{ImageDelta, Primitive},
};
use std::collections::HashMap;
use top_gfx::{
    Blend, Filter, FrameCtx, GfxBackend, GfxError, Rect, Sampler, TexDesc, TexId, Vertex2D, Wrap,
};

pub(crate) fn icon_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name("Bootstrap Icons".into()))
}

pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
}

fn fonts() -> egui::FontDefinitions {
    /// After each text face: kana and the JIS X 0208 kanji, so a Japanese
    /// title draws on a host with no CJK font of its own (Q65).
    const JAPANESE: &str = "IBM Plex Sans JP";
    let mut defs = egui::FontDefinitions::empty();
    defs.font_data.insert(
        JAPANESE.into(),
        egui::FontData::from_static(include_bytes!("../fonts/IBMPlexSansJP-Regular.ttf")).into(),
    );
    for (family, name, bytes, text) in [
        (
            FontFamily::Proportional,
            "IBM Plex Sans",
            include_bytes!("../fonts/IBMPlexSans-Regular.ttf").as_slice(),
            true,
        ),
        (
            design::text::semibold(16.).family,
            design::text::SEMIBOLD,
            include_bytes!("../fonts/IBMPlexSans-SemiBold.ttf").as_slice(),
            true,
        ),
        (
            icon_font(16.).family,
            "Bootstrap Icons",
            include_bytes!("../fonts/BootstrapIcons.ttf").as_slice(),
            false,
        ),
        (
            FontFamily::Monospace,
            "IBM Plex Mono",
            include_bytes!("../fonts/IBMPlexMono-Regular.ttf").as_slice(),
            true,
        ),
    ] {
        defs.font_data
            .insert(name.into(), egui::FontData::from_static(bytes).into());
        let mut faces = vec![name.to_owned()];
        if text {
            faces.push(JAPANESE.into());
        }
        defs.families.insert(family, faces);
    }
    defs
}

#[derive(Default)]
pub struct Painter {
    managed: HashMap<u64, TexId>,
    vertices: Vec<Vertex2D>,
}
impl Painter {
    /// Discards the retired device's texture IDs and queues the complete
    /// font atlas for the next egui output, keeping the UI context alive.
    /// Call between UI passes after `DeviceLost`, once egui has run at
    /// least one pass. Callers must also re-send their own managed images
    /// and replace user texture IDs from the retired backend.
    pub fn reset_device(&mut self, ctx: &egui::Context) {
        self.managed.clear();
        let atlas =
            ctx.fonts(|fonts| ImageDelta::full(fonts.image(), egui::TextureOptions::LINEAR));
        ctx.tex_manager().write().set(TextureId::default(), atlas);
        ctx.request_repaint();
    }

    fn lookup(&self, id: TextureId) -> Result<TexId, GfxError> {
        match id {
            TextureId::Managed(id) => self
                .managed
                .get(&id)
                .copied()
                .ok_or(GfxError::UnknownTexture),
            TextureId::User(id) => Ok(TexId(id)),
        }
    }
    fn upload(
        &mut self,
        backend: &mut dyn GfxBackend,
        id: TextureId,
        delta: &ImageDelta,
    ) -> Result<(), GfxError> {
        let TextureId::Managed(key) = id else {
            return Err(GfxError::UnknownTexture);
        };
        let filter = |f| match f {
            egui::TextureFilter::Linear => Filter::Linear,
            egui::TextureFilter::Nearest => Filter::Nearest,
        };
        let sampler = Sampler {
            min: filter(delta.options.minification),
            mag: filter(delta.options.magnification),
            wrap: match delta.options.wrap_mode {
                egui::TextureWrapMode::ClampToEdge => Wrap::Clamp,
                egui::TextureWrapMode::Repeat => Wrap::Repeat,
                egui::TextureWrapMode::MirroredRepeat => Wrap::Mirror,
            },
        };
        let egui::ImageData::Color(image) = &delta.image;
        let dim = |n| u32::try_from(n).map_err(|_| GfxError::InvalidRegion);
        let [x, y] = delta.pos.unwrap_or_default();
        let region = Rect {
            x: dim(x)?,
            y: dim(y)?,
            width: dim(image.size[0])?,
            height: dim(image.size[1])?,
        };
        let pixels: Vec<_> = image.pixels.iter().map(egui::Color32::to_array).collect();
        if delta.pos.is_some() {
            return backend.tex_update(self.lookup(id)?, region, &pixels, sampler);
        }
        let tex = backend.tex_create(&TexDesc {
            size: [region.width, region.height],
            sampler,
        })?;
        if let Err(e) = backend.tex_update(tex, region, &pixels, sampler) {
            backend.tex_free(tex);
            return Err(e);
        }
        if let Some(old) = self.managed.insert(key, tex) {
            backend.tex_free(old);
        }
        Ok(())
    }
    /// Applies atlas deltas, draws in submission order, then releases retired textures.
    /// User texture ids borrow the backend handle with that numeric id.
    ///
    /// `scale` is physical pixels per point. egui sends each delta once and
    /// panics if one is dropped unhandled, so the painter takes it by value,
    /// and applies the uploads and the frees even when nothing can be drawn.
    /// # Errors
    /// Reports invalid scale, stale managed textures and backend failures.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn paint(
        &mut self,
        backend: &mut dyn GfxBackend,
        frame: &mut FrameCtx,
        scale: f32,
        mut delta: egui::TexturesDelta,
        primitives: &[ClippedPrimitive],
        mut log: impl FnMut(&str),
    ) -> Result<(), GfxError> {
        let result = (|| {
            for (&id, updates) in &delta.set {
                for update in updates {
                    self.upload(backend, id, update)?;
                }
            }
            if !scale.is_finite() || scale <= 0. {
                return Err(GfxError::InvalidFrame);
            }
            for primitive in primitives {
                let Primitive::Mesh(mesh) = &primitive.primitive else {
                    log("skipping unsupported egui paint callback");
                    continue;
                };
                let bounds = primitive.clip_rect;
                let bound = |v: f32, max: u32| ((v * scale).round() as u32).min(max);
                let [w, h] = frame.size;
                let (x, y) = (bound(bounds.min.x, w), bound(bounds.min.y, h));
                let clip = Rect {
                    x,
                    y,
                    width: bound(bounds.max.x, w).saturating_sub(x),
                    height: bound(bounds.max.y, h).saturating_sub(y),
                };
                if clip.width == 0 || clip.height == 0 {
                    continue;
                }
                let tex = self.lookup(mesh.texture_id)?;
                self.vertices.clear();
                self.vertices.extend(mesh.vertices.iter().map(|v| Vertex2D {
                    pos: [v.pos.x * scale, v.pos.y * scale],
                    uv: [v.uv.x, v.uv.y],
                    color: v.color.to_array(),
                }));
                backend.draw_mesh(
                    frame,
                    tex,
                    &self.vertices,
                    &mesh.indices,
                    clip,
                    Blend::Premultiplied,
                )?;
            }
            Ok(())
        })();
        for id in &delta.free {
            if let TextureId::Managed(key) = id
                && let Some(tex) = self.managed.remove(key)
            {
                backend.tex_free(tex);
            }
        }
        delta.clear();
        result
    }
}
/// Reusable F8 conformance page. Warm the atlas with the first pass, then
/// introduce new glyphs while retaining both font families in the second.
pub fn test_page(ui: &egui::Ui, second: bool) {
    use egui::{Align2, Color32, FontId, pos2};
    let p = ui.painter();
    p.text(
        pos2(4., 4.),
        Align2::LEFT_TOP,
        if second { "Atlas Ω" } else { "Atlas" },
        FontId::proportional(14.),
        Color32::WHITE,
    );
    p.text(
        pos2(4., 24.),
        Align2::LEFT_TOP,
        if second { "PC $F012" } else { "PC" },
        FontId::monospace(14.),
        Color32::WHITE,
    );
    let rect = |x, y, w, h| egui::Rect::from_min_size(pos2(x, y), egui::vec2(w, h));
    p.rect_filled(rect(4., 45., 75., 16.), 0., Color32::from_rgb(20, 40, 80));
    // Both vertical clip edges fall on .75 of a pixel at 1.5 pixels per
    // point, where rounding and truncation disagree.
    let p = p.with_clip_rect(rect(10.5, 44., 58., 20.));
    p.rect_filled(
        rect(4., 45., 42., 16.),
        0.,
        Color32::from_rgba_premultiplied(60, 0, 0, 128),
    );
    p.rect_filled(
        rect(33., 45., 45., 16.),
        0.,
        Color32::from_rgb_additive(0, 30, 10),
    );
}

pub mod scenes;

pub mod shell;

/// A presentation-only mouse crosshair, clipped to the game image.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn gun_crosshair(
    position: [f32; 2],
    clip: top_gfx::Rect,
    scale: f32,
) -> egui::ClippedPrimitive {
    let [x, y] = position.map(|v| v / scale);
    let mut mesh = egui::Mesh::default();
    for (width, color) in [(3., egui::Color32::BLACK), (1., egui::Color32::WHITE)] {
        let half = width / scale;
        let reach = 9. / scale;
        mesh.add_colored_rect(
            egui::Rect::from_min_max(
                egui::pos2(x - reach, y - half),
                egui::pos2(x + reach, y + half),
            ),
            color,
        );
        mesh.add_colored_rect(
            egui::Rect::from_min_max(
                egui::pos2(x - half, y - reach),
                egui::pos2(x + half, y + reach),
            ),
            color,
        );
    }
    egui::ClippedPrimitive {
        clip_rect: egui::Rect::from_min_size(
            egui::pos2(clip.x as f32 / scale, clip.y as f32 / scale),
            egui::vec2(clip.width as f32 / scale, clip.height as f32 / scale),
        ),
        primitive: egui::epaint::Primitive::Mesh(mesh),
    }
}

/// Current-pass modal/text input ownership, evaluated after drawing the UI.
#[must_use]
pub fn blocks_game_input(ui: &Ui) -> bool {
    ui.ctx().text_edit_focused() || egui::Popup::is_any_open(ui.ctx())
}
pub use egui::Event as InputEvent;

pub use egui::{Color32, ColorImage, TextureHandle, TextureOptions};

/// Exclude floating viewers and interactive UI from game pointer presses.
#[must_use]
pub fn game_pointer_blocked(ui: &Ui, point: [f32; 2]) -> bool {
    let pos = egui::pos2(point[0], point[1]);
    ui.ctx()
        .layer_id_at(pos)
        .is_some_and(|layer| layer.order != egui::Order::Background)
        || ui
            .ctx()
            .interactive_rects_last_pass()
            .iter()
            .any(|rect| rect.contains(pos))
}

/// Host-only shot feedback. `None` flashes the image edge for an off-screen shot.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn gun_shot_marker(
    point: Option<[f32; 2]>,
    clip: top_gfx::Rect,
    scale: f32,
    age: f32,
) -> ClippedPrimitive {
    let rect = egui::Rect::from_min_size(
        egui::pos2(clip.x as f32 / scale, clip.y as f32 / scale),
        egui::vec2(clip.width as f32 / scale, clip.height as f32 / scale),
    );
    let mut mesh = egui::Mesh::default();
    let fade = (1. - age).clamp(0., 1.);
    let color = egui::Color32::from_rgba_unmultiplied(255, 180, 32, (255. * fade) as u8);
    if let Some(point) = point {
        let center = egui::pos2(point[0] / scale, point[1] / scale);
        let radius = 6. + 10. * fade;
        for step in 0..32 {
            let start = step as f32 * std::f32::consts::TAU / 32.;
            let end = (step + 1) as f32 * std::f32::consts::TAU / 32.;
            let base = mesh.vertices.len() as u32;
            for (angle, radius) in [
                (start, radius),
                (end, radius),
                (end, radius - 2.),
                (start, radius - 2.),
            ] {
                mesh.colored_vertex(
                    center + egui::vec2(angle.cos(), angle.sin()) * radius,
                    color,
                );
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
    } else {
        // A reload flash at all four image edges is visible even with the
        // pointer outside the image. No text/font texture enters clean UI.
        for edge in [
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 4.)),
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 4.), rect.max),
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + 4., rect.bottom())),
            egui::Rect::from_min_max(egui::pos2(rect.right() - 4., rect.top()), rect.max),
        ] {
            mesh.add_colored_rect(edge, color);
        }
    }
    ClippedPrimitive {
        clip_rect: rect,
        primitive: egui::epaint::Primitive::Mesh(mesh),
    }
}

/// Small host-only START label; the mesh needs no font atlas or clean-UI texture.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn gun_start_marker(
    point: Option<[f32; 2]>,
    clip: top_gfx::Rect,
    scale: f32,
    age: f32,
) -> ClippedPrimitive {
    const S: [u8; 7] = [15, 16, 16, 14, 1, 1, 30];
    const T: [u8; 7] = [31, 4, 4, 4, 4, 4, 4];
    const A: [u8; 7] = [14, 17, 17, 31, 17, 17, 17];
    const R: [u8; 7] = [30, 17, 17, 30, 20, 18, 17];
    let rect = egui::Rect::from_min_size(
        egui::pos2(clip.x as f32 / scale, clip.y as f32 / scale),
        egui::vec2(clip.width as f32 / scale, clip.height as f32 / scale),
    );
    let fade = (1. - age).clamp(0., 1.);
    let color = egui::Color32::from_rgba_unmultiplied(255, 220, 100, (255. * fade) as u8);
    let anchor = point.map_or(rect.min, |point| {
        egui::pos2(point[0] / scale, point[1] / scale)
    });
    let origin = egui::pos2(
        (anchor.x + 8.).min(rect.right() - 43.).max(rect.left()),
        (anchor.y + 8.).min(rect.bottom() - 14.).max(rect.top()),
    );
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(
        egui::Rect::from_min_size(origin, egui::vec2(42., 13.)),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, (200. * fade) as u8),
    );
    for (letter, glyph) in [S, T, A, R, T].into_iter().enumerate() {
        for (row, bits) in glyph.into_iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    let cell = origin
                        + egui::vec2(
                            2. + (letter * 6 + column) as f32 * 1.25,
                            2. + row as f32 * 1.25,
                        );
                    mesh.add_colored_rect(
                        egui::Rect::from_min_size(cell, egui::vec2(1.25, 1.25)),
                        color,
                    );
                }
            }
        }
    }
    ClippedPrimitive {
        clip_rect: rect,
        primitive: egui::epaint::Primitive::Mesh(mesh),
    }
}
