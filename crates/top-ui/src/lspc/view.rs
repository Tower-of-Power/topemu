// SPDX-License-Identifier: MPL-2.0
//! The LSPC viewer. Five pages share one snapshot: sprites, the fix map, both
//! palette banks, the tile browser and the raster. Saving a PNG copies the
//! picture on the page and does not touch the machine.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
use super::decode;
use crate::design;
use egui::{
    Color32, ColorImage, ImageData, Response, ScrollArea, Sense, TextureHandle, TextureOptions, Ui,
    Vec2,
};
use std::sync::Arc;
use top_host_api::{
    LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LspcFixBanking, LspcFixSource, LspcSpriteStore, LspcView,
};
use top_probe::lspc::{self, FixCell};

/// Which page is showing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Page {
    #[default]
    Sprites,
    Fix,
    Palettes,
    Tiles,
    Raster,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Sprites,
        Self::Fix,
        Self::Palettes,
        Self::Tiles,
        Self::Raster,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Sprites => "Sprites",
            Self::Fix => "Fix",
            Self::Palettes => "Palettes",
            Self::Tiles => "Tiles",
            Self::Raster => "Raster",
        }
    }
}

/// A PNG the host should offer to save.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Save {
    pub name: String,
    pub png: Vec<u8>,
}

/// The viewer's own selection. The snapshot stays with the caller.
pub struct Viewer {
    pub page: Page,
    /// Sprite 1 through 381.
    pub sprite: u16,
    line: u16,
    fix_column: u8,
    fix_row: u8,
    sprite_tile: u32,
    fix_tile: u16,
    fix_bank: u8,
    pen: u8,
    palette_index: u8,
    chart: Picture,
    map: Picture,
    banks: [Picture; 2],
    sprite_image: Picture,
    fix_image: Picture,
    raster: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self::showing(Page::Sprites)
    }
}

impl Viewer {
    #[must_use]
    pub fn showing(page: Page) -> Self {
        Self {
            page,
            sprite: 1,
            line: 0,
            fix_column: 0,
            fix_row: 0,
            sprite_tile: 0,
            fix_tile: 0,
            fix_bank: 0,
            pen: 1,
            palette_index: 0,
            chart: Picture::new("lspc-lines"),
            map: Picture::new("lspc-fix"),
            banks: [
                Picture::new("lspc-palette-0"),
                Picture::new("lspc-palette-1"),
            ],
            sprite_image: Picture::new("lspc-sprite-tile"),
            fix_image: Picture::new("lspc-fix-tile"),
            raster: Picture::new("lspc-raster"),
        }
    }

    /// The sprite tile, fix tile and fix bank the next capture should peek.
    /// The fix pair is the cell last painted, so the picture trails a selection
    /// by one frame.
    #[must_use]
    pub fn tile_request(&self) -> (u32, u16, u8) {
        (self.sprite_tile, self.fix_tile, self.fix_bank)
    }

