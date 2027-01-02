// SPDX-License-Identifier: MPL-2.0
//! Pure pixel rendering, sprite-chain analysis, and palette inspection helpers
//! for [`top_host_api::NgpVideoView`].
//!
//! Geometry, flips, sprite chains, shade LUTs, and K2GE native / compatibility
//! palettes follow the chip spec in `crates/top-k2ge/src/lib.rs` (quirks 2–6).

use egui::{Color32, ColorImage};
use top_host_api::{
    NGP_HEIGHT, NGP_MAP_ENTRIES, NGP_TILES, NGP_WIDTH, NgpChip, NgpLayer, NgpSprite, NgpVideoView,
    ngp_grey, ngp_rgb,
};

/// Tile sheet grid dimensions: 32 columns by 16 rows = 512 shared 8×8 tiles.
pub const TILE_COLUMNS: usize = 32;
pub const TILE_ROWS: usize = NGP_TILES / TILE_COLUMNS;
pub const TILE_SHEET_SIZE: [usize; 2] = [TILE_COLUMNS * 8, TILE_ROWS * 8];

/// Each plane map is 32×32 tiles = 256×256 pixels, wrapping modulo 256.
pub const PLANE_TILES: usize = 32;
pub const PLANE_SIZE: [usize; 2] = [PLANE_TILES * 8, PLANE_TILES * 8];

/// Sprite coordinates resolve modulo 256 on both axes.
pub const SPRITE_SPACE: [usize; 2] = [256, 256];

/// Swatch cell size in pixels for exported palette PNGs.
const EXPORT_SWATCH: usize = 16;

#[must_use]
pub const fn layer_index(layer: NgpLayer) -> usize {
    match layer {
        NgpLayer::Sprite => 0,
        NgpLayer::Plane1 => 1,
        NgpLayer::Plane2 => 2,
    }
}

#[must_use]
pub const fn layer_name(layer: NgpLayer) -> &'static str {
    match layer {
        NgpLayer::Sprite => "Sprites",
        NgpLayer::Plane1 => "Plane 1",
        NgpLayer::Plane2 => "Plane 2",
    }
}

#[must_use]
pub fn rgb_color(word: u16) -> Color32 {
    let [r, g, b] = ngp_rgb(word);
    Color32::from_rgb(r, g, b)
}

#[must_use]
pub fn grey_color(shade: u8) -> Color32 {
    Color32::from_gray(ngp_grey(shade))
}

/// Apply the K2GE NEG bit (`$8012` bit 7, quirk 6): complement all three RGB
/// nibbles when `negative` is set.
#[must_use]
pub fn present_rgb(word: u16, negative: bool) -> Color32 {
    let word = word & 0x0fff;
    rgb_color(if negative { word ^ 0x0fff } else { word })
}

/// Apply the K1GE NEG bit (`$8012` bit 7, quirk 6): complement the three shade
/// bits when `negative` is set.
#[must_use]
pub fn present_grey(shade: u8, negative: bool) -> Color32 {
    let shade = shade & 7;
    grey_color(if negative { shade ^ 7 } else { shade })
}

/// Resolve a 2-bit pattern pixel code (`0..=3`) for `layer` using the active
/// chip, mode, and NEG bit. Code `0` is always transparent
/// (`crates/top-k2ge/src/lib.rs`, quirks 3, 5, 6).
#[must_use]
pub fn pixel_color(
    view: &NgpVideoView,
    layer: NgpLayer,
    palette: u8,
    shade_select: bool,
    code: u8,
) -> Color32 {
    if code == 0 {
        return Color32::TRANSPARENT;
    }
    let neg = view.outside.negative;
    match view.chip {
        NgpChip::K1ge => {
            let shade = view.shades.shade(layer, shade_select, code).unwrap_or(0);
            present_grey(shade, neg)
        }
        NgpChip::K2ge if view.compatibility => {
            let shade = view.shades.shade(layer, shade_select, code).unwrap_or(0) & 7;
            let word = view.palettes.compatible[layer_index(layer)][usize::from(shade_select)]
                [usize::from(shade)];
            present_rgb(word, neg)
        }
        NgpChip::K2ge => {
            let word = view.palettes.native[layer_index(layer)][usize::from(palette & 15)]
                [usize::from(code & 3)];
            present_rgb(word, neg)
        }
    }
}

/// Background fill colour beneath transparent layers (`$8118`, quirk 6),
/// including the NEG output inversion (`$8012` bit 7).
#[must_use]
pub fn background_color(view: &NgpVideoView) -> Color32 {
    let neg = view.outside.negative;
    if !view.background.enabled {
        return match view.chip {
            NgpChip::K1ge => present_grey(0, neg),
            NgpChip::K2ge => present_rgb(0, neg),
        };
    }
    match view.chip {
        NgpChip::K1ge => present_grey(view.background.index, neg),
        NgpChip::K2ge => present_rgb(
            view.palettes.background[usize::from(view.background.index & 7)],
            neg,
        ),
    }
}

