// SPDX-License-Identifier: MPL-2.0
//! Canonical SPG290A video fields (`SourceId::Spg290`, `PixelLayout::Rgb888`)
//! and 48 kHz canonical stereo PCM batches (ADR-0083 §4).

use top_audio::RATE;
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_hyperscan::Event;
use top_spg290::video::{Parity as TvParity, TvRasterInfo, VideoEvent};
use top_spg290::{Reset, Spg290, TICKS_PER_SECOND};
use top_time::{HyperScanTimebase, Time};

const SOURCE: SourceId = SourceId::Spg290;
const REFERENCE_CLOCK: u64 = HyperScanTimebase::REFERENCE_CLOCK;
const ACTIVE_CLOCKS: u32 = 1280;

/// Visible active scanlines per SPG290A TV field (`0..240`).
pub const ACTIVE_LINES: usize = 240;
/// Maximum visible pixels per scanline (`640` in VGA/HVGA, `320` in QVGA).
pub const MAX_LINE_PIXELS: usize = 640;

/// Widen a 16-bit RGB565 sample (`[15:11]=R, [10:5]=G, [4:0]=B`) to 24-bit
/// RGB888 by top-bit replication.
#[must_use]
pub const fn decode_rgb565(sample: u16) -> [u8; 3] {
    let r5 = ((sample >> 11) & 0x1f).to_le_bytes()[0];
    let g6 = ((sample >> 5) & 0x3f).to_le_bytes()[0];
    let b5 = (sample & 0x1f).to_le_bytes()[0];
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

/// Widen a 16-bit RGB555 sample (`[14:10]=R, [9:5]=G, [4:0]=B`, bit 15 ignored)
/// to 24-bit RGB888 by top-bit replication.
#[must_use]
pub const fn decode_rgb555(sample: u16) -> [u8; 3] {
    let r5 = ((sample >> 10) & 0x1f).to_le_bytes()[0];
    let g5 = ((sample >> 5) & 0x1f).to_le_bytes()[0];
    let b5 = (sample & 0x1f).to_le_bytes()[0];
    [
        (r5 << 3) | (r5 >> 2),
        (g5 << 3) | (g5 >> 2),
        (b5 << 3) | (b5 >> 2),
    ]
}

/// Apply per-field fade (`0` = full brightness, `255` = black) using exact
/// integer attenuation (provisional Q6).
#[must_use]
pub fn apply_fade(rgb: [u8; 3], fade: u8) -> [u8; 3] {
    if fade == 0 {
        return rgb;
    }
    let scale = 255_u16 - u16::from(fade);
    rgb.map(|c| ((u16::from(c) * scale) / 255).to_le_bytes()[0])
}

fn clamp_u8(val: i32) -> u8 {
    u8::try_from(val.clamp(0, 255)).unwrap_or(0)
}

/// Decode one `YCbCr` 4:2:2 pixel pair (`even`, `odd` 16-bit samples) using a
/// provisional integer BT.601 matrix (Q6). `mode` bit 10 selects component
/// order (`0`: Y in low byte, Cb/Cr in high byte; `1`: Cb/Cr in low byte, Y in
/// high byte); bit 11 swaps Cb and Cr.
#[must_use]
pub fn decode_ycbcr_pair(even: u16, odd: u16, mode: u32) -> [[u8; 3]; 2] {
    let [e0, e1] = even.to_le_bytes();
    let [o0, o1] = odd.to_le_bytes();
    let (y0, c0, y1, c1) = if mode & (1 << 10) == 0 {
        (e0, e1, o0, o1)
    } else {
        (e1, e0, o1, o0)
    };
    let (cb, cr) = if mode & (1 << 11) == 0 {
        (c0, c1)
    } else {
        (c1, c0)
    };
    let d = i32::from(cb) - 128;
    let e = i32::from(cr) - 128;
    let dr = (359 * e + 128) >> 8;
    let dg = (88 * d + 183 * e + 128) >> 8;
    let db = (454 * d + 128) >> 8;
    let y0i = i32::from(y0);
    let y1i = i32::from(y1);
    [
        [clamp_u8(y0i + dr), clamp_u8(y0i - dg), clamp_u8(y0i + db)],
        [clamp_u8(y1i + dr), clamp_u8(y1i - dg), clamp_u8(y1i + db)],
    ]
}

fn decode_sample(x: u32, sample: Option<u16>, mode: u32, fade: u8, pair: Option<u32>) -> [u8; 3] {
    let Some(raw) = sample else {
        // Active-pixel SDRAM underflow emits driven black (distinct from blank).
        return [0, 0, 0];
    };
    let rgb = if mode & (1 << 8) != 0 {
        if mode & (1 << 10) != 0 {
            decode_rgb555(raw)
        } else {
            decode_rgb565(raw)
        }
    } else if let Some(word) = pair {
        let [b0, b1, b2, b3] = word.to_le_bytes();
        let (even, odd) = if mode & (1 << 9) == 0 {
            (u16::from_le_bytes([b0, b1]), u16::from_le_bytes([b2, b3]))
        } else {
            (u16::from_be_bytes([b0, b1]), u16::from_be_bytes([b2, b3]))
        };
        let pair_rgb = decode_ycbcr_pair(even, odd, mode);
        pair_rgb[usize::from(x & 1 != 0)]
    } else {
        [0, 0, 0]
    };
    apply_fade(rgb, fade)
}

const fn map_parity(parity: TvParity) -> Parity {
    match parity {
        TvParity::Progressive => Parity::Progressive,
        TvParity::Even => Parity::Even,
        TvParity::Odd => Parity::Odd,
    }
}

/// Per-pass output staging. Flushes partial scanlines and PCM batches on pass
/// end so arbitrary cuts and saves/restores produce identical canonical spans.
pub(crate) struct Batches<'a, S> {
    sink: &'a mut S,
    pixels: bool,
    origin: u64,
    line: Span,
    codes: [PixelCode; MAX_LINE_PIXELS],
    used: usize,
    first: u64,
    frames: [[i16; 2]; 128],
    count: usize,
}

