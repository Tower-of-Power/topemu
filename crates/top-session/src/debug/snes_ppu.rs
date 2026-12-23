// SPDX-License-Identifier: MPL-2.0
//! Read-only SNES PPU viewer snapshots, presentation-only layer mask helpers,
//! and RGBA/PNG export builders (`#959`).

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    System,
    snes::{
        BgTileFormat, LayerMask, Memory, PRESENTATION_RGB8_LUT_V1, Snes, SnesDebugExt, TileBpp,
        TilemapEntry, WindowLogic, WindowTargetView, bg_pixel_bgr555, decode_mode7_tile,
        decode_tile_2bpp, decode_tile_4bpp, decode_tile_8bpp, decode_tile_entry_pixel,
    },
};
use top_host_api::{
    SnesPpuBgFormat, SnesPpuBgLayer, SnesPpuLayerMask, SnesPpuMode7, SnesPpuOamEval,
    SnesPpuRegisters, SnesPpuRgbaImage, SnesPpuSprite, SnesPpuTileFormat, SnesPpuView,
    SnesPpuWindowLogic, SnesPpuWindowTarget, SnesPpuWindows,
};

/// Maximum uncompressed RGBA payload accepted by [`encode_rgba_png`] (16 MiB).
const MAX_PNG_RGBA_BYTES: usize = 16 * 1024 * 1024;
/// Maximum stored-DEFLATE block payload length (RFC 1951 §3.2.4).
const DEFLATE_STORED_BLOCK_MAX: usize = 65_535;
/// PNG file header signature (RFC 2083).
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Convert a host-API [`SnesPpuLayerMask`] into a core [`LayerMask`].
#[must_use]
pub const fn to_core_layer_mask(mask: SnesPpuLayerMask) -> LayerMask {
    let norm = mask.normalized();
    LayerMask {
        main: norm.main,
        sub: norm.sub,
    }
}

/// Capture a complete, side-effect-free [`SnesPpuView`] at the current cut.
#[must_use]
pub(crate) fn snapshot(system: &System<Snes>, layer_mask: SnesPpuLayerMask) -> SnesPpuView {
    let (oam_eval, sprites) = snapshot_oam(system);
    SnesPpuView {
        registers: snapshot_registers(system),
        bg: snapshot_bg_layers(system),
        mode7: snapshot_mode7(system),
        windows: snapshot_windows(system),
        oam_eval,
        sprites,
        vram: system.snes_memory(Memory::Vram).into(),
        cgram: system.snes_memory(Memory::Cgram).into(),
        oam: system.snes_memory(Memory::Oam).into(),
        layer_mask: layer_mask.normalized(),
    }
}

fn snapshot_registers(system: &System<Snes>) -> SnesPpuRegisters {
    let state = system.snes_ppu_state();
    SnesPpuRegisters {
        inidisp: state.inidisp,
        force_blank: state.force_blank,
        brightness: state.brightness,
        obsel: state.obsel,
        obj_size_select: state.obj_size_select,
        obj_name_base_word: state.obj_name_base_word,
        obj_name_gap_word: state.obj_name_gap_word,
        oam_reload: state.oam_reload,
        oam_addr: state.oam_addr,
        oam_priority_rotation: state.oam_priority_rotation,
        bgmode: state.bgmode,
        mode: state.mode,
        bg3_priority: state.bg3_priority,
        mosaic: state.mosaic,
        vmain: state.vmain,
        vram_addr: state.vram_addr,
        cgadd: state.cgadd,
        tm: state.tm,
        ts: state.ts,
        setini: state.setini,
        overscan: state.overscan,
        interlace: state.interlace,
        obj_interlace: state.obj_interlace,
        pseudo_hires: state.pseudo_hires,
        extbg: state.extbg,
        v: state.v,
        h: state.h,
        field: state.field,
        frame: state.frame,
        display_end: state.display_end,
    }
}