/// Outside-window fill colour (`$8012`, quirk 6), including the NEG output
/// inversion (`$8012` bit 7).
#[must_use]
pub fn outside_color(view: &NgpVideoView) -> Color32 {
    let neg = view.outside.negative;
    match view.chip {
        NgpChip::K1ge => present_grey(view.outside.index, neg),
        NgpChip::K2ge => present_rgb(
            view.palettes.window[usize::from(view.outside.index & 7)],
            neg,
        ),
    }
}

/// Paint all 512 shared 8×8 tiles in a 32×16 sheet (`256×128`).
#[must_use]
pub fn tile_sheet_image(
    view: &NgpVideoView,
    layer: NgpLayer,
    palette: u8,
    shade_select: bool,
) -> ColorImage {
    let mut image = ColorImage::filled(TILE_SHEET_SIZE, Color32::TRANSPARENT);
    let width = TILE_SHEET_SIZE[0];
    for tile_index in 0..NGP_TILES {
        let Some(tile) = view.tile(tile_index) else {
            continue;
        };
        let tx = (tile_index % TILE_COLUMNS) * 8;
        let ty = (tile_index / TILE_COLUMNS) * 8;
        for y in 0..8 {
            for x in 0..8 {
                let code = tile.0[y * 8 + x];
                image.pixels[(ty + y) * width + tx + x] =
                    pixel_color(view, layer, palette, shade_select, code);
            }
        }
    }
    image
}

/// Reference counts for a single pattern tile across both planes and shown sprites.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileUsage {
    pub plane1: usize,
    pub plane2: usize,
    pub sprites: usize,
}

#[must_use]
pub fn tile_usage(view: &NgpVideoView, tile: usize) -> TileUsage {
    let count_plane = |plane: usize| {
        view.planes[plane]
            .map
            .iter()
            .filter(|entry| usize::from(entry.tile) == tile)
            .count()
    };
    let sprites = view
        .sprites
        .iter()
        .filter(|sprite| sprite.shown() && usize::from(sprite.tile) == tile)
        .count();
    TileUsage {
        plane1: count_plane(0),
        plane2: count_plane(1),
        sprites,
    }
}

#[must_use]
pub fn describe_tile(tile: usize, usage: TileUsage) -> String {
    format!(
        "Tile ${tile:03X} ({tile}) · VRAM ${:04X} · Plane 1: {} · Plane 2: {} · Sprites: {}",
        0xa000 + tile * 16,
        usage.plane1,
        usage.plane2,
        usage.sprites,
    )
}

/// Paint Plane 1 (`plane_index == 0`) or Plane 2 (`plane_index == 1`) as a
/// `256×256` tile map, honouring flips and either per-tile or forced palettes.
#[must_use]
pub fn plane_image(
    view: &NgpVideoView,
    plane_index: usize,
    per_tile_palette: bool,
    forced_palette: u8,
    forced_shade_select: bool,
) -> ColorImage {
    let mut image = ColorImage::filled(PLANE_SIZE, Color32::TRANSPARENT);
    let Some(plane) = view.planes.get(plane_index) else {
        return image;
    };
    let layer = if plane_index == 0 {
        NgpLayer::Plane1
    } else {
        NgpLayer::Plane2
    };
    let width = PLANE_SIZE[0];
    for (cell, entry) in plane.map.iter().take(NGP_MAP_ENTRIES).enumerate() {
        let Some(tile) = view.tile(usize::from(entry.tile)) else {
            continue;
        };
        let cx = (cell % PLANE_TILES) * 8;
        let cy = (cell / PLANE_TILES) * 8;
        let palette = if per_tile_palette {
            entry.palette
        } else {
            forced_palette
        };
        let shade_select = if per_tile_palette {
            entry.shade_select
        } else {
            forced_shade_select
        };
        for y in 0..8 {
            let sy = if entry.v_flip { 7 - y } else { y };
            for x in 0..8 {
                let sx = if entry.h_flip { 7 - x } else { x };
                let code = tile.0[sy * 8 + sx];
                image.pixels[(cy + y) * width + cx + x] =
                    pixel_color(view, layer, palette, shade_select, code);
            }
        }
    }
    image
}

/// The window clip rectangle in plane-map coordinates `(origin, size)`, or
/// `None` when the window clips the whole picture.
#[must_use]
pub fn window_on_plane(
    view: &NgpVideoView,
    plane_index: usize,
) -> Option<([usize; 2], [usize; 2])> {
    let rect = view.window.rect()?;
    let scroll = view.planes.get(plane_index)?.scroll;
    let origin = [
        (usize::from(scroll[0]) + usize::from(rect.left)) % PLANE_SIZE[0],
        (usize::from(scroll[1]) + usize::from(rect.top)) % PLANE_SIZE[1],
    ];
    let size = [
        usize::from(rect.right - rect.left),
        usize::from(rect.bottom - rect.top),
    ];
    Some((origin, size))
}

