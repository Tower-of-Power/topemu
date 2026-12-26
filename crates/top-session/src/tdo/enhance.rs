// SPDX-License-Identifier: MPL-2.0
//! Session side of higher-internal-resolution 3DO CEL rendering (ADR-0044,
//! ADR-0005 §8.2).
//!
//! `top-enhance` owns the draw list, shadow canvas, and witness-based line
//! painter. This module lends a rewindable [`Tap`] to `Tapped` for displayed
//! fields, maps each scanned framebuffer row to its canvas surface using the
//! 3DO paired-row addressing rule (ADR-0044 rule 19), pairs each code with its
//! canonical field colour (rule 20), and overlays verified sub-dot edges onto
//! an enlarged copy of the canonical [`TdoPresentation`].
//!
//! All of this is host state. It is never serialized, never enters a digest,
//! and is dropped on state load or any change of timeline so restored pictures
//! stay native until the guest draws again.

use alloc::vec::Vec;
use core::convert::Infallible;
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind,
    av::{
        Field,
        draw::{DrawRecord, Scan},
    },
};
use top_enhance::{Canvas, DrawList, Mark, Painter, Scale};
use top_host_api::{FieldInfo, FrameRef, PixelFormat};

use super::presentation::{ASPECT, TdoPresentation, window};
use crate::video::rgb888::Window;

/// Longest CLIO raster line in encoder dots (PAL `944`).
const MAX_LINE_DOTS: usize = 944;
/// Marker for an unlit (blanking) encoder dot in the scratch row buffer.
const BLANK: u32 = u32::MAX;
/// Bytes per `XRGB8888` pixel.
const PIXEL_BYTES: usize = 4;

/// Rewindable draw-list observer lent to `top_core::Tapped` during one run.
pub(super) struct Tap<'a>(&'a mut DrawList);

impl Rewind for Tap<'_> {
    type Mark = Mark;

    fn mark(&mut self) -> Mark {
        self.0.mark()
    }

    fn rewind(&mut self, to: &Mark) {
        self.0.rewind(to);
    }
}

impl Observer for Tap<'_> {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const DRAW_LIST: bool = true;

    fn draw(&mut self, record: DrawRecord) {
        self.0.push(record);
    }

    fn scan(&mut self, scan: Scan, codes: &[u8]) {
        self.0.scan(scan, codes);
    }

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

/// Host-only higher-internal-resolution state for a `TdoSession`.
pub(super) struct CelEnhance {
    list: DrawList,
    canvas: Canvas,
    painter: Painter,
    pixels: Vec<u8>,
    size: [u32; 2],
    ready: bool,
    row_rgb: Vec<u32>,
    native: Vec<(u32, u32)>,
    line_out: Vec<u32>,
}

impl CelEnhance {
    #[must_use]
    pub(super) fn new(scale: Scale) -> Self {
        Self {
            list: DrawList::new(),
            canvas: Canvas::new(scale),
            painter: Painter::new(),
            pixels: Vec::new(),
            size: [0; 2],
            ready: false,
            row_rgb: Vec::new(),
            native: Vec::new(),
            line_out: Vec::new(),
        }
    }

    #[must_use]
    pub(super) const fn scale(&self) -> Scale {
        self.canvas.scale()
    }

