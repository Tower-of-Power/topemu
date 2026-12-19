// SPDX-License-Identifier: MPL-2.0
//! The K1GE / K2GE visual viewer. Four pages share one [`NgpVideoView`]
//! snapshot: the shared tile sheet, Plane 1 and Plane 2 maps with the scroll
//! and window outlines, sprite chains with the sprite layer canvas, and
//! palettes (native colour, K1GE compatibility on Color, and K1GE monochrome).
//!
//! Uses the existing `top-ui` viewer primitives (`crate::lspc::Picture` and
//! `crate::vdp::{palette_swatch, draw_grid, outline, wrapped_outline,
//! hover_pixel, png}`) without adding a new widget family.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use super::decode::{
    self, PLANE_SIZE, PLANE_TILES, PaletteSelection, SPRITE_SPACE, SpriteChainInfo, TILE_COLUMNS,
    TILE_SHEET_SIZE,
};
use crate::{design::text, lspc::Picture, vdp};
use egui::{Color32, ColorImage, Grid, Response, ScrollArea, Stroke, StrokeKind, Ui, Vec2};
use top_host_api::{NGP_HEIGHT, NGP_TILES, NGP_WIDTH, NgpChip, NgpLayer, NgpSprite, NgpVideoView};

/// Which K2GE viewer page is showing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Page {
    #[default]
    Tiles,
    Planes,
    Sprites,
    Palettes,
}

impl Page {
    const ALL: [Self; 4] = [Self::Tiles, Self::Planes, Self::Sprites, Self::Palettes];

    const fn label(self) -> &'static str {
        match self {
            Self::Tiles => "Tiles",
            Self::Planes => "Planes",
            Self::Sprites => "Sprites",
            Self::Palettes => "Palettes",
        }
    }
}

/// A PNG the host should offer to save.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Save {
    pub name: String,
    pub png: Vec<u8>,
}

/// Persistent viewer selection and reusable textures. The snapshot stays with
/// the caller.
#[allow(clippy::struct_excessive_bools)] // Independent viewer options across the four pages.
pub struct Viewer {
    pub page: Page,
    /// Which tile map is active on [`Page::Planes`]: `0` = Plane 1, `1` = Plane 2.
    pub plane: usize,
    /// Selected sprite index (`0..64`) on [`Page::Sprites`].
    pub sprite: u8,
    /// Selected pattern tile (`0..512`) on [`Page::Tiles`].
    pub tile: u16,
    tile_layer: NgpLayer,
    tile_palette: u8,
    tile_shade_select: bool,
    tile_zoom: f32,
    tile_grid: bool,
    plane_zoom: f32,
    plane_grid: bool,
    plane_per_tile_palette: bool,
    plane_palette: u8,
    plane_shade_select: bool,
    plane_cell: [u8; 2],
    sprite_zoom: f32,
    sprite_show_hidden: bool,
    palette_show_alternate: bool,
    palette_selection: Option<PaletteSelection>,
    tiles_picture: Picture,
    planes_picture: Picture,
    sprites_picture: Picture,
    sprite_preview: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self::showing(Page::Tiles)
    }
}

impl Viewer {
    #[must_use]
    pub fn showing(page: Page) -> Self {
        Self {
            page,
            plane: 0,
            sprite: 0,
            tile: 0,
            tile_layer: NgpLayer::Plane1,
            tile_palette: 0,
            tile_shade_select: false,
            tile_zoom: 2.,
            tile_grid: false,
            plane_zoom: 1.5,
            plane_grid: false,
            plane_per_tile_palette: true,
            plane_palette: 0,
            plane_shade_select: false,
            plane_cell: [0, 0],
            sprite_zoom: 1.5,
            sprite_show_hidden: false,
            palette_show_alternate: false,
            palette_selection: None,
            tiles_picture: Picture::new("k2ge-tiles"),
            planes_picture: Picture::new("k2ge-planes"),
            sprites_picture: Picture::new("k2ge-sprites"),
            sprite_preview: Picture::new("k2ge-sprite-preview"),
        }
    }

