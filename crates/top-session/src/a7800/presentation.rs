// SPDX-License-Identifier: MPL-2.0
//! Canonical MARIA and TIA capture and downstream RGB presentation (ADR-0038).

use alloc::{sync::Arc, vec, vec::Vec};
use core::{num::NonZeroU64, ops::ControlFlow};
use top_core::{
    System, Time,
    a7800::{
        A7800, A7800DebugExt, A7800Ext, A7800TimingProfile, BoardEvent, DebugRun, DebugWorkspace,
        FrameBoundary, RunError,
    },
    av::{self, FrameSink, PixelCode, Retain},
};
use top_host_api::{
    A7800AudioMix, FieldInfo, FrameRef, Line, PixelFormat, Ratio, SourceId, StateError, StopDetail,
};
use top_time::A7800Timebase;

use crate::{FrameDigests, HostedRewindPicture, hosted_rewind, picture_codec};

use super::debug::A7800SharedObserver;

pub(super) const WIDTH: usize = 454;
pub(super) const MAX_HEIGHT: usize = 313;
const MAX_PCM: usize = 2_084;
const TIA_WIDTH: usize = 228;
// A locked board can select blank MARIA during a full 675-wrap TIA interval.
const MARIA_RASTERS: usize = 680;
const TIA_RASTERS: usize = 676;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Crop {
    #[default]
    Stock,
    SafeTv,
    Full,
}

/// Composite artifact colours, mostly seen in MARIA's 320 modes, where a dot
/// is half a colour clock. The strength and phase are an approximation, not a
/// measurement (U-1819).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum A7800Artifact {
    #[default]
    Off,
    Normal,
    /// The two tints exchanged.
    Reversed,
}

/// Red chroma of a full luminance swing inside one colour clock: the largest
/// the Atari 5200's model adds, twice its ladder's 27463 over 128 (U-1819).
const ARTIFACT_STRENGTH: i32 = 429;

/// The palette, framing and artifact colours have no effect on native codes or
/// optical input.
#[derive(Clone, Debug, Default)]
pub struct Presentation {
    pub crop: Crop,
    pub aspect: Option<Ratio>,
    pub palette: Option<[[u8; 3]; 256]>,
    /// The region whose built-in colors to show, when there is no explicit
    /// palette; `None` follows the console's.
    pub palette_region: Option<A7800TimingProfile>,
    /// Applied on an NTSC console only, whatever colors are chosen.
    pub artifact: A7800Artifact,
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
    source: av::SourceId,
    mixed: bool,
}

#[derive(Clone)]
struct Raster {
    lines: Vec<av::SourceLine>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<PixelCode>,
    prefix: Option<av::FieldPrefix>,
}

impl Raster {
    fn new(rows: usize, columns: usize) -> Self {
        Self {
            lines: vec![av::SourceLine::default(); rows],
            spans: vec![av::SourceSpan::default(); rows],
            codes: vec![PixelCode(0); rows * columns],
            prefix: None,
        }
    }

    fn writer(&mut self) -> av::FieldWriter<'_> {
        let mut writer = av::FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes);
        if let Some(prefix) = self.prefix {
            writer.resume(prefix);
        }
        writer
    }

    fn field(&self, info: av::FieldInfo, source: av::SourceId) -> av::Field<'_> {
        let prefix = self.prefix;
        av::Field {
            info: av::FieldInfo {
                complete: info.complete && prefix.is_some_and(|p| p.complete()),
                ..info
            },
            source,
            lines: &self.lines[..prefix.map_or(0, |p| p.lines())],
            spans: &self.spans[..prefix.map_or(0, |p| p.spans())],
            codes: &self.codes[..prefix.map_or(0, |p| p.codes())],
            select: &[],
        }
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    maria: Raster,
    tia: Raster,
    projected: Vec<Line>,
    mixed_codes: Vec<PixelCode>,
    mixed_spans: Vec<av::SourceSpan>,
    mux: Vec<(u64, av::SourceId)>,
    select: Vec<av::SelRun>,
    host_select: Vec<top_host_api::SelectRun>,
    pub(super) first: u64,
    pub(super) pcm: Vec<[i16; 2]>,
    pub(super) incomplete: bool,
    sealed: Option<Sealed>,
    listening: Listening,
}

