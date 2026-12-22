// SPDX-License-Identifier: MPL-2.0
//! Super NES PPU viewers: tilemap, tiles/VRAM, OAM, CGRAM palette with admitted
//! edits, Mode 7 matrix, windows/color math, presentation-only layer toggles,
//! and PNG export (`#959`).

use super::super::Command;
use egui::{
    Button, Color32, ColorImage, ComboBox, DragValue, Grid, Rect, Response, ScrollArea, Sense,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, vec2,
};
use top_host_api::{
    SnesPpuBgFormat, SnesPpuBgLayer, SnesPpuLayerMask, SnesPpuSprite, SnesPpuTileFormat,
    SnesPpuView, SnesPpuWindowTarget, WorkspaceCommand,
};

const VIEWPORT_OUTLINE: Color32 = Color32::from_rgb(90, 225, 255);
const HIGHLIGHT_COLOR: Color32 = Color32::from_rgb(255, 195, 65);
const WARNING_COLOR: Color32 = Color32::from_rgb(255, 105, 97);
const WINDOW_ON_COLOR: Color32 = Color32::from_rgb(95, 210, 140);
const WINDOW_OFF_COLOR: Color32 = Color32::from_gray(42);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Tilemap,
    Tiles,
    Oam,
    Palette,
    Mode7,
    Windows,
    Layers,
}

impl Page {
    const ALL: [(Self, &'static str); 7] = [
        (Self::Tilemap, "Tilemap"),
        (Self::Tiles, "Tiles / VRAM"),
        (Self::Oam, "OAM"),
        (Self::Palette, "Palette (CGRAM)"),
        (Self::Mode7, "Mode 7"),
        (Self::Windows, "Windows & Math"),
        (Self::Layers, "Layers & Regs"),
    ];
}

pub(super) struct Viewer {
    page: Page,
    bg: usize,
    show_viewport: bool,
    tile_format: SnesPpuTileFormat,
    tile_base_word: u16,
    tile_palette: u8,
    oam_line_only: bool,
    selected_cgram: u8,
    edit_cgram_synced: Option<(u8, u16)>,
    edit_r: u8,
    edit_g: u8,
    edit_b: u8,
    texture: Option<TextureHandle>,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            page: Page::Tilemap,
            bg: 0,
            show_viewport: true,
            tile_format: SnesPpuTileFormat::Bpp4,
            tile_base_word: 0,
            tile_palette: 0,
            oam_line_only: false,
            selected_cgram: 0,
            edit_cgram_synced: None,
            edit_r: 0,
            edit_g: 0,
            edit_b: 0,
            texture: None,
        }
    }
}

