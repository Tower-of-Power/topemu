// SPDX-License-Identifier: MPL-2.0
//! Game Boy PPU pages. All controls change only the debugger presentation.

use egui::{
    Color32, ColorImage, ComboBox, Grid, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, vec2,
};
use std::fmt::Write as _;
use top_host_api::{GbPpuRegisters, GbPpuView};

const BANK_BYTES: usize = 0x2000;
const SCREEN: [f32; 2] = [160., 144.];
const MAP_LABELS: [&str; 2] = ["$9800", "$9C00"];
const SCREEN_OUTLINE: Color32 = Color32::from_rgb(90, 225, 255);
const WINDOW_OUTLINE: Color32 = Color32::from_rgb(255, 195, 65);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Tiles,
    Tilemap,
    Oam,
    Palettes,
    Registers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Palette {
    DmgBg,
    DmgObj(usize),
    CgbBg(usize),
    CgbObj(usize),
}

impl Palette {
    fn label(self) -> String {
        match self {
            Self::DmgBg => "BGP".into(),
            Self::DmgObj(index) => format!("OBP{index}"),
            Self::CgbBg(index) => format!("CGB BG {index}"),
            Self::CgbObj(index) => format!("CGB OBJ {index}"),
        }
    }

    const fn is_cgb(self) -> bool {
        matches!(self, Self::CgbBg(_) | Self::CgbObj(_))
    }

    fn colors(self, view: &GbPpuView) -> [Color32; 4] {
        let regs = &view.registers;
        let color = view.color.as_ref();
        match self {
            Self::DmgBg => dmg_colors(regs.bgp, color.map(|c| cram_word_set(&c.bg_ram, 0))),
            Self::DmgObj(index) => dmg_colors(
                [regs.obp0, regs.obp1][index],
                color.map(|c| cram_word_set(&c.obj_ram, index)),
            ),
            Self::CgbBg(index) => color.map_or([Color32::BLACK; 4], |c| {
                cram_word_set(&c.bg_ram, index).map(rgb555)
            }),
            Self::CgbObj(index) => color.map_or([Color32::BLACK; 4], |c| {
                cram_word_set(&c.obj_ram, index).map(rgb555)
            }),
        }
    }
}