impl Capture {
    pub(super) fn new() -> Self {
        Self {
            maria: Raster::new(MARIA_RASTERS, WIDTH),
            tia: Raster::new(TIA_RASTERS, TIA_WIDTH),
            projected: Vec::with_capacity(MAX_HEIGHT),
            mixed_codes: Vec::new(),
            mixed_spans: Vec::new(),
            mux: Vec::new(),
            select: Vec::new(),
            host_select: Vec::new(),
            first: 0,
            pcm: Vec::with_capacity(MAX_PCM),
            incomplete: false,
            sealed: None,
            listening: Listening::default(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.maria.prefix = None;
        self.tia.prefix = None;
        self.sealed = None;
        self.projected.clear();
        self.mixed_spans.clear();
        self.mixed_codes.clear();
        self.mux.clear();
        self.select.clear();
        self.host_select.clear();
        self.first = 0;
        self.pcm.clear();
        self.listening.pcm.clear();
        self.incomplete = false;
    }

    pub(super) const fn started(&self) -> bool {
        self.maria.prefix.is_some()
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
        let mut output = Output {
            maria: self.maria.writer(),
            tia: self.tia.writer(),
            mux: &mut self.mux,
            first: &mut self.first,
            pcm: &mut self.pcm,
            listening: &mut self.listening,
            pixels,
        };
        let result = run(&mut output);
        let (maria, tia) = (output.maria.prefix(), output.tia.prefix());
        self.maria.prefix = Some(maria);
        self.tia.prefix = Some(tia);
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
        let raster = match sealed.source {
            av::SourceId::Tia => &self.tia,
            _ => &self.maria,
        };
        Some(raster.field(sealed.info, sealed.source))
    }

    /// The sealed field as the debugger probe publishes it.
    pub(super) fn host_field(&self) -> Option<top_host_api::Field<'_>> {
        let sealed = self.sealed?;
        let field = self.field()?;
        Some(top_host_api::Field {
            info: host_info(sealed.info),
            lines: &self.projected,
            spans: if sealed.mixed {
                &self.mixed_spans
            } else {
                field.spans
            },
            codes: if sealed.mixed {
                &self.mixed_codes
            } else {
                field.codes
            },
            select: &self.host_select,
        })
    }

    pub(super) fn finish(
        &mut self,
        boundary: FrameBoundary,
        region: A7800TimingProfile,
    ) -> Option<Finished> {
        let mut info = boundary.field_info(region);
        let source = if boundary.tia_selected && !boundary.mixed {
            av::SourceId::Tia
        } else {
            av::SourceId::Maria
        };
        let maria = self.maria.field(info, av::SourceId::Maria);
        let tia = self.tia.field(info, av::SourceId::Tia);
        let field = if source == av::SourceId::Tia {
            &tia
        } else {
            &maria
        };
        let complete = |field: &av::Field<'_>, period| {
            field.info.complete
                && field
                    .lines
                    .first()
                    .zip(field.spans.first())
                    .is_some_and(|(line, span)| {
                        line.origin + span.start == info.start.div_ceil(period) * period
                    })
        };
        let primary_period = if source == av::SourceId::Tia {
            A7800Timebase::TIA_COLOUR
        } else {
            A7800Timebase::MARIA_DOT
        };
        info.complete = !self.incomplete
            && complete(field, primary_period)
            && (!boundary.mixed || complete(&tia, A7800Timebase::TIA_COLOUR));
        self.sealed = Some(Sealed {
            info,
            source,
            mixed: boundary.mixed,
        });
        self.projected.clear();
        if boundary.mixed {
            let [maria_spans, maria_codes] = [maria.spans.len(), maria.codes.len()]
                .map(|len| u32::try_from(len).expect("one field of picture"));
            append_source(&mut self.projected, &maria, 0);
            append_source(&mut self.projected, &tia, maria_spans);
            self.mixed_codes.extend_from_slice(maria.codes);
            self.mixed_codes.extend_from_slice(tia.codes);
            self.mixed_spans.extend_from_slice(maria.spans);
            self.mixed_spans
                .extend(tia.spans.iter().map(|span| av::SourceSpan {
                    first: span.first + maria_codes,
                    ..*span
                }));
            let sources = [maria, tia];
            self.select = mux_runs(&self.mux, info);
            self.host_select
                .extend(self.select.iter().map(|run| top_host_api::SelectRun {
                    raster: run.raster,
                    start: run.start,
                    len: run.len,
                    pass: SourceId(run.pass as u32),
                }));
            return Some(Finished {
                picture: None,
                digests: FrameDigests {
                    vid2: av::muxed_video_digest(info, &sources, &self.select)?,
                    aud1: av::audio_digest(self.first, &self.pcm)?,
                },
            });
        }
        append_source(&mut self.projected, field, 0);
        let field = self.field()?;
        let vid2 = field.digest()?;
        let aud1 = av::audio_digest(self.first, &self.pcm)?;
        let codes = if source == av::SourceId::Tia {
            tia_grid(&field)
        } else {
            field.codes.to_vec()
        };
        Some(Finished {
            picture: Some((codes, source)),
            digests: FrameDigests { vid2, aud1 },
        })
    }
}

