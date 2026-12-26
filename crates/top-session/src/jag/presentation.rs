// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::num::{NonZeroU16, NonZeroU64};
use top_core::{av, jag::JagStandard};
use top_host_api::{Field, FieldInfo, FrameRef, Line, PcmBatch, Ratio, SourceId, Time};

use crate::{
    HostedRewindPicture,
    video::{PLACEHOLDER, Surface},
};

use super::FieldRun;

pub(super) mod objects;

pub(super) const MAX: u32 = 2048;
pub(super) const PCM_RATE: Ratio = ratio(48_000, NonZeroU64::MIN);
pub(super) const ASPECT: Ratio = ratio(4, NonZeroU64::new(3).unwrap());

pub(super) const fn ratio(numerator: u64, denominator: NonZeroU64) -> Ratio {
    Ratio {
        numerator,
        denominator,
    }
}

pub(super) struct Audio<'a>(pub Option<&'a mut dyn top_host_api::AudioSink>);

impl av::AudioSink for Audio<'_> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if let Some(sink) = &mut self.0 {
            sink.push(PcmBatch {
                first: batch.first,
                rate: ratio(u64::from(batch.rate), NonZeroU64::MIN),
                frames: batch.frames,
            });
        }
    }
}

const SOURCE: SourceId = SourceId(av::SourceId::JagTom as u32);
// Surface reserves its finest grid at units of six. Scale relative Jaguar
// pixel offsets and periods to that grid while leaving the canonical codes
// and reference cut timestamps untouched.
const UNIT: u64 = 6;
#[derive(Clone, Default)]
struct Raster {
    lines: Vec<Line>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<av::PixelCode>,
    ticks: u64,
    incomplete: bool,
}

impl Raster {
    fn clear(&mut self) {
        self.lines.clear();
        self.spans.clear();
        self.codes.clear();
        self.ticks = 0;
        self.incomplete = false;
    }