#[derive(Default)]
pub(super) struct Viewer {
    page: Page,
    bank: usize,
    map: usize,
    palette: Option<Palette>,
    texture: Option<TextureHandle>,
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &GbPpuView) {
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Page::Tiles, "Tiles"),
                (Page::Tilemap, "Tilemap"),
                (Page::Oam, "OAM"),
                (Page::Palettes, "Palettes"),
                (Page::Registers, "LCD registers"),
            ] {
                ui.selectable_value(&mut self.page, page, label);
            }
        });
        ui.separator();
        ScrollArea::both()
            .id_salt("gb-ppu")
            .show(ui, |ui| match self.page {
                Page::Tiles => self.tiles(ui, view),
                Page::Tilemap => self.tilemap(ui, view),
                Page::Oam => oam(ui, view),
                Page::Palettes => palettes(ui, view),
                Page::Registers => registers(ui, view),
            });
    }

    fn tiles(&mut self, ui: &mut Ui, view: &GbPpuView) {
        let has_cgb = view.color.is_some();
        if !has_cgb {
            self.bank = 0;
        }
        let palette = self.palette.get_or_insert(if native(view) {
            Palette::CgbBg(0)
        } else {
            Palette::DmgBg
        });
        if !has_cgb && palette.is_cgb() {
            *palette = Palette::DmgBg;
        }
        ui.horizontal(|ui| {
            for (bank, label) in [(0, "VRAM bank 0"), (1, "VRAM bank 1")] {
                if bank == 0 || has_cgb {
                    ui.selectable_value(&mut self.bank, bank, label);
                }
            }
            ComboBox::from_id_salt("gb-tile-palette")
                .selected_text(palette.label())
                .show_ui(ui, |ui| {
                    let choices = [Palette::DmgBg, Palette::DmgObj(0), Palette::DmgObj(1)]
                        .into_iter()
                        .chain((0..8).flat_map(|i| [Palette::CgbBg(i), Palette::CgbObj(i)]));
                    for choice in choices.filter(|choice| has_cgb || !choice.is_cgb()) {
                        ui.selectable_value(palette, choice, choice.label());
                    }
                });
        });
        let colors = palette.colors(view);
        let mut image = ColorImage::filled([128, 192], Color32::BLACK);
        for tile in 0..384 {
            let origin = [tile % 16 * 8, tile / 16 * 8];
            paint_tile(&mut image, origin, view, self.bank, tile, &colors, 0);
        }
        let response = image_widget(ui, &mut self.texture, image, vec2(256., 384.), "VRAM tiles");
        if let Some([x, y]) = hover_cell(&response, [16, 24]) {
            let tile = y * 16 + x;
            let address = 0x8000 + tile * 16;
            response.on_hover_text(format!(
                "Bank {} · tile ${tile:03X} · ${address:04X}",
                self.bank
            ));
        }
    }

    fn tilemap(&mut self, ui: &mut Ui, view: &GbPpuView) {
        let regs = &view.registers;
        ui.horizontal(|ui| {
            for (index, label) in MAP_LABELS.into_iter().enumerate() {
                ui.selectable_value(&mut self.map, index, label);
            }
            ui.label(if regs.lcdc & 0x10 == 0 {
                "Signed tile IDs ($9000 base)"
            } else {
                "Unsigned tile IDs ($8000 base)"
            });
        });
        let mut image = ColorImage::filled([256, 256], Color32::BLACK);
        for cell in 0..1024 {
            let entry = MapEntry::read(view, self.map, cell);
            let origin = [cell % 32 * 8, cell / 32 * 8];
            let colors = entry.palette().colors(view);
            paint_tile(
                &mut image,
                origin,
                view,
                entry.bank(),
                entry.tile,
                &colors,
                entry.flags,
            );
        }
        let response = image_widget(
            ui,
            &mut self.texture,
            image,
            vec2(512., 512.),
            "VRAM tilemap",
        );
        map_outlines(ui, &response, regs, self.map);
        if let Some([x, y]) = hover_cell(&response, [32, 32]) {
            let cell = y * 32 + x;
            let entry = MapEntry::read(view, self.map, cell);
            response.on_hover_text(entry.description(self.map, cell));
        }
    }
}

#[derive(Clone, Copy)]
struct MapEntry {
    id: u8,
    tile: usize,
    flags: u8,
    colors: bool,
}

impl MapEntry {
    fn read(view: &GbPpuView, map: usize, cell: usize) -> Self {
        let offset = 0x1800 + map * 0x400 + cell;
        let id = vram(view, 0, offset);
        let unsigned = view.registers.lcdc & 0x10 != 0;
        let tile = usize::from(id) + usize::from(!unsigned && id < 128) * 256;
        let colors = native(view);
        Self {
            id,
            tile,
            flags: if colors { vram(view, 1, offset) } else { 0 },
            colors,
        }
    }

    fn palette(self) -> Palette {
        if self.colors {
            Palette::CgbBg(usize::from(self.flags & 7))
        } else {
            Palette::DmgBg
        }
    }

    fn bank(self) -> usize {
        usize::from((self.flags >> 3) & 1)
    }

    fn description(self, map: usize, cell: usize) -> String {
        let address = 0x9800 + map * 0x400 + cell;
        let pattern = 0x8000 + self.tile * 16;
        let mut label = format!(
            "Map ${address:04X} · ID ${:02X} · tile ${pattern:04X}",
            self.id
        );
        if self.colors {
            let _ = write!(
                label,
                "\nAttr ${:02X} · bank {} · {}\nX flip {} · Y flip {} · priority {}",
                self.flags,
                self.bank(),
                self.palette().label(),
                self.flags & 0x20 != 0,
                self.flags & 0x40 != 0,
                self.flags & 0x80 != 0,
            );
        }
        label
    }
}

