// SPDX-License-Identifier: MPL-2.0
//! Frame-cut VDP inspection. Capture copies only while requested; decoding and
//! reusable texture uploads belong to the UI, never the emulation run loop.
// VDP dimensions and image coordinates are at most 2048 pixels. Conversion
// to egui's f32 points is exact; hovered image positions are nonnegative.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
mod decode;
mod export;
mod sms;
use decode::{Name, Sprite};
use egui::{
    Color32, ColorImage, ImageData, Rect, Response, ScrollArea, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2,
};
pub use export::{Action, Export, ExportData, png};
use std::sync::{Arc, Mutex};
use top_host_api::{Probe, SmsVdpDebug, VdpDebug};

const SPRITE_FORMAT: &str = "4bpp tiles in VDP column-major order, 32 bytes per 8×8 tile (interlace: two tiles per cell). No flips. Companion .pal: 16 big-endian CRAM words ($0EEE mask).";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Viewer {
    Palette,
    Tiles,
    Planes,
    Sprites,
    Registers,
}
impl Viewer {
    pub const ALL: [Self; 5] = [
        Self::Palette,
        Self::Tiles,
        Self::Planes,
        Self::Sprites,
        Self::Registers,
    ];
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Palette => "VDP palette",
            Self::Tiles => "VDP VRAM tiles",
            Self::Planes => "VDP planes",
            Self::Sprites => "VDP sprites",
            Self::Registers => "VDP registers and VSRAM",
        }
    }
    #[must_use]
    pub const fn sms_title(self) -> &'static str {
        match self {
            Self::Palette => "VDP palette",
            Self::Tiles => "VDP VRAM patterns",
            Self::Planes => "VDP name table",
            Self::Sprites => "VDP sprites",
            Self::Registers => "VDP registers",
        }
    }
    const fn index(self) -> usize {
        self as usize
    }
}

/// Shared, reusable transfer storage. The mutex only covers inspection between
/// runs and a short copy into UI-owned storage. No locks, allocations or
/// observers enter top-core.
#[derive(Clone, Default)]
pub struct Capture(Arc<Mutex<Snapshot>>);
impl PartialEq for Capture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Capture {}
impl Capture {
    pub(crate) fn sample(&self, probe: &dyn Probe) {
        let mut s = self.0.lock().expect("VDP capture");
        s.available = false;
        s.sms = None;
        if let Some(v) = probe.vdp() {
            s.vram.clear();
            s.vram.extend_from_slice(v.vram);
            s.cram.clear();
            s.cram.extend_from_slice(v.cram);
            s.vsram.clear();
            s.vsram.extend_from_slice(v.vsram);
            s.registers = v.registers;
            s.sat = *v.sat_cache;
            s.raster = v.raster;
            s.line = v.sprite_line;
            s.selected.clear();
            s.selected.extend_from_slice(v.sprite_selected);
            s.masked = v.sprite_masked;
            s.flags = v.sprite_flags;
            s.locks = probe.vdp_palette_locks();
            s.available = true;
        }
        if let Some(v) = probe.sms_vdp() {
            s.vram.clear();
            s.vram.extend_from_slice(v.vram);
            s.cram.clear();
            s.cram.extend_from_slice(v.cram);
            s.sms = Some(SmsVdpDebug {
                vram: &[],
                cram: &[],
                ..v
            });
            s.locks = probe.vdp_palette_locks();
            s.available = true;
        }
        s.revision = s.revision.wrapping_add(1);
    }
}
struct Snapshot {
    locks: [Option<u16>; 64],
    sms: Option<SmsVdpDebug<'static>>,
    available: bool,
    revision: u64,
    vram: Vec<u8>,
    cram: Vec<u8>,
    vsram: Vec<u8>,
    registers: [u8; 24],
    sat: [[u8; 4]; 80],
    raster: [u16; 2],
    line: u16,
    selected: Vec<u8>,
    masked: bool,
    flags: u8,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            locks: [None; 64],
            sms: None,
            available: false,
            revision: 0,
            vram: Vec::new(),
            cram: Vec::new(),
            vsram: Vec::new(),
            registers: [0; 24],
            sat: [[0; 4]; 80],
            raster: [0; 2],
            line: 0,
            selected: Vec::new(),
            masked: false,
            flags: 0,
        }
    }
}
impl Snapshot {
    fn copy_from(&mut self, source: &Self) {
        self.vram.clone_from(&source.vram);
        self.cram.clone_from(&source.cram);
        self.vsram.clone_from(&source.vsram);
        self.selected.clone_from(&source.selected);
        self.locks = source.locks;
        self.sms = source.sms;
        self.available = source.available;
        self.revision = source.revision;
        self.registers = source.registers;
        self.sat = source.sat;
        self.raster = source.raster;
        self.line = source.line;
        self.masked = source.masked;
        self.flags = source.flags;
    }
    fn view(&self) -> VdpDebug<'_> {
        VdpDebug {
            vram: &self.vram,
            cram: &self.cram,
            vsram: &self.vsram,
            registers: self.registers,
            sat_cache: &self.sat,
            raster: self.raster,
            sprite_line: self.line,
            sprite_selected: &self.selected,
            sprite_masked: self.masked,
            sprite_flags: self.flags,
        }
    }
}

#[derive(Default)]
struct Canvas {
    image: Option<Arc<ColorImage>>,
    texture: Option<TextureHandle>,
    invalid: bool,
}
impl Canvas {
    #[allow(clippy::too_many_arguments)] // A reusable image, its geometry and its decoder.
    fn show(
        &mut self,
        ui: &mut Ui,
        title: &'static str,
        size: [usize; 2],
        zoom: f32,
        dirty: bool,
        paint: impl FnOnce(&mut [Color32]),
    ) -> Response {
        if self.image.as_ref().is_none_or(|image| image.size != size) {
            self.image = Some(Arc::new(ColorImage::filled(size, Color32::TRANSPARENT)));
            self.texture = None;
        }
        if dirty || self.invalid || self.texture.is_none() {
            self.invalid = false;
            let image = self.image.as_mut().expect("image storage");
            paint(&mut Arc::make_mut(image).pixels);
            let data = ImageData::Color(Arc::clone(image));
            if let Some(texture) = &mut self.texture {
                texture.set(data, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(title, data, TextureOptions::NEAREST));
            }
        }
        let size = Vec2::new(size[0] as f32, size[1] as f32) * zoom;
        ui.add(
            egui::Image::new((self.texture.as_ref().expect("texture").id(), size))
                .sense(Sense::click())
                .alt_text(title),
        )
    }
}

#[derive(Clone, Copy)]
struct PalettePicker {
    index: usize,
    channels: [u8; 3],
    original: u16,
    format: PaletteFormat,
    locked: bool,
    swatch: Rect,
    size: Vec2,
}

