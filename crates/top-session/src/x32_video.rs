// SPDX-License-Identifier: MPL-2.0
//! Field delivery for the serial 32X board (4g). Session boot belongs to 4j.
use alloc::vec::Vec;
use top_core::{Exec, Observer, Rewind, RunOutcome, S32xMachine, Slot, System, Time, av};
use top_host_api::{Field, FieldInfo, LayerTap, Line, SelectRun, SourceId};

/// Optional host recording of the mux inputs and its actual source decisions.
/// Filter lines by source ID and follow their span ranges to inspect either input.
#[derive(Default)]
pub struct S32xLayers {
    info: Option<FieldInfo>,
    lines: Vec<Line>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<av::PixelCode>,
    select: Vec<SelectRun>,
    pending: Option<LayerPrefix>,
}

impl LayerTap for S32xLayers {
    fn field(&self) -> Option<Field<'_>> {
        Some(Field {
            info: self.info?,
            lines: &self.lines,
            spans: &self.spans,
            codes: &self.codes,
            select: &self.select,
        })
    }
}

struct LayerPrefix {
    md: Source,
    mars: Source,
    line: Option<(u16, u64)>,
}

#[derive(Default)]
struct Source {
    spans: Vec<(av::Span, usize)>,
    codes: Vec<av::PixelCode>,
}
impl av::FrameSink for Source {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        if let Some((last, count)) = self.spans.last_mut()
            && last.raster == span.raster
            && last.period == span.period
            && last.start + *count as u64 * u64::from(last.period) == span.start
        {
            *count += codes.len();
        } else {
            self.spans.push((span, codes.len()));
        }
        self.codes.extend_from_slice(codes);
    }
}

struct Winners<'a, S> {
    sink: &'a mut S,
    select: &'a mut Vec<SelectRun>,
    line: Option<(u16, u64)>,
    end: u64,
}
impl<S: av::FrameSink> av::FrameSink for Winners<'_, S> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.sink.span(span, codes);
        if self.line.is_none_or(|(line, _)| line != span.raster) {
            self.line = Some((span.raster, span.start));
        }
        let origin = self.line.expect("current line").1;
        let mut start = u32::try_from(span.start - origin).expect("line offset");
        let period = span.period;
        let end = u32::try_from(self.end - origin).unwrap_or(u32::MAX);
        for code in codes {
            let len = period.min(end - start);
            let pass = SourceId((code.0 >> 24) & 15);
            if let Some(run) = self.select.last_mut()
                && run.pass == pass
                && run.raster == span.raster
                && run.start + run.len == start
            {
                run.len += len;
            } else {
                self.select.push(SelectRun {
                    raster: span.raster,
                    start,
                    len,
                    pass,
                });
            }
            start += period;
        }
    }
}

fn opening_origin(info: FieldInfo) -> Option<(u16, u64)> {
    let cut = info.start_cut?;
    Some((
        cut.raster,
        info.start.edge.checked_sub(u64::from(cut.offset))?,
    ))
}

impl S32xLayers {
    fn publish(&mut self, info: FieldInfo, md: Source, mars: Source) {
        self.info = Some(info);
        self.lines.clear();
        self.spans.clear();
        self.codes.clear();
        for (src, data) in [(av::SourceId::MegaDrive, md), (av::SourceId::MarsVdp, mars)] {
            let src = SourceId(src as u32);
            let mut first = u32::try_from(self.codes.len()).expect("one field");
            self.codes.extend(data.codes);
            let mut md_line = 0;
            for (s, n) in data.spans {
                let idx = u32::try_from(self.spans.len()).expect("one field");
                if self
                    .lines
                    .last()
                    .is_none_or(|line| line.raster != s.raster || line.source != src)
                {
                    let mut origin = s.start;
                    if self.lines.is_empty()
                        && let Some((line, first)) = opening_origin(info)
                        && line == s.raster
                    {
                        origin = first;
                    }
                    if src != crate::MD_VIDEO {
                        // Relative offsets use the MD raster origin for both sources.
                        while self.lines.get(md_line + 1).is_some_and(|l| {
                            l.source == crate::MD_VIDEO && l.origin.edge <= s.start
                        }) {
                            md_line += 1;
                        }
                        if let Some(md) = self.lines.get(md_line)
                            && md.raster == s.raster
                            && md.origin.edge <= s.start
                        {
                            origin = md.origin.edge;
                        }
                    }
                    self.lines.push(Line {
                        source: src,
                        raster: s.raster,
                        origin: Time::md(origin),
                        spans: idx..idx,
                    });
                }
                let line = self.lines.last_mut().expect("source line");
                let start = u32::try_from(s.start - line.origin.edge).expect("line offset");
                let count = u16::try_from(n).expect("line dots");
                self.spans.push(av::SourceSpan {
                    start,
                    period: s.period,
                    count,
                    first,
                });
                line.spans.end += 1;
                first += u32::from(count);
            }
        }
    }
}

