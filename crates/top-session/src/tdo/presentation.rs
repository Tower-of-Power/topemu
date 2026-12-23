// SPDX-License-Identifier: MPL-2.0
//! Integer projection of CLIO's ADR-0030 encoder-input raster.
//!
//! # Visible window
//!
//! The machine emits the full raster and `VID2` hashes it. The player's
//! picture is the active display only, as on a television:
//!
//! ```text
//!        Rows (VCNT, inclusive)  Dots (HCNT, inclusive)  Raster
//! NTSC   21..=260 (240)          120..=759 (640)         780 x 263
//! PAL    22..=309 (288)          144..=911 (768)         944 x 313
//! ```
//!
//! Both fields of a frame show the same rows. The window keeps the 4:3
//! display aspect of the active area. A dot is half a framebuffer pixel wide
//! and a row is one line of one field.
//!
//! - **Rows, NTSC** (`high`). The vendor counts active lines 22 through 261
//!   from 1 (`top-madam` \[2], quirk 18), which is 21 through 260 of the
//!   modeled `VCNT` (`top-clio`, quirk 11). Opera shows the same rows.
//! - **Rows, PAL** (`medium`). 288 lines, first row as in Opera's 384-pixel
//!   region (`libopera/opera_region.c:16-19`). Not confirmed by a board
//!   trace, see U-1043.
//! - **Dots** (`medium`). The modeled active start with `HDELAY` 0 and the
//!   widest line of each standard (`top-clio`, quirk 11). See U-1043.
//! - **The line above the picture** (`high`). Portfolio's display list turns
//!   the bitmap on for one line in the vertical interval, the vendor's line
//!   19, for the vertical reference signal (`top-clio`, quirk 11). The
//!   machine emits it at row 18. A television hides it, and so does the window.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    av::{self, Field, FieldPrefix, FieldWriter, PixelCode, SourceLine, SourceSpan},
    tdo::{TDO_VIDEO_CODES_CAP, TDO_VIDEO_LINES_CAP, TDO_VIDEO_SPANS_CAP, TdoField, prelude::*},
};
use top_host_api::{FieldInfo, FrameRef, PcmBatch, PixelFormat, Ratio, Time, VideoStandard};
use top_state::Xxh64;

use crate::{FrameDigests, HostedRewindPicture};

pub const TDO_RGB_REVISION: u8 = 2;

pub(super) const ASPECT: Ratio = Ratio {
    numerator: 4,
    denominator: NonZeroU64::new(3).unwrap(),
};

/// The retained software projection of a 3DO encoder field.
#[derive(Clone)]
pub struct TdoPresentation {
    pub(super) image: HostedRewindPicture,
    pub(super) info: Option<FieldInfo>,
}

impl TdoPresentation {
    #[must_use]
    pub fn frame(&self) -> FrameRef<'_> {
        FrameRef {
            field: self.info.as_ref(),
            ..self.image.as_frame()
        }
    }

    pub(super) fn render(&mut self, field: &Field<'_>, dot: u64) {
        let window = Window::new(field.info.standard);
        let (width, height) = (window.width, window.height);
        let pitch = width * 4;
        if self.image.width != width || self.image.height != height {
            self.image = new_image(width, height);
        }
        let pitch = pitch as usize;
        self.image.pixels.fill(0);
        for line in field.lines {
            let Some(row) = usize::from(line.raster)
                .checked_sub(window.y)
                .and_then(|row| self.image.pixels.chunks_exact_mut(pitch).nth(row))
            else {
                continue;
            };
            let first = line.first_span as usize;
            let spans = field
                .spans
                .iter()
                .skip(first)
                .take(line.span_count as usize);
            for span in spans {
                let first = span.first as usize;
                let Ok(column) = usize::try_from(span.start / dot) else {
                    continue;
                };
                let hidden = window.x.saturating_sub(column);
                let codes = field.codes.iter().skip(first);
                let codes = codes.take(usize::from(span.count)).skip(hidden);
                let columns = row.chunks_exact_mut(4);
                let columns = columns.skip(column.saturating_sub(window.x));
                for (pixel, code) in columns.zip(codes) {
                    let rgb = if code.0 & 0x8000_0000 == 0 {
                        code.0 & 0x00ff_ffff
                    } else {
                        0
                    };
                    pixel.copy_from_slice(&rgb.to_ne_bytes());
                }
            }
        }
        self.info = Some(project(field.info));
    }
}