    /// Paint one page. `sprite` and `fix` are the tiles last peeked for
    /// [`Self::tile_request`].
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &LspcView,
        sprite: Option<&[[u8; 16]; 16]>,
        fix: Option<&[[u8; 8]; 8]>,
    ) -> Option<Save> {
        ui.heading("LSPC");
        ui.horizontal_wrapped(|ui| {
            for page in Page::ALL {
                ui.selectable_value(&mut self.page, page, page.label());
            }
        });
        ui.separator();
        let save = match self.page {
            Page::Sprites => self.sprites(ui, view),
            Page::Fix => self.fix(ui, view, fix),
            Page::Palettes => self.palettes(ui, view),
            Page::Tiles => self.tiles(ui, view, sprite, fix),
            Page::Raster => self.raster_page(ui, view),
        };
        let cell = self.cell(view);
        self.fix_tile = cell.tile;
        self.fix_bank = cell.bank;
        save
    }

    fn sprites(&mut self, ui: &mut Ui, view: &LspcView) -> Option<Save> {
        ui.label("381 sprite control blocks");
        ui.weak("Sticky strips inherit Y and height. A line past 96 drops the later sprites.");
        let rows = lspc::strips(&view.vram);
        let counts = lspc::line_counts(&rows, view.mode_read);
        let line = usize::from(self.line).min(counts.len() - 1);
        self.line = u16::try_from(line).unwrap_or(0);
        let summary = decode::describe_line(self.line, counts[line]);
        if counts[line] > 96 {
            ui.colored_label(design::DARK.danger_text, summary);
        } else {
            ui.label(summary);
        }
        let chart = line_chart(&counts, line);
        let response = self.chart.show(ui, &chart, 2.);
        if let Some(pointer) = response.interact_pointer_pos() {
            let x = (pointer.x - response.rect.min.x) / 2.;
            if (0. ..counts.len() as f32).contains(&x) {
                self.line = x as u16;
            }
        }
        let save = save_button(ui, "lspc-sprites", &chart).or(export_menu(
            &response,
            "lspc-sprites",
            &chart,
        ));
        if let Some(strip) = rows.iter().find(|strip| strip.index == self.sprite) {
            ui.label(decode::describe_strip(strip));
            let row = lspc::sprite_row(
                &view.vram,
                strip.index,
                0,
                view.animation,
                view.substitution_disabled,
            );
            ui.label(format!(
                "Tile row 0 ${programmed:05X} fetched ${fetched:05X} palette {palette}{eight}{four}{flip}",
                programmed = row.programmed,
                fetched = row.fetched,
                palette = row.palette,
                eight = if row.eight_frame() { "  8-frame" } else { "" },
                four = if row.four_frame() { "  4-frame" } else { "" },
                flip = match (row.horizontal_flip(), row.vertical_flip()) {
                    (true, true) => "  flip H V",
                    (true, false) => "  flip H",
                    (false, true) => "  flip V",
                    (false, false) => "",
                },
            ));
        }
        if view.sprites_disabled {
            ui.label("Sprites disabled");
        }
        ScrollArea::vertical()
            .id_salt("lspc sprites")
            .max_height(280.)
            .show(ui, |ui| {
                for strip in &rows {
                    let text = decode::describe_strip(strip);
                    if ui
                        .selectable_label(strip.index == self.sprite, text)
                        .clicked()
                    {
                        self.sprite = strip.index;
                    }
                }
            });
        save
    }

    fn fix(&mut self, ui: &mut Ui, view: &LspcView, tile: Option<&[[u8; 8]; 8]>) -> Option<Save> {
        ui.label("Fix map");
        ui.label(fix_source(view));
        ui.label(fix_banking(view.fix_banking));
        let lines = lspc::visible_lines(view.mode_read);
        ui.weak(format!(
            "40 by 32 cells. Rows {}–{} are the visible aperture. Colour is the bank.",
            lines.start / 8,
            (lines.end - 1) / 8
        ));
        let image = fix_image(view, self.fix_column, self.fix_row);
        let response = self.map.show(ui, &image, 1.);
        if let Some(pointer) = response.interact_pointer_pos() {
            let local = pointer - response.rect.min;
            let column = (local.x / 8.).floor() as i32;
            let row = (local.y / 8.).floor() as i32;
            if (0..LSPC_FIX_COLUMNS as i32).contains(&column)
                && (0..LSPC_FIX_ROWS as i32).contains(&row)
            {
                self.fix_column = column as u8;
                self.fix_row = row as u8;
            }
        }
        let cell = self.cell(view);
        ui.label(decode::describe_fix(cell));
        let save =
            save_button(ui, "lspc-fix", &image).or(export_menu(&response, "lspc-fix", &image));
        if let Some(tile) = tile {
            let zoomed = pen_image(tile, 8);
            self.fix_image.show(ui, &zoomed, 1.);
        } else {
            ui.weak("This fix tile is outside the store.");
        }
        if view.fix_disabled {
            ui.label("Fix disabled");
        }
        save
    }

    fn palettes(&mut self, ui: &mut Ui, view: &LspcView) -> Option<Save> {
        ui.label("Palette banks");
        ui.label(if view.shadow {
            "Shadow latch on"
        } else {
            "Shadow latch off"
        });
        ui.label(format!(
            "Selected palette bank {}",
            usize::from(view.palette_bank)
        ));
        ui.weak(
            "Bit 15 darkens a pen. The shadow latch darkens every pen. Each row is one palette, pens 0–15.",
        );
        let picked_pen = std::cell::Cell::new(self.pen);
        let picked_palette = std::cell::Cell::new(self.palette_index);
        let save = std::cell::RefCell::new(None);
        let export_bank = palette_image(&view.palette, false, view.shadow);
        ui.horizontal_top(|ui| {
            for (bank, picture) in self.banks.iter_mut().enumerate() {
                let picked_pen = &picked_pen;
                let picked_palette = &picked_palette;
                let save = &save;
                ui.vertical(|ui| {
                    ui.label(format!("Palette bank {bank}"));
                    let image = palette_image(&view.palette, bank == 1, view.shadow);
                    let response = picture.show(ui, &image, 1.);
                    if let Some(pointer) = response.interact_pointer_pos() {
                        let local = pointer - response.rect.min;
                        let pen = (local.x / PALETTE_CELL as f32).floor() as i32;
                        let palette = (local.y / PALETTE_CELL as f32).floor() as i32;
                        if (0..16).contains(&pen) && (0..16).contains(&palette) {
                            picked_pen.set(pen as u8);
                            picked_palette.set(palette as u8);
                        }
                    }
                    keep_save(
                        save,
                        export_menu(&response, &format!("lspc-palette-{bank}"), &image),
                    );
                });
            }
            let picked_pen = picked_pen.get();
            let picked_palette = picked_palette.get();
            ui.vertical(|ui| {
                let index = usize::from(picked_palette) * 16 + usize::from(picked_pen);
                for bank in [false, true] {
                    let word = lspc::palette_word(&view.palette, bank, index);
                    ui.label(decode::describe_pen(
                        bank,
                        picked_palette,
                        picked_pen,
                        word,
                        view.shadow,
                    ));
                }
                keep_save(&save, save_button(ui, "lspc-palettes", &export_bank));
            });
        });
        self.pen = picked_pen.get();
        self.palette_index = picked_palette.get();
        save.into_inner()
    }

    fn tiles(
        &mut self,
        ui: &mut Ui,
        view: &LspcView,
        sprite: Option<&[[u8; 16]; 16]>,
        fix: Option<&[[u8; 8]; 8]>,
    ) -> Option<Save> {
        ui.label("Tile browser");
        ui.label(match view.sprite_store {
            LspcSpriteStore::Cartridge => "Sprite store: cartridge C ROM",
            LspcSpriteStore::Cd => "Sprite store: CD sprite RAM",
        });
        ui.label(match view.fix_source {
            LspcFixSource::Cartridge => "Fix store: cartridge S ROM",
            LspcFixSource::Board => "Fix store: board SFIX",
            LspcFixSource::Cd => "Fix store: CD fix RAM",
        });
        ui.weak("Pens use a fixed colour. Pen 0 is transparent. This is not a sprite's palette.");
        step_u32(ui, "sprite tile", &mut self.sprite_tile, view.sprite_tiles);
        ui.label(format!("Sprite tile {}", self.sprite_tile));
        let mut save = None;
        if let Some(tile) = sprite {
            let image = pen_image(tile, 8);
            let response = self.sprite_image.show(ui, &image, 1.);
            save = save_button(ui, "lspc-sprite-tile", &image).or(export_menu(
                &response,
                "lspc-sprite-tile",
                &image,
            ));
        } else {
            ui.weak("This sprite tile is outside the store.");
        }
        let cell = self.cell(view);
        ui.label(format!("Fix tile ${:04X} bank {}", cell.tile, cell.bank));
        if let Some(tile) = fix {
            let image = pen_image(tile, 8);
            self.fix_image.show(ui, &image, 1.);
        } else {
            ui.weak("This fix tile is outside the store.");
        }
        ui.label(format!("{} fix tiles", view.fix_tiles));
        save
    }

    fn raster_page(&mut self, ui: &mut Ui, view: &LspcView) -> Option<Save> {
        ui.label("Raster");
        let image = raster_image(view);
        let response = self.raster.show(ui, &image, 1.);
        let save = save_button(ui, "lspc-raster", &image).or(export_menu(
            &response,
            "lspc-raster",
            &image,
        ));
        egui::Grid::new("lspc-raster-facts")
            .num_columns(2)
            .spacing(egui::vec2(24., 2.))
            .show(ui, |ui| {
                raster_fact(ui, "Beam line", &view.beam_line.to_string());
                raster_fact(ui, "Beam dot", &view.beam_dot.to_string());
                raster_fact(ui, "Horizontal sync", on_off(view.hsync));
                raster_fact(ui, "Vertical sync", on_off(view.vsync));
                raster_fact(ui, "Vertical blank", on_off(view.vblank));
                raster_fact(ui, "Video", on_off(view.video_enabled));
                raster_fact(
                    ui,
                    "Sprites",
                    if view.sprites_disabled {
                        "disabled"
                    } else {
                        "enabled"
                    },
                );
                raster_fact(
                    ui,
                    "Fix",
                    if view.fix_disabled {
                        "disabled"
                    } else {
                        "enabled"
                    },
                );
                raster_fact(ui, "Animation counter", &view.animation.to_string());
                raster_fact(ui, "Animation divider", &view.animation_divider.to_string());
                raster_fact(ui, "Animation speed", &view.animation_speed.to_string());
                raster_fact(
                    ui,
                    "Auto-animation",
                    if view.substitution_disabled {
                        "off"
                    } else {
                        "on"
                    },
                );
                raster_fact(ui, "Raster read", &format!("${:04X}", view.mode_read));
            });
        ui.weak(
            "The strip is one line of 384 dots. The mark is the beam. Active dots sit in the brighter band.",
        );
        save
    }

    fn cell(&self, view: &LspcView) -> FixCell {
        lspc::fix_cell(
            &view.vram,
            &view.fix_banks,
            usize::from(self.fix_column),
            usize::from(self.fix_row),
        )
    }
}

