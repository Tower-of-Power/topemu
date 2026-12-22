// SPDX-License-Identifier: MPL-2.0

use egui::{Color32, ColorImage, DragValue, ScrollArea, TextureHandle, Ui, vec2};
use top_host_api::{
    GbaGraphicsRequest as Request, GbaGraphicsView, GbaVideoRegion, WorkspaceCommand,
};
use top_i18n::t;

use super::super::{
    Command,
    snes_ppu::{bgr555_to_color32, encode_png_command, hover_cell, image_widget},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    Layers,
    #[default]
    Tiles,
    Map,
    Bitmap,
    Oam,
    Palette,
    Windows,
}

pub(in crate::debugger) struct Viewer {
    page: Page,
    texture: Option<TextureHandle>,
    block: u8,
    depth8: bool,
    obj: bool,
    bank: u8,
    bg: u8,
    bitmap: u8,
    sprite: u8,
    line: u8,
    layer_mask: u8,
    swatch: u16,
    color: String,
    vram_edit: WordEdit,
    oam_edit: WordEdit,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            page: Page::default(),
            texture: None,
            block: 0,
            depth8: false,
            obj: false,
            bank: 0,
            bg: 0,
            bitmap: 0,
            sprite: 0,
            line: 0,
            layer_mask: 0x1f,
            swatch: 0,
            color: String::new(),
            vram_edit: WordEdit::default(),
            oam_edit: WordEdit::default(),
        }
    }
}

impl Viewer {
    pub(in crate::debugger) fn request(&self) -> Request {
        match self.page {
            Page::Layers => Request::Layers(self.layer_mask),
            Page::Tiles => Request::Tiles {
                block: self.block,
                depth8: self.depth8,
                obj: self.obj,
                bank: self.bank,
            },
            Page::Map => Request::Map(self.bg),
            Page::Bitmap => Request::Bitmap(self.bitmap),
            Page::Oam => Request::Sprite {
                index: self.sprite,
                line: self.line,
            },
            Page::Palette => Request::Palettes,
            Page::Windows => Request::Windows,
        }
    }