/// True when the window clips part or all of the 160×152 LCD.
#[must_use]
pub fn window_clips_screen(view: &NgpVideoView) -> bool {
    view.window.rect().is_none_or(|rect| {
        rect.left != 0
            || rect.top != 0
            || usize::from(rect.right) != NGP_WIDTH
            || usize::from(rect.bottom) != NGP_HEIGHT
    })
}

#[must_use]
pub fn describe_cell(view: &NgpVideoView, plane_index: usize, col: usize, row: usize) -> String {
    let base = if plane_index == 0 { 0x9000 } else { 0x9800 };
    let cell = row * PLANE_TILES + col;
    let Some(entry) = view.planes.get(plane_index).and_then(|p| p.map.get(cell)) else {
        return format!("Plane {} cell ({col},{row})", plane_index + 1);
    };
    let flips = flip_text(entry.h_flip, entry.v_flip);
    let color_attr = if view.chip == NgpChip::K2ge && !view.compatibility {
        format!("palette {}", entry.palette)
    } else {
        format!("LUT {}", usize::from(entry.shade_select))
    };
    format!(
        "Plane {} cell ({col},{row}) · VRAM ${:04X} · tile ${:03X} · {color_attr} · flip {flips}",
        plane_index + 1,
        base + cell * 2,
        entry.tile,
    )
}

#[must_use]
pub fn flip_text(h_flip: bool, v_flip: bool) -> &'static str {
    match (h_flip, v_flip) {
        (true, true) => "HV",
        (true, false) => "H",
        (false, true) => "V",
        (false, false) => "none",
    }
}

/// Chain membership metadata for one sprite record (`0..64`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteChainInfo {
    pub index: u8,
    /// First sprite index of the chain this sprite belongs to.
    pub head: u8,
    /// True when sprite 0 itself has chain bits set (chains from `(0, 0)`).
    pub chained_from_origin: bool,
    /// Total number of sprites in this chain (`>= 1`).
    pub chain_len: u8,
    /// Position of this sprite within its chain (`0` for the head).
    pub member_offset: u8,
    /// True if at least one sprite in this chain has `depth != 0`.
    pub has_shown_member: bool,
}

/// Group the sprite table into chains. Every sprite with `!h_chain && !v_chain`
/// begins a new chain; consecutive sprites with `h_chain` or `v_chain` belong
/// to the same chain (including across hidden chain heads, per quirk 4).
#[must_use]
pub fn sprite_chains(sprites: &[NgpSprite]) -> Vec<SpriteChainInfo> {
    let mut infos = Vec::with_capacity(sprites.len());
    let mut head = 0_u8;
    let mut offset = 0_u8;
    for (i, sprite) in sprites.iter().enumerate() {
        let index = u8::try_from(i).unwrap_or(u8::MAX);
        let chained = sprite.h_chain || sprite.v_chain;
        let from_origin = i == 0 && chained;
        if i == 0 {
            head = 0;
            offset = 0;
        } else if chained {
            offset = offset.saturating_add(1);
        } else {
            head = index;
            offset = 0;
        }
        infos.push(SpriteChainInfo {
            index,
            head,
            chained_from_origin: from_origin,
            chain_len: 1,
            member_offset: offset,
            has_shown_member: sprite.shown(),
        });
    }

    // Back-fill chain length and visibility per chain group.
    let mut start = 0;
    while start < infos.len() {
        let group_head = infos[start].head;
        let mut end = start + 1;
        while end < infos.len() && infos[end].head == group_head {
            end += 1;
        }
        let len = u8::try_from(end - start).unwrap_or(u8::MAX);
        let any_shown = infos[start..end].iter().any(|info| info.has_shown_member);
        for info in &mut infos[start..end] {
            info.chain_len = len;
            info.has_shown_member = any_shown;
        }
        start = end;
    }
    infos
}

/// Number of multi-sprite chains that contain at least one shown sprite.
#[must_use]
pub fn active_chain_count(infos: &[SpriteChainInfo]) -> usize {
    infos
        .iter()
        .filter(|info| info.member_offset == 0 && info.chain_len > 1 && info.has_shown_member)
        .count()
}

/// Paint all shown sprites onto the `256×256` modulo-256 coordinate space.
/// Sprites are painted in reverse order so the lowest-numbered sprite with a
/// non-transparent pixel wins overlap (`crates/top-k2ge/src/lib.rs`, quirk 4).
#[must_use]
pub fn sprite_layer_image(view: &NgpVideoView) -> ColorImage {
    let mut image = ColorImage::filled(SPRITE_SPACE, Color32::TRANSPARENT);
    let width = SPRITE_SPACE[0];
    for sprite in view.sprites.iter().rev() {
        if !sprite.shown() {
            continue;
        }
        let Some(tile) = view.tile(usize::from(sprite.tile)) else {
            continue;
        };
        for y in 0..8 {
            let sy = if sprite.v_flip { 7 - y } else { y };
            let py = (usize::from(sprite.position[1]) + y) % SPRITE_SPACE[1];
            for x in 0..8 {
                let sx = if sprite.h_flip { 7 - x } else { x };
                let code = tile.0[sy * 8 + sx];
                if code != 0 {
                    let px = (usize::from(sprite.position[0]) + x) % width;
                    image.pixels[py * width + px] = pixel_color(
                        view,
                        NgpLayer::Sprite,
                        sprite.palette,
                        sprite.shade_select,
                        code,
                    );
                }
            }
        }
    }
    image
}