impl Viewer {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &SnesPpuView,
        running: bool,
    ) -> Option<Command> {
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            for (page, label) in Page::ALL {
                ui.selectable_value(&mut self.page, page, label);
            }
        });
        ui.separator();
        ScrollArea::both().id_salt("snes-ppu").show(ui, |ui| {
            command = match self.page {
                Page::Tilemap => self.tilemap_page(ui, view),
                Page::Tiles => self.tiles_page(ui, view),
                Page::Oam => self.oam_page(ui, view),
                Page::Palette => self.palette_page(ui, view, running),
                Page::Mode7 => {
                    mode7_page(ui, view);
                    None
                }
                Page::Windows => {
                    windows_page(ui, view);
                    None
                }
                Page::Layers => layers_page(ui, view),
            };
        });
        command
    }

    fn tilemap_page(&mut self, ui: &mut Ui, view: &SnesPpuView) -> Option<Command> {
        let mode = view.registers.mode;
        ui.horizontal_wrapped(|ui| {
            for (index, layer_info) in view.bg.iter().enumerate() {
                let fmt = bg_format_label(layer_info.format);
                ui.selectable_value(&mut self.bg, index, format!("BG{} ({fmt})", index + 1));
            }
            ui.checkbox(&mut self.show_viewport, "Scroll viewport");
        });

        let layer = view.bg[self.bg];
        ui.monospace(format!(
            "Mode {mode} · {}×{} tiles ({}×{} px tiles, {}×{} px) · Map ${:04X} · Chr ${:04X} · HOFS {} · VOFS {} · Main {} · Sub {}",
            layer.tiles_x,
            layer.tiles_y,
            layer.tile_width,
            layer.tile_height,
            layer.pixel_width(),
            layer.pixel_height(),
            layer.map_base_word,
            layer.char_base_word,
            layer.hofs,
            layer.vofs,
            on_off(layer.main_enabled),
            on_off(layer.sub_enabled),
        ));

        let Some(image) = build_tilemap_image(view, self.bg) else {
            ui.label(format!("BG{} is not active in Mode {mode}.", self.bg + 1));
            return None;
        };

        let export_name = format!("snes-tilemap-bg{}-mode{mode}", self.bg + 1);
        let mut command = save_png_button(ui, &export_name, &image);
        let display_w = f32::from(u16::try_from(image.size[0]).unwrap_or(512)).min(512.);
        let display_h = f32::from(u16::try_from(image.size[1]).unwrap_or(512)).min(512.);
        let response = image_widget(
            ui,
            &mut self.texture,
            image.clone(),
            vec2(display_w, display_h),
            "SNES BG tilemap",
        );
        if self.show_viewport {
            draw_tilemap_viewport(ui, &response, view, layer);
        }
        let response = if let Some([tx, ty]) = hover_cell(&response, [layer.tiles_x, layer.tiles_y])
        {
            let tip = describe_tilemap_cell(view, self.bg, tx, ty);
            response.on_hover_text(tip)
        } else {
            response
        };
        if command.is_none() {
            command = export_png_menu(&response, &export_name, &image);
        }
        command
    }

    fn tiles_controls(&mut self, ui: &mut Ui, view: &SnesPpuView) {
        ui.horizontal_wrapped(|ui| {
            for (fmt, label) in [
                (SnesPpuTileFormat::Bpp2, "2bpp"),
                (SnesPpuTileFormat::Bpp4, "4bpp"),
                (SnesPpuTileFormat::Bpp8, "8bpp"),
                (SnesPpuTileFormat::Mode7, "Mode 7"),
            ] {
                ui.selectable_value(&mut self.tile_format, fmt, label);
            }
            if self.tile_format != SnesPpuTileFormat::Mode7 {
                ComboBox::from_id_salt("snes-tile-base")
                    .selected_text(format!("Base ${:04X}", self.tile_base_word))
                    .show_ui(ui, |ui| {
                        for step in 0..8_u16 {
                            let base = step * 0x1000;
                            ui.selectable_value(
                                &mut self.tile_base_word,
                                base,
                                format!("${base:04X} (byte ${:04X})", base * 2),
                            );
                        }
                    });
            }
            match self.tile_format {
                SnesPpuTileFormat::Bpp2 => {
                    self.tile_palette &= 0x3f;
                    ui.add(
                        DragValue::new(&mut self.tile_palette)
                            .range(0..=63)
                            .prefix("Palette "),
                    );
                }
                SnesPpuTileFormat::Bpp4 => {
                    self.tile_palette &= 0x0f;
                    ui.add(
                        DragValue::new(&mut self.tile_palette)
                            .range(0..=15)
                            .prefix("Palette "),
                    );
                }
                SnesPpuTileFormat::Bpp8 | SnesPpuTileFormat::Mode7 => {
                    ui.weak("Direct 256-color CGRAM");
                }
            }
        });
        if self.tile_format != SnesPpuTileFormat::Mode7 {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Jump to:");
                for (index, layer) in view.bg.iter().enumerate() {
                    let base = layer.char_base_word;
                    if ui
                        .small_button(format!("BG{} (${base:04X})", index + 1))
                        .clicked()
                    {
                        self.tile_base_word = base;
                    }
                }
                let obj_base = view.registers.obj_name_base_word;
                if ui.small_button(format!("OBJ0 (${obj_base:04X})")).clicked() {
                    self.tile_base_word = obj_base;
                }
                let obj_second = obj_base.wrapping_add(view.registers.obj_name_gap_word) & 0x7fff;
                if ui
                    .small_button(format!("OBJ1 (${obj_second:04X})"))
                    .clicked()
                {
                    self.tile_base_word = obj_second;
                }
            });
        }
    }

    fn tiles_page(&mut self, ui: &mut Ui, view: &SnesPpuView) -> Option<Command> {
        self.tiles_controls(ui, view);
        let cols = 16_u16;
        let rows = 16_u16;
        let image = build_tiles_image(
            view,
            self.tile_format,
            self.tile_base_word,
            self.tile_palette,
            cols,
            rows,
        );
        let export_name = format!(
            "snes-tiles-{}-{:04x}",
            tile_format_slug(self.tile_format),
            self.tile_base_word
        );
        let mut command = save_png_button(ui, &export_name, &image);
        let response = image_widget(
            ui,
            &mut self.texture,
            image.clone(),
            vec2(256., 256.),
            "SNES VRAM tiles",
        );
        let response = if let Some([col, row]) = hover_cell(&response, [cols, rows]) {
            let tile = row * usize::from(cols) + col;
            let words_per_tile: usize = match self.tile_format {
                SnesPpuTileFormat::Bpp2 => 8,
                SnesPpuTileFormat::Bpp4 => 16,
                SnesPpuTileFormat::Bpp8 => 32,
                SnesPpuTileFormat::Mode7 => 64,
            };
            let base = if self.tile_format == SnesPpuTileFormat::Mode7 {
                0
            } else {
                usize::from(self.tile_base_word)
            };
            let word_addr = (base + tile * words_per_tile) & 0x7fff;
            response.on_hover_text(format!(
                "Tile ${tile:02X} ({tile}) · VRAM word ${word_addr:04X} · byte ${:04X}",
                word_addr * 2
            ))
        } else {
            response
        };
        if command.is_none() {
            command = export_png_menu(&response, &export_name, &image);
        }
        command
    }

    fn oam_page(&mut self, ui: &mut Ui, view: &SnesPpuView) -> Option<Command> {
        let eval = view.oam_eval;
        let regs = view.registers;
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "Line {} · {}/32 sprites · {}/34 tiles · OBSEL ${:02X} (base ${:04X}, gap +${:04X}, rot {})",
                regs.v,
                eval.count,
                eval.fetched_tiles,
                regs.obsel,
                regs.obj_name_base_word,
                regs.obj_name_gap_word,
                on_off(regs.oam_priority_rotation),
            ));
            if eval.range_over {
                ui.colored_label(WARNING_COLOR, "RANGE OVER (>32 sprites)");
            }
            if eval.time_over {
                ui.colored_label(WARNING_COLOR, "TIME OVER (>34 tiles)");
            }
        });

        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.oam_line_only, "Evaluated on current line only");
            if ui.button("Save OAM sheet PNG…").clicked() {
                let sheet = build_oam_sheet_image(view);
                command = Some(encode_png_command("snes-oam-sheet", &sheet));
            }
        });

        Grid::new("snes-oam-table").striped(true).show(ui, |ui| {
            for heading in [
                "Idx", "Preview", "X, Y", "Size", "Tile", "Pal", "Prio", "Flip", "Line",
            ] {
                ui.strong(heading);
            }
            ui.end_row();
            for &sprite in &*view.sprites {
                if self.oam_line_only && !sprite.selected_on_line {
                    continue;
                }
                let idx_label = format!("{:03}", sprite.index);
                if sprite.selected_on_line {
                    ui.colored_label(HIGHLIGHT_COLOR, idx_label);
                } else {
                    ui.monospace(idx_label);
                }
                paint_oam_preview(ui, view, sprite);
                ui.monospace(format!("{:4}, {:3}", sprite.x, sprite.y));
                ui.monospace(format!("{}×{}", sprite.width, sprite.height));
                ui.monospace(format!(
                    "${:02X} ({})",
                    sprite.tile,
                    if sprite.second_table { "T1" } else { "T0" }
                ));
                ui.monospace(format!("{}", sprite.palette));
                ui.monospace(format!("{}", sprite.priority));
                ui.monospace(format!(
                    "{}{}",
                    if sprite.hflip { "H" } else { "-" },
                    if sprite.vflip { "V" } else { "-" }
                ));
                if sprite.selected_on_line {
                    ui.colored_label(HIGHLIGHT_COLOR, "Active");
                } else {
                    ui.weak("—");
                }
                ui.end_row();
            }
        });
        command
    }

    fn palette_page(&mut self, ui: &mut Ui, view: &SnesPpuView, running: bool) -> Option<Command> {
        let mut command = None;
        let current_word = view.cgram_bgr555(self.selected_cgram);
        if self.edit_cgram_synced != Some((self.selected_cgram, current_word)) {
            self.sync_cgram_editor(self.selected_cgram, current_word);
        }

        ui.horizontal_wrapped(|ui| {
            ui.label("256-entry CGRAM (15-bit BGR555)");
            if ui.button("Save palette PNG…").clicked() {
                let img = build_palette_image(view, 8);
                command = Some(encode_png_command("snes-cgram-palette", &img));
            }
        });

        Grid::new("snes-cgram-grid")
            .spacing(vec2(2., 2.))
            .show(ui, |ui| {
                for row in 0..16_u8 {
                    ui.monospace(format!("${:02X}", row * 16));
                    for col in 0..16_u8 {
                        let idx = row * 16 + col;
                        let word = view.cgram_bgr555(idx);
                        let color = bgr555_to_color32(word);
                        let (rect, resp) = ui.allocate_exact_size(vec2(16., 16.), Sense::click());
                        ui.painter().rect_filled(rect, 1., color);
                        let stroke = if idx == self.selected_cgram {
                            Stroke::new(2., HIGHLIGHT_COLOR)
                        } else {
                            ui.visuals().widgets.noninteractive.bg_stroke
                        };
                        ui.painter()
                            .rect_stroke(rect, 1., stroke, StrokeKind::Inside);
                        if resp.clicked() {
                            self.sync_cgram_editor(idx, word);
                        }
                        let (r, g, b) = unpack_bgr555(word);
                        resp.on_hover_text(format!(
                            "Index ${idx:02X} ({idx}) · BGR555 ${word:04X} · R{r} G{g} B{b}"
                        ));
                    }
                    ui.end_row();
                }
            });

        ui.separator();
        let edited_word = pack_bgr555(self.edit_r, self.edit_g, self.edit_b);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Selected ${:02X}", self.selected_cgram));
            ui.monospace(format!("Live ${current_word:04X}"));
            ui.monospace(format!("Edit ${edited_word:04X}"));
            let (rect, _) = ui.allocate_exact_size(vec2(24., 18.), Sense::hover());
            ui.painter()
                .rect_filled(rect, 2., bgr555_to_color32(edited_word));
            ui.painter().rect_stroke(
                rect,
                2.,
                ui.visuals().widgets.noninteractive.bg_stroke,
                StrokeKind::Inside,
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(DragValue::new(&mut self.edit_r).range(0..=31).prefix("R "));
            ui.add(DragValue::new(&mut self.edit_g).range(0..=31).prefix("G "));
            ui.add(DragValue::new(&mut self.edit_b).range(0..=31).prefix("B "));
            let can_apply = !running && edited_word != current_word;
            if ui
                .add_enabled(can_apply, Button::new("Apply CGRAM edit"))
                .on_hover_text(
                    "Admits a PaletteEdit mutation through docs/debug-mutation.md (undoable, bumps epoch, marks session debug-modified).",
                )
                .clicked()
            {
                command = Some(Command::Workspace(WorkspaceCommand::SnesPpuEditCgram {
                    index: self.selected_cgram,
                    bgr555: edited_word,
                }));
            }
            if ui.button("Reset").clicked() {
                self.sync_cgram_editor(self.selected_cgram, current_word);
            }
        });
        if running {
            ui.weak("Pause execution to admit a CGRAM palette edit.");
        }
        command
    }

    fn sync_cgram_editor(&mut self, index: u8, word: u16) {
        self.selected_cgram = index;
        let (r, g, b) = unpack_bgr555(word);
        self.edit_r = r;
        self.edit_g = g;
        self.edit_b = b;
        self.edit_cgram_synced = Some((index, word));
    }
}

