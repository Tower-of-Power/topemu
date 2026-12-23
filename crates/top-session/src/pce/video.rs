// SPDX-License-Identifier: MPL-2.0
//! Native VCE spans and the master-clock presentation raster (ADR-0033 §4).

use alloc::{collections::BTreeMap, sync::Arc, vec, vec::Vec};
use top_core::av::{self, FrameSink, PixelCode, SourceId};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio, StateError, Time};

use super::{Grid, ratio};
use crate::mld::project::{blend, sample_width};
use top_core::pce::ld::{
    COMPOSITE_LINE_OFFSET, COMPOSITE_LINES, COMPOSITE_VCE_SAMPLE, COMPOSITE_WIDTH,
};

/// A host decoder for one immutable, admitted LD side slot and picture index.
pub type PceLdVideo = Arc<dyn Fn(u8, u32) -> Option<Arc<[u8]>> + Send + Sync>;

use crate::{HostedRewindPicture, hosted_rewind};

/// A picture in the rewind history, with its field, lines and LD flag.
pub(super) type StoredPicture = hosted_rewind::StoredPicture<(FieldInfo, u32, bool)>;

pub const PCE_RASTER_WIDTH: u32 = 1365;
pub const PCE_PIXEL_ASPECT: Ratio = ratio(5, 16);
pub const PCE_CROP_REVISION: u8 = 1;
const MAX_LINES: u16 = 263;
const MAX_CODES: usize = PCE_RASTER_WIDTH as usize * MAX_LINES as usize;
const CROP_X: u32 = 120;
const CROP_Y: u32 = 14;
const CROP_WIDTH: u32 = 1336 - CROP_X;
const CROP_HEIGHT: u32 = 256 - CROP_Y;
const PITCH: u32 = PCE_RASTER_WIDTH * 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PceViewport {
    #[default]
    Active,
    FullRaster,
}

impl PceViewport {
    pub(super) const fn geometry(self, lines: u32) -> (u32, u32, Ratio) {
        let (width, height) = match self {
            Self::Active => (CROP_WIDTH, CROP_HEIGHT),
            Self::FullRaster => (PCE_RASTER_WIDTH, lines),
        };
        let aspect = ratio(
            width as u64 * PCE_PIXEL_ASPECT.numerator,
            height as u64 * PCE_PIXEL_ASPECT.denominator.get(),
        );
        (width, height, aspect)
    }
}

/// The host prefix is session-owned and never enters TOPS or TOPP.
#[derive(Clone)]
pub(super) struct Capture {
    pub prefix: Time,
    origin: u64,
    lines: Vec<av::SourceLine>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<PixelCode>,
    pub first_pcm: u64,
    pub pcm: Vec<[i16; 2]>,
    listening: Option<Vec<[i16; 2]>>,
    valid: bool,
    ld_lines: Vec<av::PceLdLine>,
    ld_dots: Vec<(u8, PixelCode)>,
}

impl Capture {
    pub fn new(prefix: Time, origin: u64) -> Self {
        Self {
            prefix,
            origin,
            lines: Vec::with_capacity(usize::from(MAX_LINES)),
            spans: Vec::with_capacity(usize::from(MAX_LINES)),
            codes: Vec::with_capacity(MAX_CODES / 4),
            first_pcm: pcm_index(prefix.edge),
            pcm: Vec::with_capacity(804),
            listening: None,
            valid: true,
            ld_lines: Vec::new(),
            ld_dots: Vec::new(),
        }
    }

    pub fn playback(&self) -> &[[i16; 2]] {
        self.listening.as_deref().unwrap_or(&self.pcm)
    }

