// SPDX-License-Identifier: MPL-2.0
//! Canonical MARIA capture and downstream RGB presentation (ADR-0038).

use alloc::{vec, vec::Vec};
use core::{num::NonZeroU64, ops::ControlFlow};
use top_core::{
    System, Time,
    a2600::Retain,
    a7800::{
        A7800, A7800TimingProfile, BoardEvent, DebugRun, DebugWorkspace, FrameBoundary, RunError,
    },
    av::{self, FrameSink, PixelCode},
};
use top_host_api::{
    A7800AudioMix, FieldInfo, FrameRef, Line, PixelFormat, Ratio, SourceId, StopDetail,
};
use top_time::A7800Timebase;

use crate::FrameDigests;

use super::debug::A7800SharedObserver;

pub(super) const WIDTH: usize = 454;
pub(super) const MAX_HEIGHT: usize = 313;
const MAX_PCM: usize = 2_084;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Crop {
    #[default]
    Stock,
    SafeTv,
    Full,
}

/// The palette and framing have no effect on native codes or optical input.
#[derive(Clone, Debug, Default)]
pub struct Presentation {
    pub crop: Crop,
    pub aspect: Option<Ratio>,
    pub palette: Option<[[u8; 3]; 256]>,
    /// The region whose built-in colors to show, when there is no explicit
    /// palette; `None` follows the console's.
    pub palette_region: Option<A7800TimingProfile>,
}

impl Presentation {
    /// The crop as (x, y, width, height) in MARIA dots and native lines.
    #[must_use]
    pub const fn window(&self, region: A7800TimingProfile) -> (usize, usize, usize, usize) {
        use A7800TimingProfile::{Ntsc, Pal};
        match (self.crop, region) {
            (Crop::Full, Ntsc) => (0, 0, WIDTH, 263),
            (Crop::Full, Pal) => (0, 0, WIDTH, MAX_HEIGHT),
            (Crop::Stock, Ntsc) => (134, 16, 320, 243),
            (Crop::Stock, Pal) => (134, 16, 320, 293),
            (Crop::SafeTv, Ntsc) => (134, 41, 320, 192),
            (Crop::SafeTv, Pal) => (134, 42, 320, 240),
        }
    }

    pub(super) fn aspect(&self) -> Ratio {
        self.aspect.unwrap_or(ratio(4, 3))
    }
}

pub(super) fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).expect("positive AV denominator"),
    }
}

pub(super) fn field_info(boundary: FrameBoundary, region: A7800TimingProfile) -> FieldInfo {
    host_info(boundary.field_info(region))
}

fn host_info(info: av::FieldInfo) -> FieldInfo {
    FieldInfo {
        index: info.index,
        start: Time::a7800(info.start),
        end: Time::a7800(info.end),
        parity: info.parity,
        aligned: info.aligned,
        complete: info.complete,
        start_cut: info.start_cut,
        standard: info.standard,
        aperture: info.aperture,
    }
}

#[derive(Clone, Copy)]
struct Sealed {
    info: av::FieldInfo,
    lines: usize,
    spans: usize,
    codes: usize,
}

#[derive(Clone)]
pub(super) struct Capture {
    lines: Vec<av::SourceLine>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<PixelCode>,
    /// The sealed lines in the host's time and source types.
    projected: Vec<Line>,
    pub(super) prefix: Option<av::FieldPrefix>,
    pub(super) first: u64,
    pub(super) pcm: Vec<[i16; 2]>,
    pub(super) incomplete: bool,
    sealed: Option<Sealed>,
    listening: Listening,
}