/// Prefer below/right; use another side when the host window has less room.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteFormat {
    Md,
    Sms,
    Gg,
}

impl PaletteFormat {
    const fn max(self) -> u8 {
        match self {
            Self::Md => 7,
            Self::Sms => 3,
            Self::Gg => 15,
        }
    }
    fn channels(self, word: u16) -> [u8; 3] {
        match self {
            Self::Md => decode::channels(word),
            Self::Sms => [0, 2, 4].map(|shift| ((word >> shift) & 3) as u8),
            Self::Gg => [0, 4, 8].map(|shift| ((word >> shift) & 15) as u8),
        }
    }
    fn encode(self, channels: [u8; 3]) -> u16 {
        let [r, g, b] = channels.map(u16::from);
        match self {
            Self::Md => decode::encode(channels),
            Self::Sms => r | g << 2 | b << 4,
            Self::Gg => r | g << 4 | b << 8,
        }
    }
    fn rgb(self, word: u16) -> [u8; 3] {
        match self {
            Self::Md => decode::rgb(word, 0),
            Self::Sms | Self::Gg => self.channels(word).map(|c| c * (255 / self.max())),
        }
    }
}

fn picker_position(swatch: Rect, size: Vec2, bounds: Rect) -> egui::Pos2 {
    let max = bounds.max - size.min(bounds.size());
    let clamp = |p: egui::Pos2| p.clamp(bounds.min, max);
    let below = swatch.bottom() + 8.;
    let right = swatch.right() + 8.;
    let above = swatch.top() - size.y - 8.;
    let left = swatch.left() - size.x - 8.;
    let candidates = [
        egui::pos2(right, below),
        egui::pos2(right, above),
        egui::pos2(right, swatch.top()),
        egui::pos2(left, swatch.top()),
        egui::pos2(swatch.left(), below),
        egui::pos2(swatch.left(), above),
    ];
    candidates
        .into_iter()
        .map(clamp)
        .find(|pos| !Rect::from_min_size(*pos, size).intersects(swatch))
        .unwrap_or_else(|| clamp(egui::pos2(right, below)))
}

#[allow(clippy::struct_excessive_bools)] // Independent viewer options and session status.
pub struct Viewers {
    open: [bool; 5],
    capture: Capture,
    snapshot: Snapshot,
    revision: u64,
    zoom: f32,
    grid: bool,
    palette: usize,
    priority: u8,
    tile_palette: bool,
    selected: usize,
    plane: usize,
    sprite_layer: bool,
    canvases: [Canvas; 6],
    picker: Option<PalettePicker>,
    pick_screen: bool,
    run_ahead_depth: u8,
    capture_ready: bool,
    preview: [Option<u16>; 64],
    debug_modified: bool,
    paused: bool,
    actions: Vec<Action>,
}
impl Default for Viewers {
    fn default() -> Self {
        Self {
            open: [false; 5],
            capture: Capture::default(),
            snapshot: Snapshot::default(),
            revision: 0,
            zoom: 2.,
            grid: false,
            palette: 0,
            priority: 0,
            tile_palette: true,
            selected: 0,
            plane: 0,
            sprite_layer: false,
            picker: None,
            pick_screen: true,
            run_ahead_depth: 0,
            capture_ready: false,
            preview: [None; 64],
            debug_modified: false,
            paused: false,
            actions: Vec::new(),
            canvases: std::array::from_fn(|_| Canvas::default()),
        }
    }
}
impl Viewers {
    pub fn set_status(&mut self, modified: bool, paused: bool, _field_boundary: bool) {
        self.debug_modified = modified;
        self.paused = paused;
        if !paused {
            self.clear_preview();
        }
    }
    #[must_use]
    pub fn palette_open(&self) -> bool {
        self.open[Viewer::Palette.index()]
    }
    #[must_use]
    pub fn picking_screen(&self) -> bool {
        self.palette_open() && self.pick_screen
    }
    pub fn set_run_ahead_depth(&mut self, depth: u8) {
        self.run_ahead_depth = depth;
    }
    pub fn set_capture_ready(&mut self, ready: bool) {
        self.capture_ready = ready;
    }
    pub fn clear_preview(&mut self) {
        self.preview.fill(None);
    }