fn snapshot_bg_layers(system: &System<Snes>) -> [SnesPpuBgLayer; 4] {
    core::array::from_fn(|index| {
        let layer = system.snes_bg_layer(index).unwrap_or_default();
        let geom = system.snes_tilemap_geometry(index).unwrap_or_default();
        SnesPpuBgLayer {
            map_base_word: layer.map_base_word,
            char_base_word: layer.char_base_word,
            wide: layer.wide,
            tall: layer.tall,
            large_tiles: layer.large_tiles,
            hofs: layer.hofs,
            vofs: layer.vofs,
            main_enabled: layer.main_enabled,
            sub_enabled: layer.sub_enabled,
            format: map_bg_format(geom.format),
            tiles_x: geom.tiles_x,
            tiles_y: geom.tiles_y,
            tile_width: geom.tile_width,
            tile_height: geom.tile_height,
        }
    })
}

fn snapshot_mode7(system: &System<Snes>) -> SnesPpuMode7 {
    let m7 = system.snes_mode7_view();
    SnesPpuMode7 {
        m7a: m7.m7a,
        m7b: m7.m7b,
        m7c: m7.m7c,
        m7d: m7.m7d,
        m7x: m7.m7x,
        m7y: m7.m7y,
        hofs: m7.hofs,
        vofs: m7.vofs,
        hofs_latched: m7.hofs_latched,
        vofs_latched: m7.vofs_latched,
        m7sel: m7.m7sel,
        hflip: m7.hflip,
        vflip: m7.vflip,
        screen_over: m7.screen_over,
        extbg: m7.extbg,
        product: m7.product,
    }
}

fn snapshot_windows(system: &System<Snes>) -> SnesPpuWindows {
    let win = system.snes_window_view();
    SnesPpuWindows {
        wh0: win.wh0,
        wh1: win.wh1,
        wh2: win.wh2,
        wh3: win.wh3,
        w_sel: win.w_sel,
        w_log: win.w_log,
        tmw: win.tmw,
        tsw: win.tsw,
        bg: win.bg.map(map_window_target),
        obj: map_window_target(win.obj),
        color: map_window_target(win.color),
        cgwsel: win.cgwsel,
        cgadsub: win.cgadsub,
        clip_to_black: win.clip_to_black,
        prevent_math: win.prevent_math,
        add_subscreen: win.add_subscreen,
        direct_color: win.direct_color,
        subtract: win.subtract,
        half_color: win.half_color,
        math_layers: win.math_layers,
        fixed_color_r: win.fixed_color_r,
        fixed_color_g: win.fixed_color_g,
        fixed_color_b: win.fixed_color_b,
    }
}

fn snapshot_oam(system: &System<Snes>) -> (SnesPpuOamEval, Box<[SnesPpuSprite; 128]>) {
    let eval = system.snes_evaluated_sprites();
    let eval_count = usize::from(eval.count.min(32));
    let mut selected_flags = [false; 128];
    for &entry in &eval.entries[..eval_count] {
        if let Some(slot) = selected_flags.get_mut(usize::from(entry)) {
            *slot = true;
        }
    }
    let oam_eval = SnesPpuOamEval {
        count: eval.count,
        entries: eval.entries,
        range_over: eval.range_overflow,
        time_over: eval.time_overflow,
        fetched_tiles: eval.fetched_tiles,
    };
    let sprites = Box::new(core::array::from_fn(|index| {
        let idx = u8::try_from(index).unwrap_or(0);
        let entry = system.snes_sprite_entry(idx).unwrap_or_default();
        SnesPpuSprite {
            index: entry.index,
            x: entry.x,
            y: entry.y,
            tile: entry.tile,
            second_table: entry.second_table,
            palette: entry.palette,
            priority: entry.priority,
            hflip: entry.hflip,
            vflip: entry.vflip,
            large: entry.large,
            width: entry.width,
            height: entry.height,
            selected_on_line: selected_flags[index],
        }
    }));
    (oam_eval, sprites)
}

