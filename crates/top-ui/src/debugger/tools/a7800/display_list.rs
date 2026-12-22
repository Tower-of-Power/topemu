// SPDX-License-Identifier: MPL-2.0
use std::hash::{DefaultHasher, Hash, Hasher};

use egui::{
    Color32, ColorImage, Rect, RichText, ScrollArea, Sense, TextureHandle, TextureOptions, Ui, vec2,
};
use top_host_api::{A7800DisplayListView, A7800DisplayObject};
use top_i18n::t;

#[derive(Default)]
pub(in crate::debugger::tools) struct DisplayList {
    zone: usize,
    row: usize,
    object: Option<usize>,
    texture: Option<(u64, TextureHandle)>,
}

impl DisplayList {
    pub(in crate::debugger::tools) fn show(
        &mut self,
        ui: &mut Ui,
        view: Option<&A7800DisplayListView>,
    ) {
        let Some(view) = view else {
            self.texture = None;
            ui.label(t!("debug-a7800-dl-wait"));
            return;
        };
        if self.zone >= view.zones.len() {
            self.zone = 0;
            self.object = None;
        }
        if view.zones.is_empty() {
            ui.label(t!("debug-a7800-dl-wait"));
            self.picture(ui, view);
            return;
        }
        ui.horizontal_top(|ui| {
            let jump = self.picture(ui, view);
            ScrollArea::vertical()
                .id_salt("maria-zones")
                .max_height(240.)
                .show(ui, |ui| {
                    ui.label(t!("debug-a7800-zones"));
                    for (i, zone) in view.zones.iter().enumerate() {
                        let text = format!(
                            "DLL ${:04X}  DL ${:04X}  {}L{}{}{}",
                            zone.dll,
                            zone.list,
                            zone.height,
                            if zone.dli { " DLI" } else { "" },
                            if zone.hole_16 { " H16" } else { "" },
                            if zone.hole_8 { " H8" } else { "" },
                        );
                        let entry =
                            ui.selectable_label(i == self.zone, RichText::new(text).monospace());
                        if jump && i == self.zone {
                            entry.scroll_to_me(Some(egui::Align::Center));
                        }
                        if entry.clicked() {
                            self.zone = i;
                            self.object = None;
                        }
                    }
                });
        });
        let Some(first) = view.rows.iter().position(|row| row.zone == Some(self.zone)) else {
            ui.label(t!("debug-a7800-dl-wait"));
            return;
        };
        if view
            .rows
            .get(self.row)
            .is_none_or(|row| row.zone != Some(self.zone))
        {
            self.row = first;
            self.object = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("debug-a7800-lines"));
            for (i, _) in view
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.zone == Some(self.zone))
            {
                if ui
                    .selectable_value(
                        &mut self.row,
                        i,
                        (usize::from(view.top_line) + i).to_string(),
                    )
                    .changed()
                {
                    self.object = None;
                }
            }
        });
        let row = &view.rows[self.row];
        ScrollArea::vertical()
            .id_salt("maria-objects")
            .max_height(160.)
            .show(ui, |ui| {
                ui.label(t!("debug-a7800-objects"));
                for (i, object) in row.objects.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.object,
                        Some(i),
                        RichText::new(header(object)).monospace(),
                    );
                }
            });
        if let Some(object) = self.object.and_then(|i| row.objects.get(i)) {
            preview(ui, object);
        }
    }

    fn picture(&mut self, ui: &mut Ui, view: &A7800DisplayListView) -> bool {
        let height = view.pixels.len() / view.width;
        let mut hash = DefaultHasher::new();
        (view.width, &view.pixels).hash(&mut hash);
        let key = hash.finish();
        if self.texture.as_ref().is_none_or(|(old, _)| *old != key) {
            let pixels = view
                .pixels
                .iter()
                .map(|pixel| {
                    pixel.map_or(Color32::from_gray(32), |[r, g, b]| {
                        Color32::from_rgb(r, g, b)
                    })
                })
                .collect();
            let image = ColorImage::new([view.width, height], pixels);
            self.texture = Some((
                key,
                ui.ctx()
                    .load_texture("maria-debug-screen", image, TextureOptions::NEAREST),
            ));
        }
        let Some((_, texture)) = &self.texture else {
            return false;
        };
        let scale = (ui.available_width() / (texture.size_vec2().x + 250.)).clamp(0.5, 1.);
        let response = ui.add(
            egui::Image::new(texture)
                .fit_to_exact_size(texture.size_vec2() * scale)
                .sense(Sense::click()),
        );
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let point = (pos - response.rect.min) / scale;
            // The clicked texture bounds limit both coordinates to the raster.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "pixel hit testing floors nonnegative raster coordinates"
            )]
            let (x, y) = (point.x.max(0.0) as usize, point.y.max(0.0) as usize);
            if let Some((zone, object)) = view.hit(x, y) {
                self.zone = zone;
                self.row = y;
                self.object = object;
                return true;
            }
        }
        false
    }
}

fn header(object: &A7800DisplayObject) -> String {
    let mode = match (object.read_mode, object.write_mode) {
        (2, false) => "320D",
        (2, true) => "320B",
        (3, false) => "320A",
        (3, true) => "320C",
        (_, false) => "160A",
        (_, true) => "160B",
    };
    format!(
        "${:04X} → ${:04X}  P{}  W{}  X{}  {}  WM{}  IND{}  {}B",
        object.header,
        object.source,
        object.palette,
        object.width,
        object.x,
        mode,
        u8::from(object.write_mode),
        u8::from(object.indirect),
        if object.long { 5 } else { 4 },
    )
}

fn preview(ui: &mut Ui, object: &A7800DisplayObject) {
    ui.label(t!("debug-a7800-object-preview"));
    let (response, painter) = ui.allocate_painter(vec2(256., 16.), Sense::hover());
    painter.rect_filled(response.rect, 0, Color32::from_gray(48));
    for (x, dot) in object.preview.iter().enumerate() {
        if let (Ok(x), Some(index)) = (u16::try_from(x), dot) {
            let point = response.rect.min + vec2(f32::from(x), 0.);
            let shade = if *index == 0 { 0 } else { 63 + 6 * index };
            painter.rect_filled(
                Rect::from_min_size(point, vec2(1., 16.)),
                0,
                Color32::from_gray(shade),
            );
        }
    }
}