    /// Run after the shell, before viewer windows, so a pick can open its editor this pass.
    pub fn pick_picture(
        &mut self,
        ui: &Ui,
        picture: Option<(top_gfx::Rect, top_gfx::Rotation)>,
        pixels: Option<&top_host_api::PalettePixels>,
        enabled: bool,
    ) {
        if !self.picking_screen() || !enabled || crate::blocks_game_input(ui) {
            return;
        }
        let Some(((picture, rotation), pixels)) = picture.zip(pixels) else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let response = ui.interact(
            Rect::from_min_size(
                egui::pos2(picture.x as f32 / ppp, picture.y as f32 / ppp),
                Vec2::new(picture.width as f32 / ppp, picture.height as f32 / ppp),
            ),
            egui::Id::unique("palette game picture"),
            Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, "Game picture palette picker")
        });
        let sample = |point: egui::Pos2| {
            if crate::game_pointer_blocked(ui, [point.x, point.y]) {
                return None;
            }
            let ppp = ui.ctx().pixels_per_point();
            let physical = [(point.x * ppp).round(), (point.y * ppp).round()].map(f64::from);
            let [x, y] =
                top_gfx::picture_pixel(physical, picture, rotation, [pixels.width, pixels.height])?;
            pixels.at(x, y)
        };
        if let Some(pixel) = ui.input(|i| i.pointer.hover_pos()).and_then(sample) {
            let word = self.preview[usize::from(pixel.index)].unwrap_or_else(|| {
                decode::be_word(&self.snapshot.cram, usize::from(pixel.index) * 2)
            });
            let mut label = format!(
                "Line {} · entry {} · ${word:03X}",
                pixel.index / 16,
                pixel.index % 16
            );
            if pixel.gain == 1 {
                label.push_str(" (shadow)");
            }
            if pixel.gain == 2 {
                label.push_str(" (highlight)");
            }
            if pixel.backdrop {
                label.push_str(" (backdrop)");
            }
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                response.id,
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(label);
            });
        }
        let presses: Vec<_> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|event| {
                    if let egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } = event
                    {
                        Some(*pos)
                    } else {
                        None
                    }
                })
                .collect()
        });
        let selected = presses.into_iter().find_map(sample);
        if let Some(pixel) = selected {
            let index = usize::from(pixel.index);
            let frozen = decode::be_word(&self.snapshot.cram, index * 2);
            self.open_palette_entry(
                index,
                frozen,
                self.snapshot.locks[index].is_some(),
                Rect::NOTHING,
            );
        }
    }

    fn open_palette_entry(&mut self, index: usize, frozen: u16, locked: bool, swatch: Rect) {
        self.open_colour(index, frozen & 0xeee, locked, swatch, PaletteFormat::Md);
    }

    fn open_colour(
        &mut self,
        index: usize,
        frozen: u16,
        locked: bool,
        swatch: Rect,
        format: PaletteFormat,
    ) {
        // Previews match queued edits and remain visible across entry switches.
        // Revert always returns this entry to the captured core word.
        let shown = self.preview[index].unwrap_or(frozen);
        self.picker = Some(PalettePicker {
            index,
            channels: format.channels(shown),
            original: frozen,
            format,
            locked,
            swatch,
            size: Vec2::new(240., 260.),
        });
    }

    /// Make a host-only frozen-frame preview; core frame bytes stay untouched.
    #[must_use]
    pub fn preview_frame(
        &self,
        frame: top_host_api::FrameRef<'_>,
        pixels: Option<&top_host_api::PalettePixels>,
    ) -> Option<top_gfx::OwnedFrame> {
        if !self.paused || !self.palette_open() || self.preview.iter().all(Option::is_none) {
            return None;
        }
        let pixels = pixels?;
        if [pixels.width, pixels.height] != [frame.width, frame.height]
            || frame
                .field
                .is_none_or(|f| f.index != pixels.field.index || f.end != pixels.field.end)
            || frame.format != top_host_api::PixelFormat::Xrgb8888
        {
            return None;
        }
        let mut bytes = frame.pixels.to_vec();
        for y in 0..frame.height {
            for x in 0..frame.width {
                if let Some(pixel) = pixels.at(x, y)
                    && let Some(word) = self.preview[usize::from(pixel.index)]
                {
                    let [r, g, b] = decode::rgb(word, usize::from(pixel.gain));
                    let at = (y * frame.pitch + x * 4) as usize;
                    bytes[at..at + 4]
                        .copy_from_slice(&u32::from_be_bytes([0, r, g, b]).to_ne_bytes());
                }
            }
        }
        Some(
            top_host_api::FrameRef {
                pixels: &bytes,
                ..frame
            }
            .into(),
        )
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    pub fn open(&mut self, viewer: Viewer) {
        self.open[viewer.index()] = true;
        self.revision = u64::MAX;
    }
    #[must_use]
    pub fn any_open(&self) -> bool {
        self.open.iter().any(|open| *open)
    }
    #[must_use]
    pub fn capture(&self) -> Capture {
        self.capture.clone()
    }
    pub fn close_all(&mut self) {
        *self = Self::default();
    }
    /// Re-upload retained images after the painter loses its managed textures.
    pub fn reset_device(&mut self) {
        self.invalidate();
    }
    /// Paint the open viewers from the last completed capture.
    /// # Panics
    /// If a prior capture panicked while holding the snapshot lock.
    pub fn show(&mut self, ui: &mut Ui) {
        if !self.any_open() {
            return;
        }
        let shared = Arc::clone(&self.capture.0);
        let mut snapshot = std::mem::take(&mut self.snapshot);
        {
            let captured = shared.lock().expect("VDP snapshot");
            if captured.revision != snapshot.revision {
                snapshot.copy_from(&captured);
            }
        } // Release before any egui layout, decoding or texture upload.

        let dirty = self.revision != snapshot.revision;
        if dirty {
            self.invalidate();
        }
        for viewer in Viewer::ALL {
            if !self.open[viewer.index()] {
                continue;
            }
            let mut open = true;
            egui::Window::new(if snapshot.sms.is_some() { viewer.sms_title() } else { viewer.title() }).id(egui::Id::unique(("vdp viewer window", viewer.index()))).open(&mut open).default_pos([96.,108.]).fade_in(false).fade_out(false).default_size(if viewer == Viewer::Sprites {[920.,560.]} else {[720.,560.]}).max_width((ui.ctx().content_rect().width()-24.).max(200.)).show(ui.ctx(),|ui| {
                if !snapshot.available {ui.label("Waiting for a VDP snapshot."); return;}
                if let Some(meta) = snapshot.sms {
                    let v = SmsVdpDebug { vram: &snapshot.vram, cram: &snapshot.cram, ..meta };
                    self.show_sms(ui, viewer, v, &snapshot.locks, dirty);
                    return;
                }
                let v = snapshot.view();
                ui.label(format!("VDP snapshot · raster H={} V={}",v.raster[0],v.raster[1]));
                ui.small("Running: sampled between fields. Paused or stepping: the current debugger cut.");
                if self.debug_modified { ui.small("Debug-modified session"); }
                if v.registers[1] & 4 == 0 {ui.label("Mode 5 is disabled; these are Mode 5 interpretations of raw storage.");}
                if decode::wide(v) {ui.small("128 KiB address mode · Model 1 fitted RAM is 64 KiB; logical fetches show its aliasing. Raw tile bank 1 is unfitted.");}
                match viewer {
                    Viewer::Palette => self.palette_ui(ui,v, &snapshot.locks),
                    Viewer::Tiles => self.tiles(ui,v,dirty),
                    Viewer::Planes => self.planes(ui,v,dirty),
                    Viewer::Sprites => self.sprites(ui,v,dirty),
                    Viewer::Registers => Self::registers(ui,v),
                }
            });
            self.open[viewer.index()] = open;
        }
        if self.open[Viewer::Palette.index()] {
            self.palette_picker(ui);
        } else {
            self.picker = None;
            self.clear_preview();
        }
        self.revision = snapshot.revision;
        self.snapshot = snapshot;
    }
    fn controls(&mut self, ui: &mut Ui, tile_options: bool) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            if tile_options {
                ui.label("Palette line");
                for i in 0..4 {
                    let response = ui.selectable_value(&mut self.palette, i, i.to_string());
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            self.palette == i,
                            format!("Palette line {i}"),
                        )
                    });
                    changed |= response.changed();
                }
            }
            changed |= ui
                .add(egui::Slider::new(&mut self.zoom, 1.0..=6.0).text("Zoom"))
                .changed();
            if tile_options {
                changed |= ui.checkbox(&mut self.grid, "Grid").changed();
            }
        });
        if changed {
            self.invalidate();
        }
        changed
    }
    fn invalidate(&mut self) {
        for canvas in &mut self.canvases {
            canvas.invalid = true;
        }
    }
    fn palette_ui(&mut self, ui: &mut Ui, v: VdpDebug<'_>, locks: &[Option<u16>; 64]) {
        ui.checkbox(&mut self.pick_screen, "Pick from screen");
        if self.run_ahead_depth > 0 {
            ui.small("Run-ahead paused while palette is open");
        }
        if !self.capture_ready && self.paused {
            ui.small("Step once to capture");
        }
        if ui
            .button("Reset edits")
            .on_hover_text("Clear all locks. Colours are not restored; the game can rewrite them.")
            .clicked()
        {
            self.actions.push(Action::ResetPaletteLocks);
            if let Some(picker) = &mut self.picker {
                picker.locked = false;
            }
        }

        egui::Grid::new("palette swatches")
            .spacing([3., 6.])
            .show(ui, |ui| {
                for line in 0..4 {
                    ui.label(format!("Line {line}"));
                    for color in 0..16 {
                        let index = line * 16 + color;
                        let word = self.preview[index].unwrap_or_else(|| decode::be_word(v.cram, index * 2));
                        let normal = decode::rgb(word, 0);
                        let packed =
                            ((word >> 1) & 7) | ((word >> 2) & 0x38) | ((word >> 3) & 0x1c0);
                        let fill = Color32::from_rgb(normal[0],normal[1],normal[2]);
                        let response = palette_swatch(ui, color, locks[index].is_some(), fill);
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true,
                            format!("CRAM ${index:02X}, word ${word:04X}, raw 9-bit ${packed:03X}, RGB {normal:?}, shadow {:?}, highlight {:?}",decode::rgb(word,1),decode::rgb(word,2))));
                        export::menu(&response, || export::palette_image(v), "palette",
                            Some(("64 big-endian CRAM words ($0EEE mask), 128 bytes.", &|| ExportData::Original { bytes: export::palette(v,None), palette: None })),
                            &mut self.actions);
                        if response.clicked() {
                            self.open_palette_entry(index, decode::be_word(v.cram, index * 2), locks[index].is_some(), response.rect);
                        }
                        if let Some(picker) = &mut self.picker && picker.index == index {
                            picker.swatch = response.rect;
                        }
                        response.on_hover_ui(|ui| {
                            ui.label(format!("CRAM ${index:02X} · line {line}, colour {color}"));
                            ui.monospace(format!("Word ${word:04X} · raw 9-bit ${packed:03X}"));
                            for (gain, label) in
                                ["Normal", "Shadow", "Highlight"].into_iter().enumerate()
                            {
                                let rgb = decode::rgb(word, gain);
                                ui.horizontal(|ui| {
                                    let (rect,_) = ui.allocate_exact_size(Vec2::splat(16.),Sense::hover());
                                    ui.painter().rect_filled(rect,2.,Color32::from_rgb(rgb[0],rgb[1],rgb[2]));
                                    ui.monospace(format!("{label}: RGB {rgb:?}"));
                                });
                            }
                        });
                    }
                    ui.end_row();
                }
            });
        ui.small("* Locked · Colour 0 is transparent in tiles and sprites, opaque in the backdrop. RGB uses the measured Mode 5 DAC profile.");
        if self.paused && self.capture_ready && self.preview.iter().any(Option::is_some) {
            ui.small("Preview · edited entries stay visible until Continue or Step.");
        }
    }
    #[must_use]
    pub fn editing_palette(&self) -> bool {
        self.picker.is_some()
    }

    fn palette_picker(&mut self, ui: &Ui) {
        let Some(mut picker) = self.picker else {
            return;
        };
        let id = egui::Id::unique("CRAM picker");
        let bounds = ui.ctx().content_rect().shrink(8.);
        let pos = picker_position(picker.swatch, picker.size, bounds);
        let modal = egui::Modal::new(id)
            .area(
                egui::Modal::default_area(id)
                    .fade_in(false)
                    .anchor(egui::Align2::LEFT_TOP, pos - bounds.min)
                    .constrain_to(bounds),
            )
            .show(ui.ctx(), |ui| {
                ui.set_min_width(240.);
                ui.ctx().accesskit_node_builder(id, |node| {
                    node.set_label(format!("Edit CRAM ${:02X}", picker.index));
                    node.set_modal();
                });
                ui.heading(format!("Edit CRAM ${:02X}", picker.index));
                let mut changed = false;
                let mut reverted = false;
                for (channel, label) in picker.channels.iter_mut().zip(["R", "G", "B"]) {
                    let response =
                        ui.add(egui::Slider::new(channel, 0..=picker.format.max()).text(label));
                    changed |= response.changed();
                    response
                        .widget_info(|| egui::WidgetInfo::slider(true, f64::from(*channel), label));
                }
                let word = picker.format.encode(picker.channels);
                let rgb = picker.format.rgb(word);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(120., 32.), Sense::hover());
                ui.painter()
                    .rect_filled(rect, 2., Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                ui.monospace(format!("${word:04X} · RGB {rgb:?}"));
                changed |= ui
                    .checkbox(&mut picker.locked, "Lock")
                    .on_hover_text(
                        "Reapply the live colour after every field. Locks stay in this session.",
                    )
                    .changed();
                let done = ui
                    .horizontal(|ui| {
                        if ui
                            .button("Revert")
                            .on_hover_text(
                                "Restore the opening colour and clear this entry's lock.",
                            )
                            .clicked()
                        {
                            reverted = true;
                            picker.channels = picker.format.channels(picker.original);
                            picker.locked = false;
                            changed = true;
                        }
                        ui.button("Done").clicked()
                    })
                    .inner;
                if changed {
                    if self.paused {
                        self.preview[picker.index] =
                            (!reverted).then_some(picker.format.encode(picker.channels));
                    }
                    self.actions.push(Action::SetPalette {
                        index: picker.index as u8,
                        word: picker.format.encode(picker.channels),
                        locked: picker.locked,
                    });
                }
                if self.paused && picker.format != PaletteFormat::Md {
                    ui.small("Colour edits apply when emulation advances.");
                } else if self.paused {
                    ui.small(if !self.capture_ready {
                        "Step once to capture"
                    } else if self.preview.iter().any(Option::is_some) {
                        "Preview · core write pending until the next field."
                    } else {
                        "Paused · changes preview on the game picture."
                    });
                }
                done
            });
        picker.size = modal.response.rect.size();
        self.picker = (!modal.inner && !modal.should_close()).then_some(picker);
    }
    fn tiles(&mut self, ui: &mut Ui, v: VdpDebug<'_>, dirty: bool) {
        let changed = self.controls(ui, true);
        ui.small("Raw physical tiles · 8×8 pixels / 32 bytes each, independent of interlace. Coloured outlines mark table storage.");
        let count = if decode::wide(v) { 4096 } else { 2048 };
        let size = [32 * 8, count / 32 * 8];
        for (i, label) in ["Plane A", "Plane B", "Window", "Sprite table", "H-scroll"]
            .into_iter()
            .enumerate()
        {
            ui.colored_label(
                [
                    Color32::LIGHT_GREEN,
                    Color32::LIGHT_BLUE,
                    Color32::YELLOW,
                    Color32::LIGHT_RED,
                    Color32::LIGHT_GRAY,
                ][i],
                format!(
                    "{label}: ${:05X} + ${:X} bytes",
                    decode::base(v, i),
                    table_length(v, i)
                ),
            );
        }
        ScrollArea::both().id_salt("tile scroll").show(ui, |ui| {
            let palette = self.palette;
            let response = self.canvases[0].show(
                ui,
                "VRAM tiles",
                size,
                self.zoom,
                dirty || changed,
                |pixels| {
                    for tile in 0..count {
                        for y in 0..8 {
                            for x in 0..8 {
                                let address = tile * 32 + y * 4 + x / 2;
                                let byte = v.vram.get(address ^ 1).copied();
                                let color = byte.map_or(Color32::from_gray(28), |b| {
                                    let nibble = if x % 2 == 0 { b >> 4 } else { b & 15 };
                                    color(v, palette, usize::from(nibble))
                                });
                                pixels[(tile / 32 * 8 + y) * size[0] + tile % 32 * 8 + x] = color;
                            }
                        }
                    }
                },
            );
            let image = Arc::clone(self.canvases[0].image.as_ref().expect("tile image"));
            export::menu(&response, || Arc::clone(&image), "tiles", Some(("Physical VRAM range, guest byte order, 4bpp / 32 bytes per tile. Unfitted RAM is omitted.", &|| ExportData::Original { bytes: v.vram.as_chunks::<2>().0.iter().flat_map(|b| [b[1],b[0]]).collect(), palette: None })), &mut self.actions);
            if self.grid {
                draw_grid(ui, &response, size, [8, 8], self.zoom);
            }
            let colors = [
                Color32::LIGHT_GREEN,
                Color32::LIGHT_BLUE,
                Color32::YELLOW,
                Color32::LIGHT_RED,
                Color32::LIGHT_GRAY,
            ];
            for (table, tint) in colors.into_iter().enumerate() {
                let length = table_length(v, table);
                let start = decode::base(v, table);
                let mut used = [false; 4096];
                for offset in (0..length).step_by(2) {
                    used[decode::physical_address(v, start + offset) / 32] = true;
                }
                for (tile, used) in used[..count].iter().enumerate() {
                    if *used {
                        outline(
                            ui,
                            &response,
                            [((tile % 32) * 8) as f32, ((tile / 32) * 8) as f32],
                            [8., 8.],
                            self.zoom,
                            tint,
                        );
                    }
                }
            }
            if let Some([x, y]) = hover_pixel(&response, self.zoom) {
                let tile = y / 8 * 32 + x / 8;
                response.on_hover_ui(|ui| tile_details(ui, v, tile));
            }
        });
    }

    fn planes(&mut self, ui: &mut Ui, view: VdpDebug<'_>, dirty: bool) {
        let mut changed = self.controls(ui, true);
        ui.horizontal(|ui| {
            for (mode, label) in ["All priorities", "Priority only", "No priority"]
                .into_iter()
                .enumerate()
            {
                changed |= ui
                    .selectable_value(&mut self.priority, mode as u8, label)
                    .changed();
            }
            changed |= ui
                .checkbox(&mut self.tile_palette, "Per-tile palette")
                .changed();
        });
        ui.horizontal(|ui| {
            for (index, title) in ["Plane A", "Plane B", "Window"].into_iter().enumerate() {
                changed |= ui.selectable_value(&mut self.plane, index, title).changed();
            }
        });
        if changed {
            self.invalidate();
        }
        if view.registers[11] & 7 != 0 {
            ui.small(
                "Per-line / per-cell scrolling: viewport outlines use line 0 and column 0 only.",
            );
        }
        ScrollArea::both().id_salt("plane scroll").show(ui,|ui| {
            for plane in [self.plane] {
                let title = ["Plane A","Plane B","Window"][plane];
                ui.heading(title);
                let Some([width,height]) = decode::dimensions(view,plane) else {ui.label("Unsupported plane-size code; dimensions are unknown.");continue;};
                let th = decode::height(view); let size = [width*8,height*th];
                let palette = self.palette; let per_tile = self.tile_palette; let priority = self.priority;
                let response = self.canvases[plane+1].show(ui,title,size,self.zoom,dirty || changed,|pixels| {
                    for cell in 0..width*height {
                        let name = decode::name(view,plane,cell);
                        let enabled = priority == 0 || (priority == 1) == name.priority;
                        for y in 0..th {for x in 0..8 {
                            let pixel = if enabled {decode::tile_pixel(view,name,decode::pattern_bank(view,plane),x,y)} else {0};
                            pixels[(cell/width*th+y)*size[0]+cell%width*8+x] = color(view,if per_tile {name.palette} else {palette},usize::from(pixel));
                        }}
                    }
                });
                let image = Arc::clone(self.canvases[plane+1].image.as_ref().expect("plane image"));
                export::menu(&response, || Arc::clone(&image), title, None, &mut self.actions);
                if self.grid {draw_grid(ui,&response,size,[8,th],self.zoom);}
                let screen = decode::screen(view);
                let scroll = if plane == 2 {[0,0]} else {
                    let hs = usize::from(decode::word(view,decode::base(view,4)+plane*2) & 1023);
                    let vs = usize::from(decode::be_word(view.vsram,plane*2) & 1023);
                    [(size[0] - hs % size[0]) % size[0],vs % size[1]]
                };
                wrapped_outline(ui,&response,size,scroll,screen,self.zoom,Color32::WHITE);
                // The window occupies the union of a horizontal and vertical region.
                if plane != 1 {
                    for region in window_regions(view) {
                        let origin = [scroll[0]+region[0],scroll[1]+region[1]];
                        wrapped_outline(ui,&response,size,origin,[region[2],region[3]],self.zoom,Color32::YELLOW);
                    }
                }
                if let Some([x,y]) = hover_pixel(&response,self.zoom) {
                    let cell = y/th*width+x/8; let name = decode::name(view,plane,cell);
                    response.on_hover_text(format!("Cell ({},{}) · VRAM ${:05X}\n{}",x/8,y/th,decode::base(view,plane)+cell*2,name_text(name)));
                }
                ui.small(format!("{width}×{height} cells · white: viewport · yellow: window replacement region · wraps at plane edges"));
            }
        });
    }
    fn sprites(&mut self, ui: &mut Ui, v: VdpDebug<'_>, dirty: bool) {
        let changed = if self.sprite_layer {
            self.controls(ui, false)
        } else {
            false
        };
        let (order, chain, count) = decode::sprite_order(v);
        ui.label(format!(
            "{count} entries · {chain} on link chain · cached Y/size/link, live VRAM attributes/X"
        ));
        ui.label(format!("Core pipeline line {}: selected {:?} · masking {} · sticky overflow {} · sticky collision {}",v.sprite_line,v.sprite_selected,v.sprite_masked,v.sprite_flags&0x40!=0,v.sprite_flags&0x20!=0));
        ui.small("Flags describe the sampled pipeline, not each row or a whole-frame overflow analysis. Chain entries are marked ●; cycles and invalid links stop traversal.");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.sprite_layer, false, "Sprite table");
            ui.selectable_value(&mut self.sprite_layer, true, "Sprite layer");
        });
        if self.sprite_layer {
            self.sprite_layer_ui(ui, v, dirty || changed, &order[..chain]);
        } else {
            self.sprite_table_ui(ui, v, dirty || changed, &order[..count], chain);
        }
    }
    fn sprite_table_ui(
        &mut self,
        ui: &mut Ui,
        v: VdpDebug<'_>,
        dirty: bool,
        order: &[usize],
        chain: usize,
    ) {
        self.sprite_columns(
            ui,
            |this, ui, height| this.sprite_entries(ui, v, order, chain, height),
            |this, ui| this.sprite_preview(ui, v, dirty),
        );
    }

    fn sprite_columns(
        &mut self,
        ui: &mut Ui,
        entries: impl FnOnce(&mut Self, &mut Ui, f32),
        preview: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let height = ui.available_height().max(180.);
        if ui.available_width() >= 700. {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(490., height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| entries(self, ui, height),
                );
                ui.separator();
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| preview(self, ui),
                );
            });
        } else {
            entries(self, ui, (height * 0.55).max(100.));
            preview(self, ui);
        }
    }
    fn sprite_entries(
        &mut self,
        ui: &mut Ui,
        v: VdpDebug<'_>,
        order: &[usize],
        chain: usize,
        height: f32,
    ) {
        ScrollArea::both()
            .id_salt("sprite entries")
            .max_height(height)
            .show(ui, |ui| {
                egui::Grid::new("sprite attributes")
                    .striped(true)
                    .show(ui, |ui| {
                        for title in [
                            "Sprite", "Position", "Cells", "Link", "Tile", "Palette", "Priority",
                            "Flips",
                        ] {
                            ui.strong(title);
                        }
                        ui.end_row();
                        for (position, index) in order.iter().copied().enumerate() {
                            let sprite = decode::sprite(v, index);
                            let linked = position < chain;
                            let label = format!("{} #{index:02}", if linked { "●" } else { "○" });
                            let tint = if linked {
                                ui.visuals().hyperlink_color
                            } else {
                                ui.visuals().weak_text_color()
                            };
                            let response = ui
                                .selectable_value(
                                    &mut self.selected,
                                    index,
                                    egui::RichText::new(label).color(tint),
                                )
                                .on_hover_text(name_text(sprite.name));
                            if response.changed() {
                                self.canvases[5].invalid = true;
                            }
                            export::menu(
                                &response,
                                || export::sprite_image(v, index),
                                &format!("sprite-{index:02}"),
                                Some((SPRITE_FORMAT, &|| export::sprite_raw(v, index))),
                                &mut self.actions,
                            );
                            ui.monospace(format!(
                                "{}, {}",
                                sprite.x as i32 - 128,
                                sprite.y as i32 - (128 * decode::height(v) / 8) as i32
                            ));
                            ui.monospace(format!("{}×{}", sprite.width, sprite.height));
                            ui.monospace(format!("{:02}", sprite.link));
                            ui.monospace(format!("${:03X}", sprite.name.tile));
                            ui.monospace(sprite.name.palette.to_string());
                            ui.label(if sprite.name.priority { "High" } else { "Low" });
                            ui.monospace(format!(
                                "{}{}",
                                if sprite.name.flip_x { "X" } else { "·" },
                                if sprite.name.flip_y { "Y" } else { "·" }
                            ));
                            ui.end_row();
                        }
                    });
            });
    }
    fn sprite_preview(&mut self, ui: &mut Ui, v: VdpDebug<'_>, dirty: bool) {
        self.selected = self.selected.min(if decode::h40(v) { 79 } else { 63 });
        let sprite = decode::sprite(v, self.selected);
        let th = decode::height(v);
        ui.label(format!(
            "Selected sprite #{} · {}×{} pixels",
            self.selected,
            sprite.width * 8,
            sprite.height * th
        ));
        let size = [sprite.width * 8, sprite.height * th];
        let fit = (ui.available_width() / size[0] as f32)
            .min(ui.available_height() / size[1] as f32)
            .floor()
            .max(1.);
        let response = self.canvases[5].show(ui, "Selected sprite", size, fit, dirty, |pixels| {
            for y in 0..sprite.height * th {
                for x in 0..sprite.width * 8 {
                    pixels[y * sprite.width * 8 + x] = color(
                        v,
                        sprite.name.palette,
                        usize::from(decode::sprite_pixel(v, sprite, x, y)),
                    );
                }
            }
        });
        export::menu(
            &response,
            || export::sprite_image(v, self.selected),
            &format!("sprite-{:02}", self.selected),
            Some((SPRITE_FORMAT, &|| export::sprite_raw(v, self.selected))),
            &mut self.actions,
        );
    }
    fn sprite_layer_ui(&mut self, ui: &mut Ui, v: VdpDebug<'_>, dirty: bool, order: &[usize]) {
        let sprite = decode::sprite(v, self.selected.min(if decode::h40(v) { 79 } else { 63 }));
        let th = decode::height(v);
        ui.heading("Sprite layer");
        ui.small("Unclipped link-chain preview; earlier sprites win overlapping opaque pixels. Scanline caps and masking are reported above, not applied to this overview.");
        let size = [512, 512 * th / 8];
        ScrollArea::both()
            .id_salt("sprite layer scroll")
            .show(ui, |ui| {
                let response =
                    self.canvases[4].show(ui, "Sprite plane", size, self.zoom, dirty, |pixels| {
                        pixels.fill(Color32::TRANSPARENT);
                        for index in order.iter().rev().copied() {
                            let s = decode::sprite(v, index);
                            paint_sprite(v, s, size, pixels);
                        }
                    });
                let image =
                    Arc::clone(self.canvases[4].image.as_ref().expect("sprite layer image"));
                export::menu(
                    &response,
                    || Arc::clone(&image),
                    "sprite-layer",
                    None,
                    &mut self.actions,
                );
                let screen = decode::screen(v);
                outline(
                    ui,
                    &response,
                    [128., (128 * th / 8) as f32],
                    [screen[0] as f32, screen[1] as f32],
                    self.zoom,
                    Color32::WHITE,
                );
                outline(
                    ui,
                    &response,
                    [sprite.x as f32, sprite.y as f32],
                    [(sprite.width * 8) as f32, (sprite.height * th) as f32],
                    self.zoom,
                    Color32::YELLOW,
                );
            });
    }
    fn registers(ui: &mut Ui, v: VdpDebug<'_>) {
        let r = v.registers;
        ScrollArea::vertical().show(ui,|ui| {
            ui.monospace(format!("Mode {} · display {} · {} · {} lines · interlace {} · shadow/highlight {}",if r[1]&4!=0 {5} else {4},r[1]&64!=0,if decode::h40(v) {"H40"} else {"H32"},decode::screen(v)[1],(r[12]>>1)&3,r[12]&8!=0));
            ui.monospace(format!("Interrupts H={} V={} external={} · HV latch={} · DMA enabled={}",r[0]&16!=0,r[1]&32!=0,r[11]&8!=0,r[0]&2!=0,r[1]&16!=0));
            ui.monospace(format!("Plane size {:?} · H-scroll mode {} · V-scroll {}",decode::dimensions(v,0),["whole screen", "8-line repeating strips", "per tile row", "per line"][usize::from(r[11]&3)],if r[11]&4!=0 {"per 2 cells"} else {"whole plane"}));
            for (i,label) in ["Plane A","Plane B","Window","Sprite table","H-scroll"].into_iter().enumerate() {ui.monospace(format!("{label:12} ${:05X}",decode::base(v,i)));}
            let length = u32::from(r[19]) | u32::from(r[20]) << 8;
            let source = if r[23]&128==0 {
                (u32::from(r[21]) | u32::from(r[22])<<8 | u32::from(r[23]&0x7f)<<16)<<1
            } else {u32::from(r[21]) | u32::from(r[22])<<8};
            ui.monospace(format!("DMA source ${source:06X} · length {} · type {}",if length==0 {65536} else {length},match r[23]>>6 {0|1=>"68000 → VDP",2=>"fill",_=>"VRAM copy"}));
            ui.monospace(format!("Auto-increment {} bytes · backdrop ${:02X} · pattern banks A=${:05X} B=${:05X} sprite=${:05X}",r[15],r[7]&63,decode::pattern_bank(v,0),decode::pattern_bank(v,1),decode::pattern_bank(v,3)));
            ui.monospace(format!("Window X={} ({}) · Y={} ({})",usize::from(r[17]&31)*16,if r[17]&128!=0 {"right"} else {"left"},usize::from(r[18]&31)*decode::height(v),if r[18]&128!=0 {"below"} else {"above"}));
            ui.separator();
            egui::Grid::new("raw registers").show(ui,|ui| {
                for (i,word) in r.into_iter().enumerate() {ui.monospace(format!("R{i:02X} ${word:02X}"));if i%6==5 {ui.end_row();}}
            });
            ui.heading("VSRAM");
            egui::Grid::new("vsram words").striped(true).show(ui,|ui| {
                ui.label("Column pair");ui.label("Plane A: raw / scroll");ui.label("Plane B: raw / scroll");ui.end_row();
                for pair in 0..v.vsram.len()/4 {
                    ui.label(pair.to_string());
                    for plane in 0..2 {let word=decode::be_word(v.vsram,pair*4+plane*2);ui.monospace(format!("${word:04X} / {}",word&1023));}
                    ui.end_row();
                }
            });
        });
    }
}
pub(crate) fn palette_swatch(ui: &mut Ui, index: usize, locked: bool, fill: Color32) -> Response {
    let label = format!("{index:X}{}", if locked { "*" } else { "" });
    let ink = if crate::theme::contrast(Color32::WHITE, fill) >= 4.5 {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).color(ink))
            .fill(fill)
            .min_size(Vec2::splat(28.)),
    )
}

