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
//! NTSC   21..=260 (240)          140..=779 (640)         780 x 263
//! PAL    24..=311 (288)          176..=943 (768)         944 x 313
//! ```
//!
//! Both fields of a frame show the same raster rows. The window keeps the 4:3
//! display aspect of the active area. A dot is half a framebuffer pixel wide
//! and a row is one line of one field.
//!
//! - **Rows, NTSC** (`high`). The vendor counts active lines 22 through 261
//!   from 1 (`top-madam` \[2], quirk 18), which is 21 through 260 of the
//!   modeled `VCNT` (`top-clio`, quirk 11). Opera shows the same rows.
//! - **Rows, PAL** (`medium`). The last 288 rows that the display list can
//!   drive (`top-clio`, quirk 11). On the FZ-10 European firmware a 240-line
//!   disc shows its picture on rows 49 through 288, so this window centers it
//!   within a row. Opera starts at row 21 or 22
//!   (`libopera/opera_region.c:16-19`). No board trace settles it, see U-1043.
//! - **Dots** (`medium`). The last dots of the line, as wide as the widest
//!   mode. The modeled start is `120 + HDELAY` (NTSC) or `144 + HDELAY`
//!   (PAL), limited so that the picture ends inside the line (`top-clio`,
//!   quirk 11). The boot screens of the US and Japanese FZ-1 and one disc on each
//!   start at dot 140, which is that limit. A 320-pixel picture on PAL starts
//!   at dot 270 and keeps a border on each side. A smaller NTSC `HDELAY` would
//!   lose dots on the left. Physical apertures stay open in U-1043.
//! - **The line above the picture** (`high`). Portfolio's display list turns
//!   the bitmap on for one line in the vertical interval, the vendor's line
//!   19, for the vertical reference signal (`top-clio`, quirk 11). The
//!   machine emits it at row 18. A television hides it, and so does the window.
//!
//! # Rows of the two fields
//!
//! The field that CLIO counts as odd (`F0` = 1) is the upper one of a pair, so
//! the host sees it as [`Parity::Even`] (ADR-0063 §4). `VID2` keeps `F0`.
//!
//! - **Row order** (`high`). For row `k` of each field CLIO blends the current
//!   source line with the one above it. In US 5,481,275 (The 3DO Company,
//!   Fig. 2) one pass over the source lines `k - 1` and `k` gives display row
//!   `k` in field F1 and row `k - 0.5` in field F2. With the vertical filter
//!   on and the samples at the top of each cell, `top-clio` gives the plain
//!   line for `F0` = 0 and the blend for `F0` = 1, which are F1 and F2. In the
//!   other order the rows of a smooth picture go up and down.
//! - **Which field the raster scans half a line higher** (`medium`). The
//!   patent does not name `F0`, and no board trace does, see U-1043.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    av::{self, Field, FieldPrefix, FieldWriter, PixelCode, SourceLine, SourceSpan},
    tdo::{TDO_VIDEO_CODES_CAP, TDO_VIDEO_LINES_CAP, TDO_VIDEO_SPANS_CAP, TdoField},
};
use top_host_api::{
    FieldInfo, FrameRef, Parity, PcmBatch, PixelFormat, Ratio, Time, VideoStandard,
};
use top_state::Xxh64;

use crate::{FrameDigests, HostedRewindPicture, video::rgb888::Window};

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
        let window = window(field.info.standard);
        let (width, height) = (window.width, window.height);
        if self.image.width != width || self.image.height != height {
            self.image = new_image(width, height);
        }
        window.paint(field, dot, &mut self.image.pixels);
        self.info = Some(project(field.info));
    }
}

impl super::TdoSession {
    /// The SDK turns the gun counter into framebuffer columns and rows
    /// (`top-core` `tdo/pbus.rs` §6), so the beam grid is the 320 x 240
    /// picture. On PAL that picture starts at raster 49 and dot 270 (module
    /// header). The PBUS device still validates the hit time, and the counter
    /// phase stays open in U-1072.
    #[must_use]
    pub fn gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        let frame = self.retained_picture()?;
        let [left, top] = if self.video_standard() == VideoStandard::Pal {
            [94, 25]
        } else {
            [0, 0]
        };
        Some(top_host_api::GunGeometry {
            source: [frame.width, frame.height],
            active: [left, top, 640, 240],
            beam: [320, 240],
        })
    }
}

/// The active display inside the emitted raster (module header).
pub(super) const fn window(standard: VideoStandard) -> Window {
    let (x, y, width, height) = if matches!(standard, VideoStandard::Pal) {
        (176, 24, 768, 288)
    } else {
        (140, 21, 640, 240)
    };
    Window {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn dimensions(standard: VideoStandard) -> (u32, u32) {
    let window = window(standard);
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
        // The other way round, see the module header.
        parity: match info.parity {
            Parity::Even => Parity::Odd,
            Parity::Odd => Parity::Even,
            Parity::Progressive => Parity::Progressive,
        },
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
