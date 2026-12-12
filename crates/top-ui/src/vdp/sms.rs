// SPDX-License-Identifier: MPL-2.0
//! Native storage views. The address and colour interpretations follow the
//! SMS VDP spec and mirror the core's Mode 4 and legacy fetch paths.
use super::{
    Action, Arc, Color32, ColorImage, ExportData, PaletteFormat, Response, ScrollArea, Sense,
    SmsVdpDebug, Ui, Vec2, Viewer, Viewers, draw_grid, export, hover_pixel, palette_swatch,
    wrapped_outline,
};
use top_host_api::SmsVdpRevision;

const LEGACY_PALETTE: [u8; 16] = [
    0x00, 0x00, 0x08, 0x0c, 0x10, 0x30, 0x01, 0x3c, 0x02, 0x03, 0x05, 0x0f, 0x04, 0x33, 0x15, 0x3f,
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mode {
    Four,
    GraphicsI,
    GraphicsII,
    Multicolor,
    Text,
    Unsupported,
}

impl Mode {
    const fn from_regs(r: [u8; 11]) -> Self {
        if r[0] & 4 != 0 {
            return Self::Four;
        }
        match (r[0] & 2, r[1] & 0x18) {
            (0, 0) => Self::GraphicsI,
            (2, 0) => Self::GraphicsII,
            (0, 8) => Self::Multicolor,
            (0, 0x10) => Self::Text,
            _ => Self::Unsupported,
        }
    }
    const fn label(self) -> &'static str {
        match self {
            Self::Four => "Mode 4",
            Self::GraphicsI => "Graphics I",
            Self::GraphicsII => "Graphics II",
            Self::Multicolor => "Multicolor",
            Self::Text => "Text",
            Self::Unsupported => "Unsupported mode",
        }
    }
}

#[derive(Clone, Copy)]
struct Native<'a> {
    v: SmsVdpDebug<'a>,
    mode: Mode,
    format: PaletteFormat,
}

impl<'a> Native<'a> {
    fn new(v: SmsVdpDebug<'a>) -> Self {
        let format = if v.revision == SmsVdpRevision::GameGear {
            PaletteFormat::Gg
        } else {
            PaletteFormat::Sms
        };
        Self {
            v,
            mode: Mode::from_regs(v.registers),
            format,
        }
    }

    fn word(self, index: usize) -> u16 {
        match self.format {
            PaletteFormat::Gg => {
                u16::from_le_bytes([self.v.cram[index * 2], self.v.cram[index * 2 + 1]]) & 0xfff
            }
            _ => u16::from(self.v.cram[index] & 0x3f),
        }
    }

    fn colour(self, index: usize) -> Color32 {
        let (word, format) = if self.mode == Mode::Four {
            (self.word(index), self.format)
        } else if self.format == PaletteFormat::Gg {
            (self.word(16 + index), self.format)
        } else {
            (u16::from(LEGACY_PALETTE[index]), PaletteFormat::Sms)
        };
        rgb(format.rgb(word))
    }

    fn pattern(self, tile: usize, x: usize, y: usize, background: bool) -> usize {
        let start = tile * 32 + y * 4;
        let r = self.v.registers;
        let (low, high) = if background && self.v.revision == SmsVdpRevision::Sms1 {
            (
                start & (0x003f | usize::from(r[3]) << 6),
                start & (0x07ff | usize::from(r[4] & 7) << 11),
            )
        } else {
            (start, start)
        };
        [low, low + 1, high + 2, high + 3]
            .into_iter()
            .enumerate()
            .map(|(plane, at)| usize::from((self.v.vram[at] >> (7 - x)) & 1) << plane)
            .sum()
    }

    fn map_size(self) -> [usize; 2] {
        match self.mode {
            Mode::Four => [256, if self.v.height == 192 { 224 } else { 256 }],
            Mode::Text => [240, 192],
            _ => [256, 192],
        }
    }

