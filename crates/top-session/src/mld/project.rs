// SPDX-License-Identifier: MPL-2.0
//! Native, single-field, integer projection per crates/top-mld/src/video.rs notes 1-6.
use crate::{
    DacProfile, MD_VIDEO,
    md::ASPECT,
    video::{Palette, raster_aspect},
};
use alloc::{sync::Arc, vec, vec::Vec};
use top_core::{
    LdLine, LdRun, LdVideo, PictureKey,
    av::{Field, PixelCode, SourceLine, SourceSpan},
};
use top_host_api::{FieldInfo, FrameRef, PixelFormat, Ratio};
use top_state::{Put, Xxh64};

pub const COMPOSITOR_REVISION: u32 = 1;
const FULL: usize = 1495;
const FULL_ROWS: usize = 262;
const ACTIVE: usize = 1280;
const ACTIVE_ROWS: usize = 224;

/// The aspect of the active picture, or of the whole mixed picture with the
/// same pixel shape (ADR-0005 §3.2).
pub(crate) const fn aspect(active: bool) -> Ratio {
    if active {
        ASPECT
    } else {
        raster_aspect(
            ASPECT,
            [FULL as u64, ACTIVE as u64],
            [FULL_ROWS as u64, ACTIVE_ROWS as u64],
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pass {
    pub generation: u64,
    pub cut: u64,
    pub id: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fault {
    pub pass: Pass,
    pub key: Option<PictureKey>,
}

/// Called on the presentation worker. A miss must decode the exact key
/// synchronously. An unavailable or malformed RGB24 picture fails this pass.
pub trait Decoder {
    fn picture(&mut self, key: PictureKey) -> Option<&[u8]>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DecodeStats {
    /// Distinct picture keys requested, counted once per selected pass.
    pub requests: u64,
    pub misses: u64,
    pub prefetch_hits: u64,
    /// Last projection's time on the worker, excluding exact decode misses.
    pub compositor: core::time::Duration,
    /// Time spent waiting for the worker to return this projection.
    pub wait: core::time::Duration,
}

pub trait Worker: Send {
    /// Queue immutable picture hints without waiting on the decoder.
    fn prefetch(&mut self, _keys: [Option<PictureKey>; 3]) {}

    fn stats(&self) -> DecodeStats {
        DecodeStats::default()
    }

    fn present(&mut self, request: Request) -> Completion;
}

#[derive(Clone, Copy)]
pub(crate) struct Settings {
    pub dac: DacProfile,
    pub active: bool,
    pub h40: bool,
}

/// Owned packet. No access to a drive, mutable output arena or current session.
#[derive(Clone)]
pub struct Request {
    pass: Pass,
    pub(super) binding: Arc<()>,
    field: Arc<Sealed>,
}

struct Sealed {
    info: FieldInfo,
    settings: Settings,
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
    backdrop: Vec<u8>,
    mix: Vec<LdLine>,
    runs: Vec<LdRun>,
}

pub struct Completion {
    pub(super) pass: Pass,
    pub(super) binding: Arc<()>,
    pub(super) result: Result<Projection, Fault>,
}

pub struct Projection {
    info: FieldInfo,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    aspect: Ratio,
    digest: u64,
}

impl Projection {
    #[must_use]
    pub fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            pixels: &self.pixels,
            width: self.width,
            height: self.height,
            pitch: self.width * 4,
            format: PixelFormat::Xrgb8888,
            aspect: self.aspect,
            field: Some(&self.info),
        }
    }
    #[must_use]
    pub const fn digest(&self) -> u64 {
        self.digest
    }
}

impl Request {
    pub(super) fn seal(
        pass: Pass,
        field: &Field<'_>,
        video: LdVideo<'_>,
        settings: Settings,
    ) -> Self {
        Self {
            pass,
            binding: Arc::new(()),
            field: Arc::new(Sealed {
                info: crate::project_info(field.info),
                settings,
                lines: field.lines.to_vec(),
                spans: field.spans.to_vec(),
                codes: field.codes.to_vec(),
                backdrop: video.backdrop.to_vec(),
                mix: video.lines.to_vec(),
                runs: video.runs.to_vec(),
            }),
        }
    }

    #[must_use]
    pub const fn pass(&self) -> Pass {
        self.pass
    }

    pub(super) fn retag(&mut self, pass: Pass) {
        self.pass = pass;
        self.binding = Arc::new(());
    }

    pub(super) fn retained_bytes(&self) -> usize {
        let field = &self.field;
        core::mem::size_of::<Sealed>()
            + core::mem::size_of_val(field.lines.as_slice())
            + core::mem::size_of_val(field.spans.as_slice())
            + core::mem::size_of_val(field.codes.as_slice())
            + field.backdrop.len()
            + core::mem::size_of_val(field.mix.as_slice())
            + core::mem::size_of_val(field.runs.as_slice())
    }

    pub fn keys(&self) -> impl Iterator<Item = PictureKey> + '_ {
        self.field
            .runs
            .iter()
            .filter(|r| r.mix.mode != 0 && !r.mix.blank)
            .filter_map(|r| r.mix.picture)
    }

    #[must_use]
    pub fn project(self, decoder: &mut impl Decoder) -> Completion {
        Completion {
            pass: self.pass,
            result: self.resolve(decoder),
            binding: self.binding,
        }
    }

    fn picture<'a>(
        &self,
        decoder: &'a mut impl Decoder,
        mix: top_core::LdMix,
    ) -> Result<Option<&'a [u8]>, Fault> {
        Ok(match mix.picture {
            Some(key) if !mix.blank && mix.mode != 0 => Some(
                decoder
                    .picture(key)
                    .filter(|p| p.len() == 910 * 525 * 3)
                    .ok_or(Fault {
                        pass: self.pass,
                        key: Some(key),
                    })?,
            ),
            _ => None,
        })
    }

    #[allow(clippy::too_many_lines)]
    fn resolve(&self, decoder: &mut impl Decoder) -> Result<Projection, Fault> {
        let Settings { dac, active, h40 } = self.field.settings;
        let (left, top, width, height) = if active {
            (105, 30, ACTIVE, ACTIVE_ROWS)
        } else {
            (0, 0, FULL, FULL_ROWS)
        };
        let mut pixels = vec![0; width * height * 4];
        let palette = Palette::new(dac.table(MD_VIDEO));
        for (line_index, (line, ld)) in self.field.lines.iter().zip(&self.field.mix).enumerate() {
            let y = match line.raster {
                232..=234 => usize::from(line.raster) - 232,
                485..=511 => usize::from(line.raster) - 482,
                0..=231 => usize::from(line.raster) + 30,
                _ => continue,
            };
            if !(top..top + height).contains(&y) {
                continue;
            }
            let row = &mut pixels[(y - top) * width * 4..(y - top + 1) * width * 4];
            let spans = &self.field.spans
                [line.first_span as usize..(line.first_span + line.span_count) as usize];
            // The interval can open on the previous picture's final tail.
            let offset = self
                .field
                .info
                .start_cut
                .filter(|c| {
                    line_index == 0
                        && c.raster == line.raster
                        && line.origin == self.field.info.start.edge
                })
                .map_or(0, |c| c.offset);
            let (border, origin) = alignment(spans, offset, h40);
            let mut span_index = 0;
            // The dot under the last pixel: its ticks, colour and backdrop
            // flag. Several pixels sample the same dot.
            let mut dot = (0..0, ([0; 3], false));
            let mut x = left;
            for run in &self.field.runs[ld.runs.clone()] {
                let mix = run.mix;
                let image = self.picture(decoder, mix)?;
                let source_y = (y + usize::from(mix.second) * 263).min(524);
                while x < left + width {
                    let tick = origin + 6 * u64::try_from(x).unwrap() + 3;
                    if tick >= offset + u64::from(run.start) + u64::from(run.len) {
                        break;
                    }
                    if tick >= offset + u64::from(run.start) {
                        let local = tick - offset;
                        while span_index < spans.len()
                            && spans[span_index].start
                                + spans[span_index].period * u64::from(spans[span_index].count)
                                <= local
                        {
                            span_index += 1;
                        }
                        let (vdp, back) = if let Some(span) = spans
                            .get(span_index)
                            .filter(|span| local >= span.start && x >= border)
                        {
                            if !dot.0.contains(&local) {
                                let count = (local - span.start) / span.period;
                                let from = span.start + count * span.period;
                                let index = span.first as usize + usize::try_from(count).unwrap();
                                let [_, red, green, blue] =
                                    u32::from_ne_bytes(palette.colour(self.field.codes[index]))
                                        .to_be_bytes();
                                dot = (
                                    from..from + span.period,
                                    ([red, green, blue], self.field.backdrop[index] != 0),
                                );
                            }
                            dot.1
                        } else {
                            ([0; 3], false)
                        };
                        let rgb = if mix.mode == 0 {
                            vdp
                        } else {
                            let ld = image.map_or([0; 3], |p| sample(p, x, source_y));
                            let weight = if back { mix.backdrop } else { mix.graphics };
                            core::array::from_fn(|c| blend(vdp[c], ld[c], weight))
                        };
                        let [red, green, blue] = rgb;
                        let index = (x - left) * 4;
                        row[index..index + 4].copy_from_slice(
                            &u32::from_be_bytes([0, red, green, blue]).to_ne_bytes(),
                        );
                    }
                    x += 1;
                }
            }
        }
        let width = u32::try_from(width).unwrap();
        let height = u32::try_from(height).unwrap();
        let digest = rgb_digest(&pixels, width, height, dac);
        Ok(Projection {
            info: self.field.info,
            pixels,
            width,
            height,
            aspect: aspect(active),
            digest,
        })
    }
}