fn mode7_page(ui: &mut Ui, view: &SnesPpuView) {
    let m7 = view.mode7;
    ui.heading("Mode 7 affine transform");
    Grid::new("snes-mode7-matrix").striped(true).show(ui, |ui| {
        ui.strong("Parameter");
        ui.strong("Raw");
        ui.strong("Value");
        ui.end_row();
        for (name, val) in [
            ("M7A ($211B)", m7.m7a),
            ("M7B ($211C)", m7.m7b),
            ("M7C ($211D)", m7.m7c),
            ("M7D ($211E)", m7.m7d),
        ] {
            ui.label(name);
            ui.monospace(format!("${:04X}", u16::from_le_bytes(val.to_le_bytes())));
            ui.monospace(format!("{val} ({:.4})", f32::from(val) / 256.));
            ui.end_row();
        }
        for (name, val) in [
            ("M7X center ($211F)", m7.m7x),
            ("M7Y center ($2120)", m7.m7y),
            ("M7HOFS live ($210D)", m7.hofs),
            ("M7VOFS live ($210E)", m7.vofs),
            ("M7HOFS latched", m7.hofs_latched),
            ("M7VOFS latched", m7.vofs_latched),
        ] {
            ui.label(name);
            ui.monospace(format!(
                "${:04X}",
                u16::from_le_bytes(val.to_le_bytes()) & 0x1fff
            ));
            ui.monospace(format!("{val}"));
            ui.end_row();
        }
        ui.label("MPY ($2134–$2136)");
        ui.monospace(format!(
            "${:06X}",
            u32::from_le_bytes(m7.product.to_le_bytes()) & 0xff_ffff
        ));
        ui.monospace(format!("{}", m7.product));
        ui.end_row();
        ui.label("M7SEL ($211A)");
        ui.monospace(format!("${:02X}", m7.m7sel));
        ui.monospace(format!(
            "H flip {} · V flip {} · Outside: {} · EXTBG {}",
            on_off(m7.hflip),
            on_off(m7.vflip),
            match m7.screen_over {
                0 | 1 => "wrap/repeat",
                2 => "transparent",
                _ => "fill with tile 0",
            },
            on_off(m7.extbg),
        ));
        ui.end_row();
    });
}