/// One physical line. Active video is dots 28 through 347 (the 320-wide aperture).
const RASTER_DOTS: usize = 384;
const RASTER_ACTIVE_DOT: usize = 28;
const RASTER_ACTIVE_WIDTH: usize = 320;

fn raster_image(view: &LspcView) -> ColorImage {
    let height = 32;
    let mut image = ColorImage::filled([RASTER_DOTS, height], Color32::from_rgb(24, 24, 28));
    let blank = view.vblank || view.vsync;
    if !blank {
        for x in RASTER_ACTIVE_DOT..RASTER_ACTIVE_DOT + RASTER_ACTIVE_WIDTH {
            for y in 8..24 {
                image.pixels[y * RASTER_DOTS + x] = Color32::from_rgb(48, 72, 96);
            }
        }
    }
    let dot = usize::from(view.beam_dot).min(RASTER_DOTS - 1);
    let mark = if view.hsync || blank {
        Color32::from_rgb(196, 64, 64)
    } else {
        Color32::WHITE
    };
    for y in 0..height {
        image.pixels[y * RASTER_DOTS + dot] = mark;
    }
    image
}

fn fix_source(view: &LspcView) -> String {
    match view.fix_source {
        LspcFixSource::Cartridge => "Fix source: cartridge S ROM".to_owned(),
        LspcFixSource::Board => "Fix source: board SFIX".to_owned(),
        LspcFixSource::Cd => "Fix source: CD fix RAM".to_owned(),
    }
}

