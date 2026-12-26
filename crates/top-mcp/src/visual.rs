// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust picture transforms, pixel-coordinate overlays, frame analysis,
//! side-by-side comparison composites and filmstrips.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::{Picture, Result, ToolError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn from_value(value: &Value) -> Result<Self> {
        let map = value.as_object().ok_or_else(|| {
            ToolError::new("A crop rectangle must be an object with x, y, width and height.")
        })?;
        for key in map.keys() {
            if !matches!(key.as_str(), "x" | "y" | "width" | "height") {
                return Err(ToolError(format!(
                    "Unknown rectangle key `{key}`. Accepted: x, y, width, height."
                )));
            }
        }
        let get = |key: &str| -> Result<u32> {
            let n = map.get(key).and_then(Value::as_u64).ok_or_else(|| {
                ToolError(format!(
                    "Crop rectangle needs a non-negative integer `{key}`."
                ))
            })?;
            u32::try_from(n).map_err(|_| ToolError(format!("Crop `{key}` is too large.")))
        };
        let rect = Self {
            x: get("x")?,
            y: get("y")?,
            width: get("width")?,
            height: get("height")?,
        };
        if rect.width == 0 || rect.height == 0 {
            return Err(ToolError::new("Crop width and height must be positive."));
        }
        Ok(rect)
    }

    pub fn to_json(self) -> Value {
        json!({
            "x": self.x,
            "y": self.y,
            "width": self.width,
            "height": self.height,
        })
    }
}

pub(crate) fn encode_png(picture: &Picture) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| {
            writer.write_image_data(&picture.rgb)?;
            writer.finish()
        })
        .map_err(|error| ToolError(format!("Could not encode the picture: {error}")))?;
    Ok(bytes)
}

pub(crate) fn crop(picture: &Picture, rect: Rect) -> Result<Picture> {
    if rect.x.saturating_add(rect.width) > picture.width
        || rect.y.saturating_add(rect.height) > picture.height
    {
        return Err(ToolError(format!(
            "Crop {}x{}+{}+{} exceeds the {}x{} picture.",
            rect.width, rect.height, rect.x, rect.y, picture.width, picture.height
        )));
    }
    let mut rgb = Vec::with_capacity((rect.width as usize) * (rect.height as usize) * 3);
    for y in rect.y..rect.y + rect.height {
        let start = ((y as usize) * (picture.width as usize) + (rect.x as usize)) * 3;
        let end = start + (rect.width as usize) * 3;
        rgb.extend_from_slice(&picture.rgb[start..end]);
    }
    Ok(Picture {
        width: rect.width,
        height: rect.height,
        rgb,
    })
}