fn mux_runs(mux: &[(u64, av::SourceId)], info: av::FieldInfo) -> Vec<av::SelRun> {
    let width = A7800Timebase::MARIA_LINE;
    let mut runs = Vec::new();
    for (index, &(at, source)) in mux.iter().enumerate() {
        let end = mux
            .get(index + 1)
            .map_or(info.end, |entry| entry.0)
            .min(info.end);
        let mut start = at.max(info.start);
        while start < end {
            let elapsed = start - info.start;
            let x = elapsed % width;
            let len = (end - start).min(width - x);
            runs.push(av::SelRun {
                raster: u16::try_from(elapsed / width).unwrap_or_default(),
                start: u32::try_from(x).unwrap_or_default(),
                len: u32::try_from(len).unwrap_or_default(),
                pass: source,
            });
            start += len;
        }
    }
    runs
}

fn append_source(lines: &mut Vec<Line>, field: &av::Field<'_>, offset: u32) {
    lines.extend(field.lines.iter().map(|line| Line {
        source: SourceId(field.source as u32),
        raster: line.raster,
        origin: top_host_api::Time::a7800(line.origin),
        spans: line.first_span + offset..line.first_span + offset + line.span_count,
    }));
}

fn tia_grid(field: &av::Field<'_>) -> Vec<PixelCode> {
    let rows = field
        .lines
        .last()
        .map_or(0, |line| usize::from(line.raster) + 1);
    let mut grid = vec![PixelCode(PixelCode::SOURCE_BLANK); rows * TIA_WIDTH];
    for line in field.lines {
        for span in
            &field.spans[line.first_span as usize..(line.first_span + line.span_count) as usize]
        {
            let col = (span.start / A7800Timebase::TIA_COLOUR) as usize;
            let row = usize::from(line.raster) * TIA_WIDTH;
            let first = span.first as usize;
            let count = usize::from(span.count);
            if col + count <= TIA_WIDTH {
                grid[row + col..row + col + count]
                    .copy_from_slice(&field.codes[first..first + count]);
            }
        }
    }
    grid
}

pub(super) struct Finished {
    pub(super) picture: Option<(Vec<PixelCode>, av::SourceId)>,
    pub(super) digests: FrameDigests,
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
    maria: av::FieldWriter<'a>,
    tia: av::FieldWriter<'a>,
    mux: &'a mut Vec<(u64, av::SourceId)>,
    first: &'a mut u64,
    pcm: &'a mut Vec<[i16; 2]>,
    listening: &'a mut Listening,
    pixels: bool,
}

