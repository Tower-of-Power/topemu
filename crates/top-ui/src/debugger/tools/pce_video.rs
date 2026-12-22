// SPDX-License-Identifier: MPL-2.0
//! PC Engine VDC viewers: tiles, BAT, SATB, palette, registers and the raster
//! log (#597). `SuperGrafx` sessions pick either VDC and see the VPC.
//! Register and bit mnemonics follow the chip and are not translated.

use super::super::Command;
use egui::{
    Color32, ColorImage, ComboBox, Grid, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, vec2,
};
use top_host_api::{
    PCE_VIDEO_CELLS_PER_LINE, PCE_VIDEO_SPRITES, PceRasterField, PceRasterLog, PceSprite,
    PceVideoDebug, WorkspaceCommand as Action, pce_rgb,
};
use top_i18n::t;

const OUTLINE: Color32 = Color32::from_rgb(90, 225, 255);
const WARNING: Color32 = Color32::from_rgb(255, 195, 65);
const MISSING: Color32 = Color32::from_rgb(255, 0, 255);
/// BG tiles in VRAM and 16×16 sprite cells in VRAM.
const TILES: usize = 2048;
const CELLS: usize = 512;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Tiles,
    Bat,
    Sprites,
    Palette,
    Registers,
    Raster,
}

#[derive(Default)]
pub(super) struct Viewer {
    chip: u8,
    page: Page,
    /// Show sprite cells instead of background tiles.
    sprite_cells: bool,
    palette: u8,
    pair: bool,
    line: u16,
    previous_field: bool,
    textures: [Option<TextureHandle>; 2],
}

impl Viewer {
    /// The VDC to sample.
    pub(super) const fn chip(&self) -> u8 {
        self.chip
    }

