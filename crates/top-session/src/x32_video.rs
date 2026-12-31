// SPDX-License-Identifier: MPL-2.0
//! Field delivery for the cartridge and CD 32X compositions.
//!
//! `run_s32x_field` delivers the mux winner on each MD dot; the optional
//! `S32xLayers` tap exposes both unoccluded sources and the select runs
//! (`LayerTap::field`). The recording contract (`PixelCode` flag bits 18–23,
//! source IDs), the native source capture and the tap/filter rules are
//! specified in `crates/top-core/src/x32/video/scanout.rs`; bitmap decode,
//! page switching and the H/V observations are in
//! `crates/top-core/src/x32/video.rs`.

use alloc::vec::Vec;
use top_core::{
    Composition, Exec, FieldInterval, Observer, Rewind, RunOutcome, S32xCd, S32xCdMachine,
    S32xMachine, Slot, System, Time, av,
};
use top_host_api::{Field, LayerTap, Line, SelectRun, SourceId};

pub const S32X_VIDEO_VIEW_KEY: &str = "32x_video_view";

impl crate::NativeSession<S32xCd> {
    /// Change the presentation of the retained field at the current cut.
    pub fn set_video_view(&mut self, view: crate::S32xView) {
        if self.integrity_gate.forced && view != crate::S32xView::Composite {
            return;
        }
        if self.staging.view != view {
            self.staging.view = view;
            if self.field_info.is_some() {
                self.render_x32cd_view();
            }
        }
    }

    pub(crate) fn render_x32cd_view(&mut self) {
        let Some(field) = self.capture.field() else {
            return;
        };
        let (last, first) = self.system.video_field_rows(field.info.parity);
        self.surface.set_md_raster_order(last, first);
        self.surface
            .show_area(self.system.video_active_area(), self.crop_active);
        let info = self.field_info.insert(field.info);
        let layers = (self.staging.view != crate::S32xView::Composite)
            .then(|| self.staging.layers.field())
            .flatten();
        self.staging.picture.render(
            &mut self.surface,
            self.profile,
            &field,
            layers.as_ref(),
            self.staging.view,
            info,
            false,
        );
    }

    /// Active 320-dot adapter composite, independent of the presentation view.
    pub fn native_composite(&mut self) -> Option<top_host_api::FrameRef<'_>> {
        let info = self.field_info.as_ref()?;
        if self.staging.native.info.as_ref() != Some(info)
            && !self.staging.native.copy_native(
                &self.staging.picture,
                &mut self.surface,
                self.system.video_active_area(),
                info,
            )
        {
            let field = self.capture.field()?;
            self.staging.native.render_native(
                &mut self.surface,
                self.profile,
                &field,
                self.system.video_active_area(),
                info,
            );
        }
        Some(self.staging.native.frame(info))
    }
}

/// Optional host recording of the mux inputs and its actual source decisions.
/// Filter lines by source ID and follow their span ranges to inspect either input.
#[derive(Default)]
pub struct S32xLayers {
    info: Option<av::FieldInfo>,
    lines: Vec<Line>,
    spans: Vec<av::SourceSpan>,
    codes: Vec<av::PixelCode>,
    select: Vec<SelectRun>,
    pending: Option<LayerPrefix>,
}