impl super::TdoSession {
    /// The SDK turns the gun counter into framebuffer columns and rows
    /// (`top-core` `tdo/pbus.rs` §6), so the beam grid follows the picture at
    /// two dots per column. The PBUS device still validates the hit time.
    ///
    /// The PAL constants put row 0 on raster 46 (58995 / 1279.6), which is
    /// where a 240-line picture centred in 288 lines starts. The rows above it
    /// have no counter value. Raster phase stays open in U-1072.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let frame = self.retained_picture()?;
        let top = if self.video_standard() == VideoStandard::Pal {
            24
        } else {
            0
        };
        let rows = frame.height.checked_sub(top)?;
        Some(top_host_api::GunGeometry {
            source: [frame.width, frame.height],
            active: [0, top, frame.width, rows],
            beam: [
                u16::try_from(frame.width / 2).ok()?,
                u16::try_from(rows).ok()?,
            ],
        })
    }
}

/// The active display inside the emitted raster (module header).
struct Window {
    x: usize,
    y: usize,
    width: u32,
    height: u32,
}

impl Window {
    const fn new(standard: VideoStandard) -> Self {
        let (x, y, width, height) = if matches!(standard, VideoStandard::Pal) {
            (144, 22, 768, 288)
        } else {
            (120, 21, 640, 240)
        };
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

pub(super) fn dimensions(standard: VideoStandard) -> (u32, u32) {
    let window = Window::new(standard);
    (window.width, window.height)
}

pub(super) fn new_image(width: u32, height: u32) -> HostedRewindPicture {
    HostedRewindPicture {
        width,
        height,
        pitch: width * 4,
        format: PixelFormat::Xrgb8888,
        aspect: ASPECT,
        pixels: vec![0; (width * height * 4) as usize].into_boxed_slice(),
    }
}

pub(super) fn project(info: av::FieldInfo) -> FieldInfo {
    FieldInfo {
        index: info.index,
        start: Time::tdo(info.start),
        end: Time::tdo(info.end),
        parity: info.parity,
        aligned: info.aligned,
        start_cut: info.start_cut,
        complete: info.complete,
        standard: info.standard,
        aperture: info.aperture,
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    pub(super) field: TdoField,
    lines: Box<[SourceLine]>,
    spans: Box<[SourceSpan]>,
    codes: Box<[PixelCode]>,
    pub(super) prefix: Option<FieldPrefix>,
    pub(super) pcm: Pcm,
}

impl Capture {
    pub(super) fn new(field: TdoField, first: u64) -> Self {
        Self {
            field,
            lines: vec![SourceLine::default(); TDO_VIDEO_LINES_CAP].into_boxed_slice(),
            spans: vec![SourceSpan::default(); TDO_VIDEO_SPANS_CAP].into_boxed_slice(),
            codes: vec![PixelCode(0); TDO_VIDEO_CODES_CAP].into_boxed_slice(),
            prefix: None,
            pcm: Pcm {
                first,
                frames: Vec::with_capacity(1_000),
            },
        }
    }

    pub(super) fn reset(&mut self, field: TdoField, first: u64) {
        self.field = field;
        self.prefix = None;
        self.pcm.first = first;
        self.pcm.frames.clear();
    }

    pub(super) fn sinks(&mut self) -> (FieldWriter<'_>, &mut Pcm) {
        let mut writer = FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        (writer, &mut self.pcm)
    }
}

#[derive(Clone)]
pub(super) struct Pcm {
    pub(super) first: u64,
    pub(super) frames: Vec<[i16; 2]>,
}

impl av::AudioSink for Pcm {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        debug_assert_eq!(batch.first, self.first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

impl Pcm {
    pub(super) fn batch(&self) -> PcmBatch<'_> {
        PcmBatch {
            first: self.first,
            rate: Ratio {
                numerator: u64::from(top_core::tdo::AUDIO_RATE),
                denominator: NonZeroU64::MIN,
            },
            frames: &self.frames,
        }
    }
}

pub(super) fn digests(field: &Field<'_>, pcm: &Pcm) -> Option<FrameDigests> {
    let mut vid2 = Xxh64::new(0);
    field.write_vid2(&mut vid2)?;
    Some(FrameDigests {
        vid2: vid2.finish(),
        aud1: av::audio_digest(pcm.first, &pcm.frames)?,
    })
}