impl Capture {
    pub(super) fn new() -> Self {
        Self {
            lines: vec![av::SourceLine::default(); MAX_HEIGHT],
            spans: vec![av::SourceSpan::default(); MAX_HEIGHT],
            codes: vec![PixelCode(0); WIDTH * MAX_HEIGHT],
            projected: Vec::with_capacity(MAX_HEIGHT),
            prefix: None,
            first: 0,
            pcm: Vec::with_capacity(MAX_PCM),
            incomplete: false,
            sealed: None,
            listening: Listening::default(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.prefix = None;
        self.sealed = None;
        self.projected.clear();
        self.first = 0;
        self.pcm.clear();
        self.listening.pcm.clear();
        self.incomplete = false;
    }

    pub(super) fn run(
        &mut self,
        system: &mut System<A7800>,
        cut: Time,
        pixels: bool,
    ) -> Result<Time, RunError> {
        self.with_output(pixels, |output| system.a7800_run_until_av(cut, output))
    }

    pub(super) fn run_observed(
        &mut self,
        system: &mut System<A7800>,
        cut: Time,
        pixels: bool,
        guest: bool,
        observe: &mut dyn FnMut(BoardEvent) -> ControlFlow<()>,
    ) -> Result<Time, RunError> {
        self.with_output(pixels, |output| {
            system.a7800_run_observed_with_guest(cut, Some(output), guest, observe)
        })
    }

    pub(super) fn run_debug(
        &mut self,
        system: &mut System<A7800>,
        cut: Time,
        pixels: bool,
        observer: &mut A7800SharedObserver,
        workspace: &mut DebugWorkspace,
    ) -> DebugRun<StopDetail> {
        self.with_output(pixels, |output| {
            system.a7800_run_debug(cut, output, observer, workspace)
        })
    }

    fn with_output<T>(&mut self, pixels: bool, run: impl FnOnce(&mut Output<'_>) -> T) -> T {
        let mut writer = av::FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        let mut output = Output {
            writer,
            first: &mut self.first,
            pcm: &mut self.pcm,
            listening: &mut self.listening,
            pixels,
        };
        let result = run(&mut output);
        self.prefix = Some(output.writer.prefix());
        result
    }

    pub(super) const fn audio_mix(&self) -> Option<A7800AudioMix> {
        self.listening.mix
    }

    pub(super) fn configure_listening(&mut self, mix: Option<A7800AudioMix>, mask: Option<u32>) {
        self.listening.mix = mix;
        if self.listening.mask == mask {
            return;
        }
        self.listening.mask = mask;
        self.reset_listening_cut();
        if mask.is_some() {
            self.listening.pcm.extend_from_slice(&self.pcm);
        } else {
            self.listening.pcm = Vec::new();
        }
    }

    pub(super) fn restore_prefix(&mut self, checkpoint: &Self) {
        let mix = self.listening.mix;
        let mask = self.listening.mask;
        self.clone_from(checkpoint);
        self.listening = Listening::default();
        self.configure_listening(mix, mask);
    }

    pub(super) fn reset_listening_cut(&mut self) {
        self.listening.interval = ListeningInterval::default();
        self.listening.ym = None;
        self.listening.pcm.clear();
    }

    pub(super) fn listening_frames(&self) -> &[[i16; 2]] {
        if self.listening.mask.is_some() {
            &self.listening.pcm
        } else {
            &self.pcm
        }
    }

    pub(super) const fn sealed(&self) -> bool {
        self.sealed.is_some()
    }

    pub(super) fn field(&self) -> Option<av::Field<'_>> {
        let sealed = self.sealed?;
        Some(av::Field {
            info: sealed.info,
            source: av::SourceId::Maria,
            lines: &self.lines[..sealed.lines],
            spans: &self.spans[..sealed.spans],
            codes: &self.codes[..sealed.codes],
            select: &[],
        })
    }

    /// The sealed field as the debugger probe publishes it.
    pub(super) fn host_field(&self) -> Option<top_host_api::Field<'_>> {
        let sealed = self.sealed?;
        Some(top_host_api::Field {
            info: host_info(sealed.info),
            lines: &self.projected,
            spans: &self.spans[..sealed.spans],
            codes: &self.codes[..sealed.codes],
            select: &[],
        })
    }

    pub(super) fn finish(
        &mut self,
        boundary: FrameBoundary,
        region: A7800TimingProfile,
    ) -> Option<(Vec<PixelCode>, FrameDigests)> {
        let prefix = self.prefix?;
        let mut writer = av::FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        writer.resume(prefix);
        let info = boundary.field_info(region);
        let field = writer.finish(info);
        let expected = usize::try_from((info.end - info.start) / A7800Timebase::MARIA_LINE).ok()?;
        let complete = field.info.complete
            && !self.incomplete
            && field.lines.len() == expected
            && field.codes.len() == WIDTH * expected;
        self.sealed = Some(Sealed {
            info: av::FieldInfo {
                complete,
                ..field.info
            },
            lines: field.lines.len(),
            spans: field.spans.len(),
            codes: field.codes.len(),
        });
        self.projected.clear();
        self.projected.extend(field.lines.iter().map(|line| Line {
            source: SourceId(av::SourceId::Maria as u32),
            raster: line.raster,
            origin: top_host_api::Time::a7800(line.origin),
            spans: line.first_span..line.first_span + line.span_count,
        }));
        let field = self.field()?;
        let vid2 = field.digest()?;
        let aud1 = av::audio_digest(self.first, &self.pcm)?;
        Some((field.codes.to_vec(), FrameDigests { vid2, aud1 }))
    }
}

/// Output-side integration and its retained PCM. Neither enters a board slot.
#[derive(Clone, Default)]
struct Listening {
    mix: Option<A7800AudioMix>,
    mask: Option<u32>,
    interval: ListeningInterval,
    ym: Option<[i16; 2]>,
    pcm: Vec<[i16; 2]>,
}

#[derive(Clone, Copy, Default)]
struct ListeningInterval {
    ticks: u64,
    area: i64,
    sample: Option<[i16; 2]>,
}

struct Output<'a> {
    writer: av::FieldWriter<'a>,
    first: &'a mut u64,
    pcm: &'a mut Vec<[i16; 2]>,
    listening: &'a mut Listening,
    pixels: bool,
}