/// Paint an 8×8 preview of one sprite, with a subtle checkerboard for
/// transparent pixels so black pixels remain distinct.
#[must_use]
pub fn sprite_preview_image(view: &NgpVideoView, sprite: &NgpSprite) -> ColorImage {
    let mut image = ColorImage::filled([8, 8], Color32::TRANSPARENT);
    let tile = view.tile(usize::from(sprite.tile));
    for y in 0..8 {
        let sy = if sprite.v_flip { 7 - y } else { y };
        for x in 0..8 {
            let sx = if sprite.h_flip { 7 - x } else { x };
            let code = tile.map_or(0, |t| t.0[sy * 8 + sx]);
            image.pixels[y * 8 + x] = if code == 0 {
                checker(x, y)
            } else {
                pixel_color(
                    view,
                    NgpLayer::Sprite,
                    sprite.palette,
                    sprite.shade_select,
                    code,
                )
            };
        }
    }
    image
}

/// Find the topmost (lowest-index) shown sprite covering `(x, y)` in the
/// `256×256` sprite space, preferring an opaque pixel hit over a transparent
/// bounding-box hit.
#[must_use]
pub fn sprite_at_pixel(view: &NgpVideoView, x: usize, y: usize) -> Option<usize> {
    let mut fallback = None;
    for (index, sprite) in view.sprites.iter().enumerate() {
        if !sprite.shown() {
            continue;
        }
        let dx = (x + SPRITE_SPACE[0] - usize::from(sprite.position[0])) % SPRITE_SPACE[0];
        let dy = (y + SPRITE_SPACE[1] - usize::from(sprite.position[1])) % SPRITE_SPACE[1];
        if dx < 8 && dy < 8 {
            if fallback.is_none() {
                fallback = Some(index);
            }
            if let Some(tile) = view.tile(usize::from(sprite.tile)) {
                let sx = if sprite.h_flip { 7 - dx } else { dx };
                let sy = if sprite.v_flip { 7 - dy } else { dy };
                if tile.0[sy * 8 + sx] != 0 {
                    return Some(index);
                }
            }
        }
    }
    fallback
}

/// Compact chain tag for the sprite table column.
#[must_use]
pub fn chain_badge(sprite: &NgpSprite, info: SpriteChainInfo) -> String {
    match (sprite.h_chain, sprite.v_chain) {
        (false, false) if info.chain_len > 1 => format!("head ({})", info.chain_len),
        (false, false) => "—".into(),
        (h, v) => {
            let axes = match (h, v) {
                (true, true) => "HV",
                (true, false) => "H",
                (false, true) => "V",
                (false, false) => "",
            };
            if info.index == 0 && info.chained_from_origin {
                format!("{axes} ← 0,0")
            } else {
                format!("{axes} ← #{}", info.head)
            }
        }
    }
}

/// Format raw coordinate pair, showing signed relative deltas for chained axes.
#[must_use]
pub fn raw_coord_text(sprite: &NgpSprite) -> String {
    let axis = |value: u8, chained: bool| {
        if chained {
            format!("{:+}", i8::from_ne_bytes([value]))
        } else {
            value.to_string()
        }
    };
    format!(
        "{},{}",
        axis(sprite.raw[0], sprite.h_chain),
        axis(sprite.raw[1], sprite.v_chain)
    )
}

#[must_use]
pub fn describe_sprite(view: &NgpVideoView, sprite: &NgpSprite, info: SpriteChainInfo) -> String {
    let chain = match (sprite.h_chain, sprite.v_chain) {
        (false, false) if info.chain_len > 1 => {
            format!("chain head ({} sprites)", info.chain_len)
        }
        (false, false) => "standalone".into(),
        (h, v) => {
            let axes = match (h, v) {
                (true, true) => "HV",
                (true, false) => "H",
                (false, true) => "V",
                (false, false) => "",
            };
            if info.index == 0 && info.chained_from_origin {
                format!("chain {axes} from origin ({} sprites)", info.chain_len)
            } else {
                format!(
                    "chain {axes} from #{} ({} sprites)",
                    info.head, info.chain_len
                )
            }
        }
    };
    let depth = if sprite.shown() {
        format!("depth {}", sprite.depth)
    } else {
        "hidden".into()
    };
    let color_attr = if view.chip == NgpChip::K2ge && !view.compatibility {
        format!("palette {}", sprite.palette)
    } else {
        format!("LUT {}", usize::from(sprite.shade_select))
    };
    format!(
        "Sprite #{} · {chain} · tile ${:03X} · pos ({},{}) · raw ({}) · {depth} · {color_attr} · flip {}",
        sprite.index,
        sprite.tile,
        sprite.position[0],
        sprite.position[1],
        raw_coord_text(sprite),
        flip_text(sprite.h_flip, sprite.v_flip),
    )
}