    pub fn field(&self, mut info: av::FieldInfo) -> av::Field<'_> {
        let lines = (info.end - info.start) / Grid::LINE;
        info.complete &= self.valid
            && self.lines.len() as u64 == lines
            && self
                .lines
                .last()
                .is_some_and(|line| u64::from(line.raster) + 1 == lines);
        av::Field {
            info,
            source: SourceId::PceVce,
            lines: &self.lines,
            spans: &self.spans,
            codes: &self.codes,
            select: &[],
        }
    }

    pub fn render(&self, field: &av::Field<'_>, source: Option<&PceLdVideo>) -> Picture {
        let native = Picture::render(field);
        if !self.ld_lines.iter().any(|line| line.mode != 0) {
            return native;
        }
        let mut pixels = vec![0; COMPOSITE_WIDTH * COMPOSITE_LINES * 4];
        let mut pictures = BTreeMap::new();
        for line in field.lines {
            let raster = usize::from(line.raster);
            if raster >= COMPOSITE_LINES - 1 {
                continue;
            }
            let index = (raster + COMPOSITE_LINE_OFFSET) % COMPOSITE_LINES;
            let row = &mut pixels[index * COMPOSITE_WIDTH * 4..][..COMPOSITE_WIDTH * 4];
            let mix = self.ld_lines.get(raster).copied().unwrap_or_default();
            let picture = if let Some(key) = mix.picture {
                pictures
                    .entry(key)
                    .or_insert_with(|| {
                        source
                            .and_then(|decode| decode(key.0, key.1))
                            .filter(|rgb| rgb.len() == 910 * 525 * 3)
                    })
                    .as_deref()
            } else {
                None
            };
            let y = (index + usize::from(mix.second) * COMPOSITE_LINES).min(524);
            let mut dots = [(3, PixelCode(0)); COMPOSITE_WIDTH];
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                let mut start = (span.start / Grid::MASTER) as usize;
                let width = (span.period / Grid::MASTER) as usize;
                for i in span.first as usize..span.first as usize + usize::from(span.count) {
                    let a = start
                        .saturating_sub(COMPOSITE_VCE_SAMPLE)
                        .min(COMPOSITE_WIDTH);
                    let b = (start + width)
                        .saturating_sub(COMPOSITE_VCE_SAMPLE)
                        .min(COMPOSITE_WIDTH);
                    if let Some(&dot) = self.ld_dots.get(i) {
                        dots[a..b].fill(dot);
                    }
                    start += width;
                }
            }
            for (x, (word, (class, code))) in row.chunks_exact_mut(4).zip(dots).enumerate() {
                if mix.mode == 0 {
                    let start = (raster * PCE_RASTER_WIDTH as usize + x) * 4;
                    word.copy_from_slice(&native.image.pixels[start..start + 4]);
                    continue;
                }
                let mut console = u32::from_ne_bytes(rgb(code)).to_be_bytes();
                let disc = picture.map_or([0; 3], |picture| {
                    sample_width(picture, x, y, COMPOSITE_WIDTH)
                });
                for (channel, disc) in console[1..].iter_mut().zip(disc) {
                    *channel = blend(*channel, disc, mix.weights[usize::from(class)]);
                }
                word.copy_from_slice(&u32::from_be_bytes(console).to_ne_bytes());
            }
        }
        let lines = u32::try_from(COMPOSITE_LINES).unwrap_or_default();
        Picture {
            image: image(pixels, lines),
            info: native.info,
            lines,
            ld: true,
        }
    }

    pub fn audio_digest(&self, end: u64) -> Option<u64> {
        let first = pcm_index(self.prefix.edge);
        let end = pcm_index(end);
        if self.first_pcm != first || end.checked_sub(first)? != self.pcm.len() as u64 {
            return None;
        }
        av::audio_digest(self.first_pcm, &self.pcm)
    }

    fn append(&mut self, span: av::Span, codes: &[PixelCode]) -> Option<()> {
        let origin = self.origin + u64::from(span.raster) * Grid::LINE;
        let start = span.start.checked_sub(origin)?;
        let count = u16::try_from(codes.len()).ok()?;
        let first = u32::try_from(self.codes.len()).ok()?;
        let clipped_last_dot =
            span.period == Grid::MASTER && count == 1 && start == Grid::LINE - Grid::MASTER;
        if span.raster >= MAX_LINES
            || self.codes.len() + codes.len() > MAX_CODES
            || start >= Grid::LINE
            || !(Grid::DOT.contains(&span.period) || clipped_last_dot)
            || start % Grid::MASTER != 0
        {
            return None;
        }
        if self
            .lines
            .last()
            .is_none_or(|line| line.raster < span.raster)
        {
            self.lines.push(av::SourceLine {
                raster: span.raster,
                origin,
                first_span: u32::try_from(self.spans.len()).ok()?,
                span_count: 0,
            });
        }
        let line = self.lines.last_mut()?;
        if line.raster != span.raster {
            return None;
        }
        if let Some(previous) = self.spans.last_mut().filter(|_| line.span_count != 0) {
            let end = previous.start + u64::from(previous.count) * previous.period;
            if start < end {
                return None;
            }
            if previous.period == span.period && start == end {
                previous.count = previous.count.checked_add(count)?;
                self.codes.extend_from_slice(codes);
                return Some(());
            }
        }
        self.spans.push(av::SourceSpan {
            start,
            period: span.period,
            count,
            first,
        });
        line.span_count += 1;
        self.codes.extend_from_slice(codes);
        Some(())
    }
}