fn windows_page(ui: &mut Ui, view: &SnesPpuView) {
    let win = &view.windows;
    ui.heading("Windows & color math");
    ui.monospace(format!(
        "Window 1: [{}, {}] (${:02X}..=${:02X}) · Window 2: [{}, {}] (${:02X}..=${:02X})",
        win.wh0, win.wh1, win.wh0, win.wh1, win.wh2, win.wh3, win.wh2, win.wh3,
    ));

    Grid::new("snes-window-strips").show(ui, |ui| {
        paint_window_strip(ui, "Window 1", |x| win.in_window1(x));
        paint_window_strip(ui, "Window 2", |x| win.in_window2(x));
        for (target, label) in [
            (0, "BG1"),
            (1, "BG2"),
            (2, "BG3"),
            (3, "BG4"),
            (4, "OBJ"),
            (5, "Color"),
        ] {
            paint_window_strip(ui, label, |x| win.eval_target(target, x));
        }
    });

    ui.separator();
    Grid::new("snes-window-table").striped(true).show(ui, |ui| {
        for h in ["Target", "W1", "W2", "Logic", "TMW (Main)", "TSW (Sub)"] {
            ui.strong(h);
        }
        ui.end_row();
        for (name, cfg) in [
            ("BG1", win.bg[0]),
            ("BG2", win.bg[1]),
            ("BG3", win.bg[2]),
            ("BG4", win.bg[3]),
            ("OBJ", win.obj),
            ("Color math", win.color),
        ] {
            window_target_row(ui, name, cfg);
        }
    });

    ui.separator();
    Grid::new("snes-color-math").striped(true).show(ui, |ui| {
        ui.label("CGWSEL ($2130)");
        ui.monospace(format!(
            "${:02X} · Clip black: {} · Prevent math: {} · Subscreen: {} · Direct color: {}",
            win.cgwsel,
            cw_region_label(win.clip_to_black),
            cw_region_label(win.prevent_math),
            on_off(win.add_subscreen),
            on_off(win.direct_color),
        ));
        ui.end_row();
        ui.label("CGADSUB ($2131)");
        ui.monospace(format!(
            "${:02X} · {} · Half: {} · Layers: BG1:{} BG2:{} BG3:{} BG4:{} OBJ:{} BD:{}",
            win.cgadsub,
            if win.subtract { "Subtract" } else { "Add" },
            on_off(win.half_color),
            on_off(win.math_layers & 0x01 != 0),
            on_off(win.math_layers & 0x02 != 0),
            on_off(win.math_layers & 0x04 != 0),
            on_off(win.math_layers & 0x08 != 0),
            on_off(win.math_layers & 0x10 != 0),
            on_off(win.math_layers & 0x20 != 0),
        ));
        ui.end_row();
        ui.label("COLDATA ($2132)");
        ui.horizontal(|ui| {
            let word = pack_bgr555(win.fixed_color_r, win.fixed_color_g, win.fixed_color_b);
            let (rect, _) = ui.allocate_exact_size(vec2(20., 16.), Sense::hover());
            ui.painter().rect_filled(rect, 2., bgr555_to_color32(word));
            ui.monospace(format!(
                "R {} · G {} · B {} (BGR555 ${word:04X})",
                win.fixed_color_r, win.fixed_color_g, win.fixed_color_b
            ));
        });
        ui.end_row();
    });
}

fn layers_page(ui: &mut Ui, view: &SnesPpuView) -> Option<Command> {
    let mut command = None;
    ui.heading("Presentation layer visibility");
    ui.weak(
        "Presentation only — never alters emulation state, savestates, or canonical VID2 digests.",
    );
    let mut mask = view.layer_mask;
    Grid::new("snes-layer-toggles")
        .striped(true)
        .show(ui, |ui| {
            ui.strong("Layer");
            ui.strong("Main (TM)");
            ui.strong("Sub (TS)");
            ui.strong("Hardware TM/TS");
            ui.end_row();
            for (name, bit) in [
                ("BG1", SnesPpuLayerMask::BG1),
                ("BG2", SnesPpuLayerMask::BG2),
                ("BG3", SnesPpuLayerMask::BG3),
                ("BG4", SnesPpuLayerMask::BG4),
                ("OBJ", SnesPpuLayerMask::OBJ),
            ] {
                ui.label(name);
                let mut main_on = mask.main_visible(bit);
                let mut sub_on = mask.sub_visible(bit);
                let changed_main = ui.checkbox(&mut main_on, "").changed();
                let changed_sub = ui.checkbox(&mut sub_on, "").changed();
                if changed_main || changed_sub {
                    mask = mask.with_layer(bit, main_on, sub_on);
                }
                ui.monospace(format!(
                    "TM {} · TS {}",
                    on_off(view.registers.tm & bit != 0),
                    on_off(view.registers.ts & bit != 0),
                ));
                ui.end_row();
            }
        });
    if ui
        .add_enabled(!mask.is_all(), Button::new("Show all layers"))
        .clicked()
    {
        mask = SnesPpuLayerMask::ALL;
    }
    if mask != view.layer_mask {
        command = Some(Command::Workspace(WorkspaceCommand::SnesPpuLayerMask(mask)));
    }

    ui.separator();
    core_registers_grid(ui, view);
    command
}