/// Render the full BG tilemap (`bg` in `0..4`) into an unmultiplied RGBA8888 image.
///
/// Supports Modes 0–6 (8×8, 16×8, 16×16 tiles; 32×32, 64×32, 32×64, 64×64 layouts)
/// and Mode 7 (`128×128` tiles = `1024×1024` pixels). Color 0 is transparent.
#[must_use]
#[allow(clippy::similar_names)]
pub fn render_tilemap_rgba(view: &SnesPpuView, bg: usize) -> Option<SnesPpuRgbaImage> {
    let layer = *view.bg.get(bg)?;
    if matches!(
        layer.format,
        SnesPpuBgFormat::Mode7 | SnesPpuBgFormat::Mode7ExtBg
    ) {
        return Some(render_mode7_tilemap_rgba(view, bg));
    }
    let bpp = match layer.format {
        SnesPpuBgFormat::Bpp2 => TileBpp::Bpp2,
        SnesPpuBgFormat::Bpp4 => TileBpp::Bpp4,
        SnesPpuBgFormat::Bpp8 => TileBpp::Bpp8,
        _ => return None,
    };
    let width = u32::from(layer.pixel_width());
    let height = u32::from(layer.pixel_height());
    if width == 0 || height == 0 {
        return None;
    }
    let w_usize = usize::try_from(width).ok()?;
    let h_usize = usize::try_from(height).ok()?;
    let mut rgba = vec![0u8; w_usize.checked_mul(h_usize)?.checked_mul(4)?];
    let tile_w = layer.tile_width;
    let tile_h = layer.tile_height;
    let tile_w_usize = usize::from(tile_w);
    let tile_h_usize = usize::from(tile_h);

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
            let entry = TilemapEntry {
                tile: word & 0x03ff,
                palette: ((word >> 10) & 7).to_le_bytes()[0],
                priority: word & 0x2000 != 0,
                hflip: word & 0x4000 != 0,
                vflip: word & 0x8000 != 0,
            };
            for py in 0..tile_h {
                let out_y = usize::from(ty) * tile_h_usize + usize::from(py);
                for px in 0..tile_w {
                    let color = decode_tile_entry_pixel(
                        &view.vram,
                        layer.char_base_word,
                        entry,
                        bpp,
                        tile_w,
                        tile_h,
                        px,
                        py,
                    );
                    if let Some(bgr) = bg_pixel_bgr555(
                        &view.cgram,
                        view.registers.mode,
                        bg,
                        view.windows.direct_color,
                        entry.palette,
                        color,
                    ) {
                        let out_x = usize::from(tx) * tile_w_usize + usize::from(px);
                        put_rgba(&mut rgba, w_usize, out_x, out_y, bgr555_to_rgba(bgr));
                    }
                }
            }
        }
    }

    Some(SnesPpuRgbaImage {
        width,
        height,
        rgba,
    })
}

fn render_mode7_tilemap_rgba(view: &SnesPpuView, bg: usize) -> SnesPpuRgbaImage {
    let width = 1024_u32;
    let height = 1024_u32;
    let w_usize = 1024_usize;
    let mut rgba = vec![0u8; w_usize * w_usize * 4];
    for ty in 0..128_u16 {
        for tx in 0..128_u16 {
            let tile = view.vram_word((ty << 7) | tx).to_le_bytes()[0];
            let pixels = decode_mode7_tile(&view.vram, tile);
            for (py, row) in pixels.iter().enumerate() {
                let out_y = usize::from(ty) * 8 + py;
                for (px, &color) in row.iter().enumerate() {
                    if let Some(bgr) =
                        bg_pixel_bgr555(&view.cgram, 7, bg, view.windows.direct_color, 0, color)
                    {
                        let out_x = usize::from(tx) * 8 + px;
                        put_rgba(&mut rgba, w_usize, out_x, out_y, bgr555_to_rgba(bgr));
                    }
                }
            }
        }
    }
    SnesPpuRgbaImage {
        width,
        height,
        rgba,
    }
}