/// Which palette swatch is selected on the Palettes page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteSelection {
    Native {
        layer: NgpLayer,
        palette: u8,
        entry: u8,
    },
    Compatible {
        layer: NgpLayer,
        bank: u8,
        shade: u8,
    },
    ShadeLut {
        layer: NgpLayer,
        bank: u8,
        pixel: u8,
    },
    HardwareShade(u8),
    Background(u8),
    Window(u8),
}

/// Human-readable description with VRAM address, 12-bit word (or shade), and
/// displayed 8-bit RGB (after NEG if active) for the selected palette swatch.
#[must_use]
pub fn describe_palette_selection(view: &NgpVideoView, selection: PaletteSelection) -> String {
    let neg = view.outside.negative;
    let neg_note = if neg { " (negative)" } else { "" };
    let shown_rgb = |word: u16| ngp_rgb(if neg { (word & 0x0fff) ^ 0x0fff } else { word });
    let shown_grey = |shade: u8| ngp_grey(if neg { (shade & 7) ^ 7 } else { shade & 7 });
    match selection {
        PaletteSelection::Native {
            layer,
            palette,
            entry,
        } => {
            let idx = layer_index(layer);
            let p = usize::from(palette & 15);
            let e = usize::from(entry & 3);
            let addr = 0x8200 + 0x80 * idx + 2 * (4 * p + e);
            let word = view.palettes.native[idx][p][e];
            let rgb = shown_rgb(word);
            let note = if e == 0 { " (transparent)" } else { "" };
            format!(
                "{} · native palette {p} entry {e}{note} · ${addr:04X} · ${word:03X} · RGB {rgb:?}{neg_note}",
                layer_name(layer)
            )
        }
        PaletteSelection::Compatible { layer, bank, shade } => {
            let idx = layer_index(layer);
            let b = usize::from(bank & 1);
            let s = usize::from(shade & 7);
            let addr = 0x8380 + 0x20 * idx + 2 * (8 * b + s);
            let word = view.palettes.compatible[idx][b][s];
            let rgb = shown_rgb(word);
            format!(
                "{} · compat bank {b} shade {s} · ${addr:04X} · ${word:03X} · RGB {rgb:?}{neg_note}",
                layer_name(layer)
            )
        }
        PaletteSelection::ShadeLut { layer, bank, pixel } => {
            let idx = layer_index(layer);
            let b = usize::from(bank & 1);
            let code = pixel.clamp(1, 3);
            let addr = 0x8100 + 8 * idx + 4 * b + usize::from(code);
            let shade = view.shades.shade(layer, b != 0, code).unwrap_or(0) & 7;
            if view.chip == NgpChip::K2ge {
                let word = view.palettes.compatible[idx][b][usize::from(shade)];
                let rgb = shown_rgb(word);
                format!(
                    "{} · LUT {b} pixel {code} → shade {shade} · ${addr:04X} · ${word:03X} · RGB {rgb:?}{neg_note}",
                    layer_name(layer)
                )
            } else {
                let grey = shown_grey(shade);
                format!(
                    "{} · LUT {b} pixel {code} → shade {shade} · ${addr:04X} · grey {grey}{neg_note}",
                    layer_name(layer)
                )
            }
        }
        PaletteSelection::HardwareShade(shade) => {
            let s = shade & 7;
            let grey = shown_grey(s);
            format!("K1GE hardware shade {s} · grey {grey}{neg_note}")
        }
        PaletteSelection::Background(index) => {
            let i = usize::from(index & 7);
            let state = if view.background.enabled {
                ""
            } else {
                " · background not enabled, 0 shown"
            };
            if view.chip == NgpChip::K2ge {
                let addr = 0x83e0 + 2 * i;
                let word = view.palettes.background[i];
                let rgb = shown_rgb(word);
                format!(
                    "Background index {i} · ${addr:04X} · ${word:03X} · RGB {rgb:?}{neg_note}{state}"
                )
            } else {
                let grey = shown_grey(index & 7);
                format!("Background shade {i} · $8118 · grey {grey}{neg_note}{state}")
            }
        }
        PaletteSelection::Window(index) => {
            let i = usize::from(index & 7);
            if view.chip == NgpChip::K2ge {
                let addr = 0x83f0 + 2 * i;
                let word = view.palettes.window[i];
                let rgb = shown_rgb(word);
                format!("Window index {i} · ${addr:04X} · ${word:03X} · RGB {rgb:?}{neg_note}")
            } else {
                let grey = shown_grey(index & 7);
                format!("Outside window shade {i} · $8012 · grey {grey}{neg_note}")
            }
        }
    }
}

/// Build an exportable PNG image of the currently active palette tables.
#[must_use]
pub fn palette_export_image(view: &NgpVideoView) -> ColorImage {
    match view.chip {
        NgpChip::K2ge if !view.compatibility => export_native_palettes(view),
        NgpChip::K2ge => export_compatible_palettes(view),
        NgpChip::K1ge => export_k1ge_palettes(view),
    }
}