fn map_outlines(ui: &mut Ui, response: &Response, regs: &GbPpuRegisters, map: usize) {
    if regs.lcdc & 0x80 == 0 {
        return;
    }
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let scale = rect.width() / 256.;
    if usize::from((regs.lcdc >> 3) & 1) == map {
        ui.colored_label(SCREEN_OUTLINE, "Screen · SCX/SCY, wraps at map edges");
        for dy in [0., -256.] {
            for dx in [0., -256.] {
                let origin =
                    rect.min + scale * vec2(f32::from(regs.scx) + dx, f32::from(regs.scy) + dy);
                painter.rect_stroke(
                    Rect::from_min_size(origin, scale * vec2(SCREEN[0], SCREEN[1])),
                    0.,
                    Stroke::new(1.5, SCREEN_OUTLINE),
                    StrokeKind::Inside,
                );
            }
        }
    }
    let wx = f32::from(regs.wx) - 7.;
    let wy = f32::from(regs.wy);
    if regs.lcdc & 0x20 != 0
        && usize::from((regs.lcdc >> 6) & 1) == map
        && wx < SCREEN[0]
        && wy < SCREEN[1]
    {
        ui.colored_label(WINDOW_OUTLINE, "Window · nominal visible area from WX/WY");
        let origin = rect.min + scale * vec2((-wx).max(0.), 0.);
        let size = scale * vec2(SCREEN[0] - wx.max(0.), SCREEN[1] - wy);
        painter.rect_stroke(
            Rect::from_min_size(origin, size),
            0.,
            Stroke::new(1.5, WINDOW_OUTLINE),
            StrokeKind::Inside,
        );
    }
}

fn oam(ui: &mut Ui, view: &GbPpuView) {
    let count = view
        .oam
        .iter()
        .filter(|sprite| sprite.selected_yx.is_some())
        .count();
    let line = view.registers.line;
    let height = if view.registers.lcdc & 4 == 0 { 8 } else { 16 };
    ui.label(format!(
        "Line {line} · {count}/10 selected · 8×{height} OBJ"
    ));
    Grid::new("gb-oam").striped(true).show(ui, |ui| {
        for heading in [
            "Slot",
            "Sprite",
            "Screen X/Y",
            "Tile",
            "Flags",
            "Scan Y/X (raw)",
        ] {
            ui.strong(heading);
        }
        ui.end_row();
        for (index, sprite) in view.oam.iter().enumerate() {
            let [y, x, tile, flags] = sprite.bytes;
            let label = format!("{index:02}");
            if sprite.selected_yx.is_some() {
                ui.colored_label(WINDOW_OUTLINE, label);
            } else {
                ui.monospace(label);
            }
            sprite_preview(ui, view, tile, flags, height);
            ui.monospace(format!("{:4}, {:4}", i16::from(x) - 8, i16::from(y) - 16));
            ui.monospace(format!("${tile:02X}"));
            ui.monospace(format!("${flags:02X}"));
            if let Some([latched_y, latched_x]) = sprite.selected_yx {
                ui.colored_label(WINDOW_OUTLINE, format!("{latched_y:3}, {latched_x:3}"));
            } else {
                ui.label("—");
            }
            ui.end_row();
        }
    });
}

fn sprite_preview(ui: &mut Ui, view: &GbPpuView, tile: u8, flags: u8, height: u8) {
    let (bank, palette) = if native(view) {
        (
            usize::from((flags >> 3) & 1),
            Palette::CgbObj(usize::from(flags & 7)),
        )
    } else {
        (0, Palette::DmgObj(usize::from((flags >> 4) & 1)))
    };
    let colors = palette.colors(view);
    let tile = usize::from(if height == 16 { tile & 0xfe } else { tile });
    let (rect, _) = ui.allocate_exact_size(vec2(16., f32::from(height) * 2.), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 0., ui.visuals().extreme_bg_color);
    for y in 0..height {
        let row = if flags & 0x40 == 0 { y } else { height - 1 - y };
        for x in 0..8u8 {
            let column = if flags & 0x20 == 0 { x } else { 7 - x };
            let index = pixel(view, bank, tile, column, row);
            if index != 0 {
                let origin = rect.min + 2. * vec2(f32::from(x), f32::from(y));
                painter.rect_filled(Rect::from_min_size(origin, vec2(2., 2.)), 0., colors[index]);
            }
        }
    }
}