#[derive(Clone, Copy)]
struct OutputMark {
    maria: av::FieldPrefix,
    tia: av::FieldPrefix,
    mux_len: usize,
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
            maria: self.maria.prefix(),
            tia: self.tia.prefix(),
            mux_len: self.mux.len(),
            first: *self.first,
            pcm_len: self.pcm.len(),
            listening_interval: self.listening.interval,
            listening_ym: self.listening.ym,
            listening_pcm_len: self.listening.pcm.len(),
        }
    }

    fn resume(&mut self, mark: Self::Mark) {
        self.maria.resume(mark.maria);
        self.tia.resume(mark.tia);
        self.mux.truncate(mark.mux_len);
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
        self.maria.raster_span(origin, span, codes);
    }

    fn a7800_raster(&mut self, origin: u64, span: av::Span, codes: &[PixelCode], _: bool) {
        let writer = if span.period == A7800Timebase::TIA_COLOUR {
            &mut self.tia
        } else {
            &mut self.maria
        };
        writer.raster_span(origin, span, codes);
    }

    fn relaxed_stream_order(&self) -> bool {
        true
    }

    fn a7800_select(&mut self, at: u64, source: av::SourceId) {
        if self.mux.last().is_none_or(|&(_, prior)| source != prior) {
            self.mux.push((at, source));
        }
    }

    fn a7800_stop_after_frame(&self) -> bool {
        true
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
    pub(super) tia: bool,
    surface: Vec<u8>,
    field: Option<FieldInfo>,
}

/// The colour codes of a rewind cut, with the TIA flag and field metadata.
/// The drawn surface is left out, because a rewind draws the picture again.
pub(super) type StoredPicture = hosted_rewind::StoredPicture<(bool, Option<FieldInfo>)>;

impl Picture {
    /// The codes for the rewind history, one word a dot. `None` without codes.
    pub(super) fn store(&self) -> Option<StoredPicture> {
        if self.codes.is_empty() {
            return None;
        }
        let words = HostedRewindPicture {
            width: u32::try_from(self.codes.len()).ok()?,
            height: 1,
            pitch: u32::try_from(self.codes.len() * 4).ok()?,
            format: PixelFormat::Xrgb8888,
            aspect: ratio(1, 1),
            pixels: picture_codec::code_pixels(&self.codes).into_boxed_slice(),
        };
        Some(StoredPicture::new(Arc::new(words), (self.tia, self.field)))
    }

    /// The stored codes, not drawn yet.
    ///
    /// # Errors
    /// Refuses malformed packed codes.
    pub(super) fn restore(stored: &StoredPicture) -> Result<Self, StateError> {
        let (tia, field) = stored.about;
        Ok(Self {
            codes: picture_codec::pixel_codes(&stored.pixels()?.pixels),
            tia,
            surface: Vec::new(),
            field,
        })
    }

    pub(super) fn render(&mut self, settings: &Presentation, region: A7800TimingProfile) {
        let (x, y, width, height) = picture_window(settings, region, self.tia);
        let stride = if self.tia { TIA_WIDTH } else { WIDTH };
        self.surface.clear();
        self.surface.reserve(width * height * 4);
        let calibration;
        let palette = if let Some(palette) = &settings.palette {
            palette
        } else {
            let colours = settings.palette_region.unwrap_or(region);
            calibration = core::array::from_fn(|code| {
                if self.tia {
                    crate::tia::regional_rgb_palette(colours == A7800TimingProfile::Pal)[code & 127]
                } else {
                    display_rgb(colours, code.to_le_bytes()[0])
                }
            });
            &calibration
        };
        let artifact = match (self.tia, region, settings.artifact) {
            (false, A7800TimingProfile::Ntsc, A7800Artifact::Normal) => 1,
            (false, A7800TimingProfile::Ntsc, A7800Artifact::Reversed) => -1,
            _ => 0,
        };
        for row in y..y + height {
            for col in x..x + width {
                let at = row * stride + col;
                let rgb = self.codes.get(at).map_or([0; 3], |code| {
                    let dac = code.0.to_le_bytes()[0];
                    if code.0 & PixelCode::SOURCE_BLANK != 0 {
                        return [0; 3];
                    }
                    let base = palette[usize::from(dac)];
                    if artifact == 0 {
                        base
                    } else {
                        tint(base, artifact * self.swing(at))
                    }
                });
                let [red, green, blue] = rgb;
                self.surface
                    .extend_from_slice(&u32::from_be_bytes([0, red, green, blue]).to_ne_bytes());
            }
        }
    }