    pub(super) fn tap(&mut self) -> Tap<'_> {
        Tap(&mut self.list)
    }

    /// Prepare for a new field capture, clearing any leftover records.
    pub(super) fn begin_field(&mut self) {
        self.list.clear();
        self.ready = false;
    }

    /// Drop every remembered surface and clear the draw list (ADR-0044 rule 2).
    pub(super) fn forget(&mut self) {
        self.canvas.forget();
        self.list.clear();
        self.ready = false;
    }

    /// Resolve the finished field's draw records into the shadow canvas, build
    /// the enlarged `XRGB8888` frame from `native`, overlay verified sub-dot
    /// CEL edges for each scanned row, and clear the draw list.
    pub(super) fn finish(&mut self, field: &Field<'_>, dot: u64, native: &TdoPresentation) {
        self.canvas.resolve(&mut self.list);
        let win = window(field.info.standard);
        let has_single_dot_scan = self.list.scans().any(|(scan, _)| {
            scan.code_bytes == 2
                && scan.big_endian
                && usize::from(scan.dots) * 2 > MAX_LINE_DOTS
                && usize::from(scan.line)
                    .checked_sub(win.y)
                    .is_some_and(|y| y < usize::try_from(win.height).unwrap_or(0))
        });
        let h_mult = if has_single_dot_scan {
            self.canvas.scale().factor()
        } else {
            horizontal_multiplier(self.canvas.scale())
        };
        self.size = enlarge(native, self.canvas.scale(), h_mult, &mut self.pixels);
        let Self {
            list,
            canvas,
            painter,
            pixels,
            size,
            row_rgb,
            native: native_pairs,
            line_out,
            ..
        } = self;
        let view = FieldView {
            field,
            dot,
            win,
            h_mult,
        };
        let mut scratch = PaintScratch {
            painter,
            pixels,
            size: *size,
            row_rgb,
            native: native_pairs,
            line_out,
        };
        for (scan, codes) in list.scans() {
            paint_scan(canvas, view, scan, codes, &mut scratch);
        }
        list.clear();
        self.ready = true;
    }

    #[must_use]
    pub(super) fn frame<'a>(&'a self, info: Option<&'a FieldInfo>) -> Option<FrameRef<'a>> {
        let [width, height] = self.size;
        if !self.ready || width == 0 || height == 0 {
            return None;
        }
        Some(FrameRef {
            pixels: &self.pixels,
            width,
            height,
            pitch: width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: info,
        })
    }

    #[cfg(test)]
    #[must_use]
    pub(super) fn surface_count(&self) -> usize {
        self.canvas.surfaces().count()
    }
}

#[derive(Clone, Copy)]
struct FieldView<'a> {
    field: &'a Field<'a>,
    dot: u64,
    win: Window,
    h_mult: usize,
}

struct PaintScratch<'a> {
    painter: &'a mut Painter,
    pixels: &'a mut [u8],
    size: [u32; 2],
    row_rgb: &'a mut Vec<u32>,
    native: &'a mut Vec<(u32, u32)>,
    line_out: &'a mut Vec<u32>,
}

/// Horizontal output columns per native encoder dot for `scale`.
///
/// The canonical 3DO window already carries two encoder dots per 320/384-wide
/// framebuffer pixel (`640 × 240` NTSC, `768 × 288` PAL), so `2×` matches
/// `640 × 480` / `768 × 576` (`1` column per encoder dot) and `4×` produces
/// `1280 × 960` / `1536 × 1152` (`2` columns per encoder dot).
const fn horizontal_multiplier(scale: Scale) -> usize {
    scale.factor() / 2
}

/// Copy the canonical `TdoPresentation` enlarged by `h_mult` horizontally and
/// `scale.factor()` vertically.
fn enlarge(native: &TdoPresentation, scale: Scale, h_mult: usize, out: &mut Vec<u8>) -> [u32; 2] {
    let n = scale.factor();
    let src_w = usize::try_from(native.image.width).unwrap_or(0);
    let src_h = usize::try_from(native.image.height).unwrap_or(0);
    let src_pitch = usize::try_from(native.image.pitch).unwrap_or(0);
    let out_w = src_w * h_mult;
    let out_h = src_h * n;
    out.clear();
    if src_w == 0 || src_h == 0 || src_pitch < src_w * PIXEL_BYTES {
        return [0, 0];
    }
    out.reserve(out_w * out_h * PIXEL_BYTES);
    for row in native.image.pixels.chunks_exact(src_pitch).take(src_h) {
        let start = out.len();
        let active = &row[..src_w * PIXEL_BYTES];
        if h_mult == 1 {
            out.extend_from_slice(active);
        } else {
            for pixel in active.chunks_exact(PIXEL_BYTES) {
                for _ in 0..h_mult {
                    out.extend_from_slice(pixel);
                }
            }
        }
        let end = out.len();
        for _ in 1..n {
            out.extend_from_within(start..end);
        }
    }
    [
        u32::try_from(out_w).unwrap_or(0),
        u32::try_from(out_h).unwrap_or(0),
    ]
}