fn core_registers_grid(ui: &mut Ui, view: &SnesPpuView) {
    let r = view.registers;
    ui.heading("Core PPU registers");
    Grid::new("snes-ppu-regs").striped(true).show(ui, |ui| {
        for (name, text) in [
            (
                "Beam",
                format!(
                    "Frame {} · V {} · H {} · Field {} · Display end {}",
                    r.frame,
                    r.v,
                    r.h,
                    u8::from(r.field),
                    r.display_end
                ),
            ),
            (
                "INIDISP ($2100)",
                format!(
                    "${:02X} · Force blank {} · Brightness {}",
                    r.inidisp,
                    on_off(r.force_blank),
                    r.brightness
                ),
            ),
            (
                "BGMODE ($2105)",
                format!(
                    "${:02X} · Mode {} · BG3 priority {}",
                    r.bgmode,
                    r.mode,
                    on_off(r.bg3_priority)
                ),
            ),
            (
                "MOSAIC ($2106)",
                format!("${:02X} · Size {}", r.mosaic, (r.mosaic >> 4) + 1),
            ),
            (
                "SETINI ($2133)",
                format!(
                    "${:02X} · Overscan {} · Interlace {} · OBJ IL {} · Pseudo-hires {} · EXTBG {}",
                    r.setini,
                    on_off(r.overscan),
                    on_off(r.interlace),
                    on_off(r.obj_interlace),
                    on_off(r.pseudo_hires),
                    on_off(r.extbg),
                ),
            ),
            (
                "Ports",
                format!(
                    "VMAIN ${:02X} · VMADD ${:04X} · CGADD ${:02X} · OAMADD ${:03X} (reload ${:03X})",
                    r.vmain, r.vram_addr, r.cgadd, r.oam_addr, r.oam_reload
                ),
            ),
        ] {
            ui.label(name);
            ui.monospace(text);
            ui.end_row();
        }
    });
}

fn window_target_row(ui: &mut Ui, name: &str, cfg: SnesPpuWindowTarget) {
    ui.label(name);
    ui.monospace(window_flag_label(cfg.w1_enable, cfg.w1_invert));
    ui.monospace(window_flag_label(cfg.w2_enable, cfg.w2_invert));
    ui.monospace(cfg.logic.label());
    ui.monospace(on_off(cfg.main_mask));
    ui.monospace(on_off(cfg.sub_mask));
    ui.end_row();
}

fn paint_window_strip(ui: &mut Ui, label: &str, pred: impl Fn(u8) -> bool) {
    ui.monospace(label);
    let (rect, _) = ui.allocate_exact_size(vec2(256., 12.), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 1., WINDOW_OFF_COLOR);
    let mut x = 0_u16;
    while x < 256 {
        let col = x.to_le_bytes()[0];
        if pred(col) {
            let start = x;
            while x < 256 && pred(x.to_le_bytes()[0]) {
                x += 1;
            }
            let min = rect.min + vec2(f32::from(start), 0.);
            let size = vec2(f32::from(x - start), rect.height());
            painter.rect_filled(Rect::from_min_size(min, size), 0., WINDOW_ON_COLOR);
        } else {
            x += 1;
        }
    }
    painter.rect_stroke(
        rect,
        1.,
        ui.visuals().widgets.noninteractive.bg_stroke,
        StrokeKind::Inside,
    );
    ui.end_row();
}

fn draw_tilemap_viewport(
    ui: &mut Ui,
    response: &Response,
    view: &SnesPpuView,
    layer: SnesPpuBgLayer,
) {
    if layer.pixel_width() == 0 || layer.pixel_height() == 0 {
        return;
    }
    let map_w = f32::from(layer.pixel_width());
    let map_h = f32::from(layer.pixel_height());
    let rect = response.rect;
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let sx = rect.width() / map_w;
    let sy = rect.height() / map_h;
    let vis_h = if view.registers.overscan { 239. } else { 224. };
    let (vp_x, vp_y, vp_w) = if matches!(
        layer.format,
        SnesPpuBgFormat::Mode7 | SnesPpuBgFormat::Mode7ExtBg
    ) {
        let hx = u16::from_le_bytes(view.mode7.hofs.to_le_bytes()) & 0x03ff;
        let hy = u16::from_le_bytes(view.mode7.vofs.to_le_bytes()) & 0x03ff;
        (f32::from(hx), f32::from(hy), 256.)
    } else if matches!(view.registers.mode, 5 | 6) {
        (
            f32::from(layer.hofs.wrapping_mul(2) % layer.pixel_width()),
            f32::from(layer.vofs % layer.pixel_height()),
            512.,
        )
    } else {
        (
            f32::from(layer.hofs % layer.pixel_width()),
            f32::from(layer.vofs % layer.pixel_height()),
            256.,
        )
    };
    for dy in [0., -map_h] {
        for dx in [0., -map_w] {
            let origin = rect.min + vec2((vp_x + dx) * sx, (vp_y + dy) * sy);
            painter.rect_stroke(
                Rect::from_min_size(origin, vec2(vp_w * sx, vis_h * sy)),
                0.,
                Stroke::new(1.5, VIEWPORT_OUTLINE),
                StrokeKind::Inside,
            );
        }
    }
}

fn describe_tilemap_cell(view: &SnesPpuView, bg: usize, tx: usize, ty: usize) -> String {
    let layer = view.bg[bg];
    if matches!(
        layer.format,
        SnesPpuBgFormat::Mode7 | SnesPpuBgFormat::Mode7ExtBg
    ) {
        let addr = (u16::try_from(ty).unwrap_or(0) << 7) | u16::try_from(tx).unwrap_or(0);
        let tile = view.vram_word(addr).to_le_bytes()[0];
        return format!("Mode 7 ({tx}, {ty}) · Map word ${addr:04X} · Tile ${tile:02X} ({tile})");
    }
    let tile_x = u16::try_from(tx).unwrap_or(0);
    let tile_y = u16::try_from(ty).unwrap_or(0);
    let sx = tile_x >> 5;
    let sy = tile_y >> 5;
    let screen_offset = (sx + if layer.wide { sy * 2 } else { sy }) * 0x0400;
    let entry_offset = ((tile_y & 31) << 5) | (tile_x & 31);
    let addr = layer
        .map_base_word
        .wrapping_add(screen_offset)
        .wrapping_add(entry_offset)
        & 0x7fff;
    let word = view.vram_word(addr);
    let tile = word & 0x03ff;
    let pal = (word >> 10) & 7;
    let prio = word & 0x2000 != 0;
    let hflip = word & 0x4000 != 0;
    let vflip = word & 0x8000 != 0;
    format!(
        "({tx}, {ty}) · Map ${addr:04X} = ${word:04X}\nTile ${tile:03X} · Palette {pal} · Prio {} · H flip {} · V flip {}",
        on_off(prio),
        on_off(hflip),
        on_off(vflip),
    )
}