    /// The session no longer has the chosen VDC.
    pub(super) fn reset_chip(&mut self) {
        self.chip = 0;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &PceVideoDebug,
        tracking: Option<bool>,
        log: Option<&PceRasterLog>,
    ) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            if view.chips > 1 {
                for chip in 0..view.chips {
                    ui.selectable_value(
                        &mut self.chip,
                        chip,
                        t!("shell-debugger-pce-vdc", number = u32::from(chip) + 1),
                    );
                }
                ui.separator();
            } else {
                self.chip = 0;
            }
            for (page, label) in [
                (Page::Tiles, t!("shell-debugger-pce-tiles")),
                (Page::Bat, "BAT".into()),
                (Page::Sprites, "SATB".into()),
                (Page::Palette, t!("shell-debugger-pce-palette")),
                (Page::Registers, t!("shell-debugger-pce-registers")),
                (Page::Raster, t!("shell-debugger-pce-raster")),
            ] {
                ui.selectable_value(&mut self.page, page, label);
            }
        });
        ui.separator();
        // The sample can still be of the other VDC right after a switch.
        if view.chip != self.chip {
            ui.label(t!("shell-debugger-pce-reading"));
            return None;
        }
        ScrollArea::both()
            .id_salt("pce-video")
            .show(ui, |ui| match self.page {
                Page::Tiles => self.tiles(ui, view),
                Page::Bat => self.bat(ui, view),
                Page::Sprites => self.sprites(ui, view),
                Page::Palette => palette(ui, view),
                Page::Registers => {
                    registers(ui, view);
                    None
                }
                Page::Raster => self.raster(ui, view, tracking, log),
            })
            .inner
    }

    fn tiles(&mut self, ui: &mut Ui, view: &PceVideoDebug) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.sprite_cells,
                false,
                t!("shell-debugger-pce-background-tiles"),
            );
            ui.selectable_value(
                &mut self.sprite_cells,
                true,
                t!("shell-debugger-pce-sprite-cells"),
            );
            ComboBox::from_id_salt("pce-tile-palette")
                .selected_text(t!(
                    "shell-debugger-pce-palette-number",
                    number = u32::from(self.palette)
                ))
                .show_ui(ui, |ui| {
                    for index in 0..16 {
                        ui.selectable_value(
                            &mut self.palette,
                            index,
                            t!(
                                "shell-debugger-pce-palette-number",
                                number = u32::from(index)
                            ),
                        );
                    }
                });
            if self.sprite_cells && view.sprites_two_bit() {
                ui.checkbox(&mut self.pair, t!("shell-debugger-pce-plane-pair"));
            }
        });
        let bank = if self.sprite_cells { 256 } else { 0 };
        let base = bank + usize::from(self.palette) * 16;
        let image = if self.sprite_cells {
            let mut image = ColorImage::filled([256, CELLS / 16 * 16], Color32::TRANSPARENT);
            for cell in 0..CELLS {
                let origin = [cell % 16 * 16, cell / 16 * 16];
                for row in 0..16_u8 {
                    let colors = view.sprite_cell_row(low16(cell), row, self.pair);
                    for (x, color) in colors.into_iter().enumerate() {
                        image[(origin[0] + x, origin[1] + usize::from(row))] =
                            indexed(view, base, color);
                    }
                }
            }
            image
        } else {
            let mut image = ColorImage::filled([256, TILES / 32 * 8], Color32::TRANSPARENT);
            for tile in 0..TILES {
                let origin = [tile % 32 * 8, tile / 32 * 8];
                for row in 0..8_u8 {
                    let Some(colors) = view.tile_row(low16(tile), row) else {
                        continue;
                    };
                    for (x, color) in colors.into_iter().enumerate() {
                        image[(origin[0] + x, origin[1] + usize::from(row))] =
                            indexed(view, base, color);
                    }
                }
            }
            image
        };
        let name = if self.sprite_cells {
            "pce-sprite-cells"
        } else {
            "pce-tiles"
        };
        let save = save_button(ui, name, &image);
        let size = vec2(512., 1024.);
        let response = picture(ui, &mut self.textures[0], image.clone(), size, name);
        let menu = export_menu(&response, name, &image);
        if self.sprite_cells {
            if let Some([x, y]) = hover_cell(&response, [16, CELLS / 16]) {
                let cell = y * 16 + x;
                response.on_hover_text(t!(
                    "shell-debugger-pce-cell-hover",
                    cell = hex(cell, 3),
                    address = hex(cell * 64, 4)
                ));
            }
        } else if let Some([x, y]) = hover_cell(&response, [32, TILES / 32]) {
            let tile = y * 32 + x;
            response.on_hover_text(t!(
                "shell-debugger-pce-tile-hover",
                tile = hex(tile, 3),
                address = hex(tile * 16, 4)
            ));
        }
        save.or(menu)
    }

    fn bat(&mut self, ui: &mut Ui, view: &PceVideoDebug) -> Option<Command> {
        let (width, height) = view.bat_size();
        ui.label(t!(
            "shell-debugger-pce-bat-size",
            width = u32::from(width),
            height = u32::from(height)
        ));
        ui.colored_label(OUTLINE, t!("shell-debugger-pce-bat-window"));
        let size = [usize::from(width) * 8, usize::from(height) * 8];
        let mut image = ColorImage::filled(size, color(view, 0));
        for cell_y in 0..height {
            for cell_x in 0..width {
                let Some((tile, palette)) = view.bat_entry(cell_x, cell_y) else {
                    continue;
                };
                for row in 0..8_u8 {
                    let colors = view.tile_row(tile, row);
                    let y = usize::from(cell_y) * 8 + usize::from(row);
                    for x in 0..8 {
                        image[(usize::from(cell_x) * 8 + x, y)] =
                            colors.map_or(MISSING, |colors| {
                                if colors[x] == 0 {
                                    color(view, 0)
                                } else {
                                    color(view, usize::from(palette) * 16 + usize::from(colors[x]))
                                }
                            });
                    }
                }
            }
        }
        let save = save_button(ui, "pce-bat", &image);
        let points = vec2(f32::from(width) * 8., f32::from(height) * 8.);
        let response = picture(ui, &mut self.textures[1], image.clone(), points, "BAT");
        let menu = export_menu(&response, "pce-bat", &image);
        scroll_window(ui, &response, view, points);
        if let Some([x, y]) = hover_cell(&response, [usize::from(width), usize::from(height)])
            && let Some((tile, palette)) = view.bat_entry(low16(x), low16(y))
        {
            response.on_hover_text(t!(
                "shell-debugger-pce-bat-hover",
                column = u32::try_from(x).unwrap_or_default(),
                row = u32::try_from(y).unwrap_or_default(),
                tile = hex(usize::from(tile), 3),
                palette = u32::from(palette)
            ));
        }
        save.or(menu)
    }

    fn sprites(&mut self, ui: &mut Ui, view: &PceVideoDebug) -> Option<Command> {
        let lines = view.display_lines();
        self.line = self.line.min(lines - 1);
        let over: Vec<u16> = (0..lines)
            .filter(|&line| view.line_load(line).overflow())
            .collect();
        if over.is_empty() {
            ui.label(t!("shell-debugger-pce-no-overflow"));
        } else {
            ui.colored_label(
                WARNING,
                t!("shell-debugger-pce-overflow-lines", lines = ranges(&over)),
            );
        }
        ui.add(
            egui::Slider::new(&mut self.line, 0..=lines - 1)
                .text(t!("shell-debugger-pce-display-line")),
        );
        let load = view.line_load(self.line);
        ui.label(t!(
            "shell-debugger-pce-line-load",
            line = u32::from(self.line),
            cells = u32::from(load.cells),
            limit = u32::from(PCE_VIDEO_CELLS_PER_LINE)
        ));
        ui.weak(t!("shell-debugger-pce-selection-note"));
        let mut command = None;
        Grid::new("pce-satb").striped(true).show(ui, |ui| {
            for heading in [
                "#".into(),
                t!("shell-debugger-pce-image"),
                "X, Y".into(),
                t!("shell-debugger-pce-size"),
                t!("shell-debugger-pce-pattern"),
                t!("shell-debugger-pce-palette"),
                t!("shell-debugger-pce-priority"),
                t!("shell-debugger-pce-flip"),
                t!("shell-debugger-pce-on-line"),
            ] {
                ui.strong(heading);
            }
            ui.end_row();
            for index in 0..PCE_VIDEO_SPRITES {
                let Some(sprite) = view.sprite(index) else {
                    break;
                };
                let dropped = load.dropped & (1 << index) != 0;
                let shown = load.sprites & (1 << index) != 0;
                ui.monospace(format!("{index:02}"));
                if let Some(save) = sprite_preview(ui, view, index, &sprite) {
                    command = Some(save);
                }
                ui.monospace(format!("{:4}, {:4}", sprite.x, sprite.y));
                ui.monospace(format!("{}×{}", sprite.width, sprite.height));
                ui.monospace(format!("${:03X}", sprite.pattern));
                ui.monospace(sprite.palette.to_string());
                ui.label(if sprite.foreground {
                    t!("shell-debugger-pce-front")
                } else {
                    t!("shell-debugger-pce-behind")
                });
                ui.monospace(format!(
                    "{}{}",
                    if sprite.flip_x { "X" } else { "-" },
                    if sprite.flip_y { "Y" } else { "-" }
                ));
                match (shown, dropped) {
                    (true, false) => ui.label(t!("shell-debugger-pce-shown")),
                    (true, true) => {
                        ui.colored_label(WARNING, t!("shell-debugger-pce-partly-dropped"))
                    }
                    (false, true) => {
                        ui.colored_label(WARNING, t!("shell-debugger-pce-sprite-dropped"))
                    }
                    (false, false) => ui.label("—"),
                };
                ui.end_row();
            }
        });
        command
    }

    fn raster(
        &mut self,
        ui: &mut Ui,
        view: &PceVideoDebug,
        tracking: Option<bool>,
        log: Option<&PceRasterLog>,
    ) -> Option<Command> {
        let beam = &view.beam;
        ui.label(t!(
            "shell-debugger-pce-beam",
            line = u32::from(beam.line),
            clocks = u32::from(beam.h),
            counter = u32::from(beam.relative_line)
        ));
        display_window(ui, view);
        transfers(ui, view);
        let on = tracking?;
        let command = ui
            .horizontal_wrapped(|ui| {
                let toggle = if on {
                    t!("shell-debugger-pce-stop-capture")
                } else {
                    t!("shell-debugger-pce-start-capture")
                };
                if ui.button(toggle).clicked() {
                    return Some(Action::PceRaster(!on));
                }
                if on && ui.button(t!("shell-debugger-pce-clear-capture")).clicked() {
                    return Some(Action::ClearPceRaster);
                }
                None
            })
            .inner
            .map(Command::Workspace);
        ui.weak(t!("shell-debugger-pce-capture-hint"));
        if let Some(log) = log.filter(|log| !log.fields.is_empty()) {
            if log.fields.len() > 1 {
                ui.checkbox(
                    &mut self.previous_field,
                    t!("shell-debugger-pce-previous-field"),
                );
            }
            let back = usize::from(self.previous_field && log.fields.len() > 1);
            let field = &log.fields[log.fields.len() - 1 - back];
            raster_table(ui, field, usize::from(view.chip));
        }
        command
    }
}