fn tile_details(ui: &mut Ui, v: VdpDebug<'_>, tile: usize) {
    ui.monospace(format!(
        "Tile ${tile:03X} ({tile}) · VRAM ${:05X}",
        tile * 32
    ));
    if tile * 32 >= v.vram.len() {
        ui.label("Unfitted physical bank.");
    }
    ui.label("Name-table references (cell fetch addresses):");
    let mut references = 0;
    for plane in 0..3 {
        if let Some([w, h]) = decode::dimensions(v, plane) {
            for cell in 0..w * h {
                let n = decode::name(v, plane, cell);
                let address = decode::pattern_address(v, n.tile, decode::pattern_bank(v, plane));
                let matches_tile = (0..decode::height(v) * 4)
                    .step_by(2)
                    .any(|offset| decode::physical_address(v, address + offset) / 32 == tile);
                if matches_tile {
                    references += 1;
                    if references <= 16 {
                        ui.monospace(format!(
                            "{} cell ({},{}) @ ${:05X}",
                            ["A", "B", "Window"][plane],
                            cell % w,
                            cell / w,
                            decode::base(v, plane) + cell * 2
                        ));
                    }
                }
            }
        }
    }
    ui.label(format!(
        "{references} references{}",
        if references > 16 {
            " (first 16 shown)"
        } else {
            ""
        }
    ));
    if decode::wide(v) {
        ui.small("References include the fitted RAM's 128K-mode aliases.");
    }
}