    /// Paint the graphics viewer for the given snapshot.
    pub fn show(&mut self, ui: &mut Ui, view: &NgpVideoView) -> Option<Save> {
        let chip = match view.chip {
            NgpChip::K1ge => "K1GE",
            NgpChip::K2ge => "K2GE",
        };
        ui.label(text::title(format!("{chip} graphics")));
        Self::summary_bar(ui, view);
        ui.horizontal_wrapped(|ui| {
            for page in Page::ALL {
                ui.selectable_value(&mut self.page, page, page.label());
            }
        });
        ui.separator();
        match self.page {
            Page::Tiles => self.tiles(ui, view),
            Page::Planes => self.planes(ui, view),
            Page::Sprites => self.sprites(ui, view),
            Page::Palettes => self.palettes(ui, view),
        }
    }

    fn summary_bar(ui: &mut Ui, view: &NgpVideoView) {
        let palette_mode = match view.chip {
            NgpChip::K1ge => "Monochrome 8-shade",
            NgpChip::K2ge if view.compatibility => "Palettes K1GE compatible",
            NgpChip::K2ge => "Palettes native colour",
        };
        let window = match view.window.rect() {
            Some(rect) => format!(
                "Window {},{} – {},{}",
                rect.left, rect.top, rect.right, rect.bottom
            ),
            None => "Window clips the whole picture".into(),
        };
        let order = if view.plane2_front {
            "Plane 2 in front"
        } else {
            "Plane 1 in front"
        };
        let negative = if view.outside.negative {
            " · Negative on"
        } else {
            ""
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(palette_mode);
            ui.weak("·");
            ui.label(window);
            ui.weak("·");
            ui.label(format!("{order}{negative}"));
        });
    }

    fn tiles(&mut self, ui: &mut Ui, view: &NgpVideoView) -> Option<Save> {
        let native_color = view.chip == NgpChip::K2ge && !view.compatibility;
        let image = decode::tile_sheet_image(
            view,
            self.tile_layer,
            self.tile_palette,
            self.tile_shade_select,
        );
        let save_top = ui
            .horizontal_wrapped(|ui| {
                ui.label("Layer");
                for layer in NgpLayer::ALL {
                    ui.selectable_value(&mut self.tile_layer, layer, decode::layer_name(layer));
                }
                ui.add(egui::Slider::new(&mut self.tile_zoom, 1.0..=6.0).text("Zoom"));
                ui.checkbox(&mut self.tile_grid, "Grid");
                save_button(ui, "k2ge-tiles", &image)
            })
            .inner;
        ui.horizontal_wrapped(|ui| {
            if native_color {
                ui.label("Palette");
                for palette in 0..16_u8 {
                    let response = ui.selectable_value(
                        &mut self.tile_palette,
                        palette,
                        format!("{palette:X}"),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            true,
                            self.tile_palette == palette,
                            format!("Palette {palette}"),
                        )
                    });
                }
            } else {
                ui.label("Shade LUT");
                ui.selectable_value(&mut self.tile_shade_select, false, "LUT 0");
                ui.selectable_value(&mut self.tile_shade_select, true, "LUT 1");
            }
        });
        ui.weak("512 shared 8×8 tiles ($A000–$BFFF) · 2bpp, pixel 0 is transparent.");

        let selected = usize::from(self.tile).min(NGP_TILES - 1);
        self.tile = u16::try_from(selected).unwrap_or(0);
        let usage = decode::tile_usage(view, selected);
        ui.monospace(decode::describe_tile(selected, usage));

        let mut save_menu = None;
        ScrollArea::both()
            .id_salt("k2ge tile scroll")
            .show(ui, |ui| {
                let response = self.tiles_picture.show(ui, &image, self.tile_zoom);
                save_menu = export_menu(&response, "k2ge-tiles", &image);
                if self.tile_grid {
                    vdp::draw_grid(ui, &response, TILE_SHEET_SIZE, [8, 8], self.tile_zoom);
                }
                vdp::outline(
                    ui,
                    &response,
                    [
                        ((selected % TILE_COLUMNS) * 8) as f32,
                        ((selected / TILE_COLUMNS) * 8) as f32,
                    ],
                    [8., 8.],
                    self.tile_zoom,
                    Color32::YELLOW,
                );
                if response.clicked()
                    && let Some([x, y]) = pointer_pixel(&response, self.tile_zoom)
                {
                    let clicked = (y / 8) * TILE_COLUMNS + (x / 8);
                    if clicked < NGP_TILES {
                        self.tile = u16::try_from(clicked).unwrap_or(0);
                    }
                }
                if let Some([x, y]) = vdp::hover_pixel(&response, self.tile_zoom) {
                    let hovered = (y / 8) * TILE_COLUMNS + (x / 8);
                    if hovered < NGP_TILES {
                        let hovered_usage = decode::tile_usage(view, hovered);
                        response.on_hover_text(decode::describe_tile(hovered, hovered_usage));
                    }
                }
            });
        save_top.or(save_menu)
    }

    fn planes(&mut self, ui: &mut Ui, view: &NgpVideoView) -> Option<Save> {
        let native_color = view.chip == NgpChip::K2ge && !view.compatibility;
        self.plane = self.plane.min(1);
        let image = decode::plane_image(
            view,
            self.plane,
            self.plane_per_tile_palette,
            self.plane_palette,
            self.plane_shade_select,
        );
        let save_name = format!("k2ge-plane-{}", self.plane + 1);
        let save_top = ui
            .horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.plane, 0, "Plane 1");
                ui.selectable_value(&mut self.plane, 1, "Plane 2");
                ui.add(egui::Slider::new(&mut self.plane_zoom, 1.0..=6.0).text("Zoom"));
                ui.checkbox(&mut self.plane_grid, "Grid");
                ui.checkbox(&mut self.plane_per_tile_palette, "Per-tile palette");
                save_button(ui, &save_name, &image)
            })
            .inner;
        if !self.plane_per_tile_palette {
            ui.horizontal_wrapped(|ui| {
                if native_color {
                    ui.label("Palette");
                    for palette in 0..16_u8 {
                        ui.selectable_value(
                            &mut self.plane_palette,
                            palette,
                            format!("{palette:X}"),
                        );
                    }
                } else {
                    ui.label("Shade LUT");
                    ui.selectable_value(&mut self.plane_shade_select, false, "LUT 0");
                    ui.selectable_value(&mut self.plane_shade_select, true, "LUT 1");
                }
            });
        }

        let plane = &view.planes[self.plane];
        let front = (self.plane == 1) == view.plane2_front;
        let order = if front { "front" } else { "rear" };
        ui.label(format!(
            "Plane {} · scroll {}, {} · {order}",
            self.plane + 1,
            plane.scroll[0],
            plane.scroll[1],
        ));
        let selected_col = usize::from(self.plane_cell[0]).min(PLANE_TILES - 1);
        let selected_row = usize::from(self.plane_cell[1]).min(PLANE_TILES - 1);
        ui.monospace(decode::describe_cell(
            view,
            self.plane,
            selected_col,
            selected_row,
        ));
        ui.weak(
            "32×32 tiles (256×256 px) · white: 160×152 scroll viewport · yellow: window clip · wraps at edges",
        );

        let save_menu =
            self.plane_canvas(ui, view, &image, &save_name, [selected_col, selected_row]);
        save_top.or(save_menu)
    }

    fn plane_canvas(
        &mut self,
        ui: &mut Ui,
        view: &NgpVideoView,
        image: &ColorImage,
        save_name: &str,
        selected_cell: [usize; 2],
    ) -> Option<Save> {
        let plane = &view.planes[self.plane];
        let mut save_menu = None;
        ScrollArea::both()
            .id_salt("k2ge plane scroll")
            .show(ui, |ui| {
                let response = self.planes_picture.show(ui, image, self.plane_zoom);
                save_menu = export_menu(&response, save_name, image);
                if self.plane_grid {
                    vdp::draw_grid(ui, &response, PLANE_SIZE, [8, 8], self.plane_zoom);
                }
                let scroll = [usize::from(plane.scroll[0]), usize::from(plane.scroll[1])];
                vdp::wrapped_outline(
                    ui,
                    &response,
                    PLANE_SIZE,
                    scroll,
                    [NGP_WIDTH, NGP_HEIGHT],
                    self.plane_zoom,
                    Color32::WHITE,
                );
                if decode::window_clips_screen(view)
                    && let Some((origin, size)) = decode::window_on_plane(view, self.plane)
                {
                    vdp::wrapped_outline(
                        ui,
                        &response,
                        PLANE_SIZE,
                        origin,
                        size,
                        self.plane_zoom,
                        Color32::YELLOW,
                    );
                }
                vdp::outline(
                    ui,
                    &response,
                    [(selected_cell[0] * 8) as f32, (selected_cell[1] * 8) as f32],
                    [8., 8.],
                    self.plane_zoom,
                    Color32::from_rgb(96, 200, 255),
                );
                if response.clicked()
                    && let Some([x, y]) = pointer_pixel(&response, self.plane_zoom)
                {
                    let clicked_col = (x / 8).min(PLANE_TILES - 1);
                    let clicked_row = (y / 8).min(PLANE_TILES - 1);
                    self.plane_cell = [
                        u8::try_from(clicked_col).unwrap_or(0),
                        u8::try_from(clicked_row).unwrap_or(0),
                    ];
                }
                if let Some([x, y]) = vdp::hover_pixel(&response, self.plane_zoom) {
                    let hovered_col = (x / 8).min(PLANE_TILES - 1);
                    let hovered_row = (y / 8).min(PLANE_TILES - 1);
                    response.on_hover_text(decode::describe_cell(
                        view,
                        self.plane,
                        hovered_col,
                        hovered_row,
                    ));
                }
            });
        save_menu
    }

    fn sprites(&mut self, ui: &mut Ui, view: &NgpVideoView) -> Option<Save> {
        let chains = decode::sprite_chains(&view.sprites);
        let shown = view.sprites.iter().filter(|s| s.shown()).count();
        let on_screen = view.sprites.iter().filter(|s| s.on_screen()).count();
        let multi_chains = decode::active_chain_count(&chains);

        ui.label(format!(
            "{} sprite records · {shown} shown · {on_screen} on screen · {multi_chains} chains · global offset {}, {}",
            view.sprites.len(),
            view.sprite_offset[0],
            view.sprite_offset[1],
        ));
        let image = decode::sprite_layer_image(view);
        let save_top = ui
            .horizontal_wrapped(|ui| {
                ui.add(egui::Slider::new(&mut self.sprite_zoom, 1.0..=4.0).text("Zoom"));
                ui.checkbox(&mut self.sprite_show_hidden, "Show hidden");
                save_button(ui, "k2ge-sprites", &image)
            })
            .inner;

        if view.sprites.is_empty() {
            ui.weak("No sprite records in snapshot.");
            return save_top;
        }
        let selected = usize::from(self.sprite).min(view.sprites.len() - 1);
        self.sprite = u8::try_from(selected).unwrap_or(0);
        let selected_sprite = view.sprites[selected];
        let selected_info = chains[selected];
        ui.monospace(decode::describe_sprite(
            view,
            &selected_sprite,
            selected_info,
        ));

        let mut save_menu = None;
        let side_by_side = ui.available_width() >= 680.;
        if side_by_side {
            let canvas_width = (SPRITE_SPACE[0] as f32 * self.sprite_zoom)
                .min(ui.available_width() * 0.5)
                .max(220.);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(canvas_width, ui.available_height().max(260.)),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        save_menu = self.sprite_layer_canvas(ui, view, &chains, &image);
                    },
                );
                ui.separator();
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.sprite_detail_and_table(ui, view, &chains, selected);
                    },
                );
            });
        } else {
            save_menu = self.sprite_layer_canvas(ui, view, &chains, &image);
            ui.separator();
            self.sprite_detail_and_table(ui, view, &chains, selected);
        }
        save_top.or(save_menu)
    }

    fn sprite_layer_canvas(
        &mut self,
        ui: &mut Ui,
        view: &NgpVideoView,
        chains: &[SpriteChainInfo],
        image: &ColorImage,
    ) -> Option<Save> {
        let selected = usize::from(self.sprite).min(view.sprites.len().saturating_sub(1));
        let selected_head = chains.get(selected).map(|info| info.head);
        ui.weak("256×256 sprite space · white: 160×152 LCD · cyan: chain · amber: selected");
        let mut save_menu = None;
        ScrollArea::both()
            .id_salt("k2ge sprite layer scroll")
            .show(ui, |ui| {
                let response = self.sprites_picture.show(ui, image, self.sprite_zoom);
                save_menu = export_menu(&response, "k2ge-sprites", image);
                // 160×152 LCD aperture inside the 256×256 sprite space.
                vdp::outline(
                    ui,
                    &response,
                    [0., 0.],
                    [NGP_WIDTH as f32, NGP_HEIGHT as f32],
                    self.sprite_zoom,
                    Color32::WHITE,
                );
                // Clipped window rectangle if narrower than the LCD.
                if decode::window_clips_screen(view)
                    && let Some(rect) = view.window.rect()
                {
                    vdp::outline(
                        ui,
                        &response,
                        [f32::from(rect.left), f32::from(rect.top)],
                        [
                            f32::from(rect.right - rect.left),
                            f32::from(rect.bottom - rect.top),
                        ],
                        self.sprite_zoom,
                        Color32::YELLOW,
                    );
                }
                // Highlight every sprite in the selected sprite's chain.
                if let Some(head) = selected_head {
                    for (idx, sprite) in view.sprites.iter().enumerate() {
                        if chains[idx].head == head && idx != selected {
                            let tint = if sprite.shown() {
                                Color32::from_rgb(96, 200, 255)
                            } else {
                                Color32::from_gray(140)
                            };
                            vdp::wrapped_outline(
                                ui,
                                &response,
                                SPRITE_SPACE,
                                [
                                    usize::from(sprite.position[0]),
                                    usize::from(sprite.position[1]),
                                ],
                                [8, 8],
                                self.sprite_zoom,
                                tint,
                            );
                        }
                    }
                }
                if let Some(sprite) = view.sprites.get(selected) {
                    vdp::wrapped_outline(
                        ui,
                        &response,
                        SPRITE_SPACE,
                        [
                            usize::from(sprite.position[0]),
                            usize::from(sprite.position[1]),
                        ],
                        [8, 8],
                        self.sprite_zoom,
                        Color32::from_rgb(255, 160, 48),
                    );
                }
                if response.clicked()
                    && let Some([x, y]) = pointer_pixel(&response, self.sprite_zoom)
                    && let Some(hit) = decode::sprite_at_pixel(view, x, y)
                {
                    self.sprite = u8::try_from(hit).unwrap_or(0);
                }
                if let Some([x, y]) = vdp::hover_pixel(&response, self.sprite_zoom)
                    && let Some(hit) = decode::sprite_at_pixel(view, x, y)
                {
                    response.on_hover_text(decode::describe_sprite(
                        view,
                        &view.sprites[hit],
                        chains[hit],
                    ));
                }
            });
        save_menu
    }

    fn sprite_detail_and_table(
        &mut self,
        ui: &mut Ui,
        view: &NgpVideoView,
        chains: &[SpriteChainInfo],
        selected: usize,
    ) {
        let native_color = view.chip == NgpChip::K2ge && !view.compatibility;
        let sprite = view.sprites[selected];
        let preview = decode::sprite_preview_image(view, &sprite);
        ui.horizontal(|ui| {
            self.sprite_preview.show(ui, &preview, 5.);
            ui.vertical(|ui| {
                ui.label(text::label(format!(
                    "Sprite #{} · tile ${:03X}",
                    sprite.index, sprite.tile
                )));
                ui.monospace(format!(
                    "Pos {},{} · raw {} · depth {}",
                    sprite.position[0],
                    sprite.position[1],
                    decode::raw_coord_text(&sprite),
                    sprite.depth,
                ));
                ui.weak("Lowest sprite index wins overlap.");
            });
        });
        ui.separator();

        let visible_rows: Vec<(usize, NgpSprite, SpriteChainInfo)> = view
            .sprites
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, s)| self.sprite_show_hidden || s.shown() || chains[*i].has_shown_member)
            .map(|(i, s)| (i, s, chains[i]))
            .collect();
        if visible_rows.is_empty() {
            ui.weak("No shown sprites (enable Show hidden to inspect all 64 records).");
            return;
        }
        ScrollArea::both()
            .id_salt("k2ge sprite table")
            .show(ui, |ui| {
                Grid::new("k2ge sprites").striped(true).show(ui, |ui| {
                    let pal_header = if native_color { "Pal" } else { "LUT" };
                    for header in [
                        "#", "Chain", "Tile", "Pos", "Raw", "Depth", pal_header, "Flip",
                    ] {
                        ui.label(text::label(header));
                    }
                    ui.end_row();
                    for (idx, entry, info) in visible_rows {
                        let marker = if entry.shown() { "●" } else { "○" };
                        let tint = if entry.shown() {
                            ui.visuals().hyperlink_color
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        let label = format!("{marker} #{idx:02}");
                        if ui
                            .selectable_value(
                                &mut self.sprite,
                                entry.index,
                                egui::RichText::new(label).color(tint),
                            )
                            .clicked()
                        {
                            self.sprite = entry.index;
                        }
                        ui.monospace(decode::chain_badge(&entry, info));
                        ui.monospace(format!("${:03X}", entry.tile));
                        ui.monospace(format!("{:3},{:3}", entry.position[0], entry.position[1]));
                        ui.monospace(decode::raw_coord_text(&entry));
                        ui.monospace(entry.depth.to_string());
                        if native_color {
                            ui.monospace(entry.palette.to_string());
                        } else {
                            ui.monospace(usize::from(entry.shade_select).to_string());
                        }
                        ui.monospace(decode::flip_text(entry.h_flip, entry.v_flip));
                        ui.end_row();
                    }
                });
            });
    }

    fn palettes(&mut self, ui: &mut Ui, view: &NgpVideoView) -> Option<Save> {
        let export = decode::palette_export_image(view);
        let save = ui
            .horizontal_wrapped(|ui| {
                let save = save_button(ui, "k2ge-palettes", &export);
                if view.chip == NgpChip::K2ge {
                    let toggle_label = if view.compatibility {
                        "Show inactive native palettes"
                    } else {
                        "Show inactive compatibility palettes"
                    };
                    ui.checkbox(&mut self.palette_show_alternate, toggle_label);
                }
                save
            })
            .inner;

        if let Some(selection) = self.palette_selection {
            ui.monospace(decode::describe_palette_selection(view, selection));
        }

        ScrollArea::vertical()
            .id_salt("k2ge palettes scroll")
            .show(ui, |ui| match view.chip {
                NgpChip::K1ge => self.palettes_k1ge(ui, view),
                NgpChip::K2ge if view.compatibility => {
                    self.palettes_k2ge_compatible(ui, view, true);
                    ui.separator();
                    self.palettes_k2ge_bg_window(ui, view);
                    if self.palette_show_alternate {
                        ui.separator();
                        self.palettes_k2ge_native(ui, view, false);
                    }
                }
                NgpChip::K2ge => {
                    self.palettes_k2ge_native(ui, view, true);
                    ui.separator();
                    self.palettes_k2ge_bg_window(ui, view);
                    if self.palette_show_alternate {
                        ui.separator();
                        self.palettes_k2ge_compatible(ui, view, false);
                    }
                }
            });
        save
    }

    fn palettes_k2ge_native(&mut self, ui: &mut Ui, view: &NgpVideoView, active: bool) {
        let neg = view.outside.negative;
        ui.label(text::label(if active {
            "Native colour palettes ($8200–$837F)"
        } else {
            "Native colour palettes ($8200–$837F, inactive in compatibility mode)"
        }));
        ui.weak(
            "16 palettes of 4 colours per layer · entry 0 is transparent in tiles and sprites.",
        );
        ui.horizontal_wrapped(|ui| {
            for layer in NgpLayer::ALL {
                let idx = decode::layer_index(layer);
                let base = 0x8200 + 0x80 * idx;
                ui.vertical(|ui| {
                    ui.label(text::label(format!(
                        "{} (${base:04X})",
                        decode::layer_name(layer)
                    )));
                    Grid::new(("k2ge native", idx))
                        .spacing([3., 3.])
                        .show(ui, |ui| {
                            for row in 0..8_usize {
                                for half in 0..2_usize {
                                    let pal = half * 8 + row;
                                    ui.monospace(format!("{pal:X}"));
                                    for entry in 0..4_usize {
                                        let word = view.palettes.native[idx][pal][entry];
                                        let fill = decode::present_rgb(word, neg);
                                        let sel = PaletteSelection::Native {
                                            layer,
                                            palette: u8::try_from(pal).unwrap_or(0),
                                            entry: u8::try_from(entry).unwrap_or(0),
                                        };
                                        self.swatch(ui, entry, fill, view, sel, false);
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
                ui.add_space(8.);
            }
        });
    }

    fn palettes_k2ge_compatible(&mut self, ui: &mut Ui, view: &NgpVideoView, active: bool) {
        let neg = view.outside.negative;
        ui.label(text::label(if active {
            "K1GE compatibility palettes ($8380–$83DF)"
        } else {
            "K1GE compatibility palettes ($8380–$83DF, inactive in native mode)"
        }));
        ui.weak(
            "Mono carts map pixel codes 1–3 through each layer's shade LUT ($8100–$8117) into two 8-colour banks.",
        );
        for layer in NgpLayer::ALL {
            let idx = decode::layer_index(layer);
            let base = 0x8380 + 0x20 * idx;
            ui.label(text::label(format!(
                "{} (${base:04X})",
                decode::layer_name(layer)
            )));
            Grid::new(("k2ge compat", idx))
                .spacing([3., 4.])
                .show(ui, |ui| {
                    for bank in 0..2_usize {
                        ui.monospace(format!("Bank {bank}"));
                        for shade in 0..8_usize {
                            let word = view.palettes.compatible[idx][bank][shade];
                            let fill = decode::present_rgb(word, neg);
                            let sel = PaletteSelection::Compatible {
                                layer,
                                bank: u8::try_from(bank).unwrap_or(0),
                                shade: u8::try_from(shade).unwrap_or(0),
                            };
                            self.swatch(ui, shade, fill, view, sel, false);
                        }
                        ui.weak("LUT 1–3:");
                        for pixel in 1..=3_u8 {
                            let shade = view.shades.shade(layer, bank != 0, pixel).unwrap_or(0) & 7;
                            let word = view.palettes.compatible[idx][bank][usize::from(shade)];
                            let fill = decode::present_rgb(word, neg);
                            let sel = PaletteSelection::ShadeLut {
                                layer,
                                bank: u8::try_from(bank).unwrap_or(0),
                                pixel,
                            };
                            self.swatch(ui, usize::from(shade), fill, view, sel, false);
                        }
                        ui.end_row();
                    }
                });
        }
    }

    fn palettes_k2ge_bg_window(&mut self, ui: &mut Ui, view: &NgpVideoView) {
        let neg = view.outside.negative;
        let bg_state = if view.background.enabled {
            format!("enabled · index {}", view.background.index)
        } else {
            format!("disabled (control {:02b})", view.background.control)
        };
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(text::label("Background ($83E0)"));
                ui.weak(bg_state);
                ui.horizontal(|ui| {
                    for index in 0..8_usize {
                        let word = view.palettes.background[index];
                        let active =
                            view.background.enabled && usize::from(view.background.index) == index;
                        let sel = PaletteSelection::Background(u8::try_from(index).unwrap_or(0));
                        self.swatch(ui, index, decode::present_rgb(word, neg), view, sel, active);
                    }
                });
            });
            ui.add_space(16.);
            ui.vertical(|ui| {
                ui.label(text::label("Window ($83F0)"));
                ui.weak(format!("Outside index {}", view.outside.index));
                ui.horizontal(|ui| {
                    for index in 0..8_usize {
                        let word = view.palettes.window[index];
                        let active = usize::from(view.outside.index) == index;
                        let sel = PaletteSelection::Window(u8::try_from(index).unwrap_or(0));
                        self.swatch(ui, index, decode::present_rgb(word, neg), view, sel, active);
                    }
                });
            });
        });
    }

    fn palettes_k1ge(&mut self, ui: &mut Ui, view: &NgpVideoView) {
        let neg = view.outside.negative;
        ui.label(text::label("K1GE monochrome shades (0 white to 7 black)"));
        ui.horizontal(|ui| {
            for shade in 0..8_u8 {
                let sel = PaletteSelection::HardwareShade(shade);
                self.swatch(
                    ui,
                    usize::from(shade),
                    decode::present_grey(shade, neg),
                    view,
                    sel,
                    false,
                );
            }
        });
        ui.separator();
        ui.label(text::label("Shade LUTs ($8100–$8117)"));
        ui.weak("Pixel 0 is transparent. Pixel codes 1–3 map to a shade 0–7.");
        Grid::new("k1ge shade luts")
            .spacing([4., 4.])
            .show(ui, |ui| {
                for layer in NgpLayer::ALL {
                    for bank in 0..2_u8 {
                        ui.monospace(format!("{} LUT {bank}", decode::layer_name(layer)));
                        for pixel in 1..=3_u8 {
                            let shade = view.shades.shade(layer, bank != 0, pixel).unwrap_or(0) & 7;
                            let sel = PaletteSelection::ShadeLut { layer, bank, pixel };
                            self.swatch(
                                ui,
                                usize::from(shade),
                                decode::present_grey(shade, neg),
                                view,
                                sel,
                                false,
                            );
                        }
                        ui.end_row();
                    }
                }
            });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(text::label("Background ($8118)"));
                let sel = PaletteSelection::Background(view.background.index);
                self.swatch(
                    ui,
                    usize::from(view.background.index),
                    decode::background_color(view),
                    view,
                    sel,
                    view.background.enabled,
                );
            });
            ui.add_space(16.);
            ui.vertical(|ui| {
                ui.label(text::label("Outside window ($8012)"));
                let sel = PaletteSelection::Window(view.outside.index);
                self.swatch(
                    ui,
                    usize::from(view.outside.index),
                    decode::outside_color(view),
                    view,
                    sel,
                    true,
                );
            });
        });
    }

    fn swatch(
        &mut self,
        ui: &mut Ui,
        index: usize,
        fill: Color32,
        view: &NgpVideoView,
        selection: PaletteSelection,
        active: bool,
    ) {
        let response = vdp::palette_swatch(ui, index, false, fill);
        let description = decode::describe_palette_selection(view, selection);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &description));
        if active || self.palette_selection == Some(selection) {
            let color = if self.palette_selection == Some(selection) {
                Color32::YELLOW
            } else {
                Color32::WHITE
            };
            ui.painter().rect_stroke(
                response.rect,
                2.,
                Stroke::new(2., color),
                StrokeKind::Outside,
            );
        }
        if response.clicked() {
            self.palette_selection = Some(selection);
        }
        response.on_hover_text(description);
    }
}

fn pointer_pixel(response: &Response, zoom: f32) -> Option<[usize; 2]> {
    let pos = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos())?;
    vdp::image_pixel(response.rect, pos, zoom)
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
        png: vdp::png(image).unwrap_or_default(),
    }
}