fn export_native_palettes(view: &NgpVideoView) -> ColorImage {
    // 3 layers × 16 rows × 4 entries side-by-side (12 cols), plus 2 rows for BG/Window.
    let neg = view.outside.negative;
    let mut image = ColorImage::filled(
        [12 * EXPORT_SWATCH, 18 * EXPORT_SWATCH],
        Color32::from_rgb(16, 16, 20),
    );
    for (layer, table) in view.palettes.native.iter().enumerate() {
        for (pal, entries) in table.iter().enumerate() {
            for (entry, &word) in entries.iter().enumerate() {
                fill_swatch(
                    &mut image,
                    (layer * 4 + entry) * EXPORT_SWATCH,
                    pal * EXPORT_SWATCH,
                    present_rgb(word, neg),
                );
            }
        }
    }
    fill_k2ge_bg_window(&mut image, view, 16);
    image
}

fn export_compatible_palettes(view: &NgpVideoView) -> ColorImage {
    // 3 layers × 2 banks × 8 shades (6 rows) + BG (1 row) + Window (1 row) = 8×8 swatches.
    let neg = view.outside.negative;
    let mut image = ColorImage::filled(
        [8 * EXPORT_SWATCH, 8 * EXPORT_SWATCH],
        Color32::from_rgb(16, 16, 20),
    );
    for (layer, banks) in view.palettes.compatible.iter().enumerate() {
        for (bank, shades) in banks.iter().enumerate() {
            let row = layer * 2 + bank;
            for (shade, &word) in shades.iter().enumerate() {
                fill_swatch(
                    &mut image,
                    shade * EXPORT_SWATCH,
                    row * EXPORT_SWATCH,
                    present_rgb(word, neg),
                );
            }
        }
    }
    fill_k2ge_bg_window(&mut image, view, 6);
    image
}

fn export_k1ge_palettes(view: &NgpVideoView) -> ColorImage {
    // Row 0: 8 hardware shades; rows 1..=6: 3 layers × 2 LUTs (3 codes each); row 7: BG & outside.
    let neg = view.outside.negative;
    let mut image = ColorImage::filled(
        [8 * EXPORT_SWATCH, 8 * EXPORT_SWATCH],
        Color32::from_rgb(16, 16, 20),
    );
    for shade in 0..8_u8 {
        fill_swatch(
            &mut image,
            usize::from(shade) * EXPORT_SWATCH,
            0,
            present_grey(shade, neg),
        );
    }
    for (layer, banks) in view.shades.luts.iter().enumerate() {
        for (bank, codes) in banks.iter().enumerate() {
            let row = 1 + layer * 2 + bank;
            for (slot, &shade) in codes.iter().enumerate() {
                fill_swatch(
                    &mut image,
                    slot * EXPORT_SWATCH,
                    row * EXPORT_SWATCH,
                    present_grey(shade, neg),
                );
            }
        }
    }
    fill_swatch(&mut image, 0, 7 * EXPORT_SWATCH, background_color(view));
    fill_swatch(
        &mut image,
        EXPORT_SWATCH,
        7 * EXPORT_SWATCH,
        outside_color(view),
    );
    image
}

fn fill_k2ge_bg_window(image: &mut ColorImage, view: &NgpVideoView, bg_row: usize) {
    let neg = view.outside.negative;
    for i in 0..8 {
        fill_swatch(
            image,
            i * EXPORT_SWATCH,
            bg_row * EXPORT_SWATCH,
            present_rgb(view.palettes.background[i], neg),
        );
        fill_swatch(
            image,
            i * EXPORT_SWATCH,
            (bg_row + 1) * EXPORT_SWATCH,
            present_rgb(view.palettes.window[i], neg),
        );
    }
}

fn fill_swatch(image: &mut ColorImage, x: usize, y: usize, color: Color32) {
    let width = image.size[0];
    for row in y..y + EXPORT_SWATCH {
        for col in x..x + EXPORT_SWATCH {
            image.pixels[row * width + col] = color;
        }
    }
}