fn fix_banking(banking: LspcFixBanking) -> String {
    match banking {
        LspcFixBanking::None => "Fix banking: none".to_owned(),
        LspcFixBanking::PerLine => "Fix banking: per line".to_owned(),
        LspcFixBanking::PerTile => "Fix banking: per tile".to_owned(),
    }
}

fn step_u32(ui: &mut Ui, what: &str, value: &mut u32, count: u32) {
    ui.horizontal(|ui| {
        let last = count.saturating_sub(1);
        if ui
            .add_enabled(*value > 0, egui::Button::new(format!("Previous {what}")))
            .clicked()
        {
            *value = value.saturating_sub(1);
        }
        if ui
            .add_enabled(*value < last, egui::Button::new(format!("Next {what}")))
            .clicked()
        {
            *value = value.saturating_add(1).min(last);
        }
        ui.weak(format!("{count} tiles"));
    });
}

fn line_chart(counts: &[u16], selected: usize) -> ColorImage {
    let height = 48;
    let mut image = ColorImage::filled([counts.len(), height], Color32::from_rgb(24, 24, 28));
    for (x, &count) in counts.iter().enumerate() {
        let over = count > 96;
        let bar = if count == 0 {
            0
        } else {
            (usize::from(count.min(96)) * 40 / 96).max(1)
        };
        let color = if over {
            Color32::from_rgb(196, 64, 64)
        } else {
            Color32::from_rgb(72, 128, 196)
        };
        for y in (height - bar)..height {
            image.pixels[y * counts.len() + x] = color;
        }
        if x == selected {
            image.pixels[x] = Color32::WHITE;
        }
    }
    image
}