fn build_tilemap_image(view: &SnesPpuView, bg: usize) -> Option<ColorImage> {
    let layer = *view.bg.get(bg)?;
    if layer.format == SnesPpuBgFormat::Unused {
        return None;
    }
    let width = usize::from(layer.pixel_width());
    let height = usize::from(layer.pixel_height());
    if width == 0 || height == 0 {
        return None;
    }
    let mut image = ColorImage::filled([width, height], Color32::TRANSPARENT);
    if matches!(
        layer.format,
        SnesPpuBgFormat::Mode7 | SnesPpuBgFormat::Mode7ExtBg
    ) {
        paint_mode7_tilemap(&mut image, view, bg);
        return Some(image);
    }
    let bpp_planes: u8 = match layer.format {
        SnesPpuBgFormat::Bpp2 => 2,
        SnesPpuBgFormat::Bpp4 => 4,
        SnesPpuBgFormat::Bpp8 => 8,
        _ => return None,
    };
    let tile_w = layer.tile_width;
    let tile_h = layer.tile_height;
    for ty in 0..layer.tiles_y {
        for tx in 0..layer.tiles_x {
            let sx = tx >> 5;
            let sy = ty >> 5;
            let screen_offset = (sx + if layer.wide { sy * 2 } else { sy }) * 0x0400;
            let entry_offset = ((ty & 31) << 5) | (tx & 31);
            let addr = layer
                .map_base_word
                .wrapping_add(screen_offset)
                .wrapping_add(entry_offset)
                & 0x7fff;
            let word = view.vram_word(addr);
            let tile_base = word & 0x03ff;
            let palette = ((word >> 10) & 7).to_le_bytes()[0];
            let hflip = word & 0x4000 != 0;
            let vflip = word & 0x8000 != 0;
            for py in 0..tile_h {
                let out_y = usize::from(ty) * usize::from(tile_h) + usize::from(py);
                let sub_y = if tile_h == 16 {
                    let s = (py >> 3) & 1;
                    if vflip { s ^ 1 } else { s }
                } else {
                    0
                };
                let row = if vflip { 7 - (py & 7) } else { py & 7 };
                for px in 0..tile_w {
                    let sub_x = if tile_w == 16 {
                        let s = (px >> 3) & 1;
                        if hflip { s ^ 1 } else { s }
                    } else {
                        0
                    };
                    let col = if hflip { 7 - (px & 7) } else { px & 7 };
                    let tile = (tile_base + u16::from(sub_x) + u16::from(sub_y) * 16) & 0x03ff;
                    let color =
                        decode_vram_pixel(view, layer.char_base_word, tile, bpp_planes, col, row);
                    if let Some(c32) = bg_color32(view, bg, palette, color) {
                        let out_x = usize::from(tx) * usize::from(tile_w) + usize::from(px);
                        image[(out_x, out_y)] = c32;
                    }
                }
            }
        }
    }
    Some(image)
}

fn paint_mode7_tilemap(image: &mut ColorImage, view: &SnesPpuView, bg: usize) {
    for ty in 0..128_u16 {
        for tx in 0..128_u16 {
            let tile = u16::from(view.vram_word((ty << 7) | tx).to_le_bytes()[0]);
            for py in 0..8_u16 {
                let out_y = usize::from(ty * 8 + py);
                for px in 0..8_u16 {
                    let color = view.vram_word(tile * 64 + py * 8 + px).to_le_bytes()[1];
                    if let Some(c32) = bg_color32(view, bg, 0, color) {
                        let out_x = usize::from(tx * 8 + px);
                        image[(out_x, out_y)] = c32;
                    }
                }
            }
        }
    }
}

fn build_tiles_image(
    view: &SnesPpuView,
    format: SnesPpuTileFormat,
    base_word: u16,
    palette: u8,
    cols: u16,
    rows: u16,
) -> ColorImage {
    let w = usize::from(cols) * 8;
    let h = usize::from(rows) * 8;
    let mut image = ColorImage::filled([w, h], Color32::TRANSPARENT);
    let base = base_word & 0x7fff;
    for row in 0..rows {
        for col in 0..cols {
            let tile = row * cols + col;
            for py in 0..8_u8 {
                let out_y = usize::from(row) * 8 + usize::from(py);
                for px in 0..8_u8 {
                    let color = match format {
                        SnesPpuTileFormat::Bpp2 => decode_vram_pixel(view, base, tile, 2, px, py),
                        SnesPpuTileFormat::Bpp4 => decode_vram_pixel(view, base, tile, 4, px, py),
                        SnesPpuTileFormat::Bpp8 => decode_vram_pixel(view, base, tile, 8, px, py),
                        SnesPpuTileFormat::Mode7 => {
                            let idx = u16::from(tile.to_le_bytes()[0]);
                            view.vram_word(idx * 64 + u16::from(py) * 8 + u16::from(px))
                                .to_le_bytes()[1]
                        }
                    };
                    if color == 0 {
                        continue;
                    }
                    let cgram_idx = match format {
                        SnesPpuTileFormat::Bpp2 => (palette & 0x3f).wrapping_mul(4) + (color & 3),
                        SnesPpuTileFormat::Bpp4 => (palette & 0x0f).wrapping_mul(16) + (color & 15),
                        SnesPpuTileFormat::Bpp8 | SnesPpuTileFormat::Mode7 => color,
                    };
                    let out_x = usize::from(col) * 8 + usize::from(px);
                    image[(out_x, out_y)] = bgr555_to_color32(view.cgram_bgr555(cgram_idx));
                }
            }
        }
    }
    image
}

fn build_oam_sheet_image(view: &SnesPpuView) -> ColorImage {
    let cell = view
        .sprites
        .iter()
        .fold(8_u8, |acc, s| acc.max(s.width).max(s.height))
        .clamp(8, 64);
    let cell_u = usize::from(cell);
    let mut image = ColorImage::filled([cell_u * 16, cell_u * 8], Color32::TRANSPARENT);
    for (idx, &sprite) in view.sprites.iter().enumerate() {
        let ox = (idx % 16) * cell_u;
        let oy = (idx / 16) * cell_u;
        paint_sprite_into_image(&mut image, view, sprite, ox, oy);
    }
    image
}