fn raster_table(ui: &mut Ui, field: &PceRasterField, chip: usize) {
    ui.label(t!(
        "shell-debugger-pce-field",
        field = field.field.to_string()
    ));
    Grid::new("pce-raster").striped(true).show(ui, |ui| {
        for heading in [
            t!("shell-debugger-pce-line"),
            t!("shell-debugger-pce-counter"),
            "RCR".into(),
            "BXR, BYR".into(),
            t!("shell-debugger-pce-state"),
            "IRQ".into(),
            t!("shell-debugger-pce-compare-clock"),
            "SATB DMA".into(),
            "VRAM DMA".into(),
            "CPU".into(),
        ] {
            ui.strong(heading);
        }
        ui.end_row();
        for row in field.lines.get(chip).into_iter().flatten() {
            ui.monospace(row.line.to_string());
            ui.monospace(row.relative_line.to_string());
            // RCR values are the raster counter plus $40.
            let hit = row.rcr.checked_sub(0x40) == Some(row.relative_line);
            if hit && row.cr & 4 != 0 {
                ui.colored_label(OUTLINE, format!("${:03X}", row.rcr));
            } else {
                ui.monospace(format!("${:03X}", row.rcr));
            }
            ui.monospace(format!("{}, {}", row.bxr, row.byr));
            ui.label(if row.burst {
                t!("shell-debugger-pce-burst")
            } else if row.display {
                t!("shell-debugger-pce-display")
            } else {
                t!("shell-debugger-pce-blanking")
            });
            ui.monospace(status_names(row.status));
            ui.monospace(
                row.rcr_dot
                    .map_or_else(|| "—".into(), |dot| dot.to_string()),
            );
            for words in [row.satb_words, row.vram_dma_words, row.cpu_words] {
                ui.monospace(words.to_string());
            }
            ui.end_row();
        }
    });
}