    pub(in crate::debugger) fn show(
        &mut self,
        ui: &mut Ui,
        request: Request,
        view: &GbaGraphicsView,
        running: bool,
    ) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            for (page, id) in [
                (Page::Layers, "debug-gba-layers"),
                (Page::Tiles, "debug-gba-tiles"),
                (Page::Map, "debug-gba-map"),
                (Page::Bitmap, "debug-gba-bitmap"),
                (Page::Oam, "debug-gba-oam"),
                (Page::Palette, "debug-gba-palette"),
                (Page::Windows, "debug-gba-windows"),
            ] {
                ui.selectable_value(&mut self.page, page, t!(id));
            }
        });
        self.controls(ui, view);
        let write = match self.page {
            Page::Tiles | Page::Map | Page::Bitmap => {
                self.vram_edit.show(ui, GbaVideoRegion::Vram, running)
            }
            Page::Oam => self.oam_edit.show(ui, GbaVideoRegion::Oam, running),
            _ => None,
        };
        if write.is_some() {
            return write;
        }
        if self.request() != request {
            return None;
        }
        let Some(pixels) = &view.image else {
            ui.label(t!("debug-gba-no-image"));
            return None;
        };
        let image = ColorImage::new(
            [usize::from(pixels.width), usize::from(pixels.height)],
            pixels
                .colors
                .iter()
                .map(|color| color.map_or(Color32::TRANSPARENT, bgr555_to_color32))
                .collect(),
        );
        let name = image_name(request);
        let save = ui
            .button(t!("debug-gba-save"))
            .clicked()
            .then(|| encode_png_command(&name, &image));
        let size = match self.page {
            Page::Layers => vec2(480., 32.),
            Page::Palette => vec2(256., 512.),
            Page::Map => vec2(f32::from(pixels.width), f32::from(pixels.height)),
            _ => 2. * vec2(f32::from(pixels.width), f32::from(pixels.height)),
        };
        let cells = [pixels.width, pixels.height];
        let response = ScrollArea::both()
            .max_height(440.)
            .show(ui, |ui| {
                image_widget(ui, &mut self.texture, image, size, &name)
            })
            .inner;
        if self.page == Page::Palette {
            let response = response.interact(egui::Sense::click());
            if let Some([x, y]) = hover_cell(&response, cells) {
                let index = y * 16 + x;
                if response.clicked() {
                    self.swatch = u16::try_from(index).unwrap_or_default();
                    if let Some(Some(value)) = pixels.colors.get(index) {
                        self.color = format!("{value:04X}");
                    }
                }
                response.on_hover_text(format!(
                    "{} ${:02X}",
                    if y < 16 { "BG" } else { "OBJ" },
                    index & 255
                ));
            }
            return self.palette_edit(ui, running).or(save);
        }
        save
    }

    fn controls(&mut self, ui: &mut Ui, view: &GbaGraphicsView) {
        let mode = view.registers[0] & 7;
        ui.horizontal_wrapped(|ui| match self.page {
            Page::Layers => {
                ui.label(t!("debug-gba-line-preview"));
                ui.monospace(format!("VCOUNT {}", view.raster.0));
                for (bit, label) in ["BG0", "BG1", "BG2", "BG3", "OBJ"].into_iter().enumerate() {
                    let mask = 1 << bit;
                    let mut on = self.layer_mask & mask != 0;
                    if ui.checkbox(&mut on, label).changed() {
                        self.layer_mask ^= mask;
                    }
                }
            }
            Page::Tiles => {
                ui.selectable_value(&mut self.obj, false, "BG");
                ui.selectable_value(&mut self.obj, true, "OBJ");
                let min = u8::from(self.obj && view.obj_tile_base == 0x14000);
                let max = if self.obj { 1 } else { 3 };
                self.block = self.block.clamp(min, max);
                ui.label(t!("debug-gba-charblock"));
                ui.add(DragValue::new(&mut self.block).range(min..=max));
                ui.selectable_value(&mut self.depth8, false, "4 bpp");
                ui.selectable_value(&mut self.depth8, true, "8 bpp");
                if !self.depth8 {
                    ui.label(t!("debug-gba-palette"));
                    ui.add(DragValue::new(&mut self.bank).range(0..=15));
                }
            }
            Page::Map => {
                for bg in 0..4 {
                    ui.selectable_value(&mut self.bg, bg, format!("BG{bg}"));
                }
                ui.monospace(format!(
                    "DISPCNT[2:0]={mode}  BG{}CNT=${:04X}",
                    self.bg,
                    view.registers[4 + usize::from(self.bg)]
                ));
                if matches!((mode, self.bg), (1, 2) | (2, 2..=3)) {
                    let base = 16 + usize::from(self.bg - 2) * 8;
                    for (name, value) in ["PA", "PB", "PC", "PD"]
                        .into_iter()
                        .zip(&view.registers[base..base + 4])
                    {
                        ui.monospace(format!(
                            "{name}={}",
                            i16::from_le_bytes(value.to_le_bytes())
                        ));
                    }
                }
            }
            Page::Bitmap => {
                self.bitmap = self.bitmap.min(u8::from(matches!(mode, 4 | 5)));
                ui.monospace(format!("DISPCNT[2:0]={mode}"));
                for page in 0..=u8::from(matches!(mode, 4 | 5)) {
                    let active =
                        mode == 3 || page == ((view.registers[0] >> 4) & 1).to_le_bytes()[0];
                    let label = if active {
                        format!("{page} ●")
                    } else {
                        page.to_string()
                    };
                    ui.selectable_value(&mut self.bitmap, page, label);
                }
            }
            Page::Oam => {
                ui.label("OBJ");
                ui.add(DragValue::new(&mut self.sprite).range(0..=127));
                ui.label(t!("debug-gba-line"));
                ui.add(DragValue::new(&mut self.line).range(0..=159));
            }
            Page::Palette => {
                ui.label(t!("debug-gba-palette-banks"));
            }
            Page::Windows => {
                ui.label(t!("debug-gba-window-preview"));
            }
        });
        self.preview_details(ui, view);
    }

    fn preview_details(&self, ui: &mut Ui, view: &GbaGraphicsView) {
        if self.page == Page::Windows {
            super::io::windows(ui, &view.registers);
            ui.horizontal_wrapped(|ui| {
                for (name, color) in ["WIN0", "WIN1", "WINOUT", "OBJWIN", "DISPCNT"]
                    .into_iter()
                    .zip([0x6a60, 0x7d90, 0x2549, 0x2b3f, 0x4210])
                {
                    ui.colored_label(bgr555_to_color32(color), name);
                }
            });
        }
        if self.page == Page::Oam {
            if let Some((attrs, matrix)) = view.sprite {
                ui.monospace(format!(
                    "ATTR0 ${:04X} · ATTR1 ${:04X} · ATTR2 ${:04X}",
                    attrs[0], attrs[1], attrs[2]
                ));
                if attrs[0] & 0x100 != 0 {
                    ui.monospace(format!(
                        "PA {} · PB {} · PC {} · PD {}",
                        matrix[0], matrix[1], matrix[2], matrix[3]
                    ));
                }
            }
            if let Some((cycles, budget)) = view.object_cost {
                ui.label(format!("{} {cycles} / {budget}", t!("debug-gba-obj-cost")));
            }
        }
    }

    fn palette_edit(&mut self, ui: &mut Ui, running: bool) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{} ${:02X}",
                if self.swatch < 256 { "BG" } else { "OBJ" },
                self.swatch & 255
            ));
            ui.label("BGR555");
            ui.add_enabled(
                !running,
                egui::TextEdit::singleline(&mut self.color).desired_width(64.),
            );
            let value = u16::from_str_radix(self.color.trim().trim_start_matches('$'), 16).ok();
            if ui
                .add_enabled(
                    !running && value.is_some(),
                    egui::Button::new(t!("debug-gba-apply")),
                )
                .clicked()
            {
                value.map(|value| {
                    Command::Workspace(WorkspaceCommand::GbaEditPalette {
                        index: self.swatch,
                        value,
                    })
                })
            } else {
                None
            }
        })
        .inner
    }
}