/// Deliver one field through the same mux with or without a host layer request.
/// Passing `None` skips all layer copies and selection-run storage.
pub fn run_s32x_field<X: Exec>(
    sys: &mut System<top_core::S32x>,
    exec: &mut X,
    index: u64,
    recovery: &mut Slot<S32xMachine>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    run_s32x_field_checked(sys, exec, index, recovery, video, audio, layers).0
}

/// Return whether the mux had both source signals for the full interval.
pub(crate) fn run_s32x_field_checked<X: Exec, const PEER: bool>(
    sys: &mut System<top_core::S32xProfile<false, true, PEER>>,
    exec: &mut X,
    index: u64,
    recovery: &mut Slot<S32xMachine<false, true, PEER>>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
) -> (RunOutcome<<X::Obs as Observer>::Reason>, bool)
where
    X::Obs: Rewind,
{
    let interval = sys.predict_field();
    play_field(sys, exec, interval, index, recovery, video, audio, layers)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn play_field<X: Exec, const PEER: bool>(
    sys: &mut System<top_core::S32xProfile<false, true, PEER>>,
    exec: &mut X,
    interval: Option<top_core::FieldInterval>,
    index: u64,
    recovery: &mut Slot<S32xMachine<false, true, PEER>>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
) -> (RunOutcome<<X::Obs as Observer>::Reason>, bool)
where
    X::Obs: Rewind,
{
    deliver(
        sys,
        interval,
        index,
        video,
        layers,
        |sys, end, mut sink, layers| {
            let (outcome, missing) =
                sys.run_serial_video(exec, end, recovery, &mut sink, audio, layers);
            (outcome, missing.is_none())
        },
    )
}

struct Relay<'a>(&'a mut dyn av::FrameSink);
impl av::FrameSink for Relay<'_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.0.span(span, codes);
    }
}
type LayerSinks<'a> = Option<(&'a mut dyn av::FrameSink, &'a mut dyn av::FrameSink)>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn debug_field<const PEER: bool>(
    sys: &mut System<top_core::S32xProfile<false, true, PEER>>,
    debug: &mut crate::mars_debug::MarsDebugger<PEER>,
    interval: top_core::FieldInterval,
    index: u64,
    recovery: &mut Slot<S32xMachine<false, true, PEER>>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
) -> (RunOutcome<top_host_api::StopDetail>, bool) {
    deliver(
        sys,
        Some(interval),
        index,
        video,
        layers,
        |sys, end, mut sink, mut layers| {
            let mut complete = true;
            let ceiling = debug.ceiling.get_or_insert_with(|| sys.slot());
            loop {
                // Search at most one raster line before checking for another stop.
                let next = Time::md(end.edge.min(sys.cut().edge.saturating_add(3420 * 3)));
                let pair = layers.as_mut().map(|(md, mars)| {
                    (
                        &mut **md as &mut dyn av::FrameSink,
                        &mut **mars as &mut dyn av::FrameSink,
                    )
                });
                let out = sys.run_stoppable_video(
                    &mut debug.exec,
                    next,
                    recovery,
                    ceiling,
                    &mut sink,
                    audio,
                    pair,
                    &mut complete,
                );
                if !matches!(out, RunOutcome::Reached(t) if t == next && next != end) {
                    return (out, complete);
                }
            }
        },
    )
}