fn pcm_index(cut: u64) -> u64 {
    // Pair i closes at (i + 1) * PCM. The close remains due at an exact cut.
    cut.div_ceil(Grid::PCM).saturating_sub(1)
}

impl FrameSink for Capture {
    fn span(&mut self, span: av::Span, codes: &[PixelCode]) {
        if self.valid && !codes.is_empty() {
            self.valid = self.append(span, codes).is_some();
        }
    }

    fn field_restart(&mut self, origin: u64) {
        self.origin = origin;
        self.lines.clear();
        self.spans.clear();
        self.codes.clear();
        self.ld_lines.clear();
        self.ld_dots.clear();
    }

    fn pce_ld_line(&mut self, raster: u16, line: av::PceLdLine) {
        let raster = usize::from(raster);
        self.ld_lines.resize(raster + 1, av::PceLdLine::default());
        self.ld_lines[raster] = line;
    }

    fn pce_ld_dot(&mut self, class: u8, overlay: PixelCode, span: av::Span, pixel: PixelCode) {
        let index = self.codes.len();
        self.span(span, &[pixel]);
        if self.codes.len() != index {
            self.ld_dots.push((class, overlay));
        }
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        if batch.frames.is_empty() {
            return;
        }
        if self.pcm.is_empty() {
            self.first_pcm = batch.first;
        }
        self.valid &= batch.rate == 48_000 && self.first_pcm + self.pcm.len() as u64 == batch.first;
        self.pcm.extend_from_slice(batch.frames);
        if let Some(listening) = &mut self.listening {
            listening.extend_from_slice(batch.frames);
        }
    }

    fn pce_pcm(&mut self, canonical: av::PcmBatch<'_>, listening: [i16; 2]) {
        self.listening.get_or_insert_with(|| self.pcm.clone());
        self.pcm(canonical);
        if let Some(last) = self.listening.as_mut().and_then(|frames| frames.last_mut()) {
            *last = listening;
        }
    }
}

#[derive(Clone)]
pub(super) struct Picture {
    /// Every raster dot, shared with the rewind history.
    image: Arc<HostedRewindPicture>,
    info: FieldInfo,
    lines: u32,
    ld: bool,
}

fn image(pixels: Vec<u8>, lines: u32) -> Arc<HostedRewindPicture> {
    let pitch = u32::try_from(pixels.len()).unwrap_or_default() / lines;
    Arc::new(HostedRewindPicture {
        width: pitch / 4,
        height: lines,
        pitch,
        format: PixelFormat::Xrgb8888,
        aspect: PCE_PIXEL_ASPECT,
        pixels: pixels.into_boxed_slice(),
    })
}

impl Picture {
    pub fn store(&self) -> StoredPicture {
        StoredPicture::new(Arc::clone(&self.image), (self.info, self.lines, self.ld))
    }

    /// # Errors
    /// Refuses malformed packed pixels.
    pub fn restore(stored: &StoredPicture) -> Result<Self, StateError> {
        let (info, lines, ld) = stored.about;
        Ok(Self {
            image: stored.pixels()?,
            info,
            lines,
            ld,
        })
    }