fn palettes(ui: &mut Ui, view: &GbPpuView) {
    let regs = &view.registers;
    Grid::new("gb-palettes").show(ui, |ui| {
        for (palette, raw) in [
            (Palette::DmgBg, regs.bgp),
            (Palette::DmgObj(0), regs.obp0),
            (Palette::DmgObj(1), regs.obp1),
        ] {
            ui.monospace(format!("{} ${raw:02X}", palette.label()));
            for (index, color) in (0..4).zip(palette.colors(view)) {
                let shade = (raw >> (index * 2)) & 3;
                let label = if index == 0 && palette != Palette::DmgBg {
                    format!("Index {index} · shade {shade} · transparent for OBJ")
                } else {
                    format!("Index {index} · shade {shade}")
                };
                swatch(ui, color, label);
            }
            ui.end_row();
        }
        if let Some(color) = &view.color {
            for (name, ram) in [("CGB BG", &color.bg_ram), ("CGB OBJ", &color.obj_ram)] {
                for palette in 0..8 {
                    ui.monospace(format!("{name} {palette}"));
                    for (index, word) in cram_word_set(ram, palette).into_iter().enumerate() {
                        swatch(ui, rgb555(word), format!("Index {index} · raw ${word:04X}"));
                    }
                    ui.end_row();
                }
            }
        }
    });
}

fn registers(ui: &mut Ui, view: &GbPpuView) {
    let r = &view.registers;
    let mode = view.color.as_ref().map_or("DMG family", |color| {
        if color.native {
            "CGB native"
        } else {
            "CGB compatibility"
        }
    });
    let line = r.line;
    let dot = r.dot;
    let physical = r.physical_mode;
    ui.label(format!(
        "{mode} · physical line {line}, dot {dot}, mode {physical}"
    ));
    Grid::new("gb-lcd").striped(true).show(ui, |ui| {
        for (name, val) in [
            ("LCDC ($FF40)", r.lcdc),
            ("STAT ($FF41)", r.stat),
            ("SCY ($FF42)", r.scy),
            ("SCX ($FF43)", r.scx),
            ("LY ($FF44)", r.ly),
            ("LYC ($FF45)", r.lyc),
            ("WY ($FF4A)", r.wy),
            ("WX ($FF4B)", r.wx),
        ] {
            ui.label(name);
            ui.monospace(format!("${val:02X} · {val}"));
            ui.end_row();
        }
        if let Some(color) = &view.color {
            ui.label("CPU VRAM bank (VBK)");
            ui.monospace(color.vbk.to_string());
            ui.end_row();
        }
        ui.label("Window screen X (WX − 7)");
        ui.monospace((i16::from(r.wx) - 7).to_string());
        ui.end_row();
        ui.label("Internal window row");
        ui.monospace(r.window_line.to_string());
        ui.end_row();
    });
    for (name, value, bits) in [
        (
            "LCDC",
            r.lcdc,
            [
                (7, "LCD"),
                (6, "Window $9C00"),
                (5, "Window"),
                (4, "Unsigned tiles"),
                (3, "BG $9C00"),
                (2, "8×16 OBJ"),
                (1, "OBJ"),
                (0, "BG / priority"),
            ]
            .as_slice(),
        ),
        (
            "STAT",
            r.stat,
            [
                (6, "LYC IRQ"),
                (5, "OAM IRQ"),
                (4, "VBlank IRQ"),
                (3, "HBlank IRQ"),
                (2, "LYC match"),
            ]
            .as_slice(),
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.strong(name);
            for &(bit, label) in bits {
                let state = if value & (1 << bit) == 0 { "off" } else { "on" };
                ui.label(format!("{label} {state}"));
            }
        });
    }
    ui.label(format!("STAT reported mode {}", r.stat & 3));
}