/// Map a 3DO framebuffer row address to a canvas surface and `[x, y]` dot
/// using ADR-0044 rule 19: each 32-bit word holds two 16-bit dots of two
/// consecutive lines (`d = address - surface`, `x = (d / 4) mod width`,
/// `y = 2 * ((d / 4) / width) + ((d / 2) mod 2)`).
fn locate_scan(canvas: &Canvas, address: u32) -> Option<(u32, [u16; 2])> {
    let mut best: Option<(u32, u32, [u16; 2])> = None;
    for (surface, width, height) in canvas.surfaces() {
        let Some(d) = address.checked_sub(surface) else {
            continue;
        };
        if d & 1 != 0 || width == 0 || height == 0 {
            continue;
        }
        let Ok(d_usize) = usize::try_from(d) else {
            continue;
        };
        let words = d_usize / 4;
        let x = words % width;
        let y = 2 * (words / width) + ((d_usize / 2) % 2);
        if x >= width || y >= height {
            continue;
        }
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            continue;
        };
        if best.is_none_or(|(best_d, _, _)| d < best_d) {
            best = Some((d, surface, [x, y]));
        }
    }
    best.map(|(_, surface, origin)| (surface, origin))
}

/// Extract the contiguous run of driven (non-blank) RGB pixels emitted on
/// `raster` into `row_rgb`, returning `(h_start, driven_count)`.
fn extract_driven_line(
    field: &Field<'_>,
    dot: u64,
    raster: u16,
    row_rgb: &mut Vec<u32>,
) -> Option<(usize, usize)> {
    if dot == 0 {
        return None;
    }
    if row_rgb.len() == MAX_LINE_DOTS {
        row_rgb.fill(BLANK);
    } else {
        row_rgb.resize(MAX_LINE_DOTS, BLANK);
    }
    let mut min_col = usize::MAX;
    let mut max_col = 0usize;
    let mut count = 0usize;
    for line in field.lines.iter().filter(|line| line.raster == raster) {
        let spans = field
            .spans
            .iter()
            .skip(line.first_span as usize)
            .take(line.span_count as usize);
        for span in spans {
            let Ok(column) = usize::try_from(span.start / dot) else {
                continue;
            };
            let codes = field
                .codes
                .iter()
                .skip(span.first as usize)
                .take(usize::from(span.count));
            for (offset, code) in codes.enumerate() {
                if code.0 & 0x8000_0000 != 0 {
                    continue;
                }
                let pos = column + offset;
                let Some(slot) = row_rgb.get_mut(pos) else {
                    continue;
                };
                if *slot == BLANK {
                    count += 1;
                    min_col = min_col.min(pos);
                    max_col = max_col.max(pos);
                }
                *slot = code.0 & 0x00ff_ffff;
            }
        }
    }
    if count == 0 || max_col - min_col + 1 != count {
        return None;
    }
    Some((min_col, count))
}