/// The status bits by their manual mnemonics.
fn status_names(status: u8) -> String {
    let names: Vec<_> = ["CR", "OR", "RR", "DS", "DV", "VD"]
        .into_iter()
        .enumerate()
        .filter(|(bit, _)| status & (1 << bit) != 0)
        .map(|(_, name)| name)
        .collect();
    names.join(" ")
}

fn display_window(ui: &mut Ui, view: &PceVideoDebug) {
    let [hsr, hdr, vpr, vdw, vcr] = [10, 11, 12, 13, 14].map(|index| view.registers[index]);
    ui.label(t!(
        "shell-debugger-pce-horizontal",
        sync = u32::from(((hsr & 31) + 1) * 8),
        start = u32::from((((hsr >> 8) & 127) + 1) * 8),
        width = u32::from(view.display_width()),
        end = u32::from((((hdr >> 8) & 127) + 1) * 8)
    ));
    ui.label(t!(
        "shell-debugger-pce-vertical",
        sync = u32::from((vpr & 31) + 1),
        start = u32::from((vpr >> 8) + 2),
        height = u32::from((vdw & 0x1ff) + 1),
        end = u32::from(vcr & 0xff)
    ));
    ui.label(if view.beam.burst {
        t!("shell-debugger-pce-burst-on")
    } else {
        t!("shell-debugger-pce-burst-off")
    });
}