/// Render a VRAM tile sheet in `2bpp`, `4bpp`, `8bpp`, or `Mode 7` format.
///
/// `palette` selects a 4-color bank (`0..64`) in 2bpp or a 16-color bank (`0..16`)
/// in 4bpp (indices `8..16` correspond to OBJ palettes `0..7`). Color 0 is transparent.
#[must_use]
pub fn render_tiles_rgba(
    view: &SnesPpuView,
    format: SnesPpuTileFormat,
    base_word: u16,
    palette: u8,
    cols: u16,
    rows: u16,
) -> SnesPpuRgbaImage {
    let cols = cols.clamp(1, 64);
    let rows = rows.clamp(1, 64);
    let width = u32::from(cols) * 8;
    let height = u32::from(rows) * 8;
    let w_usize = usize::from(cols) * 8;
    let h_usize = usize::from(rows) * 8;
    let mut rgba = vec![0u8; w_usize * h_usize * 4];
    let base = base_word & 0x7fff;

    for row in 0..rows {
        for col in 0..cols {
            let tile = row.wrapping_mul(cols).wrapping_add(col);
            let pixels = match format {
                SnesPpuTileFormat::Bpp2 => decode_tile_2bpp(&view.vram, base, tile),
                SnesPpuTileFormat::Bpp4 => decode_tile_4bpp(&view.vram, base, tile),
                SnesPpuTileFormat::Bpp8 => decode_tile_8bpp(&view.vram, base, tile),
                SnesPpuTileFormat::Mode7 => decode_mode7_tile(&view.vram, tile.to_le_bytes()[0]),
            };
            for (py, prow) in pixels.iter().enumerate() {
                let out_y = usize::from(row) * 8 + py;
                for (px, &color) in prow.iter().enumerate() {
                    if color == 0 {
                        continue;
                    }
                    let cgram_idx = match format {
                        SnesPpuTileFormat::Bpp2 => (palette & 0x3f).wrapping_mul(4) + (color & 3),
                        SnesPpuTileFormat::Bpp4 => (palette & 0x0f).wrapping_mul(16) + (color & 15),
                        SnesPpuTileFormat::Bpp8 | SnesPpuTileFormat::Mode7 => color,
                    };
                    let bgr = view.cgram_bgr555(cgram_idx);
                    let out_x = usize::from(col) * 8 + px;
                    put_rgba(&mut rgba, w_usize, out_x, out_y, bgr555_to_rgba(bgr));
                }
            }
        }
    }

    SnesPpuRgbaImage {
        width,
        height,
        rgba,
    }
}

/// Render one OAM sprite (`index` in `0..128`) at its live `OBSEL` dimensions.
/// Color 0 is transparent.
#[must_use]
pub fn render_sprite_rgba(view: &SnesPpuView, index: u8) -> Option<SnesPpuRgbaImage> {
    let sprite = *view.sprites.get(usize::from(index))?;
    if sprite.width == 0 || sprite.height == 0 {
        return None;
    }
    let width = u32::from(sprite.width);
    let height = u32::from(sprite.height);
    let w_usize = usize::from(sprite.width);
    let h_usize = usize::from(sprite.height);
    let mut rgba = vec![0u8; w_usize * h_usize * 4];
    paint_sprite_into(view, sprite, &mut rgba, w_usize, 0, 0);
    Some(SnesPpuRgbaImage {
        width,
        height,
        rgba,
    })
}

/// Render all 128 OAM sprites into a 16×8 sheet sized to the largest active sprite dimension.
#[must_use]
pub fn render_oam_sheet_rgba(view: &SnesPpuView) -> SnesPpuRgbaImage {
    let cell = view
        .sprites
        .iter()
        .fold(8_u8, |acc, spr| acc.max(spr.width).max(spr.height))
        .clamp(8, 64);
    let cell_usize = usize::from(cell);
    let w_usize = 16 * cell_usize;
    let h_usize = 8 * cell_usize;
    let mut rgba = vec![0u8; w_usize * h_usize * 4];
    for (idx, &sprite) in view.sprites.iter().enumerate() {
        let origin_x = (idx % 16) * cell_usize;
        let origin_y = (idx / 16) * cell_usize;
        paint_sprite_into(view, sprite, &mut rgba, w_usize, origin_x, origin_y);
    }
    SnesPpuRgbaImage {
        width: u32::from(cell) * 16,
        height: u32::from(cell) * 8,
        rgba,
    }
}