    fn push(&mut self, span: av::Span, codes: &[av::PixelCode], clock: u64) -> Option<()> {
        if span.raster >= u16::try_from(MAX).ok()? || codes.is_empty() || clock == 0 {
            return None;
        }
        let period = (span.period / clock).checked_mul(UNIT)?;
        if period == 0 || span.period % clock != 0 {
            return None;
        }
        let span_index = u32::try_from(self.spans.len()).ok()?;
        if self
            .lines
            .last()
            .is_none_or(|line| line.raster != span.raster)
        {
            self.lines.push(Line {
                source: SOURCE,
                raster: span.raster,
                origin: Time::jag(span.start),
                spans: span_index..span_index,
            });
        }
        let line = self.lines.last_mut()?;
        let relative = span.start.checked_sub(line.origin.edge)?;
        if relative % clock != 0 {
            return None;
        }
        let start = (relative / clock).checked_mul(UNIT)?;
        let count = u16::try_from(codes.len()).ok()?;
        let end = start.checked_add(u64::from(count).checked_mul(period)?)?;
        if end > u64::from(MAX) * UNIT {
            return None;
        }
        self.ticks = self.ticks.max(end);
        // Keep equal-period, adjacent dots together on each presentation
        // line. Native span boundaries still reach other sinks unchanged.
        if line.spans.start != line.spans.end
            && let Some(previous) = self.spans.last_mut()
            && previous.period == period
            && previous.start + u64::from(previous.count) * period == start
            && let Some(total) = previous.count.checked_add(count)
        {
            previous.count = total;
            self.codes.extend_from_slice(codes);
        } else {
            let first = u32::try_from(self.codes.len()).ok()?;
            self.codes.extend_from_slice(codes);
            self.spans.push(av::SourceSpan {
                start,
                period,
                count,
                first,
            });
            line.spans.end += 1;
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Video {
    /// Program text of the last run, with its edges.
    pub text: Vec<(u64, u8)>,
    enabled: bool,
    clock: u64,
    open: Raster,
    spare: Raster,
    completed: Option<(Raster, u64)>,
    surface: Option<(NonZeroU16, NonZeroU16, Surface)>,
    info: Option<FieldInfo>,
    restored: Option<HostedRewindPicture>,
    enhanced: objects::Picture,
}

impl Video {
    pub fn enable(&mut self, enabled: bool, clock: NonZeroU64) {
        self.enabled = enabled;
        self.clock = clock.get();
        if !enabled {
            self.open.incomplete = true;
        }
    }

    pub fn invalidate_prefix(&mut self) {
        *self = Self::default();
        self.open.incomplete = true;
    }

    pub fn copy_prefix_from(&mut self, retained: &Self) {
        self.enhanced.clear();
        self.open.clone_from(&retained.open);
        self.completed.clone_from(&retained.completed);
        self.info = None;
        self.restored = None;
    }

    pub fn checkpoint(&self) -> Self {
        Self {
            enabled: self.enabled,
            clock: self.clock,
            open: self.open.clone(),
            completed: self.completed.clone(),
            info: self.info,
            restored: self.picture(),
            ..Self::default()
        }
    }

    pub fn picture(&self) -> Option<HostedRewindPicture> {
        self.native_frame().map(|frame| HostedRewindPicture {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            aspect: frame.aspect,
            format: frame.format,
            pixels: frame.pixels.into(),
        })
    }

    pub fn restore_picture(&mut self, picture: Option<HostedRewindPicture>) {
        self.restored = picture;
    }

    pub fn finish(
        &mut self,
        field: FieldRun,
        cut: Time,
        complete: bool,
        region: JagStandard,
        journal: &objects::Journal,
    ) {
        let (mut raster, end) = self.completed.take().unwrap_or_else(|| {
            let open = core::mem::replace(&mut self.open, core::mem::take(&mut self.spare));
            (open, cut.edge)
        });
        self.render(&raster, field, end, complete, region, journal);
        raster.clear();
        self.spare = raster;
    }

    fn render(
        &mut self,
        raster: &Raster,
        field: FieldRun,
        end: u64,
        complete: bool,
        region: JagStandard,
        journal: &objects::Journal,
    ) {
        self.enhanced.clear();
        self.info = None;
        self.restored = None;
        let Some(height) = raster
            .lines
            .last()
            .and_then(|line| NonZeroU16::new(line.raster + 1))
        else {
            return;
        };
        let Some(ticks) = u16::try_from(raster.ticks).ok().and_then(NonZeroU16::new) else {
            return;
        };
        if self
            .surface
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != (ticks, height))
        {
            self.surface = Some((ticks, height, Surface::new(ticks, height, ASPECT)));
        }
        let Some((_, _, surface)) = &mut self.surface else {
            return;
        };
        surface.clear();
        let info = FieldInfo {
            index: field.count,
            start: field.start,
            end: Time::jag(end),
            parity: av::Parity::Progressive,
            aligned: complete,
            start_cut: None,
            complete: complete && !raster.incomplete,
            standard: match region {
                JagStandard::Ntsc => av::VideoStandard::Ntsc,
                JagStandard::Pal => av::VideoStandard::Pal,
            },
            aperture: av::Aperture::FullRaster,
        };
        let period = raster
            .spans
            .first()
            .filter(|first| {
                raster
                    .spans
                    .iter()
                    .all(|span| span.period == first.period && span.start % first.period == 0)
            })
            .map_or(UNIT, |first| first.period);
        surface.resolve_grid(
            &Field {
                info,
                lines: &raster.lines,
                spans: &raster.spans,
                codes: &raster.codes,
                select: &[],
            },
            PLACEHOLDER,
            usize::try_from(period).unwrap_or(6),
        );
        if journal.scale.is_some() {
            self.enhanced
                .render(journal, raster, period, surface.frame(&info));
        }
        self.info = Some(info);
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        self.frame().map(|frame| (frame.width, frame.height))
    }

    pub fn frame(&self) -> Option<FrameRef<'_>> {
        Some(self.enhanced.frame(self.native_frame()?))
    }

    pub fn native_frame(&self) -> Option<FrameRef<'_>> {
        if let Some(restored) = &self.restored {
            let mut frame = restored.as_frame();
            frame.field = self.info.as_ref();
            return Some(frame);
        }
        let (_, _, surface) = self.surface.as_ref()?;
        Some(surface.frame(self.info.as_ref()?))
    }
}

impl av::FrameSink for Video {
    fn wants_pixels(&self) -> bool {
        self.enabled
    }

    fn debug_log(&mut self, edge: u64, _level: Option<u8>, text: &[u8]) {
        self.text.extend(text.iter().map(|&byte| (edge, byte)));
    }

    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        if self
            .open
            .lines
            .last()
            .is_some_and(|line| span.raster < line.raster)
        {
            let finished = core::mem::replace(&mut self.open, core::mem::take(&mut self.spare));
            if self.completed.is_none() {
                self.completed = Some((finished, span.start));
            } else {
                self.open.incomplete = true;
            }
        }
        if self.open.push(span, codes, self.clock).is_none() {
            self.open.incomplete = true;
        }
    }
}