fn color(v: VdpDebug<'_>, palette: usize, index: usize) -> Color32 {
    if index == 0 {
        return Color32::TRANSPARENT;
    }
    let rgb = decode::rgb(decode::be_word(v.cram, (palette * 16 + index) * 2), 0);
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}
fn name_text(n: Name) -> String {
    format!(
        "word ${:04X} · tile ${:03X} · palette {} · priority {} · flip X={} Y={}",
        n.word, n.tile, n.palette, n.priority, n.flip_x, n.flip_y
    )
}
fn table_length(v: VdpDebug<'_>, table: usize) -> usize {
    match table {
        0..=2 => decode::dimensions(v, table).map_or(0, |[w, h]| w * h * 2),
        3 => {
            if decode::h40(v) {
                80 * 8
            } else {
                64 * 8
            }
        }
        _ => match v.registers[11] & 3 {
            0 => 4,
            1 => 32,
            2 => 0x3e4,
            _ => 0x400,
        },
    }
}
pub(crate) fn hover_pixel(response: &Response, zoom: f32) -> Option<[usize; 2]> {
    response
        .hover_pos()
        .and_then(|pos| image_pixel(response.rect, pos, zoom))
}
pub(crate) fn image_pixel(rect: Rect, pos: egui::Pos2, zoom: f32) -> Option<[usize; 2]> {
    if pos.x < rect.left() || pos.y < rect.top() || pos.x >= rect.right() || pos.y >= rect.bottom()
    {
        return None;
    }
    let p = (pos - rect.min) / zoom;
    Some([p.x as usize, p.y as usize])
}
pub(crate) fn outline(
    ui: &Ui,
    response: &Response,
    origin: [f32; 2],
    size: [f32; 2],
    zoom: f32,
    color: Color32,
) {
    if size[0] <= 0. || size[1] <= 0. {
        return;
    }
    let rect = Rect::from_min_size(
        response.rect.min + Vec2::new(origin[0], origin[1]) * zoom,
        Vec2::new(size[0], size[1]) * zoom,
    );
    ui.painter()
        .with_clip_rect(response.rect.intersect(ui.clip_rect()))
        .rect_stroke(rect, 0., Stroke::new(1., color), egui::StrokeKind::Inside);
}
pub(crate) fn wrapped_outline(
    ui: &Ui,
    response: &Response,
    plane: [usize; 2],
    origin: [usize; 2],
    size: [usize; 2],
    zoom: f32,
    color: Color32,
) {
    // Draw translated rectangles, clipping at both sides of each plane seam.
    for dx in -(size[0].div_ceil(plane[0]) as i32)..=0 {
        for dy in -(size[1].div_ceil(plane[1]) as i32)..=0 {
            outline(
                ui,
                response,
                [
                    (origin[0] % plane[0]) as f32 + (dx * plane[0] as i32) as f32,
                    (origin[1] % plane[1]) as f32 + (dy * plane[1] as i32) as f32,
                ],
                [size[0] as f32, size[1] as f32],
                zoom,
                color,
            );
        }
    }
}
pub(crate) fn draw_grid(
    ui: &Ui,
    response: &Response,
    size: [usize; 2],
    cell: [usize; 2],
    zoom: f32,
) {
    let painter = ui
        .painter()
        .with_clip_rect(response.rect.intersect(ui.clip_rect()));
    let stroke = Stroke::new(0.5, ui.visuals().widgets.noninteractive.bg_stroke.color);
    for x in (0..=size[0]).step_by(cell[0]) {
        let x = response.rect.left() + x as f32 * zoom;
        painter.line_segment(
            [
                egui::pos2(x, response.rect.top()),
                egui::pos2(x, response.rect.bottom()),
            ],
            stroke,
        );
    }
    for y in (0..=size[1]).step_by(cell[1]) {
        let y = response.rect.top() + y as f32 * zoom;
        painter.line_segment(
            [
                egui::pos2(response.rect.left(), y),
                egui::pos2(response.rect.right(), y),
            ],
            stroke,
        );
    }
}
fn window_regions(view: VdpDebug<'_>) -> [[usize; 4]; 2] {
    let [width, height] = decode::screen(view);
    let x = (usize::from(view.registers[17] & 31) * 16).min(width);
    let y = (usize::from(view.registers[18] & 31) * decode::height(view)).min(height);
    [
        if view.registers[17] & 128 == 0 {
            [0, 0, x, height]
        } else {
            [x, 0, width - x, height]
        },
        if view.registers[18] & 128 == 0 {
            [0, 0, width, y]
        } else {
            [0, y, width, height - y]
        },
    ]
}
fn paint_sprite(v: VdpDebug<'_>, s: Sprite, size: [usize; 2], pixels: &mut [Color32]) {
    for y in 0..s.height * decode::height(v) {
        for x in 0..s.width * 8 {
            let pixel = decode::sprite_pixel(v, s, x, y);
            if pixel != 0 {
                let px = (s.x + x) % size[0];
                let py = (s.y + y) % size[1];
                pixels[py * size[0] + px] = color(v, s.name.palette, usize::from(pixel));
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/vdp.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiBridge, UiInput};

    #[test]
    fn captures_and_texture_updates_reuse_their_storage() {
        let probe = fixture::Synthetic::default();
        let mut viewers = Viewers::default();
        viewers.open(Viewer::Tiles);
        let capture = viewers.capture();
        let mut bridge = UiBridge::default();
        let mut previous = None;
        for frame in 0..3 {
            capture.sample(&probe);
            let mut out = bridge.run(
                UiInput {
                    size: [1280, 800],
                    scale: 1.,
                    time: f64::from(frame) / 60.,
                    focused: true,
                },
                [],
                |ui| viewers.show(ui),
            );
            // The presenter consumes the upload before the next UI pass.
            out.textures.clear();
            let snapshot = capture.0.lock().unwrap();
            let canvas = &viewers.canvases[0];
            let storage = (
                snapshot.vram.as_ptr(),
                snapshot.cram.as_ptr(),
                snapshot.vsram.as_ptr(),
                viewers.snapshot.vram.as_ptr(),
                viewers.snapshot.cram.as_ptr(),
                viewers.snapshot.vsram.as_ptr(),
                canvas.image.as_ref().unwrap().pixels.as_ptr(),
                canvas.texture.as_ref().unwrap().id(),
            );
            if let Some(previous) = previous {
                assert_eq!(storage, previous);
            }
            previous = Some(storage);
        }
    }
    #[test]
    fn palette_picker_avoids_the_swatch_and_stays_inside_window_edges() {
        let bounds = Rect::from_min_size(egui::pos2(8., 8.), Vec2::new(1264., 784.));
        let size = Vec2::new(240., 260.);
        for origin in [
            [20., 20.],
            [1220., 20.],
            [20., 740.],
            [1220., 740.],
            [500., 350.],
        ] {
            let swatch = Rect::from_min_size(origin.into(), Vec2::splat(28.));
            let popup = Rect::from_min_size(picker_position(swatch, size, bounds), size);
            assert!(bounds.contains_rect(popup));
            assert!(!swatch.intersects(popup));
        }
        let swatch = Rect::from_min_size(egui::pos2(100., 100.), Vec2::splat(28.));
        assert_eq!(
            picker_position(swatch, size, bounds),
            swatch.right_bottom() + Vec2::splat(8.)
        );
    }

    #[test]
    fn hover_excludes_the_maximum_edges() {
        let rect = Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(512., 512.));
        assert_eq!(image_pixel(rect, rect.max, 2.), None);
        assert_eq!(image_pixel(rect, egui::pos2(rect.right(), 20.), 2.), None);
        assert_eq!(image_pixel(rect, egui::pos2(10., rect.bottom()), 2.), None);
        assert_eq!(
            image_pixel(rect, egui::pos2(521., 531.), 2.),
            Some([255, 255])
        );
    }
}

#[cfg(test)]
#[path = "vdp/pick_tests.rs"]
mod pick_tests;