fn fix_image(view: &LspcView, column: u8, row: u8) -> ColorImage {
    let mut image = ColorImage::filled(
        [LSPC_FIX_COLUMNS * 8, LSPC_FIX_ROWS * 8],
        Color32::from_rgb(16, 16, 20),
    );
    for cell_row in 0..LSPC_FIX_ROWS {
        for cell_column in 0..LSPC_FIX_COLUMNS {
            let cell = lspc::fix_cell(&view.vram, &view.fix_banks, cell_column, cell_row);
            let color = bank_color(cell.bank, cell.palette);
            fill_cell(&mut image, cell_column * 8, cell_row * 8, 8, color);
            if cell_column == usize::from(column) && cell_row == usize::from(row) {
                outline(&mut image, cell_column * 8, cell_row * 8, 8, Color32::WHITE);
            }
        }
    }
    image
}

fn bank_color(bank: u8, palette: u8) -> Color32 {
    let base = match bank & 3 {
        0 => [48_u32, 96, 180],
        1 => [48, 150, 96],
        2 => [200, 132, 48],
        _ => [176, 64, 72],
    };
    let scale = 90 + u32::from(palette) * 10;
    Color32::from_rgb(
        (base[0] * scale / 255) as u8,
        (base[1] * scale / 255) as u8,
        (base[2] * scale / 255) as u8,
    )
}

/// One pen of palettes 0–15. Wide enough that a row of 16 reads as swatches.
const PALETTE_CELL: usize = 16;

fn palette_image(palette: &[u8], bank: bool, shadow: bool) -> ColorImage {
    let side = 16 * PALETTE_CELL;
    let mut image = ColorImage::filled([side, side], Color32::from_rgb(16, 16, 20));
    for palette_index in 0..16 {
        for pen in 0..16 {
            let word = lspc::palette_word(palette, bank, palette_index * 16 + pen);
            let [red, green, blue] = lspc::present(word, shadow);
            let x = pen * PALETTE_CELL;
            let y = palette_index * PALETTE_CELL;
            fill_cell(
                &mut image,
                x,
                y,
                PALETTE_CELL,
                Color32::from_rgb(red, green, blue),
            );
            if lspc::dark(word) {
                image.pixels[y * side + x] = Color32::WHITE;
            }
        }
    }
    image
}