impl<'a, S: FrameSink> Batches<'a, S> {
    pub(crate) fn new(sink: &'a mut S) -> Self {
        Self {
            pixels: sink.wants_pixels(),
            sink,
            origin: 0,
            line: Span {
                raster: 0,
                start: 0,
                period: 4 * REFERENCE_CLOCK,
            },
            codes: [PixelCode(0); MAX_LINE_PIXELS],
            used: 0,
            first: 0,
            frames: [[0; 2]; 128],
            count: 0,
        }
    }

    pub(crate) fn emit(&mut self, tick: u64, event: Event, soc: &Spg290) {
        if let Some((index, pair)) = event.audio {
            if self.count == 0 {
                self.first = index;
            } else if self.first + u64::try_from(self.count).unwrap_or(0) != index {
                self.flush_audio();
                self.first = index;
            }
            self.frames[self.count] = pair;
            self.count += 1;
            if self.count == self.frames.len() {
                self.flush_audio();
            }
        }
        if !self.pixels {
            return;
        }
        if event.reset == Reset::System {
            self.flush_line();
            self.sink.field_restart(tick);
        }
        match event.video {
            Some(VideoEvent::Pixel { x, y, sample }) => {
                let Some(raster) = soc.tv_raster() else {
                    return;
                };
                let period = u64::from(raster.divider) * REFERENCE_CLOCK;
                let line_origin = tick.saturating_sub(u64::from(raster.clock) * REFERENCE_CLOCK);
                let y16 = u16::try_from(y).unwrap_or(0);
                if self.used != 0
                    && (self.line.raster != y16
                        || self.origin != line_origin
                        || self.line.period != period
                        || self.used == MAX_LINE_PIXELS)
                {
                    self.flush_line();
                }
                if self.used == 0 {
                    self.origin = line_origin;
                    self.line = Span {
                        raster: y16,
                        start: tick,
                        period,
                    };
                }
                let fade = u8::try_from(raster.field.fade & 0xff).unwrap_or(0);
                let rgb = decode_sample(x, sample, raster.field.mode, fade, soc.tv_pair());
                self.codes[self.used] = PixelCode::rgb888(SOURCE, Some(rgb));
                self.used += 1;
            }
            Some(VideoEvent::BlankStart | VideoEvent::FieldEnd(_)) => {
                self.flush_line();
            }
            None => {}
        }
    }

    fn flush_line(&mut self) {
        if self.used != 0 {
            self.sink
                .raster_span(self.origin, self.line, &self.codes[..self.used]);
            self.used = 0;
        }
    }

    fn flush_audio(&mut self) {
        if self.count != 0 {
            self.sink.pcm(PcmBatch {
                first: self.first,
                rate: RATE,
                frames: &self.frames[..self.count],
            });
            self.count = 0;
        }
    }

    pub(crate) fn finish(mut self) {
        self.flush_line();
        self.flush_audio();
    }
}

/// Target cut for capturing one canonical SPG290A TV field from the current
/// published cut to the next TV field boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    pub target: Time,
    start: u64,
    index: u64,
    standard: VideoStandard,
    parity: Parity,
    aligned: bool,
    active: bool,
    width: u32,
    clocks_per_line: u32,
    divider: u32,
    start_cut: Option<FieldCut>,
}

fn ticks_to_clocks(pclk_phase: u64, clocks: u32) -> u64 {
    if clocks == 0 {
        return 0;
    }
    let first = (TICKS_PER_SECOND - pclk_phase).div_ceil(27_000_000);
    first + u64::from(clocks - 1) * REFERENCE_CLOCK
}