fn transfers(ui: &mut Ui, view: &PceVideoDebug) {
    let [dcr, source, destination, length, satb] =
        [15, 16, 17, 18, 19].map(|index| view.registers[index]);
    ui.label(t!(
        "shell-debugger-pce-vram-dma",
        source = hex(usize::from(source), 4),
        destination = hex(usize::from(destination), 4),
        length = hex(usize::from(length), 4)
    ));
    let address = hex(usize::from(satb), 4);
    ui.label(if dcr & 16 == 0 {
        t!("shell-debugger-pce-satb-once", source = address)
    } else {
        t!("shell-debugger-pce-satb-repeat", source = address)
    });
}

fn registers(ui: &mut Ui, view: &PceVideoDebug) {
    Grid::new("pce-registers").striped(true).show(ui, |ui| {
        for (index, name) in [
            (0, "MAWR"),
            (1, "MARR"),
            (2, "VWR"),
            (5, "CR"),
            (6, "RCR"),
            (7, "BXR"),
            (8, "BYR"),
            (9, "MWR"),
            (10, "HSR"),
            (11, "HDR"),
            (12, "VPR"),
            (13, "VDW"),
            (14, "VCR"),
            (15, "DCR"),
            (16, "SOUR"),
            (17, "DESR"),
            (18, "LENR"),
            (19, "DVSSR"),
        ] {
            let value = view.registers[index];
            ui.monospace(format!("${index:02X} {name}"));
            ui.monospace(format!("${value:04X}"));
            ui.monospace(decode(index, value));
            ui.end_row();
        }
        for (name, value) in [
            ("AR", u16::from(view.selected_register)),
            ("SR", u16::from(view.status)),
            ("VCE CR", u16::from(view.vce_control)),
            ("VCE CTA", view.palette_address),
        ] {
            ui.monospace(name);
            ui.monospace(format!("${value:04X}"));
            ui.monospace(match name {
                "SR" => status_names(view.status),
                "VCE CR" => format!(
                    "/{} · {}{}",
                    view.beam.divider,
                    view.beam.frame_lines,
                    if value & 0x80 == 0 { "" } else { " · mono" }
                ),
                _ => String::new(),
            });
            ui.end_row();
        }
    });
    let Some(vpc) = view.vpc else {
        return;
    };
    ui.separator();
    ui.strong("VPC");
    let [low, high] = vpc.priority;
    ui.monospace(format!("$08 ${low:02X} · $09 ${high:02X}"));
    // $08 holds the both and window-2-only regions, $09 window-1-only and none.
    for (name, nibble) in [
        ("W1+W2", low & 15),
        ("W2", low >> 4),
        ("W1", high & 15),
        ("—", high >> 4),
    ] {
        ui.monospace(format!(
            "{name}: VDC1 {} · VDC2 {} · PRI {}",
            nibble & 1,
            (nibble >> 1) & 1,
            nibble >> 2
        ));
    }
    for (number, width) in (1_u32..).zip(vpc.widths) {
        ui.label(t!(
            "shell-debugger-pce-window",
            number = number,
            width = u32::from(width)
        ));
    }
    ui.label(t!(
        "shell-debugger-pce-st-target",
        number = u32::from(vpc.st_target) + 1
    ));
}