    /// The left dot's luminance less the right dot's, in the colour clock
    /// that holds `at`. Colour clocks start on even dots, as the cells of the
    /// 160 modes do, so equal cell halves give zero.
    fn swing(&self, at: usize) -> i32 {
        let luma = |at: usize| {
            self.codes
                .get(at)
                .filter(|code| code.0 & PixelCode::SOURCE_BLANK == 0)
                .map_or(0, |code| i32::from(code.0.to_le_bytes()[0] & 15))
        };
        // A line is an even number of dots, so both stay on it.
        luma(at & !1) - luma(at | 1)
    }

    pub(super) const fn stamp(&mut self, info: FieldInfo) {
        self.field = Some(info);
    }

    pub(super) fn frame(
        &self,
        settings: &Presentation,
        region: A7800TimingProfile,
    ) -> Option<FrameRef<'_>> {
        let (_, _, width, height) = picture_window(settings, region, self.tia);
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

pub(super) fn tia_window(region: A7800TimingProfile) -> (usize, usize, usize, usize) {
    let layout = match region {
        A7800TimingProfile::Ntsc => crate::Layout::Hz60,
        A7800TimingProfile::Pal => crate::Layout::Hz50,
    };
    let window = layout.window();
    (
        68,
        usize::from(window.first),
        160,
        usize::from(window.height),
    )
}

fn picture_window(
    settings: &Presentation,
    region: A7800TimingProfile,
    tia: bool,
) -> (usize, usize, usize, usize) {
    if tia {
        tia_window(region)
    } else {
        settings.window(region)
    }
}

/// Adds the chroma of a luminance swing, in the proportions of the Atari
/// 5200's model. A zero swing returns `base`.
fn tint(base: [u8; 3], swing: i32) -> [u8; 3] {
    let chroma = swing * ARTIFACT_STRENGTH / 15;
    let channel = |value: u8, add: i32| {
        u8::try_from((i32::from(value) + add).clamp(0, 255)).expect("clamped channel")
    };
    [
        channel(base[0], chroma),
        channel(base[1], -chroma / 3),
        channel(base[2], -chroma),
    ]
}

// Use the presentation palettes of the 7800 as endpoints (top-maria, quirk 11)
// and interpolate the 7800's 16 luminance steps within each hue. Those tables
// keep a raised black (code 0); the 7800 picture removes that pedestal, so
// code 0 is black and full scale stays full scale.
pub(super) fn display_rgb(region: A7800TimingProfile, code: u8) -> [u8; 3] {
    let palette = match region {
        A7800TimingProfile::Ntsc => &crate::tia::palette_data::MARIA_NTSC,
        A7800TimingProfile::Pal => &crate::tia::palette_data::MARIA_PAL,
    };
    let hue = usize::from(code >> 4) * 8;
    let scaled = usize::from(code & 15) * 7;
    let step = scaled / 15;
    let weight = scaled % 15;
    let a = palette[hue + step];
    let b = palette[hue + (step + 1).min(7)];
    core::array::from_fn(|i| {
        let mixed = (usize::from(a[i]) * (15 - weight) + usize::from(b[i]) * weight + 7) / 15;
        let black = usize::from(palette[0][i]);
        let level = (mixed.saturating_sub(black) * 255 + (255 - black) / 2) / (255 - black);
        level.to_le_bytes()[0]
    })
}

#[cfg(test)]
mod artifact_tests {
    use super::*;

    const GREY: u32 = 0x08;