fn image_widget(
    ui: &mut Ui,
    texture: &mut Option<TextureHandle>,
    image: ColorImage,
    size: egui::Vec2,
    label: &str,
) -> Response {
    let handle = if let Some(handle) = texture {
        handle.set(image, TextureOptions::NEAREST);
        handle
    } else {
        texture.insert(
            ui.ctx()
                .load_texture("gb-ppu", image, TextureOptions::NEAREST),
        )
    };
    ui.add(egui::Image::new((handle.id(), size)).alt_text(label))
}

fn hover_cell(response: &Response, cells: [u8; 2]) -> Option<[usize; 2]> {
    let offset = response.hover_pos()? - response.rect.min;
    let step_x = response.rect.width() / f32::from(cells[0]);
    let step_y = response.rect.height() / f32::from(cells[1]);
    let x = (1..=cells[0]).position(|x| offset.x < f32::from(x) * step_x)?;
    let y = (1..=cells[1]).position(|y| offset.y < f32::from(y) * step_y)?;
    Some([x, y])
}

fn paint_tile(
    image: &mut ColorImage,
    origin: [usize; 2],
    view: &GbPpuView,
    bank: usize,
    tile: usize,
    colors: &[Color32; 4],
    flags: u8,
) {
    for y in 0..8u8 {
        for x in 0..8u8 {
            let col = if flags & 0x20 == 0 { x } else { 7 - x };
            let row = if flags & 0x40 == 0 { y } else { 7 - y };
            let target = [origin[0] + usize::from(x), origin[1] + usize::from(y)];
            image[(target[0], target[1])] = colors[pixel(view, bank, tile, col, row)];
        }
    }
}

fn pixel(view: &GbPpuView, bank: usize, tile: usize, col: u8, row: u8) -> usize {
    let offset = tile * 16 + usize::from(row) * 2;
    let shift = 7 - col;
    let lo = (vram(view, bank, offset) >> shift) & 1;
    let hi = (vram(view, bank, offset + 1) >> shift) & 1;
    usize::from(lo | hi << 1)
}

fn vram(view: &GbPpuView, bank: usize, offset: usize) -> u8 {
    view.vram
        .get(bank * BANK_BYTES + offset)
        .copied()
        .unwrap_or(0)
}

fn native(view: &GbPpuView) -> bool {
    view.color.as_ref().is_some_and(|color| color.native)
}

fn cram_word_set(ram: &[u8; 64], index: usize) -> [u16; 4] {
    core::array::from_fn(|color| {
        let offset = index * 8 + color * 2;
        u16::from_le_bytes([ram[offset], ram[offset + 1]])
    })
}

fn dmg_colors(mapping: u8, cram: Option<[u16; 4]>) -> [Color32; 4] {
    core::array::from_fn(|index| {
        let shade = (mapping >> (index * 2)) & 3;
        cram.map_or_else(
            || Color32::from_gray(255 - shade * 85),
            |colors| rgb555(colors[usize::from(shade)]),
        )
    })
}

const fn rgb555(word: u16) -> Color32 {
    const fn expand(value: u8) -> u8 {
        let component = value & 31;
        (component << 3) | (component >> 2)
    }
    let [lo, hi] = word.to_le_bytes();
    Color32::from_rgb(expand(lo), expand((lo >> 5) | (hi << 3)), expand(hi >> 2))
}

fn swatch(ui: &mut Ui, color: Color32, label: String) {
    let (rect, response) = ui.allocate_exact_size(vec2(28., 20.), Sense::hover());
    ui.painter().rect_filled(rect, 2., color);
    ui.painter().rect_stroke(
        rect,
        2.,
        ui.visuals().widgets.noninteractive.bg_stroke,
        StrokeKind::Inside,
    );
    response.on_hover_text(label);
}