fn deliver<R, const PEER: bool>(
    sys: &mut System<top_core::S32xProfile<false, true, PEER>>,
    interval: Option<top_core::FieldInterval>,
    index: u64,
    video: &mut impl av::FrameSink,
    layers: Option<&mut S32xLayers>,
    mut run: impl FnMut(
        &mut System<top_core::S32xProfile<false, true, PEER>>,
        Time,
        Relay<'_>,
        LayerSinks<'_>,
    ) -> (RunOutcome<R>, bool),
) -> (RunOutcome<R>, bool) {
    let Some(interval) = interval else {
        if let Some(tap) = layers {
            tap.info = None;
        }
        return (RunOutcome::InvalidTarget, false);
    };
    let end = Time::md(interval.end);
    let Some(tap) = layers else {
        let (outcome, complete) = run(sys, end, Relay(video), None);
        return (outcome, complete);
    };
    tap.info = None;
    let LayerPrefix {
        mut md,
        mut mars,
        line,
    } = tap.pending.take().unwrap_or_else(|| {
        tap.select.clear();
        LayerPrefix {
            md: Source::default(),
            mars: Source::default(),
            line: opening_origin(super::project_info(sys.field_info(index, interval))),
        }
    });
    let mut winners = Winners {
        sink: video,
        select: &mut tap.select,
        line,
        end: interval.end,
    };
    let (outcome, complete) = run(sys, end, Relay(&mut winners), Some((&mut md, &mut mars)));
    if matches!(outcome, RunOutcome::Reached(t) if t == end) {
        let mut info = super::project_info(sys.field_info(index, interval));
        info.complete &= complete;
        tap.publish(info, md, mars);
    } else if matches!(outcome, RunOutcome::Stopped { .. }) {
        tap.pending = Some(LayerPrefix {
            md,
            mars,
            line: winners.line,
        });
    }
    (outcome, complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;

    fn black_through_cartridge() -> Box<[u8]> {
        let mut rom = vec![0; 0x200];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        // Run from work RAM while ADEN changes the cartridge window.
        let mut writer = Vec::new();
        for (addr, value) in [
            (0xa1_5100_u32, 1_u16), // enable the adapter, keep both SH CPUs held
            (0xc0_0004, 0x8104),
            (0xc0_0004, 0x8c81),
            (0xc0_0004, 0xc022),
            (0xc0_0004, 0),
            (0xc0_0000, 0), // MD CRAM[$11] = black
            (0xc0_0004, 0x8711),
            (0xa1_5184, 223),
            (0xa1_5186, 0),
            (0xa1_5188, 0x100), // every active row points to word $100
            (0x84_0200, 0x0100),
            (0xa1_5200, 0x8000), // both colours black, opposite through bits
            (0xa1_5202, 0),
            (0xa1_518a, 1),
            (0xa1_5180, 0x81), // packed, PRI set
        ] {
            let [a, b, c, d] = addr.to_be_bytes();
            writer.extend([
                0x33fc,
                value,
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([c, d]),
            ]);
        }
        writer.extend([0x4e72, 0x2700]);
        for (i, w) in writer.into_iter().enumerate() {
            for op in [0x33fc, w, 0xff, u16::try_from(i * 2).unwrap()] {
                rom.extend(op.to_be_bytes());
            }
        }
        for op in [0x4ef9_u16, 0xff, 0] {
            rom.extend(op.to_be_bytes());
        }
        rom.into()
    }

    #[test]
    fn host_field_exposes_both_sources_and_the_actual_mux_winners() {
        let build = || {
            System::power_on_serial(
                top_core::Board::EARLY_NTSC,
                black_through_cartridge(),
                Box::default(),
                NonZeroU64::MIN,
            )
            .unwrap()
        };
        let mut on = build();
        let mut off = build();
        let mut tap = S32xLayers::default();
        for index in 0..2 {
            let (mut a, mut b) = (Source::default(), Source::default());
            let mut slot = on.slot();
            assert!(matches!(
                run_s32x_field(
                    &mut on,
                    &mut top_core::Play,
                    index,
                    &mut slot,
                    &mut a,
                    &mut (),
                    Some(&mut tap)
                ),
                RunOutcome::Reached(_)
            ));
            let mut slot = off.slot();
            assert!(matches!(
                run_s32x_field(
                    &mut off,
                    &mut top_core::Play,
                    index,
                    &mut slot,
                    &mut b,
                    &mut (),
                    None
                ),
                RunOutcome::Reached(_)
            ));
            assert_eq!(on.cut(), off.cut());
            assert_eq!(a.codes, b.codes);
            assert_eq!(a.spans, b.spans);
            let host: &dyn LayerTap = &tap;
            let f = host.field().unwrap();
            assert!(f.info.complete);
            assert_eq!(f.info.index, index);
            assert!(f.lines.iter().any(|l| l.source == crate::MD_VIDEO));
            assert!(f.lines.iter().any(|l| l.source == SourceId(3)));
            assert!(f.select.iter().any(|r| r.pass == crate::MD_VIDEO));
            assert!(f.select.iter().any(|r| r.pass == SourceId(3)));
            // Inspect a settled active row. Its first two source dots are both
            // driven black. The mux switches source on the second dot.
            let line = |source| {
                f.lines
                    .iter()
                    .find(|l| l.source == source && l.raster == 100)
                    .unwrap()
            };
            let mars = line(SourceId(3));
            assert_eq!(mars.origin, line(crate::MD_VIDEO).origin);
            let spans = &f.spans[mars.spans.start as usize..mars.spans.end as usize];
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].count, 320);
            let mut dots = spans.iter().flat_map(|s| {
                f.codes[s.first as usize..s.first as usize + usize::from(s.count)].iter()
            });
            let front = 3 << 24 | 1 << 20;
            assert_eq!(dots.next(), Some(&av::PixelCode(front)));
            assert_eq!(dots.next(), Some(&av::PixelCode(front | 1 << 19)));
            let first = spans[0].start;
            let period = spans[0].period;
            let pass = |t| {
                f.select
                    .iter()
                    .find(|r| r.raster == 100 && (r.start..r.start + r.len).contains(&t))
                    .unwrap()
                    .pass
            };
            assert_eq!(pass(first), SourceId(3));
            assert_eq!(pass(first + period), crate::MD_VIDEO);
        }
    }
}