#[derive(Clone, Copy)]
struct OutputMark {
    prefix: av::FieldPrefix,
    first: u64,
    pcm_len: usize,
    listening_interval: ListeningInterval,
    listening_ym: Option<[i16; 2]>,
    listening_pcm_len: usize,
}

impl Retain for Output<'_> {
    type Mark = OutputMark;

    fn mark(&self) -> Self::Mark {
        OutputMark {
            prefix: self.writer.prefix(),
            first: *self.first,
            pcm_len: self.pcm.len(),
            listening_interval: self.listening.interval,
            listening_ym: self.listening.ym,
            listening_pcm_len: self.listening.pcm.len(),
        }
    }

    fn resume(&mut self, mark: Self::Mark) {
        self.writer.resume(mark.prefix);
        *self.first = mark.first;
        self.pcm.truncate(mark.pcm_len);
        self.listening.interval = mark.listening_interval;
        self.listening.ym = mark.listening_ym;
        self.listening.pcm.truncate(mark.listening_pcm_len);
    }
}

impl FrameSink for Output<'_> {
    fn wants_pixels(&self) -> bool {
        self.pixels
    }

    fn span(&mut self, span: av::Span, codes: &[PixelCode]) {
        let origin = span.start - span.start % A7800Timebase::MARIA_LINE;
        self.writer.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        if self.pcm.is_empty() {
            *self.first = batch.first;
        }
        debug_assert_eq!(batch.first, *self.first + self.pcm.len() as u64);
        self.pcm.extend_from_slice(batch.frames);
        if self.listening.mask.is_some() {
            let sample = self.listening.interval.sample.take();
            self.listening.pcm.extend(
                batch
                    .frames
                    .iter()
                    .map(|&canonical| sample.unwrap_or(canonical)),
            );
        }
    }

    fn a7800_listening_mask(&self) -> Option<u32> {
        self.listening.mask
    }

    fn a7800_listening_ym(&self) -> Option<[i16; 2]> {
        self.listening.ym
    }

    fn a7800_hold_listening_ym(&mut self, sample: [i16; 2]) {
        self.listening.ym = Some(sample);
    }

    fn a7800_listening_interval(&mut self, ticks: u64, level: i32) {
        self.listening.interval.ticks += ticks;
        self.listening.interval.area +=
            i64::from(level) * i64::try_from(ticks).expect("PCM interval width");
    }

    fn a7800_listening_sample(&mut self, ticks: u64) {
        let interval = core::mem::take(&mut self.listening.interval);
        if ticks != 0 && interval.ticks == ticks {
            let width = i64::try_from(ticks).expect("PCM interval width");
            let sample = i16::try_from((interval.area / (2 * width)).clamp(-32_768, 32_767))
                .expect("clamped PCM sample");
            self.listening.interval.sample = Some([sample; 2]);
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Picture {
    pub(super) codes: Vec<PixelCode>,
    surface: Vec<u8>,
    field: Option<FieldInfo>,
}

impl crate::rewind::RewindPicture for Picture {
    fn retained_bytes(&self) -> usize {
        self.surface.capacity() + self.codes.capacity() * core::mem::size_of::<PixelCode>()
    }
}

impl Picture {
    pub(super) fn render(&mut self, settings: &Presentation, region: A7800TimingProfile) {
        let (x, y, width, height) = settings.window(region);
        self.surface.clear();
        self.surface.reserve(width * height * 4);
        let calibration;
        let palette = if let Some(palette) = &settings.palette {
            palette
        } else {
            let colours = settings.palette_region.unwrap_or(region);
            calibration = core::array::from_fn(|code| display_rgb(colours, code.to_le_bytes()[0]));
            &calibration
        };
        for row in y..y + height {
            for col in x..x + width {
                let rgb = self.codes.get(row * WIDTH + col).map_or([0; 3], |code| {
                    let dac = code.0.to_le_bytes()[0];
                    if code.0 & PixelCode::SOURCE_BLANK != 0 {
                        return [0; 3];
                    }
                    palette[usize::from(dac)]
                });
                let [red, green, blue] = rgb;
                self.surface
                    .extend_from_slice(&u32::from_be_bytes([0, red, green, blue]).to_ne_bytes());
            }
        }
    }

    pub(super) const fn stamp(&mut self, info: FieldInfo) {
        self.field = Some(info);
    }

    pub(super) fn frame(
        &self,
        settings: &Presentation,
        region: A7800TimingProfile,
    ) -> Option<FrameRef<'_>> {
        let (_, _, width, height) = settings.window(region);
        (!self.surface.is_empty()).then_some(FrameRef {
            pixels: &self.surface,
            width: u32::try_from(width).ok()?,
            height: u32::try_from(height).ok()?,
            pitch: u32::try_from(width * 4).ok()?,
            format: PixelFormat::Xrgb8888,
            aspect: settings.aspect(),
            field: self.field.as_ref(),
        })
    }
}

// Use the repository's regional Atari presentation palettes as endpoints
// and interpolate the 7800's 16 luminance steps within each hue.
pub(super) fn display_rgb(region: A7800TimingProfile, code: u8) -> [u8; 3] {
    let palette = crate::a2600::regional_rgb_palette(region == A7800TimingProfile::Pal);
    let hue = usize::from(code >> 4) * 8;
    let scaled = usize::from(code & 15) * 7;
    let step = scaled / 15;
    let weight = scaled % 15;
    let a = palette[hue + step];
    let b = palette[hue + (step + 1).min(7)];
    core::array::from_fn(|i| {
        let mixed = (usize::from(a[i]) * (15 - weight) + usize::from(b[i]) * weight + 7) / 15;
        mixed.to_le_bytes()[0]
    })
}