    fn name(self, col: usize, row: usize) -> (usize, u16) {
        let r2 = self.v.registers[2];
        if self.mode == Mode::Four {
            let base = if self.v.height == 192 {
                usize::from(r2 & 0x0e) << 10
            } else {
                (usize::from(r2 & 0x0c) << 10) | 0x700
            };
            let mut addr = base + (row * 32 + col) * 2;
            if self.v.revision == SmsVdpRevision::Sms1 && r2 & 1 == 0 {
                addr &= !0x400;
            }
            (
                addr,
                u16::from_le_bytes([self.v.vram[addr], self.v.vram[addr + 1]]),
            )
        } else {
            let width = if self.mode == Mode::Text { 40 } else { 32 };
            let addr = (usize::from(r2 & 15) << 10) + row * width + col;
            (addr, u16::from(self.v.vram[addr]))
        }
    }

    fn legacy_pixel(self, tile: usize, x: usize, y: usize, page: usize) -> usize {
        let r = self.v.registers;
        let base = usize::from(r[4] & 7) << 11;
        let vram = self.v.vram;
        let (bits, colours) = match self.mode {
            Mode::GraphicsI => (
                vram[base + tile * 8 + y],
                vram[(usize::from(r[3]) << 6) + tile / 8],
            ),
            Mode::Text => (vram[base + tile * 8 + y], r[7]),
            Mode::GraphicsII => {
                let offset = page * 0x800 + tile * 8 + y;
                let pattern_mask = (usize::from(r[4] & 3) << 11) | 0x7ff;
                let colour_mask = (usize::from(r[3] & 0x7f) << 6) | 0x3f;
                (
                    vram[(base & 0x2000) | (offset & pattern_mask)],
                    vram[(usize::from(r[3] & 0x80) << 6) | (offset & colour_mask)],
                )
            }
            Mode::Multicolor => (0xf0, vram[base + tile * 8 + (page * 2 + y / 4) % 8]),
            _ => return 0,
        };
        usize::from(if bits & (0x80 >> x) != 0 {
            colours >> 4
        } else {
            colours & 15
        })
    }

    fn name_pixel(self, entry: u16, x: usize, y: usize, row: usize) -> Color32 {
        if self.mode == Mode::Four {
            let x = if entry & 0x200 == 0 { x } else { 7 - x };
            let y = if entry & 0x400 == 0 { y } else { 7 - y };
            let palette = if entry & 0x800 == 0 { 0 } else { 16 };
            let pixel = self.pattern(usize::from(entry & 0x1ff), x, y, true);
            self.colour(palette + pixel)
        } else {
            let page = if self.mode == Mode::Multicolor {
                row % 4
            } else {
                row / 8
            };
            let index = self.legacy_pixel(usize::from(entry), x, y, page);
            self.colour(if index == 0 {
                usize::from(self.v.registers[7] & 15)
            } else {
                index
            })
        }
    }

    fn sat(self) -> Vec<Entry> {
        let r = self.v.registers;
        let mode4 = self.mode == Mode::Four;
        if matches!(self.mode, Mode::Text | Mode::Unsupported) {
            return Vec::new();
        }
        let sms1 = self.v.revision == SmsVdpRevision::Sms1;
        let base = usize::from(r[5] & if mode4 { 0x7e } else { 0x7f }) << 7;
        let tall = r[1] & 2 != 0;
        let zoom = if r[1] & 1 == 0 { 1 } else { 2 };
        let mut entries = Vec::new();
        for index in 0..if mode4 { 64 } else { 32 } {
            let at = base + if mode4 { index } else { index * 4 };
            let raw_y = self.v.vram[at];
            if raw_y == 0xd0 && (!mode4 || self.v.height == 192) {
                break;
            }
            let (raw_x, name, attr) = if mode4 {
                let half = if sms1 && r[5] & 1 == 0 { 0 } else { 0x80 };
                let xy = base + half + index * 2;
                (self.v.vram[xy], self.v.vram[xy + 1], 0)
            } else {
                (
                    self.v.vram[at + 1],
                    self.v.vram[at + 2],
                    self.v.vram[at + 3],
                )
            };
            let x =
                i16::from(raw_x) - 8 * i16::from(r[0] & 8 != 0) - 32 * i16::from(attr & 0x80 != 0);
            let origin = i16::from(raw_y.wrapping_add(1));
            let height = if tall { 16 } else { 8 } * zoom;
            let y = if origin + i16::try_from(height).unwrap() > 256 {
                origin - 256
            } else {
                origin
            };
            let tile = if mode4 {
                let mask = if sms1 { 0x3f | (r[6] & 3) << 6 } else { 0xff };
                usize::from((if tall { name & !1 } else { name }) & mask)
                    | (usize::from(r[6] & 4) << 6)
            } else {
                usize::from(if tall { name & !3 } else { name })
            };
            entries.push(Entry {
                x,
                y,
                tile,
                zoom,
                height,
                width: if tall && !mode4 { 16 } else { 8 } * zoom,
                colour: usize::from(attr & 15),
            });
        }
        entries
    }