    pub fn render(field: &av::Field<'_>) -> Self {
        let f = field.info;
        let lines = u32::try_from((f.end - f.start).div_ceil(Grid::LINE))
            .unwrap_or(u32::from(MAX_LINES))
            .clamp(256, u32::from(MAX_LINES));
        let mut pixels = vec![0; (PITCH * lines) as usize];
        for line in field.lines {
            let row = u32::from(line.raster);
            if row >= lines {
                continue;
            }
            let first = line.first_span as usize;
            for span in &field.spans[first..first + line.span_count as usize] {
                let mut x = span.start / Grid::MASTER;
                let width = span.period / Grid::MASTER;
                let first = span.first as usize;
                for &code in &field.codes[first..first + usize::from(span.count)] {
                    let end = (x + width).min(Grid::LINE_MASTER);
                    if x >= end {
                        break;
                    }
                    let rgb = rgb(code);
                    let column = usize::try_from(x).expect("bounded raster column");
                    let end_column = usize::try_from(end).expect("bounded raster column");
                    let row_start = (row * PITCH) as usize;
                    for word in pixels[row_start + column * 4..row_start + end_column * 4]
                        .chunks_exact_mut(4)
                    {
                        word.copy_from_slice(&rgb);
                    }
                    x = end;
                }
            }
        }
        Self {
            image: image(pixels, lines),
            lines,
            ld: false,
            info: FieldInfo {
                index: f.index,
                start: Time::pce(f.start),
                end: Time::pce(f.end),
                parity: f.parity,
                aligned: f.aligned,
                start_cut: f.start_cut,
                complete: f.complete,
                standard: f.standard,
                aperture: f.aperture,
            },
        }
    }

    /// This picture as the slow LCD of the GT and `TurboExpress` shows it:
    /// three parts of it over one part of the field before. A picture that does
    /// not follow `previous` is shown as it is. The blend is a product choice,
    /// not a panel measurement.
    pub fn ghosted(&self, previous: &Self) -> Self {
        let mut shown = self.clone();
        if self.ld == previous.ld
            && self.lines == previous.lines
            && previous.info.index + 1 == self.info.index
        {
            let blended = self
                .image
                .pixels
                .iter()
                .zip(&previous.image.pixels)
                .map(|(new, old)| {
                    let blend = (u16::from(*new) * 3 + u16::from(*old)) / 4;
                    u8::try_from(blend).expect("a weighted mean of two bytes")
                })
                .collect();
            shown.image = image(blended, self.lines);
        }
        shown
    }

    pub fn frame(&self, viewport: PceViewport) -> FrameRef<'_> {
        if self.ld {
            let width = u32::try_from(COMPOSITE_WIDTH).unwrap_or_default();
            let pitch = width * 4;
            let (x, y, width, height) = match viewport {
                PceViewport::Active => (72, 33, 1032, 218),
                PceViewport::FullRaster => (0, 0, width, self.lines),
            };
            let start = y * pitch + x * 4;
            let end = start + (height - 1) * pitch + width * 4;
            return FrameRef {
                pixels: &self.image.pixels[start as usize..end as usize],
                width,
                height,
                pitch,
                format: PixelFormat::Xrgb8888,
                aspect: ratio(
                    u64::from(width) * PCE_PIXEL_ASPECT.numerator,
                    u64::from(height) * PCE_PIXEL_ASPECT.denominator.get(),
                ),
                field: Some(&self.info),
            };
        }
        let (width, height, aspect) = viewport.geometry(self.lines);
        let start = match viewport {
            PceViewport::Active => CROP_Y * PITCH + CROP_X * 4,
            PceViewport::FullRaster => 0,
        };
        let end = start + (height - 1) * PITCH + width * 4;
        FrameRef {
            pixels: &self.image.pixels[start as usize..end as usize],
            width,
            height,
            pitch: PITCH,
            format: PixelFormat::Xrgb8888,
            aspect,
            field: Some(&self.info),
        }
    }
}

fn rgb(code: PixelCode) -> [u8; 4] {
    if code.is_blank(SourceId::PceVce) {
        return [0; 4];
    }
    let channel = |shift: u32| ((code.0 >> shift) & 0x07) * 255 / 7;
    let (mut r, mut g, mut b) = (channel(3), channel(6), channel(0));
    if code.0 & 0x600 == 0x600 {
        let y = (299 * r + 587 * g + 114 * b) / 1000;
        (r, g, b) = (y, y, y);
    }
    let word: u32 = (r << 16) | (g << 8) | b;
    word.to_ne_bytes()
}