fn build_palette_image(view: &SnesPpuView, swatch: usize) -> ColorImage {
    let mut image = ColorImage::filled([16 * swatch, 16 * swatch], Color32::BLACK);
    for idx in 0..=255_u8 {
        let color = bgr555_to_color32(view.cgram_bgr555(idx));
        let ox = usize::from(idx & 0x0f) * swatch;
        let oy = usize::from(idx >> 4) * swatch;
        for dy in 0..swatch {
            for dx in 0..swatch {
                image[(ox + dx, oy + dy)] = color;
            }
        }
    }
    image
}

fn paint_sprite_into_image(
    image: &mut ColorImage,
    view: &SnesPpuView,
    sprite: SnesPpuSprite,
    origin_x: usize,
    origin_y: usize,
) {
    if sprite.width == 0 || sprite.height == 0 {
        return;
    }
    let vram_base = view.registers.obj_name_base_word;
    let gap = if sprite.second_table {
        view.registers.obj_name_gap_word
    } else {
        0
    };
    let cols = sprite.width / 8;
    let pal_base = 0x80 | ((sprite.palette & 7) << 4);
    for py in 0..sprite.height {
        let src_y = if sprite.vflip {
            py ^ (sprite.width - 1)
        } else {
            py
        };
        let tile_row = src_y / 8;
        let fine_y = src_y & 7;
        for col in 0..cols {
            let tile_col = if sprite.hflip { (cols - 1) - col } else { col };
            let tx = ((sprite.tile & 0x0f) + tile_col) & 0x0f;
            let ty = (((sprite.tile >> 4) & 0x0f) + tile_row) & 0x0f;
            let tile = u16::from((ty << 4) | tx);
            let base = vram_base.wrapping_add(gap) & 0x7fff;
            for px in 0..8_u8 {
                let src_x = if sprite.hflip { 7 - px } else { px };
                let color = decode_vram_pixel(view, base, tile, 4, src_x, fine_y);
                if color != 0 {
                    let x = origin_x + usize::from(col) * 8 + usize::from(px);
                    let y = origin_y + usize::from(py);
                    if x < image.size[0] && y < image.size[1] {
                        image[(x, y)] = bgr555_to_color32(view.cgram_bgr555(pal_base | color));
                    }
                }
            }
        }
    }
}

fn paint_oam_preview(ui: &mut Ui, view: &SnesPpuView, sprite: SnesPpuSprite) {
    let preview_side = 24.;
    let (rect, _) = ui.allocate_exact_size(vec2(preview_side, preview_side), Sense::hover());
    if !ui.is_rect_visible(rect) || sprite.width == 0 || sprite.height == 0 {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 0., ui.visuals().extreme_bg_color);
    let max_dim = f32::from(sprite.width.max(sprite.height));
    let scale = preview_side / max_dim;
    let vram_base = view.registers.obj_name_base_word;
    let gap = if sprite.second_table {
        view.registers.obj_name_gap_word
    } else {
        0
    };
    let base = vram_base.wrapping_add(gap) & 0x7fff;
    let cols = sprite.width / 8;
    let pal_base = 0x80 | ((sprite.palette & 7) << 4);
    for py in 0..sprite.height {
        let src_y = if sprite.vflip {
            py ^ (sprite.width - 1)
        } else {
            py
        };
        let tile_row = src_y / 8;
        let fine_y = src_y & 7;
        for col in 0..cols {
            let tile_col = if sprite.hflip { (cols - 1) - col } else { col };
            let tx = ((sprite.tile & 0x0f) + tile_col) & 0x0f;
            let ty = (((sprite.tile >> 4) & 0x0f) + tile_row) & 0x0f;
            let tile = u16::from((ty << 4) | tx);
            for px in 0..8_u8 {
                let src_x = if sprite.hflip { 7 - px } else { px };
                let color = decode_vram_pixel(view, base, tile, 4, src_x, fine_y);
                if color != 0 {
                    let x = f32::from(col * 8 + px) * scale;
                    let y = f32::from(py) * scale;
                    let p_rect = Rect::from_min_size(rect.min + vec2(x, y), vec2(scale, scale));
                    painter.rect_filled(
                        p_rect,
                        0.,
                        bgr555_to_color32(view.cgram_bgr555(pal_base | color)),
                    );
                }
            }
        }
    }
}

fn decode_vram_pixel(
    view: &SnesPpuView,
    word_base: u16,
    tile: u16,
    bpp: u8,
    col: u8,
    row: u8,
) -> u8 {
    let bit = 7 - (col & 7);
    let r = u16::from(row & 7);
    match bpp {
        2 => {
            let base = word_base.wrapping_add(tile.wrapping_mul(8)) & 0x7fff;
            let [p0, p1] = view.vram_word(base.wrapping_add(r) & 0x7fff).to_le_bytes();
            ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1)
        }
        4 => {
            let base = word_base.wrapping_add(tile.wrapping_mul(16)) & 0x7fff;
            let [p0, p1] = view.vram_word(base.wrapping_add(r) & 0x7fff).to_le_bytes();
            let [p2, p3] = view
                .vram_word(base.wrapping_add(8 + r) & 0x7fff)
                .to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
        }
        _ => {
            let base = word_base.wrapping_add(tile.wrapping_mul(32)) & 0x7fff;
            let [p0, p1] = view.vram_word(base.wrapping_add(r) & 0x7fff).to_le_bytes();
            let [p2, p3] = view
                .vram_word(base.wrapping_add(8 + r) & 0x7fff)
                .to_le_bytes();
            let [p4, p5] = view
                .vram_word(base.wrapping_add(16 + r) & 0x7fff)
                .to_le_bytes();
            let [p6, p7] = view
                .vram_word(base.wrapping_add(24 + r) & 0x7fff)
                .to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
                | (((p4 >> bit) & 1) << 4)
                | (((p5 >> bit) & 1) << 5)
                | (((p6 >> bit) & 1) << 6)
                | (((p7 >> bit) & 1) << 7)
        }
    }
}