    fn sprite_pixel(self, entry: Entry, x: usize, y: usize) -> Color32 {
        let x = x / entry.zoom;
        let y = y / entry.zoom;
        if self.mode == Mode::Four {
            let index = self.pattern(self.sprite_tile(entry, y / 8), x, y % 8, false);
            if index != 0 {
                return self.colour(16 + index);
            }
        } else if entry.colour != 0 {
            let at =
                (usize::from(self.v.registers[6] & 7) << 11) + (entry.tile + (x / 8) * 2) * 8 + y;
            if self.v.vram[at] & (0x80 >> (x % 8)) != 0 {
                return self.colour(entry.colour);
            }
        }
        Color32::TRANSPARENT
    }

    fn sprite_tile(self, entry: Entry, row: usize) -> usize {
        let tile = entry.tile + row;
        if self.v.revision == SmsVdpRevision::Sms1 {
            (tile & 0x100) | (tile & (0x3f | usize::from(self.v.registers[6] & 3) << 6))
        } else {
            tile
        }
    }

    fn sprite_raw(self, entry: Entry) -> ExportData {
        let vram = self.v.vram;
        let (bytes, palette) = if self.mode == Mode::Four {
            let len = entry.height / entry.zoom / 8 * 32;
            let palette = match self.format {
                PaletteFormat::Gg => &self.v.cram[32..64],
                _ => &self.v.cram[16..32],
            };
            let bytes = (0..len / 32)
                .flat_map(|row| {
                    let pattern = self.sprite_tile(entry, row);
                    vram[pattern * 32..pattern * 32 + 32].iter().copied()
                })
                .collect();
            (bytes, palette.to_vec())
        } else {
            let start = (usize::from(self.v.registers[6] & 7) << 11) + entry.tile * 8;
            let len = entry.width * entry.height / (entry.zoom * entry.zoom * 8);
            let palette = if self.format == PaletteFormat::Gg {
                self.v.cram[32..64].to_vec()
            } else {
                LEGACY_PALETTE.to_vec()
            };
            (vram[start..start + len].to_vec(), palette)
        };
        ExportData::Original {
            bytes,
            palette: Some(palette),
        }
    }

    fn raw_palette(self) -> ExportData {
        ExportData::Original {
            bytes: self.v.cram.to_vec(),
            palette: None,
        }
    }

    fn palette_image(self) -> Arc<ColorImage> {
        let mut image = ColorImage::filled([16, 2], Color32::BLACK);
        for (index, pixel) in image.pixels.iter_mut().enumerate() {
            *pixel = rgb(self.format.rgb(self.word(index)));
        }
        Arc::new(image)
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy)]
struct Entry {
    x: i16,
    y: i16,
    tile: usize,
    zoom: usize,
    width: usize,
    height: usize,
    colour: usize,
}

