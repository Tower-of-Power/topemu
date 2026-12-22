// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 graphics viewers: the captured MARIA picture with object and
//! zone outlines, a graphics and character viewer, the palettes and both line
//! buffers. Hiding only changes what this panel draws.

use egui::{
    Color32, ColorImage, ComboBox, DragValue, Grid, Rect, ScrollArea, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use top_host_api::{
    A7800GraphicsFormat, A7800GraphicsRequest, A7800GraphicsView, A7800Image, A7800Outline,
    A7800Page, WorkspaceCommand as Action,
};
use top_i18n::t;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Frame,
    Graphics,
    Palettes,
    Lines,
}

#[derive(Default)]
struct Texture {
    shown: A7800Image,
    handle: Option<TextureHandle>,
}

impl Texture {
    /// Show `image` at a whole zoom that fits, and return where it went.
    fn paint(&mut self, ui: &mut Ui, name: &str, image: &A7800Image) -> Option<(Rect, f32)> {
        let size = [image.width as usize, image.height as usize];
        if size[0] == 0 || size[1] == 0 || image.pixels.len() != size[0] * size[1] {
            return None;
        }
        if self.handle.is_none() || self.shown != *image {
            let pixels = image.pixels.iter().map(|&xrgb| colour(xrgb)).collect();
            let pixels = ColorImage::new(size, pixels);
            if let Some(handle) = &mut self.handle {
                handle.set(pixels, TextureOptions::NEAREST);
            } else {
                self.handle = Some(ui.ctx().load_texture(name, pixels, TextureOptions::NEAREST));
            }
            self.shown.clone_from(image);
        }
        let handle = self.handle.as_ref()?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "a sheet is a few hundred pixels"
        )]
        let (width, height) = (image.width as f32, image.height as f32);
        let zoom = (ui.available_width() / width).floor().clamp(1., 3.);
        let response = ui
            .add(egui::Image::new((handle.id(), vec2(width * zoom, height * zoom))).alt_text(name));
        Some((response.rect, zoom))
    }
}

#[derive(Default)]
pub(super) struct Viewer {
    page: Page,
    request: A7800GraphicsRequest,
    object_outlines: bool,
    zone_outlines: bool,
    frame: Texture,
    sheet: Texture,
}