fn paint_scan(
    canvas: &Canvas,
    view: FieldView<'_>,
    scan: Scan,
    codes: &[u8],
    scratch: &mut PaintScratch<'_>,
) {
    let FieldView {
        field,
        dot,
        win,
        h_mult,
    } = view;
    if scan.code_bytes != 2 || !scan.big_endian || scan.dots == 0 {
        return;
    }
    let dots = usize::from(scan.dots);
    if codes.len() < dots * 2 {
        return;
    }
    let win_h = usize::try_from(win.height).unwrap_or(0);
    let Some(row_y) = usize::from(scan.line)
        .checked_sub(win.y)
        .filter(|&y| y < win_h)
    else {
        return;
    };
    let Some((surface, origin)) = locate_scan(canvas, scan.address) else {
        return;
    };
    let Some((h_start, driven_count)) = extract_driven_line(field, dot, scan.line, scratch.row_rgb)
    else {
        return;
    };
    let step = if driven_count == dots * 2 {
        2
    } else if driven_count == dots {
        1
    } else {
        return;
    };

    scratch.native.clear();
    scratch.native.reserve(dots);
    for i in 0..dots {
        let code = u32::from(u16::from_be_bytes([codes[2 * i], codes[2 * i + 1]]));
        let colour = scratch.row_rgb[h_start + i * step];
        scratch.native.push((code, colour));
    }

    let n = canvas.scale().factor();
    scratch.line_out.clear();
    scratch.line_out.resize(dots * n * n, 0);
    let drawn = scratch
        .painter
        .line(canvas, surface, origin, scratch.native, scratch.line_out);
    if drawn == 0 {
        return;
    }

    write_enhanced_line(canvas.scale(), h_mult, win.x, row_y, h_start, step, scratch);
}