impl LayerTap for S32xLayers {
    fn field(&self) -> Option<Field<'_>> {
        Some(Field {
            info: super::project_info(self.info?),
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
            && last.start + *count as u64 * last.period == span.start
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
impl<S> Winners<'_, S> {
    /// Add a span to the select track. `origin` is where its line starts, if
    /// this is the first span of the line.
    fn add_select(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        if self.line.is_none_or(|(line, _)| line != span.raster) {
            self.line = Some((span.raster, origin));
        }
        let origin = self.line.expect("current line").1;
        // Only MD and MARS feed this mux. Their line-local select runs
        // and dot periods fit the MD select track's u32 timing words.
        let mut start = u32::try_from(span.start - origin).expect("MD select run offset");
        let period = u32::try_from(span.period).expect("MD dot period");
        let end = u32::try_from(self.end - origin).unwrap_or(u32::MAX);
        for code in codes {
            let len = period.min(end - start);
            let pass = SourceId(u32::from(code.source_tag()));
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
impl<S: av::FrameSink> av::FrameSink for Winners<'_, S> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.sink.span(span, codes);
        self.add_select(span.start, span, codes);
    }

    // The select track describes the first view.
    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        self.sink.view_span(view, origin, span, codes);
        if view == av::ViewId::FIRST {
            self.add_select(origin, span, codes);
        }
    }
}

fn opening_origin(info: av::FieldInfo) -> Option<(u16, u64)> {
    let cut = info.start_cut?;
    Some((cut.raster, info.start.checked_sub(cut.offset)?))
}

impl S32xLayers {
    /// VID2 digests of the unoccluded MD and MARS rasters, in that order.
    /// An incomplete field has no layer digests.
    #[must_use]
    pub fn layer_digests(&self) -> Option<[u64; 2]> {
        let info = self.info.filter(|info| info.complete)?;
        let digest = |source: av::SourceId| {
            let lines: Vec<_> = self
                .lines
                .iter()
                .filter(|line| line.source == SourceId(source as u32))
                .map(|line| av::SourceLine {
                    raster: line.raster,
                    origin: line.origin.edge,
                    first_span: line.spans.start,
                    span_count: line.spans.end - line.spans.start,
                })
                .collect();
            av::Field {
                info,
                source,
                lines: &lines,
                spans: &self.spans,
                codes: &self.codes,
                select: &[],
            }
            .digest()
        };
        Some([
            digest(av::SourceId::MegaDrive)?,
            digest(av::SourceId::MarsVdp)?,
        ])
    }

    fn publish(&mut self, info: av::FieldInfo, md: Source, mars: Source) {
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
                let start = s.start - line.origin.edge;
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

/// Run to the predicted MD field end on the 32X CD machine.
/// The boolean reports complete mux capture from the field's opening edge.
/// Starting from a mid-field cut delivers its suffix without a layer digest.
pub fn run_s32xcd_field<X: Exec>(
    sys: &mut System<S32xCd>,
    exec: &mut X,
    index: u64,
    recovery: &mut Slot<S32xCdMachine>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
) -> (RunOutcome<<X::Obs as Observer>::Reason>, bool)
where
    X::Obs: Rewind,
{
    let interval = sys.predict_field();
    play_s32xcd_field(
        sys,
        exec,
        interval,
        index,
        recovery,
        video,
        audio,
        layers,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn play_s32xcd_field<X: Exec>(
    sys: &mut System<S32xCd>,
    exec: &mut X,
    interval: Option<FieldInterval>,
    index: u64,
    recovery: &mut Slot<S32xCdMachine>,
    video: &mut impl av::FrameSink,
    audio: &mut impl av::AudioSink,
    layers: Option<&mut S32xLayers>,
    splits: &[Time],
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
        System::<S32xCd>::field_info,
        |sys, end, mut sink, mut layers| {
            let mut complete = interval.is_some_and(FieldInterval::starts_at_field_edge);
            for cut in splits.iter().copied().chain([end]) {
                let pair = layers.as_mut().map(|(md, mars)| {
                    (
                        &mut **md as &mut dyn av::FrameSink,
                        &mut **mars as &mut dyn av::FrameSink,
                    )
                });
                let (outcome, missing) =
                    sys.run_32xcd_video(exec, cut, recovery, &mut sink, audio, pair);
                if !matches!(outcome, RunOutcome::Reached(t) if t == cut) {
                    return (outcome, false);
                }
                complete &= missing.is_none();
            }
            (RunOutcome::Reached(end), complete)
        },
    )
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
        System::<top_core::S32xProfile<false, true, PEER>>::field_info,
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

    fn view_span(
        &mut self,
        view: av::ViewId,
        origin: u64,
        span: av::Span,
        codes: &[av::PixelCode],
    ) {
        self.0.view_span(view, origin, span, codes);
    }
}
type LayerSinks<'a> = Option<(&'a mut dyn av::FrameSink, &'a mut dyn av::FrameSink)>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn debug_field<const PEER: bool>(
    sys: &mut System<top_core::S32xProfile<false, true, PEER>>,
    phase: top_host_api::ExecutionPhase,
    debug: &mut crate::mars_debug::MarsDebugger<S32xMachine<false, true, PEER>>,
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
        System::<top_core::S32xProfile<false, true, PEER>>::field_info,
        |sys, end, mut sink, mut layers| {
            let mut complete = true;
            loop {
                // Search at most one raster line before checking for another stop.
                let next = Time::md(end.edge.min(sys.cut().edge.saturating_add(3420 * 3)));
                let pair = layers.as_mut().map(|(md, mars)| {
                    (
                        &mut **md as &mut dyn av::FrameSink,
                        &mut **mars as &mut dyn av::FrameSink,
                    )
                });
                debug.begin_cdl();
                debug.begin_dma(sys.cut(), phase, || sys.inspect_32x().vdp.queue);
                if phase == top_host_api::ExecutionPhase::Retained {
                    debug.begin_chains(sys.cut(), || sys.inspect_32x().vdp.queue);
                }
                let ceiling = debug.ceiling.get_or_insert_with(|| sys.slot());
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
                debug.commit_cdl(sys.cut().edge);
                debug.commit_dma(sys.cut());
                debug.commit_chains(sys.cut(), sys.cut(), None);
                debug.commit_trace(sys);
                if !matches!(out, RunOutcome::Reached(t) if t == next && next != end) {
                    return (out, complete);
                }
            }
        },
    )
}

#[allow(clippy::too_many_arguments)] // The armed entry uses the same sinks and recovery slot as Play.
pub(crate) fn debug_x32cd_field(
    sys: &mut System<S32xCd>,
    debug: &mut crate::mars_debug::MarsDebugger<S32xCdMachine, true>,
    interval: FieldInterval,
    index: u64,
    recovery: &mut Slot<S32xCdMachine>,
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
        System::<S32xCd>::field_info,
        |sys, end, mut sink, mut layers| {
            let mut complete = true;
            loop {
                let next = Time::md(
                    end.edge
                        .min(sys.next_md_tick().edge.saturating_add(3420 * 3)),
                );
                let pair = layers.as_mut().map(|(md, mars)| {
                    (
                        &mut **md as &mut dyn av::FrameSink,
                        &mut **mars as &mut dyn av::FrameSink,
                    )
                });
                let ceiling = debug.ceiling.get_or_insert_with(|| sys.slot());
                let (outcome, missing) = sys.run_stoppable_video(
                    &mut debug.exec,
                    next,
                    recovery,
                    ceiling,
                    &mut sink,
                    audio,
                    pair,
                );
                complete &= missing.is_none();
                if let Some(writers) = &mut debug.exec.obs.writers {
                    writers.retain();
                }
                debug.commit_trace(sys);
                if !matches!(outcome, RunOutcome::Reached(t) if t == next && next != end) {
                    return (outcome, complete);
                }
            }
        },
    )
}

fn deliver<R, C: Composition>(
    sys: &mut System<C>,
    interval: Option<FieldInterval>,
    index: u64,
    video: &mut impl av::FrameSink,
    layers: Option<&mut S32xLayers>,
    field_info: fn(&System<C>, u64, FieldInterval) -> av::FieldInfo,
    mut run: impl FnMut(&mut System<C>, Time, Relay<'_>, LayerSinks<'_>) -> (RunOutcome<R>, bool),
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
            line: opening_origin(field_info(sys, index, interval)),
        }
    });
    let mut winners = Winners {
        sink: video,
        select: &mut tap.select,
        line,
        end: interval.end,
    };
    let (outcome, complete) = run(sys, end, Relay(&mut winners), Some((&mut md, &mut mars)));
    if matches!(outcome,
        RunOutcome::Reached(t) | RunOutcome::Stopped { cut: t, .. } |
        RunOutcome::DeviceStopped { cut: t, .. } if t == end)
    {
        let mut info = field_info(sys, index, interval);
        info.complete &= complete;
        tap.publish(info, md, mars);
    } else if matches!(
        outcome,
        RunOutcome::Stopped { .. } | RunOutcome::DeviceStopped { .. }
    ) {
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

    mod batching;

    #[test]
    fn mux_and_relay_forward_views() {
        av::assert_forwards_views(|sink, produce| {
            let mut select = Vec::new();
            produce(&mut Winners {
                sink,
                select: &mut select,
                line: None,
                end: 10_000,
            });
            // The witness opens each line 48 ticks after its origin.
            assert_eq!(select.first().map(|run| run.start), Some(48));
        });
        av::assert_forwards_views(|sink, produce| produce(&mut Relay(sink)));
    }

    fn black_through_program(priority: bool, mars_colour: u16) -> Vec<u16> {
        let mut writer = Vec::new();
        for (addr, value) in [
            (0xa1_5100_u32, 1_u16), // enable the adapter, keep both SH CPUs held
            (0xc0_0004, 0x8104),
            (0xc0_0004, 0x8c81),
            (0xc0_0004, 0xc022),
            (0xc0_0004, 0),
            (0xc0_0000, 0), // MD CRAM[$11] = black
            (0xc0_0004, 0x8711),
            // Seed word $100 before autofill occupies the draw page in Play.
            // The line table fills only words $00 through $df.
            (0x84_0200, 0x0100),
            (0xa1_5184, 223),
            (0xa1_5186, 0),
            (0xa1_5188, 0x100), // every active row points to word $100
            (0xa1_5200, mars_colour | 0x8000),
            (0xa1_5202, mars_colour),
            (0xa1_518a, 1),
            (0xa1_5180, 1 | (u16::from(priority) << 7)),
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
        writer
    }

    fn black_through_cartridge() -> Box<[u8]> {
        let mut rom = vec![0; 0x200];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        // Run from work RAM while ADEN changes the cartridge window.
        for (i, w) in black_through_program(true, 0).into_iter().enumerate() {
            for op in [0x33fc, w, 0xff, u16::try_from(i * 2).unwrap()] {
                rom.extend(op.to_be_bytes());
            }
        }
        for op in [0x4ef9_u16, 0xff, 0] {
            rom.extend(op.to_be_bytes());
        }
        rom.into()
    }

    fn adapter_firmware() -> top_core::S32xFirmware {
        top_core::S32xFirmware {
            overlay: Box::new([0; 256]),
            master: Box::new([0; 2048]),
            slave: Box::new([0; 1024]),
        }
    }

    fn cd_system(
        priority: bool,
        mars_colour: u16,
        profile: top_core::S32xCdProfile,
    ) -> System<S32xCd> {
        use top_core::{
            Board, CD_BIOS_LEN, CdBios, CdBiosStatus, CdModel, CdRegion, MdOptions, S32xCdFirmware,
        };
        let mut bios = vec![0; CD_BIOS_LEN];
        bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 4, 0]);
        for (bytes, word) in bios[0x400..]
            .chunks_exact_mut(2)
            .zip(black_through_program(priority, mars_colour))
        {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        System::power_on_32xcd_disc_with_profile(
            Board::EARLY_NTSC,
            MdOptions::default(),
            profile,
            S32xCdFirmware {
                cd: CdBios::new(
                    bios.into(),
                    CdRegion::Usa,
                    CdModel::Model1,
                    CdBiosStatus::Candidate,
                )
                .unwrap(),
                adapter: adapter_firmware(),
            },
            Vec::new(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn cd_layer_fixture(priority: bool, mars_colour: u16) -> System<S32xCd> {
        let mut cd = cd_system(priority, mars_colour, top_core::S32xCdProfile::Exact);
        let mut exec = top_core::Inspect::trace(top_core::Silent, top_core::TableKind::Exact);
        let mut recovery = cd.slot();
        // The startup H32 to H40 write moves the original predicted cut.
        for _ in 0..3 {
            let interval = cd.predict_field().unwrap();
            if interval.starts_at_field_edge() {
                return cd;
            }
            let end = Time::md(interval.end);
            assert_eq!(
                cd.run_until(&mut exec, end, &mut recovery),
                RunOutcome::Reached(end)
            );
        }
        panic!("32X CD did not reach a settled field edge")
    }

    // The nonzero backdrop index is opaque under the single-source U-0333
    // producer rule. Both MARS dots are black, so assert the native winner.
    fn assert_black_through(f: &Field<'_>, priority: bool) {
        let mars_id = SourceId(av::SourceId::MarsVdp as u32);
        let line = |source| {
            f.lines
                .iter()
                .find(|l| l.source == source && l.raster == 100)
                .unwrap()
        };
        let mars = line(mars_id);
        assert_eq!(mars.origin, line(crate::MD_VIDEO).origin);
        let spans = &f.spans[mars.spans.start as usize..mars.spans.end as usize];
        assert_eq!(spans.len(), 1);
        let span = spans[0];
        assert_eq!(span.count, 320);
        let flags = (mars_id.0 << 24) | (u32::from(priority) * av::PixelCode::MARS_PRIORITY);
        assert_eq!(
            f.codes[span.first as usize..span.first as usize + 2],
            [
                av::PixelCode(flags),
                av::PixelCode(flags | av::PixelCode::MARS_THROUGH)
            ]
        );
        let pass = |t| {
            f.select
                .iter()
                .find(|r| {
                    r.raster == 100 && (u64::from(r.start)..u64::from(r.start + r.len)).contains(&t)
                })
                .unwrap()
                .pass
        };
        let expected = if priority {
            [mars_id, crate::MD_VIDEO]
        } else {
            [crate::MD_VIDEO, mars_id]
        };
        assert_eq!([pass(span.start), pass(span.start + span.period)], expected);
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
            assert!(a.codes.iter().all(|code| code.0 & 0xf000_0000 == 0));
            assert_eq!(a.codes, b.codes);
            assert_eq!(a.spans, b.spans);
            let host: &dyn LayerTap = &tap;
            let f = host.field().unwrap();
            assert!(f.codes.iter().all(|code| code.0 & 0xf000_0000 == 0));
            assert!(f.info.complete);
            assert_eq!(f.info.index, index);
            assert!(f.lines.iter().any(|l| l.source == crate::MD_VIDEO));
            assert!(f.lines.iter().any(|l| l.source == SourceId(3)));
            assert!(f.select.iter().any(|r| r.pass == crate::MD_VIDEO));
            assert!(f.select.iter().any(|r| r.pass == SourceId(3)));
            assert_black_through(&f, true);
        }
    }

    #[test]
    fn cd_field_delivers_unoccluded_layers_for_both_priorities() {
        let digests = [false, true].map(|priority| {
            let mut cd = cd_layer_fixture(priority, 0);
            let mut exec = top_core::Inspect::trace(top_core::Silent, top_core::TableKind::Exact);
            let mut recovery = cd.slot();
            let mut tap = S32xLayers::default();
            let end = Time::md(cd.predict_field().unwrap().end);
            let mut anchor = cd.slot();
            cd.save(&mut anchor).unwrap();
            let mut composite = Source::default();
            assert_eq!(
                run_s32xcd_field(
                    &mut cd,
                    &mut exec,
                    1,
                    &mut recovery,
                    &mut composite,
                    &mut (),
                    Some(&mut tap)
                ),
                (RunOutcome::Reached(end), true)
            );
            let field = tap.field().unwrap();
            assert_black_through(&field, priority);
            assert!(field.lines.iter().all(|l| matches!(l.source.0, 0 | 3)));
            let digests = tap.layer_digests().unwrap();
            cd.load(&mut anchor).unwrap();
            let mut untapped = Source::default();
            assert_eq!(
                run_s32xcd_field(
                    &mut cd,
                    &mut exec,
                    1,
                    &mut recovery,
                    &mut untapped,
                    &mut (),
                    None
                ),
                (RunOutcome::Reached(end), true)
            );
            assert_eq!(composite.spans, untapped.spans);
            assert_eq!(composite.codes, untapped.codes);
            digests
        });
        assert_eq!(digests[0][0], digests[1][0]);
        assert_ne!(digests[0][1], digests[1][1]);
    }

    #[derive(Default, Debug, Eq, PartialEq)]
    struct Audio {
        first: u64,
        frames: Vec<[i16; 2]>,
    }

    impl top_host_api::AudioSink for Audio {
        fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
            self.first = batch.first;
            self.frames.extend_from_slice(batch.frames);
        }
    }

    #[test]
    fn cd_views_reproject_one_field_and_preserve_audio() {
        use crate::{EffectJournal, NativeSession, S32xView};
        use top_host_api::{
            CoreSession, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, RunControl,
            VideoOut,
        };

        let run = |session: &mut NativeSession<S32xCd>| {
            let mut audio = Audio::default();
            let mut effects = EffectJournal::default();
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut effects,
            };
            assert_eq!(
                session.run_frame(
                    RunControl {
                        video: true,
                        audio: true,
                        audio_never_needed: false,
                        phase: ExecutionPhase::Retained,
                    },
                    &mut out,
                ),
                top_host_api::RunOutcome::FrameDone,
            );
            assert!(matches!(out.video, VideoOut::Software(_)));
            assert!(!audio.frames.is_empty());
            audio
        };
        let mut session = NativeSession::new_x32cd(cd_layer_fixture(true, 0x1f));
        let mut reference = NativeSession::new_x32cd(cd_layer_fixture(true, 0x1f));
        assert_eq!(run(&mut session), run(&mut reference));
        let cut = session.cut();
        let state = session.x32cd_state_hash().unwrap();
        let digests = session.digests().unwrap();
        let info = *session.frame().unwrap().field.unwrap();
        let composite = session.frame().unwrap().pixels.to_vec();
        let native = session.native_composite().unwrap().pixels.to_vec();
        assert!(session.layers().unwrap().field().unwrap().info.complete);
        let mut panes = Vec::new();
        for view in S32xView::ALL
            .into_iter()
            .skip(1)
            .chain([S32xView::Composite])
        {
            session
                .push_event(HostEvent {
                    at: Some(cut),
                    kind: HostEventKind::Option {
                        key: S32X_VIDEO_VIEW_KEY.into(),
                        value: view.key().into(),
                    },
                })
                .unwrap();
            let frame = session.frame().unwrap();
            assert_eq!(frame.field, Some(&info));
            match view {
                S32xView::MegaDrive | S32xView::Mars => {
                    panes.push((frame.pitch as usize, frame.pixels.to_vec()));
                }
                S32xView::SideBySide => {
                    let (pitch, md) = &panes[0];
                    let (_, mars) = &panes[1];
                    assert_eq!(frame.pitch as usize, 2 * pitch);
                    assert!(md != mars, "the native source panes must differ");
                    for ((pair, md), mars) in frame
                        .pixels
                        .chunks_exact(2 * pitch)
                        .zip(md.chunks_exact(*pitch))
                        .zip(mars.chunks_exact(*pitch))
                    {
                        assert!(pair.split_at(*pitch) == (md, mars), "side-by-side row");
                    }
                }
                S32xView::Composite => assert!(frame.pixels == composite, "retained composite"),
                S32xView::SideBySideComposite => unreachable!(),
            }
            assert_eq!(session.cut(), cut);
            assert_eq!(session.x32cd_state_hash().unwrap(), state);
            assert_eq!(session.digests(), Some(digests));
            assert!(
                session
                    .native_composite()
                    .unwrap()
                    .pixels
                    .iter()
                    .eq(&native)
            );
        }
        session.set_video_view(S32xView::Mars);
        assert_eq!(run(&mut session), run(&mut reference));
        assert_eq!(session.x32cd_state_hash(), reference.x32cd_state_hash());
    }

    #[test]
    fn cd_field_suffix_replays_after_a_mid_line_save_without_a_digest() {
        let mut cd = cd_layer_fixture(true, 0);
        let mut exec = top_core::Inspect::trace(top_core::Silent, top_core::TableKind::Exact);
        let mut recovery = cd.slot();
        let interval = cd.predict_field().unwrap();
        // A fractional drive cut inside the first full field of the NTSC fixture.
        let cut = Time::drive(380_001);
        let (mut prefix, mut md, mut mars) =
            (Source::default(), Source::default(), Source::default());
        assert_eq!(
            cd.run_32xcd_video(
                &mut exec,
                cut,
                &mut recovery,
                &mut prefix,
                &mut (),
                Some((&mut md, &mut mars)),
            )
            .0,
            RunOutcome::Reached(cut)
        );
        let md_cut = cd.next_md_tick().edge;
        assert!(interval.start < md_cut && md_cut < interval.end);
        for source in [&prefix, &md, &mars] {
            let (last, count) = *source.spans.last().unwrap();
            assert!(last.start + (count as u64 - 1) * last.period < md_cut);
        }
        let mut anchor = cd.slot();
        cd.save(&mut anchor).unwrap();
        let mut hashes = cd.hash_tools();
        let mut tap = S32xLayers::default();
        let mut suffix = |cd: &mut System<S32xCd>| {
            let mut composite = Source::default();
            assert_eq!(
                run_s32xcd_field(
                    cd,
                    &mut exec,
                    0,
                    &mut recovery,
                    &mut composite,
                    &mut (),
                    Some(&mut tap)
                ),
                (RunOutcome::Reached(Time::md(interval.end)), false)
            );
            assert!(!tap.field().unwrap().info.complete);
            assert_eq!(tap.layer_digests(), None);
            assert!(composite.spans.first().unwrap().0.start >= md_cut);
            let state = cd.state_hash(&mut hashes.0, &mut hashes.1).unwrap();
            (
                composite.spans,
                composite.codes,
                tap.lines.clone(),
                tap.spans.clone(),
                tap.codes.clone(),
                tap.select.clone(),
                state,
            )
        };
        let expected = suffix(&mut cd);
        cd.load(&mut anchor).unwrap();
        assert_eq!(suffix(&mut cd), expected);
    }
}