fn bg_color32(view: &SnesPpuView, bg: usize, palette: u8, color: u8) -> Option<Color32> {
    let format = view.bg.get(bg)?.format;
    match format {
        SnesPpuBgFormat::Unused => None,
        SnesPpuBgFormat::Mode7ExtBg => {
            let idx = color & 0x7f;
            (idx != 0).then(|| bgr555_to_color32(view.cgram_bgr555(idx)))
        }
        SnesPpuBgFormat::Mode7 => {
            if color == 0 {
                None
            } else if view.windows.direct_color {
                Some(bgr555_to_color32(direct_color_bgr555(color, 0)))
            } else {
                Some(bgr555_to_color32(view.cgram_bgr555(color)))
            }
        }
        SnesPpuBgFormat::Bpp8 => {
            if color == 0 {
                None
            } else if view.windows.direct_color {
                Some(bgr555_to_color32(direct_color_bgr555(color, palette & 7)))
            } else {
                Some(bgr555_to_color32(view.cgram_bgr555(color)))
            }
        }
        SnesPpuBgFormat::Bpp4 => {
            if color == 0 {
                None
            } else {
                let idx = (palette & 7) * 16 + (color & 0x0f);
                Some(bgr555_to_color32(view.cgram_bgr555(idx)))
            }
        }
        SnesPpuBgFormat::Bpp2 => {
            if color == 0 {
                None
            } else {
                let bank = if view.registers.mode == 0 {
                    u8::try_from(bg & 3).unwrap_or(0) * 32
                } else {
                    0
                };
                let idx = bank + (palette & 7) * 4 + (color & 3);
                Some(bgr555_to_color32(view.cgram_bgr555(idx)))
            }
        }
    }
}

const fn direct_color_bgr555(index: u8, palette: u8) -> u16 {
    let r = ((index & 0x07) << 2) | ((palette & 0x01) << 1);
    let g = (((index >> 3) & 0x07) << 2) | (palette & 0x02);
    let b = (((index >> 6) & 0x03) << 3) | (palette & 0x04);
    (u16::from_le_bytes([b, 0]) << 10)
        | (u16::from_le_bytes([g, 0]) << 5)
        | u16::from_le_bytes([r, 0])
}

const fn unpack_bgr555(word: u16) -> (u8, u8, u8) {
    let r = (word & 0x1f).to_le_bytes()[0];
    let g = ((word >> 5) & 0x1f).to_le_bytes()[0];
    let b = ((word >> 10) & 0x1f).to_le_bytes()[0];
    (r, g, b)
}

const fn pack_bgr555(r: u8, g: u8, b: u8) -> u16 {
    let r16 = u16::from_le_bytes([r & 0x1f, 0]);
    let g16 = u16::from_le_bytes([g & 0x1f, 0]);
    let b16 = u16::from_le_bytes([b & 0x1f, 0]);
    (b16 << 10) | (g16 << 5) | r16
}

pub(super) const fn bgr555_to_color32(word: u16) -> Color32 {
    const fn expand(v: u8) -> u8 {
        let c = v & 0x1f;
        (c << 3) | (c >> 2)
    }
    let (r, g, b) = unpack_bgr555(word);
    Color32::from_rgb(expand(r), expand(g), expand(b))
}

pub(super) fn image_widget(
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
                .load_texture("snes-ppu", image, TextureOptions::NEAREST),
        )
    };
    ui.add(egui::Image::new((handle.id(), size)).alt_text(label))
}

pub(super) fn hover_cell(response: &Response, cells: [u16; 2]) -> Option<[usize; 2]> {
    if cells[0] == 0 || cells[1] == 0 {
        return None;
    }
    let offset = response.hover_pos()? - response.rect.min;
    let step_x = response.rect.width() / f32::from(cells[0]);
    let step_y = response.rect.height() / f32::from(cells[1]);
    let x = (1..=cells[0]).position(|x| offset.x < f32::from(x) * step_x)?;
    let y = (1..=cells[1]).position(|y| offset.y < f32::from(y) * step_y)?;
    Some([x, y])
}

fn save_png_button(ui: &mut Ui, name: &str, image: &ColorImage) -> Option<Command> {
    ui.button("Save PNG…")
        .clicked()
        .then(|| encode_png_command(name, image))
}

fn export_png_menu(response: &Response, name: &str, image: &ColorImage) -> Option<Command> {
    let mut command = None;
    response.context_menu(|ui| {
        if ui.button("Copy image").clicked() {
            ui.ctx().copy_image(image.clone());
            ui.close();
        }
        if ui.button("Save image…").clicked() {
            command = Some(encode_png_command(name, image));
            ui.close();
        }
    });
    command
}

pub(super) fn encode_png_command(name: &str, image: &ColorImage) -> Command {
    Command::SavePng {
        name: name.to_owned(),
        bytes: crate::vdp::png(image).unwrap_or_default(),
    }
}

const fn bg_format_label(format: SnesPpuBgFormat) -> &'static str {
    match format {
        SnesPpuBgFormat::Unused => "off",
        SnesPpuBgFormat::Bpp2 => "2bpp",
        SnesPpuBgFormat::Bpp4 => "4bpp",
        SnesPpuBgFormat::Bpp8 => "8bpp",
        SnesPpuBgFormat::Mode7 => "M7",
        SnesPpuBgFormat::Mode7ExtBg => "M7 EXTBG",
    }
}

const fn tile_format_slug(format: SnesPpuTileFormat) -> &'static str {
    match format {
        SnesPpuTileFormat::Bpp2 => "2bpp",
        SnesPpuTileFormat::Bpp4 => "4bpp",
        SnesPpuTileFormat::Bpp8 => "8bpp",
        SnesPpuTileFormat::Mode7 => "mode7",
    }
}

const fn window_flag_label(enabled: bool, inverted: bool) -> &'static str {
    match (enabled, inverted) {
        (false, _) => "Off",
        (true, false) => "Inside",
        (true, true) => "Outside",
    }
}

const fn cw_region_label(mode: u8) -> &'static str {
    match mode & 3 {
        0 => "Never",
        1 => "Outside",
        2 => "Inside",
        _ => "Always",
    }
}

const fn on_off(flag: bool) -> &'static str {
    if flag { "on" } else { "off" }
}