impl Viewers {
    pub(super) fn show_sms(
        &mut self,
        ui: &mut Ui,
        viewer: Viewer,
        v: SmsVdpDebug<'_>,
        locks: &[Option<u16>; 64],
        dirty: bool,
    ) {
        let native = Native::new(v);
        let board = match v.revision {
            SmsVdpRevision::Sms1 => "Master System VDP (315-5124)",
            SmsVdpRevision::Sms2 => "Master System VDP (315-5246)",
            SmsVdpRevision::GameGear => "Game Gear VDP (315-5377)",
        };
        ui.label(format!(
            "{board} · {} · dot {} · line {}",
            native.mode.label(),
            v.raster[0],
            v.raster[1]
        ));
        if self.debug_modified {
            ui.small("Debug-modified session");
        }
        match viewer {
            Viewer::Palette => self.sms_palette(ui, native, locks),
            Viewer::Tiles => self.sms_tiles(ui, native, dirty),
            Viewer::Planes => self.sms_names(ui, native, dirty),
            Viewer::Sprites => self.sms_sprites(ui, native, dirty),
            Viewer::Registers => Self::sms_registers(ui, v),
        }
    }

    fn sms_palette(&mut self, ui: &mut Ui, v: Native<'_>, locks: &[Option<u16>; 64]) {
        if v.mode != Mode::Four && v.format == PaletteFormat::Sms {
            ui.label("The current mode uses the fixed legacy palette. CRAM is shown below.");
            ui.horizontal(|ui| {
                for (index, word) in LEGACY_PALETTE.into_iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(22.), Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        2.,
                        rgb(PaletteFormat::Sms.rgb(u16::from(word))),
                    );
                    response.on_hover_text(format!("Legacy colour ${index:X}"));
                }
            });
        }
        if ui.button("Reset edits").clicked() {
            self.actions.push(Action::ResetPaletteLocks);
            self.preview.fill(None);
            self.picker = None;
        }
        let packing = if v.format == PaletteFormat::Gg {
            "RGB444 · little-endian pairs"
        } else {
            "RGB222 · one byte per colour"
        };
        ui.small(packing);
        egui::Grid::new("palette swatches")
            .spacing([3., 6.])
            .show(ui, |ui| {
                for (index, lock) in locks[..32].iter().enumerate() {
                    if index % 16 == 0 {
                        ui.label(format!("Line {}", index / 16));
                    }
                    let word = self.preview[index].unwrap_or_else(|| v.word(index));
                    let fill = rgb(v.format.rgb(word));
                    let response = palette_swatch(ui, index % 16, lock.is_some(), fill);
                    let description = format!(
                        "CRAM ${index:02X} · ${word:03X} · RGB {:?}",
                        v.format.rgb(word)
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, &description)
                    });
                    export::menu(
                        &response,
                        || v.palette_image(),
                        "palette",
                        Some((packing, &|| v.raw_palette())),
                        &mut self.actions,
                    );
                    if response.clicked() {
                        self.open_colour(
                            index,
                            v.word(index),
                            lock.is_some(),
                            response.rect,
                            v.format,
                        );
                    }
                    if let Some(picker) = &mut self.picker
                        && picker.index == index
                    {
                        picker.swatch = response.rect;
                    }
                    response.on_hover_text(description);
                    if index % 16 == 15 {
                        ui.end_row();
                    }
                }
            });
    }

    fn sms_tiles(&mut self, ui: &mut Ui, v: Native<'_>, dirty: bool) {
        if v.mode == Mode::Unsupported {
            ui.label("The current video mode does not have a supported pattern layout.");
            return;
        }
        let changed = self.controls(ui, false);
        let mode4 = v.mode == Mode::Four;
        let mut extra = false;
        ui.horizontal(|ui| {
            if mode4 {
                ui.label("Palette line");
                for bank in 0..2 {
                    extra |= ui
                        .selectable_value(&mut self.palette, bank, bank.to_string())
                        .changed();
                }
            }
            extra |= ui.checkbox(&mut self.grid, "Grid").changed();
        });
        let (width, height) = if mode4 {
            (128, 256)
        } else if v.mode == Mode::GraphicsII {
            (128, 384)
        } else if v.mode == Mode::Multicolor {
            (128, 512)
        } else {
            (128, 128)
        };
        let size = [width, height];
        ScrollArea::both()
            .id_salt("native patterns")
            .show(ui, |ui| {
                let palette = self.palette.min(1);
                let response = self.canvases[0].show(
                    ui,
                    "VRAM patterns",
                    size,
                    self.zoom,
                    dirty || changed || extra,
                    |pixels| {
                        for (i, dst) in pixels.iter_mut().enumerate() {
                            let x = i % width;
                            let y = i / width;
                            let tile = y / 8 * 16 + x / 8;
                            let pixel = if mode4 {
                                v.pattern(tile, x % 8, y % 8, false)
                            } else {
                                v.legacy_pixel(tile % 256, x % 8, y % 8, tile / 256)
                            };
                            *dst = if mode4 && pixel == 0 {
                                Color32::TRANSPARENT
                            } else {
                                v.colour(pixel + if mode4 { palette * 16 } else { 0 })
                            };
                        }
                    },
                );
                let image = Arc::clone(self.canvases[0].image.as_ref().unwrap());
                export::menu(
                    &response,
                    || Arc::clone(&image),
                    "patterns",
                    Some(("Raw VRAM in address order, 16 KiB.", &|| {
                        ExportData::Original {
                            bytes: v.v.vram.to_vec(),
                            palette: None,
                        }
                    })),
                    &mut self.actions,
                );
                if self.grid {
                    draw_grid(ui, &response, size, [8, 8], self.zoom);
                }
                if let Some([x, y]) = hover_pixel(&response, self.zoom) {
                    let tile = y / 8 * 16 + x / 8;
                    response.on_hover_text(if mode4 {
                        format!("Pattern ${tile:03X} · VRAM ${:04X}", tile * 32)
                    } else {
                        format!("Pattern ${:02X} · group {}", tile % 256, tile / 256)
                    });
                }
            });
    }

    fn sms_names(&mut self, ui: &mut Ui, v: Native<'_>, dirty: bool) {
        if v.mode == Mode::Unsupported {
            ui.label("The current video mode does not have a supported name table layout.");
            return;
        }
        let changed = self.controls(ui, false);
        let size = v.map_size();
        let tile_width = if v.mode == Mode::Text { 6 } else { 8 };
        ScrollArea::both()
            .id_salt("native name table")
            .show(ui, |ui| {
                let response = self.canvases[1].show(
                    ui,
                    "Name table",
                    size,
                    self.zoom,
                    dirty || changed,
                    |pixels| {
                        for (i, dst) in pixels.iter_mut().enumerate() {
                            let x = i % size[0];
                            let y = i / size[0];
                            let (_, entry) = v.name(x / tile_width, y / 8);
                            *dst = v.name_pixel(entry, x % tile_width, y % 8, y / 8);
                        }
                    },
                );
                let image = Arc::clone(self.canvases[1].image.as_ref().unwrap());
                export::menu(
                    &response,
                    || Arc::clone(&image),
                    "name-table",
                    None,
                    &mut self.actions,
                );
                if self.grid {
                    draw_grid(ui, &response, size, [tile_width, 8], self.zoom);
                }
                if v.mode == Mode::Four {
                    self.sms_viewport(ui, &response, v);
                }
                if let Some([x, y]) = hover_pixel(&response, self.zoom) {
                    let (col, row) = (x / tile_width, y / 8);
                    let (addr, entry) = v.name(col, row);
                    response.on_hover_text(format!(
                        "Cell ({col},{row}) · VRAM ${addr:04X} · ${entry:04X}"
                    ));
                }
            });
    }

    fn sms_viewport(&self, ui: &mut Ui, response: &Response, v: Native<'_>) {
        let r = v.v.registers;
        let size = v.map_size();
        let height = usize::from(v.v.height);
        let scroll = [(256 - usize::from(r[8])) % 256, usize::from(r[9])];
        let split_y = if r[0] & 0x40 != 0 { 16 } else { 0 };
        let split_x = if r[0] & 0x80 != 0 { 192 } else { 256 };
        let aperture = if v.format == PaletteFormat::Gg && height != 240 {
            let top = (height - 144) / 2;
            [48, top, 208, top + 144]
        } else {
            [0, 0, 256, height]
        };
        for (y0, y1, dx) in [(0, split_y, 0), (split_y, height, scroll[0])] {
            for (x0, x1, dy) in [(0, split_x, scroll[1]), (split_x, 256, 0)] {
                let (x0, x1) = (x0.max(aperture[0]), x1.min(aperture[2]));
                let (y0, y1) = (y0.max(aperture[1]), y1.min(aperture[3]));
                if x0 < x1 && y0 < y1 {
                    wrapped_outline(
                        ui,
                        response,
                        size,
                        [x0 + dx, y0 + dy],
                        [x1 - x0, y1 - y0],
                        self.zoom,
                        if dx != scroll[0] || dy != scroll[1] {
                            Color32::YELLOW
                        } else {
                            Color32::WHITE
                        },
                    );
                }
            }
        }
        ui.small("White · visible scroll window. Yellow · scroll lock region.");
    }

    fn sms_sprites(&mut self, ui: &mut Ui, v: Native<'_>, dirty: bool) {
        let sat = v.sat();
        ui.label(format!(
            "{} SAT entries · overflow {} · collision {}",
            sat.len(),
            v.v.status & 0x40 != 0,
            v.v.status & 0x20 != 0
        ));
        if let Some(line) = v.v.sprite_line {
            let selected: Vec<_> = v.v.sprite_selected.into_iter().flatten().collect();
            ui.label(format!("Scan line {line} · selected {selected:?}"));
        }
        if sat.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.sprite_layer, false, "Sprite table");
            ui.selectable_value(&mut self.sprite_layer, true, "Sprite layer");
        });
        let changed = self.controls(ui, false);
        if self.sprite_layer {
            self.sms_sprite_layer(ui, v, &sat, dirty || changed);
        } else {
            self.selected = self.selected.min(sat.len() - 1);
            self.sprite_columns(
                ui,
                |this, ui, height| {
                    ScrollArea::vertical()
                        .id_salt("native SAT")
                        .max_height(height)
                        .show(ui, |ui| {
                            for (i, s) in sat.iter().enumerate() {
                                if ui
                                    .selectable_value(
                                        &mut this.selected,
                                        i,
                                        format!(
                                            "#{i:02} · X {} Y {} · pattern ${:03X} · {}×{}",
                                            s.x, s.y, s.tile, s.width, s.height
                                        ),
                                    )
                                    .changed()
                                {
                                    this.canvases[4].invalid = true;
                                }
                            }
                        });
                },
                |this, ui| {
                    let entry = sat[this.selected];
                    let size = [entry.width, entry.height];
                    let response = this.canvases[4].show(
                        ui,
                        "Sprite preview",
                        size,
                        this.zoom,
                        dirty || changed,
                        |pixels| {
                            for (i, dst) in pixels.iter_mut().enumerate() {
                                *dst = v.sprite_pixel(entry, i % entry.width, i / entry.width);
                            }
                        },
                    );
                    let image = Arc::clone(this.canvases[4].image.as_ref().unwrap());
                    export::menu(
                        &response,
                        || Arc::clone(&image),
                        &format!("sprite-{:02}", this.selected),
                        Some(("Native sprite pattern bytes with a companion .pal for its palette line.",
                            &|| v.sprite_raw(entry))),
                        &mut this.actions,
                    );
                },
            );
        }
    }

    fn sms_sprite_layer(&mut self, ui: &mut Ui, v: Native<'_>, sat: &[Entry], dirty: bool) {
        let size = [256, usize::from(v.v.height)];
        ScrollArea::both()
            .id_salt("native sprite layer")
            .show(ui, |ui| {
                let response =
                    self.canvases[5].show(ui, "Sprite layer", size, self.zoom, dirty, |pixels| {
                        pixels.fill(Color32::TRANSPARENT);
                        for &entry in sat.iter().rev() {
                            for y in 0..entry.height {
                                for x in 0..entry.width {
                                    let (sx, sy) = (
                                        i32::from(entry.x) + x as i32,
                                        i32::from(entry.y) + y as i32,
                                    );
                                    if (0..256).contains(&sx) && (0..size[1] as i32).contains(&sy) {
                                        let colour = v.sprite_pixel(entry, x, y);
                                        if colour != Color32::TRANSPARENT {
                                            pixels[sy as usize * 256 + sx as usize] = colour;
                                        }
                                    }
                                }
                            }
                        }
                    });
                let image = Arc::clone(self.canvases[5].image.as_ref().unwrap());
                export::menu(
                    &response,
                    || Arc::clone(&image),
                    "sprite-layer",
                    None,
                    &mut self.actions,
                );
            });
        ui.small("SAT layout drawn in table order before raster sprite limits.");
    }

    fn sms_registers(ui: &mut Ui, v: SmsVdpDebug<'_>) {
        egui::Grid::new("native VDP registers").show(ui, |ui| {
            for (i, value) in v.registers.iter().enumerate() {
                ui.monospace(format!("R{i:02}"));
                ui.monospace(format!("${value:02X}"));
                ui.end_row();
            }
        });
        ui.monospace(format!(
            "Status ${:02X} · IRQ {}",
            v.status,
            if v.irq { "asserted" } else { "clear" }
        ));
        ui.monospace(format!(
            "Address ${:04X} · read buffer ${:02X}",
            v.address, v.read_buffer
        ));
        ui.monospace(format!(
            "Second command byte pending: {}",
            if v.second_command_byte { "yes" } else { "no" }
        ));
        ui.monospace(format!("H latch ${:02X}", v.h_latch));
        if v.revision == SmsVdpRevision::GameGear {
            ui.monospace(format!("CRAM byte latch ${:02X}", v.colour_latch));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_patterns_names_and_sprites_follow_the_board_colour_packing() {
        let mut vram = vec![0; 16384];
        let mut cram = [0; 64];
        // Pattern 1 row 0: colour 5 in column 0 (planes 0 and 2).
        vram[32..36].copy_from_slice(&[0x80, 0, 0x80, 0]);
        vram[0x2000] = 0x50; // Graphics I colours for patterns 0 through 7.
        // Name table uses palette 1 and flips horizontally.
        vram[0x3800..0x3802].copy_from_slice(&[1, 0x0a]);
        // First sprite (X 23, Y 2, pattern 1), then end marker.
        vram[0x3f00..0x3f02].copy_from_slice(&[1, 0xd0]);
        vram[0x3f80..0x3f82].copy_from_slice(&[23, 1]);
        for revision in [SmsVdpRevision::Sms2, SmsVdpRevision::GameGear] {
            let gg = revision == SmsVdpRevision::GameGear;
            if gg {
                cram[42..44].copy_from_slice(&[0x93, 0x0e]);
            } else {
                cram[21] = 0x39;
            }
            let v = Native::new(SmsVdpDebug {
                revision,
                vram: &vram,
                cram: if gg { &cram } else { &cram[..32] },
                registers: [4, 0x40, 0x0e, 0, 0, 0x7e, 0, 0, 0, 0, 0],
                raster: [0; 2],
                height: 192,
                status: 0,
                irq: false,
                address: 0,
                read_buffer: 0,
                second_command_byte: false,
                h_latch: 0,
                colour_latch: 0,
                sprite_line: None,
                sprite_selected: [None; 8],
            });
            assert_eq!(v.pattern(1, 0, 0, false), 5);
            let (_, entry) = v.name(0, 0);
            let expected = if gg { [51, 153, 238] } else { [85, 170, 255] };
            assert_eq!(v.name_pixel(entry, 7, 0, 0), rgb(expected));
            let sat = v.sat();
            assert_eq!(sat.len(), 1);
            assert_eq!((sat[0].x, sat[0].y, sat[0].tile), (23, 2, 1));
            assert_eq!(v.sprite_pixel(sat[0], 0, 0), rgb(expected));
            assert_eq!(v.sprite_pixel(sat[0], 1, 0), Color32::TRANSPARENT);
            assert_eq!(v.format.encode(v.format.channels(v.word(21))), v.word(21));

            let mut legacy = v.v;
            legacy.registers = [0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
            let legacy = Native::new(legacy);
            assert!(legacy.mode == Mode::GraphicsI);
            assert_eq!(legacy.legacy_pixel(4, 0, 0, 0), 5);
            let legacy_rgb = if gg { expected } else { [0, 0, 255] };
            assert_eq!(legacy.colour(5), rgb(legacy_rgb));
        }
    }
}