/// Render all 256 CGRAM colors into a 16×16 swatch grid.
#[must_use]
pub fn render_palette_rgba(view: &SnesPpuView, swatch_size: u32) -> SnesPpuRgbaImage {
    let swatch = swatch_size.clamp(1, 32);
    let s_usize = usize::try_from(swatch).unwrap_or(1);
    let w_usize = 16 * s_usize;
    let h_usize = 16 * s_usize;
    let mut rgba = vec![0u8; w_usize * h_usize * 4];
    for idx in 0..=255_u8 {
        let color = bgr555_to_rgba(view.cgram_bgr555(idx));
        let cx = usize::from(idx & 0x0f) * s_usize;
        let cy = usize::from(idx >> 4) * s_usize;
        for dy in 0..s_usize {
            for dx in 0..s_usize {
                put_rgba(&mut rgba, w_usize, cx + dx, cy + dy, color);
            }
        }
    }
    SnesPpuRgbaImage {
        width: swatch * 16,
        height: swatch * 16,
        rgba,
    }
}

/// Encode an unmultiplied RGBA8888 [`SnesPpuRgbaImage`] as a valid, deterministic
/// PNG byte stream using stored DEFLATE blocks (zero external dependencies, `#![no_std]`).
///
/// Returns `None` if dimensions are zero, overflow bounds, or do not match `image.rgba.len()`.
#[must_use]
pub fn encode_rgba_png(image: &SnesPpuRgbaImage) -> Option<Vec<u8>> {
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let width = usize::try_from(image.width).ok()?;
    let height = usize::try_from(image.height).ok()?;
    let row_bytes = width.checked_mul(4)?;
    let expected_rgba = row_bytes.checked_mul(height)?;
    if expected_rgba > MAX_PNG_RGBA_BYTES || image.rgba.len() != expected_rgba {
        return None;
    }

    let raw_len = row_bytes.checked_add(1)?.checked_mul(height)?;
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..height {
        raw.push(0);
        let start = y * row_bytes;
        raw.extend_from_slice(&image.rgba[start..start + row_bytes]);
    }

    let block_count = raw.len().div_ceil(DEFLATE_STORED_BLOCK_MAX).max(1);
    let mut zlib = Vec::with_capacity(2 + raw.len() + block_count * 5 + 4);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut pos = 0usize;
    while pos < raw.len() {
        let end = (pos + DEFLATE_STORED_BLOCK_MAX).min(raw.len());
        let is_last = end == raw.len();
        let len_u16 = u16::try_from(end - pos).ok()?;
        zlib.push(u8::from(is_last));
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..end]);
        pos = end;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(8 + 25 + 12 + zlib.len() + 12);
    out.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&image.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&image.height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;
    write_png_chunk(&mut out, *b"IHDR", &ihdr)?;
    write_png_chunk(&mut out, *b"IDAT", &zlib)?;
    write_png_chunk(&mut out, *b"IEND", &[])?;
    Some(out)
}

/// Render and encode BG `bg` (`0..4`) tilemap as PNG bytes.
#[must_use]
pub fn export_tilemap_png(view: &SnesPpuView, bg: usize) -> Option<Vec<u8>> {
    let image = render_tilemap_rgba(view, bg)?;
    encode_rgba_png(&image)
}

/// Render and encode a VRAM tile sheet as PNG bytes.
#[must_use]
pub fn export_tiles_png(
    view: &SnesPpuView,
    format: SnesPpuTileFormat,
    base_word: u16,
    palette: u8,
    cols: u16,
    rows: u16,
) -> Option<Vec<u8>> {
    let image = render_tiles_rgba(view, format, base_word, palette, cols, rows);
    encode_rgba_png(&image)
}

/// Render and encode all 128 OAM sprites as a PNG sheet.
#[must_use]
pub fn export_oam_sheet_png(view: &SnesPpuView) -> Option<Vec<u8>> {
    let image = render_oam_sheet_rgba(view);
    encode_rgba_png(&image)
}

/// Render and encode all 256 CGRAM colors as a 16×16 PNG swatch grid.
#[must_use]
pub fn export_palette_png(view: &SnesPpuView, swatch_size: u32) -> Option<Vec<u8>> {
    let image = render_palette_rgba(view, swatch_size);
    encode_rgba_png(&image)
}