fn image_name(request: Request) -> String {
    match request {
        Request::Layers(_) => "gba-scanline".to_owned(),
        Request::Tiles {
            block,
            depth8,
            obj,
            bank,
        } => format!(
            "gba-tiles-{}-{block}-{}-{bank}",
            if obj { "obj" } else { "bg" },
            if depth8 { 8 } else { 4 }
        ),
        Request::Map(bg) => format!("gba-map-bg{bg}"),
        Request::Bitmap(page) => format!("gba-bitmap-{page}"),
        Request::Sprite { index, .. } => format!("gba-obj-{index}"),
        Request::Palettes => "gba-palettes".to_owned(),
        Request::Windows => "gba-windows".to_owned(),
    }
}

#[derive(Default)]
struct WordEdit {
    offset: String,
    value: String,
}

impl WordEdit {
    fn show(&mut self, ui: &mut Ui, region: GbaVideoRegion, running: bool) -> Option<Command> {
        let name = match region {
            GbaVideoRegion::Vram => "VRAM",
            GbaVideoRegion::Oam => "OAM",
        };
        ui.collapsing(format!("{} {name}", t!("debug-gba-edit")), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t!("debug-gba-offset"));
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.offset).desired_width(68.),
                );
                ui.label(t!("debug-gba-word"));
                ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(&mut self.value).desired_width(55.),
                );
                let offset = u32::from_str_radix(self.offset.trim().trim_start_matches('$'), 16)
                    .ok()
                    .filter(|offset| region.contains_halfword(*offset));
                let value = u16::from_str_radix(self.value.trim().trim_start_matches('$'), 16).ok();
                let command = offset.zip(value).map(|(offset, value)| {
                    Command::Workspace(WorkspaceCommand::GbaEditVideo {
                        region,
                        offset,
                        value,
                    })
                });
                if ui
                    .add_enabled(
                        !running && command.is_some(),
                        egui::Button::new(t!("debug-gba-apply")),
                    )
                    .clicked()
                {
                    command
                } else {
                    None
                }
            })
            .inner
        })
        .body_returned
        .flatten()
    }
}