impl FieldTarget {
    pub(crate) fn next(soc: &Spg290, start: Time) -> Option<Self> {
        let pclk_phase = soc.pclk_phase();
        if let Some(info) = soc.tv_raster() {
            return Self::from_raster(info, pclk_phase, start);
        }
        let pal = soc.tv_pal();
        let mode = soc.tv_mode();
        let clocks_per_line = if pal { 1728 } else { 1716 };
        let last_line = if pal { 312 } else { 262 };
        let field_clocks = last_line * clocks_per_line + clocks_per_line / 2;
        let width = match (mode >> 2) & 3 {
            1 | 2 => 640,
            _ => 320,
        };
        let divider = ACTIVE_CLOCKS / width;
        let standard = if pal {
            VideoStandard::Pal
        } else {
            VideoStandard::Ntsc
        };
        let field_ticks = if pal {
            HyperScanTimebase::PAL_FIELD
        } else {
            HyperScanTimebase::NTSC_FIELD
        };
        let active = soc.tv_enabled();
        let remaining = if active {
            ticks_to_clocks(pclk_phase, field_clocks)
        } else {
            field_ticks - start.edge % field_ticks
        };
        let parity = if active && mode & 1 != 0 {
            Parity::Even
        } else {
            Parity::Progressive
        };
        Some(Self {
            target: HyperScanTimebase.checked_deadline(start, remaining)?,
            start: start.edge,
            index: start.edge / field_ticks,
            standard,
            parity,
            aligned: active && pclk_phase == 0,
            active,
            width,
            clocks_per_line,
            divider,
            start_cut: None,
        })
    }

    fn from_raster(info: TvRasterInfo, pclk_phase: u64, start: Time) -> Option<Self> {
        let remaining_clocks = info.remaining_clocks();
        let remaining_ticks = ticks_to_clocks(pclk_phase, remaining_clocks);
        let pal = info.field.mode & 2 != 0;
        let standard = if pal {
            VideoStandard::Pal
        } else {
            VideoStandard::Ntsc
        };
        let field_ticks = if pal {
            HyperScanTimebase::PAL_FIELD
        } else {
            HyperScanTimebase::NTSC_FIELD
        };
        let aligned = info.line == 0 && info.clock == 0 && pclk_phase == 0;
        let line_ticks = u64::from(info.clocks_per_line) * REFERENCE_CLOCK;
        let start_cut = if !aligned && info.line < u32::try_from(ACTIVE_LINES).unwrap_or(240) {
            let into_clock = pclk_phase / 27_000_000;
            Some(FieldCut {
                raster: u16::try_from(info.line).ok()?,
                offset: u64::from(info.clock) * REFERENCE_CLOCK + into_clock,
                line_ticks,
            })
        } else {
            None
        };
        Some(Self {
            target: HyperScanTimebase.checked_deadline(start, remaining_ticks)?,
            start: start.edge,
            index: start.edge / field_ticks,
            standard,
            parity: map_parity(info.field.parity),
            aligned,
            active: true,
            width: info.field.width(),
            clocks_per_line: info.clocks_per_line,
            divider: info.divider,
            start_cut,
        })
    }

    pub(crate) fn finish<'a>(
        self,
        soc: &Spg290,
        cut: Time,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        if cut != self.target {
            return None;
        }
        let ended_cleanly = self.active
            && soc.tv_raster().is_some_and(|r| r.line == 0 && r.clock == 0)
            && soc.pclk_phase() == 0;
        let porch = u64::from(self.clocks_per_line - ACTIVE_CLOCKS) * REFERENCE_CLOCK;
        let period = u64::from(self.divider) * REFERENCE_CLOCK;
        let line_ticks = u64::from(self.clocks_per_line) * REFERENCE_CLOCK;
        let mut field = writer.finish(FieldInfo {
            index: self.index,
            complete: self.aligned && ended_cleanly,
            aperture: Aperture::FullRaster,
            standard: self.standard,
            start: self.start,
            end: cut.edge,
            parity: self.parity,
            aligned: self.aligned,
            start_cut: self.start_cut,
        });
        field.source = SOURCE;
        field.info.complete &= field.lines.len() == ACTIVE_LINES
            && field.lines.iter().zip(0_u16..).all(|(line, raster)| {
                line.raster == raster
                    && line.origin == self.start + u64::from(raster) * line_ticks
                    && line.span_count == 1
                    && field
                        .spans
                        .get(line.first_span as usize)
                        .is_some_and(|span| {
                            (span.start, span.period, u32::from(span.count))
                                == (porch, period, self.width)
                        })
            });
        Some(field)
    }
}