    #[test]
    fn code_zero_is_black_in_both_regions() {
        for region in [A7800TimingProfile::Ntsc, A7800TimingProfile::Pal] {
            assert_eq!(display_rgb(region, 0), [0; 3]);
            let greys: Vec<_> = (0..16)
                .map(|code| {
                    let [red, green, blue] = display_rgb(region, code);
                    assert!(red == green && green == blue);
                    red
                })
                .collect();
            assert!(greys.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }

    #[test]
    fn a_pal_hue_is_the_ntsc_hue_of_the_code_before() {
        use A7800TimingProfile::{Ntsc, Pal};
        for code in 0x20..=0xFF {
            assert_eq!(display_rgb(Pal, code), display_rgb(Ntsc, code - 0x10));
        }
        assert_eq!(display_rgb(Pal, 0x18), [0x76, 0xA4, 0x00]);
        // Hue 0 alone is grey. The PAL TIA has three more grey hues.
        for hue in 1..16 {
            let [red, green, blue] = display_rgb(Pal, hue << 4 | 8);
            assert!(red != green || green != blue);
        }
    }

    #[test]
    fn each_chip_keeps_its_own_colours() {
        use A7800TimingProfile::{Ntsc, Pal};
        let maria = line(&[0x28, 0x4f], A7800Artifact::Off, Ntsc);
        assert_eq!(maria, [[0xC1, 0x75, 0x0B], [0xFF, 0xB5, 0xFF]]);
        let maria = line(&[0x28, 0x4f], A7800Artifact::Off, Pal);
        assert_eq!(maria, [[0x9F, 0x8D, 0x00], [0xFF, 0xC4, 0xBA]]);

        // COLU byte $28 in the 2600 mode. The raster holds it without bit 0.
        let mut picture = Picture {
            codes: vec![PixelCode(0x28 >> 1); TIA_RASTERS * TIA_WIDTH],
            tia: true,
            ..Picture::default()
        };
        for (region, expected) in [(Ntsc, 0x00B8_792B), (Pal, 0x00BC_9C2C)] {
            picture.render(&Presentation::default(), region);
            let pixel = picture.surface[..4].try_into().unwrap();
            assert_eq!(u32::from_ne_bytes(pixel), expected);
        }
    }

    /// The XRGB words of the first `dots` of a line holding `codes`.
    fn line(codes: &[u32], artifact: A7800Artifact, region: A7800TimingProfile) -> Vec<[u8; 3]> {
        let mut picture = Picture {
            codes: vec![PixelCode(PixelCode::SOURCE_BLANK); WIDTH * MAX_HEIGHT],
            ..Picture::default()
        };
        for (dot, &code) in codes.iter().enumerate() {
            picture.codes[dot] = PixelCode(code);
        }
        let settings = Presentation {
            crop: Crop::Full,
            artifact,
            ..Presentation::default()
        };
        picture.render(&settings, region);
        picture
            .surface
            .chunks_exact(4)
            .take(codes.len())
            .map(|pixel| {
                let [_, red, green, blue] =
                    u32::from_ne_bytes(pixel.try_into().unwrap()).to_be_bytes();
                [red, green, blue]
            })
            .collect()
    }

    #[test]
    fn equal_cell_halves_keep_their_colour_across_an_edge() {
        use A7800TimingProfile::Ntsc;
        let cells = [0x0f, 0x0f, 0x00, 0x00, 0x36, 0x36, GREY, GREY];
        let off = line(&cells, A7800Artifact::Off, Ntsc);
        assert_eq!(line(&cells, A7800Artifact::Normal, Ntsc), off);
        assert_eq!(line(&cells, A7800Artifact::Reversed, Ntsc), off);
    }

    #[test]
    fn unequal_dots_of_a_colour_clock_gain_opposite_tints() {
        use A7800TimingProfile::Ntsc;
        let codes = [0x0c, 0x04];
        let off = line(&codes, A7800Artifact::Off, Ntsc);
        let normal = line(&codes, A7800Artifact::Normal, Ntsc);
        let reversed = line(&codes, A7800Artifact::Reversed, Ntsc);
        for dot in 0..codes.len() {
            assert!(normal[dot][2] < off[dot][2] || off[dot][2] == 0);
            assert!(normal[dot][0] >= off[dot][0]);
            assert!(reversed[dot][0] < off[dot][0] || off[dot][0] == 0);
            assert!(reversed[dot][2] >= off[dot][2]);
        }
        // Exchanging the two dots is the other phase.
        assert_eq!(
            tint(off[0], -8),
            line(&[0x04, 0x0c], A7800Artifact::Normal, Ntsc)[1]
        );
    }

    #[test]
    fn a_pal_console_and_blank_dots_are_left_alone() {
        use A7800TimingProfile::{Ntsc, Pal};
        let codes = [0x0f, 0x00];
        assert_eq!(
            line(&codes, A7800Artifact::Normal, Pal),
            line(&codes, A7800Artifact::Off, Pal)
        );
        let blank = [0x0f, PixelCode::SOURCE_BLANK];
        assert_eq!(line(&blank, A7800Artifact::Normal, Ntsc)[1], [0; 3]);
    }
}