fn decode(index: usize, value: u16) -> String {
    let flags = |names: &[(u16, &str)]| {
        names
            .iter()
            .filter(|(mask, _)| value & mask != 0)
            .map(|(_, name)| *name)
            .collect::<Vec<_>>()
            .join(" ")
    };
    match index {
        5 => format!(
            "{} +{}",
            flags(&[
                (1, "IE-CR"),
                (2, "IE-OR"),
                (4, "IE-RR"),
                (8, "IE-VD"),
                (0x40, "SB"),
                (0x80, "BB"),
            ]),
            [1, 32, 64, 128][usize::from((value >> 11) & 3)]
        ),
        9 => format!(
            "VM={} SM={} {}×{}{}",
            value & 3,
            (value >> 2) & 3,
            [32, 64, 128, 128][usize::from((value >> 4) & 3)],
            if value & 0x40 == 0 { 32 } else { 64 },
            if value & 0x80 == 0 { "" } else { " CG1" }
        ),
        15 => flags(&[
            (1, "DSC"),
            (2, "DVC"),
            (4, "SOUR−"),
            (8, "DESR−"),
            (16, "DSR"),
        ]),
        _ => String::new(),
    }
}

fn palette(ui: &mut Ui, view: &PceVideoDebug) -> Option<Command> {
    let mut image = ColorImage::filled([16, 32], Color32::BLACK);
    for (index, pixel) in image.pixels.iter_mut().enumerate() {
        *pixel = color(view, index);
    }
    let save = save_button(ui, "pce-palette", &image);
    for (title, bank) in [
        (t!("shell-debugger-pce-background-palettes"), 0_usize),
        (t!("shell-debugger-pce-sprite-palettes"), 256),
    ] {
        ui.strong(title);
        Grid::new(("pce-palettes", bank))
            .spacing(vec2(2., 2.))
            .show(ui, |ui| {
                for row in 0..16 {
                    ui.monospace(format!("{row:2}"));
                    for column in 0..16 {
                        let index = bank + row * 16 + column;
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(18., 16.), Sense::hover());
                        ui.painter().rect_filled(rect, 2., color(view, index));
                        response.on_hover_text(t!(
                            "shell-debugger-pce-entry",
                            index = hex(index, 3),
                            value = hex(
                                usize::from(view.palette.get(index).copied().unwrap_or(0)),
                                3
                            )
                        ));
                    }
                    ui.end_row();
                }
            });
    }
    save
}

fn sprite_preview(
    ui: &mut Ui,
    view: &PceVideoDebug,
    index: usize,
    sprite: &PceSprite,
) -> Option<Command> {
    let base = 256 + usize::from(sprite.palette) * 16;
    let (rect, response) = ui.allocate_exact_size(
        vec2(f32::from(sprite.width), f32::from(sprite.height)),
        Sense::click(),
    );
    let pixel = |x, y| indexed(view, base, view.sprite_pixel(sprite, x, y));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0., ui.visuals().extreme_bg_color);
        for y in 0..sprite.height {
            for x in 0..sprite.width {
                let shade = pixel(x, y);
                if shade != Color32::TRANSPARENT {
                    let origin = rect.min + vec2(f32::from(x), f32::from(y));
                    painter.rect_filled(Rect::from_min_size(origin, vec2(1., 1.)), 0., shade);
                }
            }
        }
    }
    let mut command = None;
    response.context_menu(|ui| {
        // Built only while the menu is open.
        let mut image = ColorImage::filled(
            [usize::from(sprite.width), usize::from(sprite.height)],
            Color32::TRANSPARENT,
        );
        for y in 0..sprite.height {
            for x in 0..sprite.width {
                image[(usize::from(x), usize::from(y))] = pixel(x, y);
            }
        }
        if ui.button(t!("shell-debugger-pce-copy-image")).clicked() {
            ui.ctx().copy_image(image.clone());
            ui.close();
        }
        if ui.button(t!("shell-debugger-pce-save-image")).clicked() {
            command = Some(encode(&format!("pce-sprite-{index:02}"), &image));
            ui.close();
        }
    });
    command
}