fn checker(x: usize, y: usize) -> Color32 {
    if (x + y).is_multiple_of(2) {
        Color32::from_rgb(36, 36, 42)
    } else {
        Color32::from_rgb(54, 54, 62)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{NGP_APERTURE_LEN, NgpLatched, NgpRaster};

    const LATCHED: NgpLatched = NgpLatched {
        window_origin: [0; 2],
        window_size: [0xff; 2],
        scroll: [0; 4],
        sprite_offset: [0; 2],
        plane2_front: false,
        background: 7,
        outside: 0,
    };

    const RASTER: NgpRaster = NgpRaster {
        line: 0,
        terminal: 198,
        control: 0,
        h_counter: 0,
        status: 0,
        hblank_pin: false,
        drawing: false,
        rendered: 0,
        latched: LATCHED,
    };

    fn blank_aperture() -> Vec<u8> {
        vec![0; NGP_APERTURE_LEN]
    }

    fn put_word(aperture: &mut [u8], at: usize, value: u16) {
        aperture[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn pixel_color_resolves_k2ge_native_compatible_and_k1ge_shades() {
        let mut a = blank_aperture();
        // Plane 1 native palette 2, code 1 = full red ($00F).
        put_word(&mut a, 0x200 + 0x80 + 2 * (4 * 2 + 1), 0x000f);
        // Plane 1 shade LUT 1, code 2 -> shade 5.
        a[0x100 + 8 + 4 + 2] = 5;
        // Plane 1 compatibility bank 1, shade 5 = full green ($0F0).
        put_word(&mut a, 0x200 + 0x180 + 0x20 + 2 * (8 + 5), 0x00f0);

        let native = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        assert_eq!(
            pixel_color(&native, NgpLayer::Plane1, 2, false, 0),
            Color32::TRANSPARENT
        );
        assert_eq!(
            pixel_color(&native, NgpLayer::Plane1, 2, false, 1),
            Color32::from_rgb(255, 0, 0)
        );

        a[0x7e2] = 0x80; // K1GE compatibility mode on K2GE
        let compat = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        assert_eq!(
            pixel_color(&compat, NgpLayer::Plane1, 0, true, 2),
            Color32::from_rgb(0, 255, 0)
        );

        let mono = NgpVideoView::decode(NgpChip::K1ge, &a, RASTER).unwrap();
        assert_eq!(
            pixel_color(&mono, NgpLayer::Plane1, 0, true, 2),
            Color32::from_gray(ngp_grey(5))
        );
    }

    #[test]
    fn plane_image_respects_flips_and_window_wrap() {
        let mut a = blank_aperture();
        // Tile 1 row 0: leftmost pixel = 1 (bits 15:14), rightmost pixel = 2 (bits 1:0).
        put_word(&mut a, 0x2000 + 16, 0x4002);
        // Plane 1 palette 0: code 1 = red, code 2 = blue.
        put_word(&mut a, 0x200 + 0x80 + 2, 0x000f);
        put_word(&mut a, 0x200 + 0x80 + 4, 0x0f00);
        // Cell (0,0) uses tile 1 with H-flip (bit 15) and V-flip (bit 14).
        put_word(&mut a, 0x1000, 1 | 0xc000);
        // Scroll (250, 240) and window origin (10, 20), size (100, 80).
        a[0x02] = 10;
        a[0x03] = 20;
        a[0x04] = 100;
        a[0x05] = 80;
        a[0x32] = 250;
        a[0x33] = 240;

        let view = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        let img = plane_image(&view, 0, true, 0, false);
        assert_eq!(img.size, PLANE_SIZE);
        // Original (0,0)=code 1 flips to (7,7); original (7,0)=code 2 flips to (0,7).
        assert_eq!(img.pixels[7 * 256 + 7], Color32::from_rgb(255, 0, 0));
        assert_eq!(img.pixels[7 * 256], Color32::from_rgb(0, 0, 255));
        assert_eq!(window_on_plane(&view, 0), Some(([4, 4], [100, 80])));
        assert!(window_clips_screen(&view));
    }

    #[test]
    fn sprite_chains_group_hidden_heads_and_lowest_index_wins_overlap() {
        let mut a = blank_aperture();
        // Tile 1: solid code 1 at (0,0); tile 2: solid code 2 at (0,0).
        put_word(&mut a, 0x2000 + 16, 0x4000);
        put_word(&mut a, 0x2000 + 32, 0x8000);
        // Sprite palette 0: code 1 = red, code 2 = green.
        put_word(&mut a, 0x200 + 2, 0x000f);
        put_word(&mut a, 0x200 + 4, 0x00f0);
        // Sprite 0: tile 1, depth 1, pos (252, 4).
        put_word(&mut a, 0x800, 1 | (1 << 11));
        a[0x802] = 252;
        a[0x803] = 4;
        // Sprite 1: H-chained from sprite 0, raw X = 0 -> overlaps sprite 0 at (252, 4), tile 2.
        put_word(&mut a, 0x804, 2 | 0x400 | (3 << 11));
        a[0x806] = 0;
        a[0x807] = 4;
        // Sprite 2: hidden chain head at (20, 30).
        put_word(&mut a, 0x808, 1);
        a[0x80a] = 20;
        a[0x80b] = 30;
        // Sprite 3: H+V chained from hidden sprite 2 by (+8, -4).
        put_word(&mut a, 0x80c, 2 | 0x600 | (2 << 11));
        a[0x80e] = 8;
        a[0x80f] = 252; // -4

        let view = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        let chains = sprite_chains(&view.sprites);
        assert_eq!((chains[0].head, chains[0].chain_len), (0, 2));
        assert_eq!((chains[1].head, chains[1].member_offset), (0, 1));
        assert_eq!(
            (
                chains[2].head,
                chains[2].chain_len,
                chains[2].has_shown_member
            ),
            (2, 2, true)
        );
        assert_eq!((chains[3].head, chains[3].member_offset), (2, 1));
        assert_eq!(active_chain_count(&chains), 2);
        assert_eq!(raw_coord_text(&view.sprites[3]), "+8,-4");

        let layer = sprite_layer_image(&view);
        // Sprite 0 (red) beats sprite 1 (green) even though sprite 1 has higher depth.
        assert_eq!(layer.pixels[4 * 256 + 252], Color32::from_rgb(255, 0, 0));
        assert_eq!(sprite_at_pixel(&view, 252, 4), Some(0));
        assert_eq!(sprite_at_pixel(&view, 28, 26), Some(3));
    }

    #[test]
    fn palette_selection_reports_spec_addresses() {
        let mut a = blank_aperture();
        put_word(&mut a, 0x200 + 0x180 + 0x20 + 2 * 3, 0x0abc);
        put_word(&mut a, 0x200 + 0x1e0 + 4, 0x0123);
        let view = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        let compat = describe_palette_selection(
            &view,
            PaletteSelection::Compatible {
                layer: NgpLayer::Plane1,
                bank: 0,
                shade: 3,
            },
        );
        assert!(compat.contains("$83A6"), "{compat}");
        assert!(compat.contains("$ABC"), "{compat}");
        let bg = describe_palette_selection(&view, PaletteSelection::Background(2));
        assert!(bg.contains("$83E4"), "{bg}");
        assert!(bg.contains("$123"), "{bg}");
    }

    #[test]
    fn negative_display_inverts_pixels_fills_and_disabled_background() {
        let mut a = blank_aperture();
        // Plane 1 native palette 0, code 1 = red ($00F); disabled BG control 01; outside index 2.
        put_word(&mut a, 0x200 + 0x80 + 2, 0x000f);
        // Plane 1 shade LUT 0, code 1 -> shade 2; compat bank 0 shade 2 = $0F0.
        a[0x100 + 8 + 1] = 2;
        put_word(&mut a, 0x200 + 0x180 + 0x20 + 4, 0x00f0);
        put_word(&mut a, 0x200 + 0x1f0 + 4, 0x0f00); // window index 2 = blue
        a[0x118] = 0x40; // background disabled (control 01)
        a[0x12] = 0x82; // NEG on, outside index 2

        let native = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        assert_eq!(
            pixel_color(&native, NgpLayer::Plane1, 0, false, 0),
            Color32::TRANSPARENT
        );
        // $00F ^ $FFF = $FF0 (cyan: R=0, G=255, B=255).
        assert_eq!(
            pixel_color(&native, NgpLayer::Plane1, 0, false, 1),
            Color32::from_rgb(0, 255, 255)
        );
        // Disabled K2GE background is RGB 0, inverted under NEG to white.
        assert_eq!(background_color(&native), Color32::WHITE);
        // Window index 2 is $F00 (blue), inverted to $0FF (yellow).
        assert_eq!(outside_color(&native), Color32::from_rgb(255, 255, 0));

        a[0x7e2] = 0x80; // compatibility mode on K2GE
        let compat = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        // $0F0 ^ $FFF = $F0F (magenta: R=255, G=0, B=255).
        assert_eq!(
            pixel_color(&compat, NgpLayer::Plane1, 0, false, 1),
            Color32::from_rgb(255, 0, 255)
        );

        let mono = NgpVideoView::decode(NgpChip::K1ge, &a, RASTER).unwrap();
        // Shade 2 ^ 7 = 5; disabled K1GE background shade 0 ^ 7 = 7 (black); outside 2 ^ 7 = 5.
        assert_eq!(
            pixel_color(&mono, NgpLayer::Plane1, 0, false, 1),
            Color32::from_gray(ngp_grey(5))
        );
        assert_eq!(background_color(&mono), Color32::BLACK);
        assert_eq!(outside_color(&mono), Color32::from_gray(ngp_grey(5)));
    }

    #[test]
    fn sprite_zero_chaining_from_origin_flags_only_sprite_zero() {
        let mut a = blank_aperture();
        // Sprite 0: H+V chained from origin (0,0), raw (12, 16), depth 2.
        put_word(&mut a, 0x800, 1 | 0x600 | (2 << 11));
        a[0x802] = 12;
        a[0x803] = 16;
        // Sprite 1: H chained from sprite 0, raw (+8, 16), depth 2.
        put_word(&mut a, 0x804, 2 | 0x400 | (2 << 11));
        a[0x806] = 8;
        a[0x807] = 16;

        let view = NgpVideoView::decode(NgpChip::K2ge, &a, RASTER).unwrap();
        let chains = sprite_chains(&view.sprites);
        assert!(chains[0].chained_from_origin);
        assert!(!chains[1].chained_from_origin);
        assert_eq!((chains[0].head, chains[0].chain_len), (0, 2));
        assert_eq!((chains[1].head, chains[1].member_offset), (0, 1));
        assert_eq!(chain_badge(&view.sprites[0], chains[0]), "HV ← 0,0");
        assert_eq!(chain_badge(&view.sprites[1], chains[1]), "H ← #0");
        assert!(
            describe_sprite(&view, &view.sprites[0], chains[0])
                .contains("chain HV from origin (2 sprites)")
        );
    }
}