fn alignment(spans: &[SourceSpan], offset: u64, h40: bool) -> (usize, u64) {
    // The nominal mode covers a tail with no active dots. Otherwise
    // use the actual dot period near the middle of this row.
    let wide = spans
        .iter()
        .find(|s| {
            s.start + offset <= 5000 && s.start + offset + s.period * u64::from(s.count) > 5000
        })
        .map_or(h40, |s| s.period == 24);
    if wide {
        (68, 1206 - 120 * 6)
    } else {
        (40, 1470 - 105 * 6)
    }
}

fn rgb_digest(pixels: &[u8], width: u32, height: u32, dac: DacProfile) -> u64 {
    let mut h = Xxh64::new(0);
    h.put(b"MLDR");
    h.put(&super::VIDEO_TAG);
    h.put(&COMPOSITOR_REVISION.to_be_bytes());
    h.put(&width.to_be_bytes());
    h.put(&height.to_be_bytes());
    h.put(dac.id.as_bytes());
    let mut rgb = [0; 3 * FULL];
    for row in pixels.chunks_exact(width as usize * 4) {
        for (src, dst) in row.chunks_exact(4).zip(rgb.chunks_exact_mut(3)) {
            let word = u32::from_ne_bytes(src.try_into().unwrap());
            dst.copy_from_slice(&word.to_be_bytes()[1..]);
        }
        h.put(&rgb[..width as usize * 3]);
    }
    h.finish()
}