/// Outline the programmed screen window on the BAT, wrapping at its edges.
fn scroll_window(ui: &Ui, response: &Response, view: &PceVideoDebug, map: egui::Vec2) {
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let scale = rect.width() / map.x;
    let x = f32::from(view.registers[7]).rem_euclid(map.x);
    let y = f32::from(view.registers[8]).rem_euclid(map.y);
    let size = scale
        * vec2(
            f32::from(view.display_width()).min(map.x),
            f32::from(view.display_lines()).min(map.y),
        );
    for dy in [0., -map.y] {
        for dx in [0., -map.x] {
            let origin = rect.min + scale * vec2(x + dx, y + dy);
            painter.rect_stroke(
                Rect::from_min_size(origin, size),
                0.,
                Stroke::new(1.5, OUTLINE),
                StrokeKind::Inside,
            );
        }
    }
}

fn color(view: &PceVideoDebug, index: usize) -> Color32 {
    let [r, g, b] = pce_rgb(view.palette.get(index).copied().unwrap_or(0));
    Color32::from_rgb(r, g, b)
}

/// Color nibble zero is transparent.
fn indexed(view: &PceVideoDebug, base: usize, value: u8) -> Color32 {
    if value == 0 {
        Color32::TRANSPARENT
    } else {
        color(view, base + usize::from(value))
    }
}

fn save_button(ui: &mut Ui, name: &str, image: &ColorImage) -> Option<Command> {
    ui.button(t!("shell-debugger-pce-save-png"))
        .clicked()
        .then(|| encode(name, image))
}

fn export_menu(response: &Response, name: &str, image: &ColorImage) -> Option<Command> {
    let mut command = None;
    response.context_menu(|ui| {
        if ui.button(t!("shell-debugger-pce-copy-image")).clicked() {
            ui.ctx().copy_image(image.clone());
            ui.close();
        }
        if ui.button(t!("shell-debugger-pce-save-image")).clicked() {
            command = Some(encode(name, image));
            ui.close();
        }
    });
    command
}

fn encode(name: &str, image: &ColorImage) -> Command {
    Command::SavePng {
        name: name.to_owned(),
        bytes: crate::vdp::png(image).unwrap_or_default(),
    }
}

fn picture(
    ui: &mut Ui,
    texture: &mut Option<TextureHandle>,
    image: ColorImage,
    size: egui::Vec2,
    name: &str,
) -> Response {
    let handle = if let Some(handle) = texture {
        handle.set(image, TextureOptions::NEAREST);
        handle
    } else {
        texture.insert(ui.ctx().load_texture(name, image, TextureOptions::NEAREST))
    };
    ui.add(
        egui::Image::new((handle.id(), size))
            .sense(Sense::click())
            .alt_text(name),
    )
}

fn hover_cell(response: &Response, cells: [usize; 2]) -> Option<[usize; 2]> {
    let offset = response.hover_pos()? - response.rect.min;
    let at = |offset: f32, extent: f32, count: usize| {
        (0..count).find(|&i| offset < extent * f32::from(low16(i + 1)) / f32::from(low16(count)))
    };
    Some([
        at(offset.x, response.rect.width(), cells[0])?,
        at(offset.y, response.rect.height(), cells[1])?,
    ])
}

/// `3–5, 9` for a sorted list of lines.
fn ranges(lines: &[u16]) -> String {
    let mut out: Vec<(u16, u16)> = Vec::new();
    for &line in lines {
        match out.last_mut() {
            Some((_, end)) if *end + 1 == line => *end = line,
            _ => out.push((line, line)),
        }
    }
    out.iter()
        .map(|&(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}–{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn hex(value: usize, digits: usize) -> String {
    format!("${value:0digits$X}")
}

fn low16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_lines_collapse_into_ranges() {
        assert_eq!(ranges(&[3, 4, 5, 9]), "3–5, 9");
        assert_eq!(status_names(0b10_0101), "CR RR VD");
    }
}