fn write_enhanced_line(
    scale: Scale,
    h_mult: usize,
    win_x: usize,
    row_y: usize,
    h_start: usize,
    step: usize,
    scratch: &mut PaintScratch<'_>,
) {
    let n = scale.factor();
    let cols_per_dot = step * h_mult;
    if cols_per_dot < n || cols_per_dot % n != 0 {
        return;
    }
    let rep_x = cols_per_dot / n;
    let out_width = usize::try_from(scratch.size[0]).unwrap_or(0);
    let out_pitch = out_width * PIXEL_BYTES;
    let line_stride = scratch.native.len() * n;
    let (Ok(win_x), Ok(h_mult_i)) = (isize::try_from(win_x), isize::try_from(h_mult)) else {
        return;
    };

    for (i, &(_, c0)) in scratch.native.iter().enumerate() {
        // When CLIO doubles a pixel horizontally and its two encoder dots
        // differ (H-filter or dither), preserve the native pair untouched.
        if step == 2
            && scratch.row_rgb.get(h_start + i * 2) != scratch.row_rgb.get(h_start + i * 2 + 1)
        {
            continue;
        }
        // Keep the enlarged canonical picture untouched for dots with no
        // distinct sub-dot samples.
        let has_edge = (0..n).any(|sy| {
            let src_row = sy * line_stride + i * n;
            (0..n).any(|sx| {
                scratch
                    .line_out
                    .get(src_row + sx)
                    .is_some_and(|&rgb| rgb != c0)
            })
        });
        if !has_edge {
            continue;
        }
        let Ok(dot_col) = isize::try_from(h_start + i * step) else {
            continue;
        };
        let base_x = (dot_col - win_x) * h_mult_i;
        for sy in 0..n {
            let dst_row = (row_y * n + sy) * out_pitch;
            let src_row = sy * line_stride + i * n;
            for sx in 0..n {
                let Some(&rgb) = scratch.line_out.get(src_row + sx) else {
                    continue;
                };
                let bytes = rgb.to_ne_bytes();
                for rep in 0..rep_x {
                    let Ok(cx_i) = isize::try_from(sx * rep_x + rep) else {
                        continue;
                    };
                    let Ok(out_x) = usize::try_from(base_x + cx_i) else {
                        continue;
                    };
                    if out_x >= out_width {
                        continue;
                    }
                    let off = dst_row + out_x * PIXEL_BYTES;
                    if let Some(dst) = scratch.pixels.get_mut(off..off + PIXEL_BYTES) {
                        dst.copy_from_slice(&bytes);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tdo::presentation::new_image;
    use top_core::av::draw::{Dot, Quad, Target};

    fn canvas_with_surfaces(surfaces: &[(u32, u16, u16)]) -> Canvas {
        let mut list = DrawList::new();
        for &(surface, width, height) in surfaces {
            list.push(DrawRecord::Target(Target {
                surface,
                width,
                height,
                clip: [width - 1, height - 1],
                frac_bits: 20,
            }));
            list.push(DrawRecord::Dot(Dot {
                x: 0,
                y: 0,
                code: 1,
            }));
        }
        let mut canvas = Canvas::new(Scale::Two);
        canvas.resolve(&mut list);
        canvas
    }

    #[test]
    fn locate_scan_inverts_3do_paired_row_addressing() {
        let base_a = 0x0020_0000;
        let base_b = 0x0024_0000;
        let canvas = canvas_with_surfaces(&[(base_a, 320, 240), (base_b, 320, 240)]);

        // Row 0, col 0 -> base + 0; row 1, col 0 -> base + 2.
        assert_eq!(locate_scan(&canvas, base_a), Some((base_a, [0, 0])));
        assert_eq!(locate_scan(&canvas, base_a + 2), Some((base_a, [0, 1])));
        // Row 2, col 0 -> base + 320 * 4 = base + 0x500; row 3, col 5 -> base + (320 + 5) * 4 + 2.
        assert_eq!(locate_scan(&canvas, base_a + 0x500), Some((base_a, [0, 2])));
        assert_eq!(
            locate_scan(&canvas, base_a + (320 + 5) * 4 + 2),
            Some((base_a, [5, 3]))
        );
        // Second framebuffer surface is resolved independently.
        assert_eq!(
            locate_scan(&canvas, base_b + (320 * 10 + 7) * 4),
            Some((base_b, [7, 20]))
        );
        // Unaligned, before first surface, or past height returns None.
        assert_eq!(locate_scan(&canvas, base_a + 1), None);
        assert_eq!(locate_scan(&canvas, base_a - 4), None);
        assert_eq!(locate_scan(&canvas, base_a + 320 * 120 * 4), None);
    }

    #[test]
    fn tap_rewind_truncates_records_and_scans() {
        let mut list = DrawList::new();
        let target = DrawRecord::Target(Target {
            surface: 0x0020_0000,
            width: 320,
            height: 240,
            clip: [319, 239],
            frac_bits: 20,
        });
        let quad = DrawRecord::Quad(Quad {
            corners: [[0, 0], [1 << 20, 0], [1 << 20, 1 << 20], [0, 1 << 20]],
            flat: true,
            spread: true,
        });
        let scan = Scan {
            line: 21,
            address: 0x0020_0000,
            dots: 2,
            code_bytes: 2,
            big_endian: true,
        };
        {
            let mut tap = Tap(&mut list);
            tap.draw(target);
            tap.scan(scan, &[0x7C, 0x00, 0x00, 0x1F]);
            let mark = tap.mark();
            tap.draw(quad);
            tap.draw(DrawRecord::Dot(Dot {
                x: 0,
                y: 0,
                code: 0x7C00,
            }));
            tap.scan(Scan { line: 22, ..scan }, &[0x03, 0xE0, 0x03, 0xE0]);
            tap.rewind(&mark);
        }
        assert_eq!(list.records(), [target]);
        assert_eq!(list.scans().count(), 1);
    }

    #[test]
    fn enlarge_scales_ntsc_and_pal_dimensions() {
        for (src_w, src_h) in [(640, 240), (768, 288)] {
            let native = TdoPresentation {
                image: new_image(src_w, src_h),
                info: None,
            };
            let mut out = Vec::new();
            assert_eq!(
                enlarge(&native, Scale::Two, 1, &mut out),
                [src_w, src_h * 2]
            );
            assert_eq!(out.len(), usize::try_from(src_w * src_h * 2 * 4).unwrap());
            assert_eq!(
                enlarge(&native, Scale::Four, 2, &mut out),
                [src_w * 2, src_h * 4]
            );
            assert_eq!(
                out.len(),
                usize::try_from(src_w * 2 * src_h * 4 * 4).unwrap()
            );
            // Special 640 non-doubled mode expands horizontally by the full scale factor.
            assert_eq!(
                enlarge(&native, Scale::Two, 2, &mut out),
                [src_w * 2, src_h * 2]
            );
            assert_eq!(
                out.len(),
                usize::try_from(src_w * 2 * src_h * 2 * 4).unwrap()
            );
        }
    }
}