// One output interval spans at most two source samples. Use 1/1495
// source-pixel units so neither endpoints nor the overlap need rounding.
fn sample(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
    sample_width(rgb, x, y, FULL)
}

pub(crate) fn sample_width(rgb: &[u8], x: usize, y: usize, width: usize) -> [u8; 3] {
    if x == width - 1 {
        return [0; 3];
    }
    let start = x * 792;
    let n = (y * 910 + 118 + start / width) * 3;
    let a = (width - start % width).min(792);
    core::array::from_fn(|c| {
        let first = usize::from(rgb[n + c]) * a;
        let second = if a == 792 {
            0
        } else {
            usize::from(rgb[n + 3 + c]) * (792 - a)
        };
        u8::try_from((first + second + 396) / 792).unwrap()
    })
}

pub(crate) fn blend(vdp: u8, ld: u8, k: u8) -> u8 {
    let k = u32::from(k);
    let w = k << 10 | k << 4 | k >> 2;
    let part = |level: u8, weight: u32| (u32::from(level) * 257 * weight) >> 16;
    let n = part(vdp, w) + part(ld, 65536 - w) + 128;
    u8::try_from((n - (n >> 8)) >> 8).unwrap()
}

impl Request {
    /// A disconnected worker has no fallback frame.
    #[must_use]
    pub fn failed(&self) -> Completion {
        Completion {
            pass: self.pass,
            binding: Arc::clone(&self.binding),
            result: Err(Fault {
                pass: self.pass,
                key: self.keys().next(),
            }),
        }
    }
}

#[test]
fn pin_integer_rounding_and_exact_area() {
    assert_eq!(blend(255, 0, 32), 130);
    assert_eq!(blend(0, 255, 0), 255);
    let mut rgb = [0; 910 * 3];
    rgb[119 * 3] = 255;
    assert_eq!(sample(&rgb, 1, 0), [29, 0, 0]);
}