fn paint_sprite_into(
    view: &SnesPpuView,
    sprite: SnesPpuSprite,
    rgba: &mut [u8],
    stride: usize,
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
            // Hardware V-flip reverses rows inside each square half (spec §4).
            py ^ (sprite.width - 1)
        } else {
            py
        };
        let tile_row = src_y / 8;
        let fine_y = u16::from(src_y & 7);
        for col in 0..cols {
            let tile_col = if sprite.hflip { (cols - 1) - col } else { col };
            let tx = ((sprite.tile & 0x0f) + tile_col) & 0x0f;
            let ty = (((sprite.tile >> 4) & 0x0f) + tile_row) & 0x0f;
            let tile = u16::from((ty << 4) | tx);
            let addr = vram_base
                .wrapping_add(gap)
                .wrapping_add(tile * 16)
                .wrapping_add(fine_y)
                & 0x7fff;
            let [p0, p1] = view.vram_word(addr).to_le_bytes();
            let [p2, p3] = view.vram_word(addr.wrapping_add(8) & 0x7fff).to_le_bytes();
            for px in 0..8_u8 {
                let bit = if sprite.hflip { px } else { 7 - px };
                let color = ((p0 >> bit) & 1)
                    | (((p1 >> bit) & 1) << 1)
                    | (((p2 >> bit) & 1) << 2)
                    | (((p3 >> bit) & 1) << 3);
                if color != 0 {
                    let bgr = view.cgram_bgr555(pal_base | color);
                    let out_x = origin_x + usize::from(col) * 8 + usize::from(px);
                    let out_y = origin_y + usize::from(py);
                    put_rgba(rgba, stride, out_x, out_y, bgr555_to_rgba(bgr));
                }
            }
        }
    }
}

const fn map_bg_format(format: BgTileFormat) -> SnesPpuBgFormat {
    match format {
        BgTileFormat::Unused => SnesPpuBgFormat::Unused,
        BgTileFormat::Bpp2 => SnesPpuBgFormat::Bpp2,
        BgTileFormat::Bpp4 => SnesPpuBgFormat::Bpp4,
        BgTileFormat::Bpp8 => SnesPpuBgFormat::Bpp8,
        BgTileFormat::Mode7 => SnesPpuBgFormat::Mode7,
        BgTileFormat::Mode7ExtBg => SnesPpuBgFormat::Mode7ExtBg,
    }
}

const fn map_window_logic(logic: WindowLogic) -> SnesPpuWindowLogic {
    match logic {
        WindowLogic::Or => SnesPpuWindowLogic::Or,
        WindowLogic::And => SnesPpuWindowLogic::And,
        WindowLogic::Xor => SnesPpuWindowLogic::Xor,
        WindowLogic::Xnor => SnesPpuWindowLogic::Xnor,
    }
}

const fn map_window_target(target: WindowTargetView) -> SnesPpuWindowTarget {
    SnesPpuWindowTarget {
        w1_enable: target.w1_enable,
        w1_invert: target.w1_invert,
        w2_enable: target.w2_enable,
        w2_invert: target.w2_invert,
        logic: map_window_logic(target.logic),
        main_mask: target.main_mask,
        sub_mask: target.sub_mask,
    }
}

fn bgr555_to_rgba(word: u16) -> [u8; 4] {
    let lut = &PRESENTATION_RGB8_LUT_V1[15];
    let r = lut[usize::from(word & 0x1f)];
    let g = lut[usize::from((word >> 5) & 0x1f)];
    let b = lut[usize::from((word >> 10) & 0x1f)];
    [r, g, b, 255]
}

fn put_rgba(buf: &mut [u8], width: usize, x: usize, y: usize, pixel: [u8; 4]) {
    let Some(base) = y
        .checked_mul(width)
        .and_then(|row| row.checked_add(x))
        .and_then(|idx| idx.checked_mul(4))
    else {
        return;
    };
    if let Some(dst) = buf.get_mut(base..base + 4) {
        dst.copy_from_slice(&pixel);
    }
}

fn write_png_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> Option<()> {
    let len = u32::try_from(data.len()).ok()?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let crc = !crc32_update(crc32_update(!0u32, &kind), data);
    out.extend_from_slice(&crc.to_be_bytes());
    Some(())
}

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &byte in bytes {
        s1 = (s1 + u32::from(byte)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}