/// Key and value on one row. The value's accessible name is the sentence the
/// gallery already looks up, such as "Beam line 40".
fn raster_fact(ui: &mut Ui, key: &str, value: &str) {
    ui.label(key);
    let shown = ui.label(value);
    let sentence = format!("{key} {value}");
    ui.ctx()
        .accesskit_node_builder(shown.id, |node| node.set_label(sentence));
    ui.end_row();
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn keep_save(slot: &std::cell::RefCell<Option<Save>>, next: Option<Save>) {
    let mut slot = slot.borrow_mut();
    if slot.is_none() {
        *slot = next;
    }
}

const PENS: [[u8; 3]; 16] = [
    [0, 0, 0],
    [232, 64, 64],
    [232, 160, 48],
    [224, 208, 64],
    [96, 192, 80],
    [48, 176, 160],
    [64, 144, 216],
    [96, 96, 208],
    [176, 80, 200],
    [216, 96, 144],
    [160, 160, 168],
    [96, 96, 104],
    [232, 232, 232],
    [120, 80, 48],
    [48, 96, 48],
    [48, 48, 96],
];

fn pen_image<const N: usize>(tile: &[[u8; N]; N], zoom: usize) -> ColorImage {
    let side = N * zoom;
    let mut image = ColorImage::filled([side, side], Color32::TRANSPARENT);
    for (row, line) in tile.iter().enumerate() {
        for (column, pen) in line.iter().enumerate() {
            let pen = usize::from(*pen & 15);
            for y in 0..zoom {
                for x in 0..zoom {
                    let color = if pen == 0 {
                        checker(column * zoom + x, row * zoom + y)
                    } else {
                        let [red, green, blue] = PENS[pen];
                        Color32::from_rgb(red, green, blue)
                    };
                    image.pixels[(row * zoom + y) * side + column * zoom + x] = color;
                }
            }
        }
    }
    image
}

fn checker(x: usize, y: usize) -> Color32 {
    if (x / 4 + y / 4).is_multiple_of(2) {
        Color32::from_rgb(32, 32, 36)
    } else {
        Color32::from_rgb(52, 52, 58)
    }
}

fn fill_cell(image: &mut ColorImage, x: usize, y: usize, side: usize, color: Color32) {
    for row in y..y + side {
        for column in x..x + side {
            image.pixels[row * image.size[0] + column] = color;
        }
    }
}

fn outline(image: &mut ColorImage, x: usize, y: usize, side: usize, color: Color32) {
    for offset in 0..side {
        image.pixels[y * image.size[0] + x + offset] = color;
        image.pixels[(y + side - 1) * image.size[0] + x + offset] = color;
        image.pixels[(y + offset) * image.size[0] + x] = color;
        image.pixels[(y + offset) * image.size[0] + x + side - 1] = color;
    }
}

fn save_button(ui: &mut Ui, name: &str, image: &ColorImage) -> Option<Save> {
    ui.button("Save PNG…")
        .clicked()
        .then(|| encode(name, image))
}

fn export_menu(response: &Response, name: &str, image: &ColorImage) -> Option<Save> {
    let mut save = None;
    let owned = image.clone();
    let name = name.to_owned();
    response.context_menu(|ui| {
        if ui.button("Save image…").clicked() {
            save = Some(encode(&name, &owned));
            ui.close();
        }
    });
    save
}

fn encode(name: &str, image: &ColorImage) -> Save {
    Save {
        name: name.to_owned(),
        png: crate::vdp::png(image).unwrap_or_default(),
    }
}

pub(crate) struct Picture {
    title: &'static str,
    image: Option<Arc<ColorImage>>,
    texture: Option<TextureHandle>,
}

impl Picture {
    pub(crate) fn new(title: &'static str) -> Self {
        Self {
            title,
            image: None,
            texture: None,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, image: &ColorImage, zoom: f32) -> Response {
        let fresh = Arc::new(image.clone());
        if self
            .image
            .as_ref()
            .is_none_or(|kept| kept.pixels != fresh.pixels || kept.size != fresh.size)
        {
            self.image = Some(Arc::clone(&fresh));
            let data = ImageData::Color(Arc::clone(&fresh));
            if let Some(texture) = &mut self.texture {
                texture.set(data, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    self.title,
                    data,
                    TextureOptions::NEAREST,
                ));
            }
        }
        let size = Vec2::new(image.size[0] as f32, image.size[1] as f32) * zoom;
        ui.add(
            egui::Image::new((self.texture.as_ref().expect("viewer texture").id(), size))
                .sense(Sense::click())
                .alt_text(self.title),
        )
    }
}