fn colour(xrgb: u32) -> Color32 {
    let [_, red, green, blue] = xrgb.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

fn swatch(ui: &mut Ui, xrgb: u32, hover: String) {
    let (rect, response) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
    ui.painter().rect_filled(rect, 2., colour(xrgb));
    response.on_hover_text(hover);
}

fn toggle(list: &mut Vec<u16>, key: u16, hidden: bool) {
    list.retain(|&entry| entry != key);
    if hidden {
        list.push(key);
    }
}

fn outlines(ui: &Ui, origin: Rect, zoom: f32, outlines: &[A7800Outline], stroke: Color32) {
    let painter = ui.painter_at(origin);
    for outline in outlines {
        let min = origin.min + vec2(f32::from(outline.x), f32::from(outline.y)) * zoom;
        let size = vec2(f32::from(outline.width), f32::from(outline.height)) * zoom;
        painter.rect_stroke(
            Rect::from_min_size(min, size),
            0.,
            Stroke::new(1., stroke),
            StrokeKind::Inside,
        );
    }
}

impl Viewer {
    pub(super) fn request(&self) -> A7800GraphicsRequest {
        self.request.clone()
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &A7800GraphicsView) -> Option<Action> {
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Page::Frame, t!("debug-a7800-gfx-frame")),
                (Page::Graphics, t!("debug-a7800-gfx-sheet")),
                (Page::Palettes, t!("debug-a7800-gfx-palettes")),
                (Page::Lines, t!("debug-a7800-gfx-lines")),
            ] {
                ui.selectable_value(&mut self.page, page, label);
            }
        });
        match self.page {
            Page::Frame => return self.picture(ui, view),
            Page::Graphics => self.graphics(ui, view),
            Page::Palettes => palettes(ui, view),
            Page::Lines => lines(ui, view),
        }
        None
    }

    fn picture(&mut self, ui: &mut Ui, view: &A7800GraphicsView) -> Option<Action> {
        let mut action = None;
        let label = if view.capturing {
            t!("shell-debugger-capture-stop")
        } else {
            t!("shell-debugger-capture-start")
        };
        if ui.button(label).clicked() {
            action = Some(Action::A7800Capture(A7800Page::Graphics, !view.capturing));
        }
        if view.dropped != 0 {
            ui.weak(t!("debug-a7800-gfx-dropped", count = view.dropped));
        }
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.object_outlines, t!("debug-a7800-gfx-objects"));
            ui.checkbox(&mut self.zone_outlines, t!("debug-a7800-gfx-zones"));
        });
        if view.tia_video {
            ui.weak(t!("debug-a7800-gfx-tia"));
        }
        ScrollArea::horizontal()
            .id_salt("a7800-frame")
            .show(ui, |ui| {
                let Some((rect, zoom)) = self.frame.paint(ui, "a7800-debug-frame", &view.frame)
                else {
                    ui.weak(t!("debug-a7800-gfx-wait"));
                    return;
                };
                if self.zone_outlines {
                    outlines(ui, rect, zoom, &view.zone_outlines, Color32::LIGHT_BLUE);
                }
                if self.object_outlines {
                    outlines(ui, rect, zoom, &view.object_outlines, Color32::YELLOW);
                }
            });
        self.hiding(ui, view);
        action
    }

    fn hiding(&mut self, ui: &mut Ui, view: &A7800GraphicsView) {
        ui.label(t!("debug-a7800-gfx-hide"));
        if ui.button(t!("debug-a7800-gfx-show-all")).clicked() {
            self.request.hidden_objects.clear();
            self.request.hidden_zones.clear();
            self.request.hidden_palettes = 0;
        }
        ui.horizontal_wrapped(|ui| {
            for palette in 0..8u8 {
                let bit = 1 << palette;
                let mut hidden = self.request.hidden_palettes & bit != 0;
                if ui.checkbox(&mut hidden, format!("P{palette}")).changed() {
                    self.request.hidden_palettes ^= bit;
                }
            }
        });
        ScrollArea::vertical()
            .id_salt("a7800-hide")
            .max_height(220.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for &zone in &view.zones {
                        let mut hidden = self.request.hidden_zones.contains(&zone);
                        let name = t!("debug-a7800-gfx-zone", address = format!("${zone:04X}"));
                        if ui.checkbox(&mut hidden, name).changed() {
                            toggle(&mut self.request.hidden_zones, zone, hidden);
                        }
                    }
                });
                for object in &view.objects {
                    let mut hidden = self.request.hidden_objects.contains(&object.header);
                    let name = format!(
                        "${:04X} · P{} · X {} · {}{}",
                        object.header,
                        object.palette,
                        object.position,
                        object.cells,
                        if object.indirect { " · IND" } else { "" },
                    );
                    if ui.checkbox(&mut hidden, name).changed() {
                        toggle(&mut self.request.hidden_objects, object.header, hidden);
                    }
                }
            });
    }

    fn graphics(&mut self, ui: &mut Ui, view: &A7800GraphicsView) {
        let sheet = &mut self.request.sheet;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut sheet.characters, t!("debug-a7800-gfx-characters"));
            ui.label(t!("debug-a7800-gfx-address"));
            ui.add(DragValue::new(&mut sheet.address).hexadecimal(4, false, true));
            ComboBox::from_id_salt("a7800-format")
                .selected_text(sheet.format.name())
                .show_ui(ui, |ui| {
                    for format in A7800GraphicsFormat::ALL {
                        ui.selectable_value(&mut sheet.format, format, format.name());
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("debug-a7800-gfx-bytes"));
            let widest = if sheet.characters { 2 } else { 32 };
            ui.add(DragValue::new(&mut sheet.width).range(1..=widest));
            ui.label(t!("debug-a7800-gfx-rows"));
            ui.add(DragValue::new(&mut sheet.rows).range(1..=16));
            ui.label(t!("debug-a7800-gfx-palette"));
            ui.add(DragValue::new(&mut sheet.palette).range(0..=7));
        });
        ScrollArea::both()
            .id_salt("a7800-sheet")
            .max_height(480.)
            .show(ui, |ui| {
                self.sheet.paint(ui, "a7800-debug-sheet", &view.sheet);
            });
    }
}

fn entry(ui: &mut Ui, view: &A7800GraphicsView, index: usize) {
    let value = view.colours[index];
    if let Some(&rgb) = view.rgb.get(index) {
        swatch(ui, rgb, format!("${value:02X}"));
    }
    ui.monospace(format!("${value:02X}"));
}

fn palettes(ui: &mut Ui, view: &A7800GraphicsView) {
    ui.horizontal(|ui| {
        ui.label("BACKGRND");
        entry(ui, view, 0);
    });
    Grid::new("a7800-palettes").striped(true).show(ui, |ui| {
        for palette in 0..8 {
            ui.monospace(format!("P{palette}"));
            for colour in 1..4 {
                ui.horizontal(|ui| entry(ui, view, palette * 4 + colour));
            }
            ui.end_row();
        }
    });
}

fn lines(ui: &mut Ui, view: &A7800GraphicsView) {
    let cell_size = vec2(4., 18.);
    for (bank, (cells, colours)) in view
        .line_ram
        .chunks(160)
        .zip(view.line_rgb.chunks(160))
        .enumerate()
    {
        let role = if bank == usize::from(view.display_bank) {
            t!("debug-a7800-gfx-shown")
        } else {
            t!("debug-a7800-gfx-building")
        };
        ui.label(format!("{bank} · {role}"));
        ScrollArea::horizontal()
            .id_salt(("a7800-line", bank))
            .show(ui, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(cell_size.x * 160., cell_size.y), Sense::hover());
                let mut x = rect.min.x;
                for &xrgb in colours {
                    ui.painter().rect_filled(
                        Rect::from_min_size(pos2(x, rect.min.y), cell_size),
                        0.,
                        colour(xrgb),
                    );
                    x += cell_size.x;
                }
                if let Some(position) = response.hover_pos() {
                    let offset = ((position.x - rect.min.x) / cell_size.x).floor();
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let cell = offset.max(0.) as usize;
                    if let Some(value) = cells.get(cell) {
                        response.on_hover_text(format!("{cell}: %{value:05b}"));
                    }
                }
            });
    }
}