pub(crate) fn scale_nearest(picture: &Picture, factor: u32) -> Picture {
    if factor <= 1 {
        return picture.clone();
    }
    let w = picture.width * factor;
    let h = picture.height * factor;
    let mut rgb = vec![0u8; (w as usize) * (h as usize) * 3];
    for y in 0..h {
        let sy = (y / factor) as usize;
        for x in 0..w {
            let sx = (x / factor) as usize;
            let src = (sy * picture.width as usize + sx) * 3;
            let dst = (y as usize * w as usize + x as usize) * 3;
            rgb[dst..dst + 3].copy_from_slice(&picture.rgb[src..src + 3]);
        }
    }
    Picture {
        width: w,
        height: h,
        rgb,
    }
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn resize_nearest(picture: &Picture, width: u32, height: u32) -> Picture {
    if picture.width == width && picture.height == height {
        return picture.clone();
    }
    let mut rgb = vec![0u8; (width as usize) * (height as usize) * 3];
    for y in 0..height {
        let sy = (u64::from(y) * u64::from(picture.height) / u64::from(height)) as usize;
        for x in 0..width {
            let sx = (u64::from(x) * u64::from(picture.width) / u64::from(width)) as usize;
            let src = (sy * picture.width as usize + sx) * 3;
            let dst = (y as usize * width as usize + x as usize) * 3;
            rgb[dst..dst + 3].copy_from_slice(&picture.rgb[src..src + 3]);
        }
    }
    Picture { width, height, rgb }
}

/// Overlay a subtle coordinate grid and pixel-ruler margins onto `picture`.
/// `step` is in native pixels (before `scale`).
pub(crate) fn with_grid(picture: &Picture, step: u32, scale: u32) -> Picture {
    let margin_left = 24u32;
    let margin_top = 12u32;
    let w = margin_left + picture.width;
    let h = margin_top + picture.height;
    let mut out = Picture {
        width: w,
        height: h,
        rgb: vec![24u8; (w as usize) * (h as usize) * 3],
    };
    blit(&mut out, picture, margin_left, margin_top);

    let px_step = (step * scale.max(1)).max(8);
    // Vertical lines + X labels
    let mut x = 0u32;
    while x < picture.width {
        let gx = margin_left + x;
        for y in margin_top..h {
            blend_pixel(&mut out, gx, y, [0, 220, 220], 96);
        }
        let label = format!("{}", x / scale.max(1));
        draw_text_3x5(&mut out, gx + 1, 3, &label, [220, 235, 235]);
        x = x.saturating_add(px_step);
    }
    // Horizontal lines + Y labels
    let mut y = 0u32;
    while y < picture.height {
        let gy = margin_top + y;
        for x in margin_left..w {
            blend_pixel(&mut out, x, gy, [0, 220, 220], 96);
        }
        let label = format!("{}", y / scale.max(1));
        draw_text_3x5(&mut out, 2, gy + 1, &label, [220, 235, 235]);
        y = y.saturating_add(px_step);
    }
    out
}

/// Horizontal non-black span across the full height of `picture` (removes
/// pillarbox borders such as Neo Geo's 8 px left/right margins without
/// distorting vertical alignment).
pub(crate) fn horizontal_active_bounds(picture: &Picture, threshold: u8) -> Option<Rect> {
    let mut min_x = picture.width;
    let mut max_x = 0u32;
    let mut found = false;
    for y in 0..picture.height {
        for x in 0..picture.width {
            let idx = (y as usize * picture.width as usize + x as usize) * 3;
            if picture.rgb[idx] > threshold
                || picture.rgb[idx + 1] > threshold
                || picture.rgb[idx + 2] > threshold
            {
                found = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
    }
    found.then(|| Rect {
        x: min_x,
        y: 0,
        width: max_x - min_x + 1,
        height: picture.height,
    })
}

/// Bounding box of pixels with any RGB channel strictly above `threshold`.
pub(crate) fn active_bounds(picture: &Picture, threshold: u8) -> Option<Rect> {
    let mut min_x = picture.width;
    let mut min_y = picture.height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..picture.height {
        for x in 0..picture.width {
            let idx = (y as usize * picture.width as usize + x as usize) * 3;
            let r = picture.rgb[idx];
            let g = picture.rgb[idx + 1];
            let b = picture.rgb[idx + 2];
            if r > threshold || g > threshold || b > threshold {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    found.then(|| Rect {
        x: min_x,
        y: min_y,
        width: max_x - min_x + 1,
        height: max_y - min_y + 1,
    })
}

/// Whether every pixel in the picture has the exact same RGB color.
pub(crate) fn is_solid(picture: &Picture) -> bool {
    if picture.rgb.len() < 3 {
        return true;
    }
    let first = &picture.rgb[0..3];
    picture.rgb.chunks_exact(3).all(|px| px == first)
}

pub(crate) fn analyze(picture: &Picture) -> Value {
    analyze_with_colors(picture).0
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn analyze_with_colors(picture: &Picture) -> (Value, BTreeMap<u32, u32>) {
    let pixels = (picture.width as usize) * (picture.height as usize);
    let mut colors: BTreeMap<u32, u32> = BTreeMap::new();
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut sum_luma = 0.0f64;
    let mut min_luma = 255.0f64;
    let mut max_luma = 0.0f64;

    for px in picture.rgb.chunks_exact(3) {
        let key = (u32::from(px[0]) << 16) | (u32::from(px[1]) << 8) | u32::from(px[2]);
        *colors.entry(key).or_insert(0) += 1;
        sum_r += u64::from(px[0]);
        sum_g += u64::from(px[1]);
        sum_b += u64::from(px[2]);
        let luma = 0.299 * f64::from(px[0]) + 0.587 * f64::from(px[1]) + 0.114 * f64::from(px[2]);
        sum_luma += luma;
        min_luma = min_luma.min(luma);
        max_luma = max_luma.max(luma);
    }

    let mut ranked: Vec<(u32, u32)> = colors.iter().map(|(&c, &n)| (c, n)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_colors: Vec<Value> = ranked
        .into_iter()
        .take(12)
        .map(|(color, count)| {
            json!({
                "hex": format!("#{:06x}", color),
                "pixels": count,
                "pct": round2(f64::from(count) * 100.0 / pixels.max(1) as f64),
            })
        })
        .collect();

    let bounds = active_bounds(picture, 4);
    let pf = pixels.max(1) as f64;
    let summary = json!({
        "width": picture.width,
        "height": picture.height,
        "is_solid": colors.len() <= 1,
        "unique_colors": colors.len(),
        "active_bounds": bounds.map(Rect::to_json),
        "borders": bounds.map(|b| json!({
            "left": b.x,
            "right": picture.width.saturating_sub(b.x + b.width),
            "top": b.y,
            "bottom": picture.height.saturating_sub(b.y + b.height),
        })),
        "mean_rgb": [
            round2(sum_r as f64 / pf),
            round2(sum_g as f64 / pf),
            round2(sum_b as f64 / pf),
        ],
        "luma": {
            "mean": round2(sum_luma / pf),
            "min": round2(min_luma),
            "max": round2(max_luma),
        },
        "dominant_colors": top_colors,
    });
    (summary, colors)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CompareOptions {
    pub trim_borders: bool,
    pub auto_align: bool,
    pub offset_x: i32,
    pub offset_y: i32,
    pub threshold: u8,
    pub diff_gain: u8,
    pub include_diff: bool,
    pub scale: u32,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            trim_borders: false,
            auto_align: false,
            offset_x: 0,
            offset_y: 0,
            threshold: 8,
            diff_gain: 4,
            include_diff: true,
            scale: 1,
        }
    }
}

pub(crate) struct CompareResult {
    pub metrics: Value,
    pub composite: Picture,
    pub diff: Picture,
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
pub(crate) fn compare(
    pic_a: &Picture,
    label_a: &str,
    pic_b: &Picture,
    label_b: &str,
    opts: CompareOptions,
) -> Result<CompareResult> {
    let bounds_a = active_bounds(pic_a, 4);
    let bounds_b = active_bounds(pic_b, 4);

    let applied_a = if opts.trim_borders {
        horizontal_active_bounds(pic_a, 4).unwrap_or(Rect {
            x: 0,
            y: 0,
            width: pic_a.width,
            height: pic_a.height,
        })
    } else {
        Rect {
            x: 0,
            y: 0,
            width: pic_a.width,
            height: pic_a.height,
        }
    };
    let applied_b = if opts.trim_borders {
        horizontal_active_bounds(pic_b, 4).unwrap_or(Rect {
            x: 0,
            y: 0,
            width: pic_b.width,
            height: pic_b.height,
        })
    } else {
        Rect {
            x: 0,
            y: 0,
            width: pic_b.width,
            height: pic_b.height,
        }
    };
    let view_a = crop(pic_a, applied_a).unwrap_or_else(|_| pic_a.clone());
    let view_b_raw = crop(pic_b, applied_b).unwrap_or_else(|_| pic_b.clone());

    let target_w = view_a.width.max(view_b_raw.width);
    let target_h = view_a.height.max(view_b_raw.height);
    let resampled = view_a.width != view_b_raw.width || view_a.height != view_b_raw.height;
    let norm_a = resize_nearest(&view_a, target_w, target_h);
    let norm_b = resize_nearest(&view_b_raw, target_w, target_h);

    let (dx, dy) = if opts.auto_align {
        find_best_offset(&norm_a, &norm_b, 16, 8)
    } else {
        (opts.offset_x, opts.offset_y)
    };

    let mut diff_rgb = vec![0u8; (target_w as usize) * (target_h as usize) * 3];
    let mut sum_abs = 0u64;
    let mut sum_sq = 0u64;
    let mut max_diff = 0u8;
    let mut diff_pixels = 0u64;
    let mut exact_pixels = 0u64;
    let mut overlap_pixels = 0u64;
    let mut bias_r = 0i64;
    let mut bias_g = 0i64;
    let mut bias_b = 0i64;
    let mut colors_a = BTreeSet::new();
    let mut colors_b = BTreeSet::new();

    // 8x7 hotspot grid.
    let cols = 8u32;
    let rows = 7u32;
    let tile_w = target_w.div_ceil(cols).max(1);
    let tile_h = target_h.div_ceil(rows).max(1);
    let mut tile_abs = vec![0u64; (cols * rows) as usize];
    let mut tile_diff = vec![0u64; (cols * rows) as usize];
    let mut tile_count = vec![0u64; (cols * rows) as usize];

    for y in 0..target_h {
        let by = i64::from(y) - i64::from(dy);
        for x in 0..target_w {
            let bx = i64::from(x) - i64::from(dx);
            let idx_a = (y as usize * target_w as usize + x as usize) * 3;
            let pa = [
                norm_a.rgb[idx_a],
                norm_a.rgb[idx_a + 1],
                norm_a.rgb[idx_a + 2],
            ];
            colors_a.insert((u32::from(pa[0]) << 16) | (u32::from(pa[1]) << 8) | u32::from(pa[2]));

            if bx < 0 || by < 0 || bx >= i64::from(target_w) || by >= i64::from(target_h) {
                diff_rgb[idx_a..idx_a + 3].copy_from_slice(&[32, 32, 48]);
                continue;
            }
            let idx_b = (by as usize * target_w as usize + bx as usize) * 3;
            let pb = [
                norm_b.rgb[idx_b],
                norm_b.rgb[idx_b + 1],
                norm_b.rgb[idx_b + 2],
            ];
            colors_b.insert((u32::from(pb[0]) << 16) | (u32::from(pb[1]) << 8) | u32::from(pb[2]));

            let dr = pa[0].abs_diff(pb[0]);
            let dg = pa[1].abs_diff(pb[1]);
            let db = pa[2].abs_diff(pb[2]);
            let ch_max = dr.max(dg).max(db);
            let sum = u64::from(dr) + u64::from(dg) + u64::from(db);
            sum_abs += sum;
            sum_sq += u64::from(dr) * u64::from(dr)
                + u64::from(dg) * u64::from(dg)
                + u64::from(db) * u64::from(db);
            max_diff = max_diff.max(ch_max);
            overlap_pixels += 1;
            if ch_max == 0 {
                exact_pixels += 1;
            }
            if ch_max > opts.threshold {
                diff_pixels += 1;
            }
            bias_r += i64::from(pb[0]) - i64::from(pa[0]);
            bias_g += i64::from(pb[1]) - i64::from(pa[1]);
            bias_b += i64::from(pb[2]) - i64::from(pa[2]);

            let tile_idx =
                ((y / tile_h).min(rows - 1) * cols + (x / tile_w).min(cols - 1)) as usize;
            tile_abs[tile_idx] += sum;
            tile_count[tile_idx] += 1;
            if ch_max > opts.threshold {
                tile_diff[tile_idx] += 1;
            }

            let heat = heatmap_color(ch_max, opts.threshold, opts.diff_gain, pa);
            diff_rgb[idx_a..idx_a + 3].copy_from_slice(&heat);
        }
    }

    if overlap_pixels == 0 {
        return Err(ToolError(format!(
            "Offset ({dx}, {dy}) leaves zero overlapping pixels on a {target_w}x{target_h} comparison."
        )));
    }
    let total_pixels = u64::from(target_w) * u64::from(target_h);
    let overlap_pct = round2(overlap_pixels as f64 * 100.0 / total_pixels.max(1) as f64);
    let denom = overlap_pixels as f64;
    let mae_rgb = sum_abs as f64 / (denom * 3.0);
    let mse = sum_sq as f64 / (denom * 3.0);
    let rms_rgb = mse.sqrt();
    let psnr_db = if mse <= 1e-9 {
        99.99
    } else {
        (20.0 * (255.0 / rms_rgb).log10()).min(99.99)
    };
    let br = bias_r as f64 / denom;
    let bg = bias_g as f64 / denom;
    let bb = bias_b as f64 / denom;
    let bias_luma = 0.299 * br + 0.587 * bg + 0.114 * bb;

    let mut hotspots = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let idx = (r * cols + c) as usize;
            let count = tile_count[idx];
            if count == 0 {
                continue;
            }
            let t_mae = tile_abs[idx] as f64 / (count as f64 * 3.0);
            let t_pct = tile_diff[idx] as f64 * 100.0 / count as f64;
            if t_pct > 0.5 || t_mae > 2.0 {
                let x = c * tile_w;
                let y = r * tile_h;
                hotspots.push((
                    t_mae,
                    json!({
                        "x": x,
                        "y": y,
                        "width": tile_w.min(target_w.saturating_sub(x)),
                        "height": tile_h.min(target_h.saturating_sub(y)),
                        "mae_rgb": round2(t_mae),
                        "diff_pct": round2(t_pct),
                    }),
                ));
            }
        }
    }
    hotspots.sort_by(|a, b| b.0.total_cmp(&a.0));
    let hotspots: Vec<Value> = hotspots.into_iter().take(8).map(|(_, v)| v).collect();

    let diff_pic = Picture {
        width: target_w,
        height: target_h,
        rgb: diff_rgb,
    };

    let panels = if opts.include_diff {
        vec![
            (label_a.to_owned(), scale_nearest(&norm_a, opts.scale)),
            (label_b.to_owned(), scale_nearest(&norm_b, opts.scale)),
            (
                format!("DIFF {}X", opts.diff_gain),
                scale_nearest(&diff_pic, opts.scale),
            ),
        ]
    } else {
        vec![
            (label_a.to_owned(), scale_nearest(&norm_a, opts.scale)),
            (label_b.to_owned(), scale_nearest(&norm_b, opts.scale)),
        ]
    };
    let composite = stitch_horizontal(&panels);

    let metrics = json!({
        "a": {
            "width": pic_a.width,
            "height": pic_a.height,
            "active_bounds": bounds_a.map(Rect::to_json),
            "applied_crop": applied_a.to_json(),
            "unique_colors": colors_a.len(),
        },
        "b": {
            "width": pic_b.width,
            "height": pic_b.height,
            "active_bounds": bounds_b.map(Rect::to_json),
            "applied_crop": applied_b.to_json(),
            "unique_colors": colors_b.len(),
        },
        "comparison_size": [target_w, target_h],
        "resampled": resampled,
        "trimmed_borders": opts.trim_borders,
        "offset": {"x": dx, "y": dy, "auto_aligned": opts.auto_align},
        "compared_pixels": overlap_pixels,
        "overlap_pct": overlap_pct,
        "threshold": opts.threshold,
        "mae_rgb": round2(mae_rgb),
        "rms_rgb": round2(rms_rgb),
        "psnr_db": round2(psnr_db),
        "max_channel_diff": max_diff,
        "diff_pixel_pct": round2(diff_pixels as f64 * 100.0 / denom),
        "exact_match_pct": round2(exact_pixels as f64 * 100.0 / denom),
        "channel_bias_b_minus_a": {
            "r": round2(br),
            "g": round2(bg),
            "b": round2(bb),
            "luma": round2(bias_luma),
        },
        "hotspots": hotspots,
    });

    Ok(CompareResult {
        metrics,
        composite,
        diff: scale_nearest(&diff_pic, opts.scale),
    })
}

/// Fast masked RGB MAE and differing-pixel percentage between `a` and `b`,
/// skipping pixels inside any `exclude` rectangle.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn masked_mae(
    a: &Picture,
    b: &Picture,
    exclude: &[Rect],
    threshold: u8,
) -> (f64, f64, u64) {
    let w = a.width.max(b.width);
    let h = a.height.max(b.height);
    let na = resize_nearest(a, w, h);
    let nb = resize_nearest(b, w, h);
    let mut sum_abs = 0u64;
    let mut diff_px = 0u64;
    let mut count = 0u64;
    for y in 0..h {
        for x in 0..w {
            if exclude.iter().any(|r| {
                x >= r.x
                    && x < r.x.saturating_add(r.width)
                    && y >= r.y
                    && y < r.y.saturating_add(r.height)
            }) {
                continue;
            }
            let idx = (y as usize * w as usize + x as usize) * 3;
            let dr = na.rgb[idx].abs_diff(nb.rgb[idx]);
            let dg = na.rgb[idx + 1].abs_diff(nb.rgb[idx + 1]);
            let db = na.rgb[idx + 2].abs_diff(nb.rgb[idx + 2]);
            sum_abs += u64::from(dr) + u64::from(dg) + u64::from(db);
            if dr.max(dg).max(db) > threshold {
                diff_px += 1;
            }
            count += 1;
        }
    }
    if count == 0 {
        return (255.0, 100.0, 0);
    }
    let mae = round2(sum_abs as f64 / (count as f64 * 3.0));
    let pct = round2(diff_px as f64 * 100.0 / count as f64);
    (mae, pct, count)
}

/// Stitch a multi-frame filmstrip: top row = A frames, second row = B frames,
/// optional third row = diff heatmaps.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn render_filmstrip(
    frames_a: &[(String, Picture)],
    frames_b: &[(String, Picture)],
    frames_diff: Option<&[Picture]>,
) -> Picture {
    let count = frames_a.len().min(frames_b.len());
    if count == 0 {
        return Picture {
            width: 1,
            height: 1,
            rgb: vec![0, 0, 0],
        };
    }
    let cell_w = frames_a[0].1.width;
    let cell_h = frames_a[0].1.height;
    let header_h = 12u32;
    let gap = 2u32;
    let row_count = if frames_diff.is_some() { 3u32 } else { 2u32 };
    let total_w = (count as u32) * cell_w + (count as u32).saturating_sub(1) * gap;
    let total_h = row_count * (header_h + cell_h) + row_count.saturating_sub(1) * gap;
    let mut out = Picture {
        width: total_w,
        height: total_h,
        rgb: vec![20u8; (total_w as usize) * (total_h as usize) * 3],
    };

    for i in 0..count {
        let x = (i as u32) * (cell_w + gap);
        // Row 0: A
        draw_header(&mut out, x, 0, cell_w, header_h, &frames_a[i].0);
        blit(&mut out, &frames_a[i].1, x, header_h);
        // Row 1: B
        let y1 = header_h + cell_h + gap;
        draw_header(&mut out, x, y1, cell_w, header_h, &frames_b[i].0);
        blit(&mut out, &frames_b[i].1, x, y1 + header_h);
        // Row 2: Diff
        if let Some(diffs) = frames_diff
            && let Some(diff) = diffs.get(i)
        {
            let y2 = 2 * (header_h + cell_h + gap);
            draw_header(&mut out, x, y2, cell_w, header_h, &format!("DIFF #{i}"));
            blit(&mut out, diff, x, y2 + header_h);
        }
    }
    out
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
fn find_best_offset(a: &Picture, b: &Picture, range_x: i32, range_y: i32) -> (i32, i32) {
    // Cap search range to at most 25% of each dimension so auto-alignment never
    // collapses to a tiny corner overlap, and require >= 50% overlapping area.
    let cap_x = range_x.min((a.width / 4) as i32);
    let cap_y = range_y.min((a.height / 4) as i32);
    let min_area = (u64::from(a.width) * u64::from(a.height)).div_ceil(2);
    let step = if a.width >= 32 && a.height >= 32 {
        4u32
    } else {
        1u32
    };
    let mut best = (0i32, 0i32);
    let mut best_score = u64::MAX;
    for dy in -cap_y..=cap_y {
        let ov_h = u64::from(a.height).saturating_sub(u64::from(dy.unsigned_abs()));
        for dx in -cap_x..=cap_x {
            let ov_w = u64::from(a.width).saturating_sub(u64::from(dx.unsigned_abs()));
            if ov_w * ov_h < min_area {
                continue;
            }
            let mut sum = 0u64;
            let mut count = 0u64;
            let mut y = 0u32;
            while y < a.height {
                if let Ok(by) = u32::try_from(i64::from(y) - i64::from(dy))
                    && by < b.height
                {
                    let mut x = 0u32;
                    while x < a.width {
                        if let Ok(bx) = u32::try_from(i64::from(x) - i64::from(dx))
                            && bx < b.width
                        {
                            let ia = (y as usize * a.width as usize + x as usize) * 3;
                            let ib = (by as usize * b.width as usize + bx as usize) * 3;
                            sum += u64::from(a.rgb[ia].abs_diff(b.rgb[ib]))
                                + u64::from(a.rgb[ia + 1].abs_diff(b.rgb[ib + 1]))
                                + u64::from(a.rgb[ia + 2].abs_diff(b.rgb[ib + 2]));
                            count += 1;
                        }
                        x = x.saturating_add(step);
                    }
                }
                y = y.saturating_add(step);
            }
            if let Some(score) = (sum * 1024).checked_div(count) {
                let dist = dx.unsigned_abs() + dy.unsigned_abs();
                let best_dist = best.0.unsigned_abs() + best.1.unsigned_abs();
                if score < best_score || (score == best_score && dist < best_dist) {
                    best_score = score;
                    best = (dx, dy);
                }
            }
        }
    }
    best
}

#[allow(clippy::cast_possible_truncation)]
fn heatmap_color(ch_max: u8, threshold: u8, gain: u8, base: [u8; 3]) -> [u8; 3] {
    if ch_max <= threshold {
        // Dimmed grayscale context so matching geometry remains recognizable.
        let g = (u16::from(base[0]) + u16::from(base[1]) + u16::from(base[2])) / 12;
        return [g as u8, g as u8, (g + 8).min(255) as u8];
    }
    let amp = u16::from(ch_max)
        .saturating_mul(u16::from(gain.max(1)))
        .min(255) as u8;
    if amp < 128 {
        // Blue -> Yellow
        let t = amp.saturating_mul(2);
        [t, t, 255 - t]
    } else {
        // Yellow -> Bright Red/Magenta
        let t = (amp - 128).saturating_mul(2);
        [255, 255 - t, t / 2]
    }
}

#[allow(clippy::cast_possible_truncation)]
fn stitch_horizontal(panels: &[(String, Picture)]) -> Picture {
    let header_h = 14u32;
    let gap = 4u32;
    let max_h = panels.iter().map(|(_, p)| p.height).max().unwrap_or(1);
    let total_w = panels.iter().map(|(_, p)| p.width).sum::<u32>()
        + (panels.len() as u32).saturating_sub(1) * gap;
    let total_h = header_h + max_h;
    let mut out = Picture {
        width: total_w.max(1),
        height: total_h.max(1),
        rgb: vec![24u8; (total_w.max(1) as usize) * (total_h.max(1) as usize) * 3],
    };
    let mut x = 0u32;
    for (label, pic) in panels {
        draw_header(&mut out, x, 0, pic.width, header_h, label);
        blit(&mut out, pic, x, header_h);
        x += pic.width + gap;
    }
    out
}

fn draw_header(dst: &mut Picture, x: u32, y: u32, w: u32, h: u32, label: &str) {
    for py in y..y.saturating_add(h).min(dst.height) {
        for px in x..x.saturating_add(w).min(dst.width) {
            let idx = (py as usize * dst.width as usize + px as usize) * 3;
            dst.rgb[idx..idx + 3].copy_from_slice(&[34, 38, 46]);
        }
    }
    draw_text_3x5(
        dst,
        x + 3,
        y + h.saturating_sub(5) / 2,
        label,
        [235, 240, 248],
    );
}

fn blit(dst: &mut Picture, src: &Picture, ox: u32, oy: u32) {
    for y in 0..src.height {
        let dy = oy + y;
        if dy >= dst.height {
            break;
        }
        let copy_w = src.width.min(dst.width.saturating_sub(ox)) as usize;
        let s = (y as usize * src.width as usize) * 3;
        let d = (dy as usize * dst.width as usize + ox as usize) * 3;
        dst.rgb[d..d + copy_w * 3].copy_from_slice(&src.rgb[s..s + copy_w * 3]);
    }
}

#[allow(clippy::cast_possible_truncation)]
fn blend_pixel(pic: &mut Picture, x: u32, y: u32, color: [u8; 3], alpha: u8) {
    if x >= pic.width || y >= pic.height {
        return;
    }
    let idx = (y as usize * pic.width as usize + x as usize) * 3;
    let a = u16::from(alpha);
    let inv = 255 - a;
    for (dst, &src) in pic.rgb[idx..idx + 3].iter_mut().zip(&color) {
        let v = (u16::from(*dst) * inv + u16::from(src) * a) / 255;
        *dst = v as u8;
    }
}

#[allow(clippy::cast_possible_truncation)]
fn draw_text_3x5(pic: &mut Picture, x: u32, y: u32, text: &str, color: [u8; 3]) {
    let mut cx = x;
    for ch in text.chars() {
        let glyph = glyph_3x5(ch.to_ascii_uppercase());
        for (row, &bits) in glyph.iter().enumerate() {
            for col in 0..3u32 {
                if bits & (1 << (2 - col)) != 0 {
                    let px = cx + col;
                    let py = y + row as u32;
                    if px < pic.width && py < pic.height {
                        let idx = (py as usize * pic.width as usize + px as usize) * 3;
                        pic.rgb[idx..idx + 3].copy_from_slice(&color);
                    }
                }
            }
        }
        cx = cx.saturating_add(4);
    }
}

#[allow(clippy::match_same_arms)]
const fn glyph_3x5(ch: char) -> [u8; 5] {
    match ch {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b111, 0b100, 0b100, 0b100, 0b111],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b111, 0b100, 0b101, 0b101, 0b111],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b111],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b101, 0b101, 0b101],
        'N' => [0b111, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b111, 0b101, 0b101, 0b101, 0b111],
        'P' => [0b111, 0b101, 0b111, 0b100, 0b100],
        'Q' => [0b111, 0b101, 0b101, 0b111, 0b001],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b111, 0b100, 0b111, 0b001, 0b111],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b101, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        ':' => [0b000, 0b010, 0b000, 0b010, 0b000],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        '=' => [0b000, 0b111, 0b000, 0b111, 0b000],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        '#' => [0b101, 0b111, 0b101, 0b111, 0b101],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        '_' => [0b000, 0b000, 0b000, 0b000, 0b111],
        _ => [0b000, 0b000, 0b000, 0b000, 0b000],
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}
