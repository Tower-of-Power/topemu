// SPDX-License-Identifier: MPL-2.0
//! Machines that show more than one picture at a time (ADR-0063 §2).
//!
//! A view is an index in the producer's call and the order of a [`FrameSet`]
//! afterwards. Fields, lines and spans do not know about it, so a machine
//! with one view neither calls [`FrameSink::view_span`] nor builds a set.

use top_state::{Pod, Put, Xxh64};

use super::{
    Field, FieldInfo, FieldPrefix, FieldWriter, FrameSink, PixelCode, Retain, SourceId, Span,
};

/// One picture of a frame. The number never changes its meaning, because
/// digests hold it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ViewId(pub u8);

impl ViewId {
    /// The view that a sink without views keeps.
    pub const FIRST: Self = Self(0);
    pub const LEFT: Self = Self(0);
    pub const RIGHT: Self = Self(1);
}

/// The views a machine delivers. Constant for a composition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ViewSet {
    #[default]
    Single,
    /// View 0 is the left eye and view 1 the right eye.
    StereoPair,
}

impl ViewSet {
    #[must_use]
    pub const fn count(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::StereoPair => 2,
        }
    }
}

/// One [`FieldWriter`] per view. A call without a view goes to the first.
/// A view outside the set marks the whole frame incomplete.
pub struct ViewWriter<'a, const N: usize> {
    views: [FieldWriter<'a>; N],
}

impl<'a, const N: usize> ViewWriter<'a, N> {
    #[must_use]
    pub const fn new(views: [FieldWriter<'a>; N]) -> Self {
        const { assert!(N >= 1 && N <= 255) };
        Self { views }
    }

    /// The fields of the frame in view order. They share one information
    /// record, which is complete only if every view is.
    #[must_use]
    pub fn finish(self, info: FieldInfo, source: SourceId) -> [Field<'a>; N] {
        let complete = info.complete && self.views.iter().all(|view| view.complete);
        self.views.map(|view| Field {
            source,
            ..view.finish(FieldInfo { complete, ..info })
        })
    }
}

impl<const N: usize> FrameSink for ViewWriter<'_, N> {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.views[0].span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        self.views[0].raster_span(origin, span, codes);
    }

    fn positioned_groups(
        &mut self,
        x: u16,
        first: Span,
        step: u64,
        group: u16,
        codes: &[PixelCode],
    ) {
        self.views[0].positioned_groups(x, first, step, group, codes);
    }

    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        match self.views.get_mut(usize::from(view.0)) {
            Some(view) => view.raster_span(origin, span, codes),
            None => self.views[0].complete = false,
        }
    }
}

impl<const N: usize> Retain for ViewWriter<'_, N> {
    type Mark = [FieldPrefix; N];

    fn mark(&self) -> Self::Mark {
        self.views.each_ref().map(FieldWriter::prefix)
    }

    fn resume(&mut self, mark: Self::Mark) {
        for (view, mark) in self.views.iter_mut().zip(mark) {
            view.resume(mark);
        }
    }
}

/// One frame of several views: one record, one source, and one field per view.
/// The index in `views` is the [`ViewId`], as [`ViewWriter::finish`] returns
/// them.
pub struct FrameSet<'a> {
    pub info: FieldInfo,
    pub source: SourceId,
    pub views: &'a [Field<'a>],
}

impl<'a> FrameSet<'a> {
    /// The set of the fields that [`ViewWriter::finish`] returned.
    #[must_use]
    pub fn new(views: &'a [Field<'a>]) -> Option<Self> {
        let first = views.first()?;
        Some(Self {
            info: first.info,
            source: first.source,
            views,
        })
    }

    /// The `VMV1` digest of ADR-0063 §2.3. `None` for fewer than two views,
    /// and for a set with a missing, incomplete or foreign view.
    #[must_use]
    pub fn digest(&self) -> Option<u64> {
        if self.views.len() < 2 {
            return None;
        }
        let mut h = Xxh64::new(0);
        h.put(b"VMV1");
        u8::try_from(self.views.len()).ok()?.put(&mut h);
        for (view, field) in (0_u8..).zip(self.views) {
            if field.info != self.info || field.source != self.source {
                return None;
            }
            // Span starts are relative to their line, so the field's own
            // stream does not show when this view was lit.
            let at = field.lines.first()?.origin.checked_sub(self.info.start)?;
            view.put(&mut h);
            at.put(&mut h);
            if field.is_wide() {
                field.write_video::<true>(&mut h).ok()?;
            } else {
                field.write_video::<false>(&mut h).ok()?;
            }
        }
        Some(h.finish())
    }
}

/// Panics unless `through` carries a two-view frame unchanged. It receives a
/// sink and a producer, and must run the producer on its wrapper around the
/// sink. Every sink that forwards to another one has a test that calls this
/// (`tools/arch_lint.py`, `single_view_sinks`).
#[doc(hidden)]
pub fn assert_forwards_views(through: impl Fn(&mut ViewWriter<'_, 2>, fn(&mut dyn FrameSink))) {
    use super::{Aperture, Parity, SourceLine, SourceSpan, VideoStandard};

    const ROWS: usize = 3;
    fn digest(run: impl Fn(&mut ViewWriter<'_, 2>)) -> Option<u64> {
        let mut lines = [[SourceLine::default(); ROWS]; 2];
        let mut spans = [[SourceSpan::default(); 2 * ROWS]; 2];
        let mut codes = [[PixelCode(0); 8 * ROWS]; 2];
        let ([l0, l1], [s0, s1], [c0, c1]) = (lines.each_mut(), spans.each_mut(), codes.each_mut());
        let mut sink =
            ViewWriter::new([FieldWriter::new(l0, s0, c0), FieldWriter::new(l1, s1, c1)]);
        run(&mut sink);
        let info = FieldInfo {
            index: 0,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: 0,
            end: 10_000,
            parity: Parity::Progressive,
            aligned: true,
            start_cut: None,
        };
        let fields = sink.finish(info, SourceId::MegaDrive);
        FrameSet::new(&fields).and_then(|set| set.digest())
    }
    fn produce(sink: &mut dyn FrameSink) {
        for raster in 0..3_u16 {
            for view in [ViewId::LEFT, ViewId::RIGHT] {
                // The line opens after its first pixel, so that a sink which
                // loses the origin is found.
                let origin = 100 + 1_000 * u64::from(raster) + 500 * u64::from(view.0);
                let code = PixelCode(u32::from(raster) * 2 + u32::from(view.0) + 1);
                for start in [origin + 48, origin + 80] {
                    let span = Span {
                        raster,
                        start,
                        period: 4,
                    };
                    sink.view_span(view, origin, span, &[code; 4]);
                }
            }
        }
    }
    let direct = digest(|sink| produce(sink));
    assert!(direct.is_some(), "the witness frame is complete");
    let forwarded = digest(|sink| through(sink, produce));
    assert_eq!(forwarded, direct, "the sink dropped or changed a view");
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::super::{Aperture, AvSink, Parity, SourceLine, SourceSpan, VideoStandard};
    use super::*;

    const INFO: FieldInfo = FieldInfo {
        index: 7,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start: 1_000,
        end: 400_000,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
    };

    /// View, row, origin, codes. The period is 1 and the span opens the row,
    /// as a column-scanned display delivers it.
    type Row = (u8, u16, u64, [u32; 3]);

    const LEFT: [Row; 2] = [(0, 0, 5_000, [1, 2, 3]), (0, 1, 5_000, [4, 5, 6])];
    const RIGHT: [Row; 2] = [(1, 0, 9_000, [7, 8, 9]), (1, 1, 9_000, [10, 11, 12])];

    struct Arenas([(Vec<SourceLine>, Vec<SourceSpan>, Vec<PixelCode>); 2]);

    impl Arenas {
        fn new(lines: usize) -> Self {
            Self(core::array::from_fn(|_| {
                (
                    vec![SourceLine::default(); lines],
                    vec![SourceSpan::default(); 8],
                    vec![PixelCode(0); 32],
                )
            }))
        }

        fn writer(&mut self) -> ViewWriter<'_, 2> {
            ViewWriter::new(
                self.0
                    .each_mut()
                    .map(|(lines, spans, codes)| FieldWriter::new(lines, spans, codes)),
            )
        }
    }

    fn send(sink: &mut dyn FrameSink, rows: &[Row]) {
        for &(view, raster, origin, codes) in rows {
            let span = Span {
                raster,
                start: origin,
                period: 1,
            };
            sink.view_span(ViewId(view), origin, span, &codes.map(PixelCode));
        }
    }

    fn digest_with(info: FieldInfo, lines: usize, rows: &[Row]) -> Option<u64> {
        let mut arenas = Arenas::new(lines);
        let mut writer = arenas.writer();
        send(&mut writer, rows);
        let fields = writer.finish(info, SourceId::MegaDrive);
        FrameSet::new(&fields)?.digest()
    }

    fn digest(rows: &[Row]) -> Option<u64> {
        digest_with(INFO, 4, rows)
    }

    #[test]
    fn single_view_types_keep_their_size() {
        assert_eq!(size_of::<Span>(), 24);
        assert_eq!(size_of::<SourceSpan>(), 24);
        assert_eq!(size_of::<SourceLine>(), 24);
        assert_eq!(size_of::<FieldInfo>(), 64);
        assert_eq!(size_of::<FieldPrefix>(), 32);
    }

    #[test]
    fn interleaved_views_equal_one_view_after_the_other() {
        let whole = digest(&[LEFT[0], LEFT[1], RIGHT[0], RIGHT[1]]);
        assert!(whole.is_some());
        assert_eq!(digest(&[LEFT[0], RIGHT[0], LEFT[1], RIGHT[1]]), whole);
        assert_eq!(digest(&[RIGHT[0], RIGHT[1], LEFT[0], LEFT[1]]), whole);
    }

    #[test]
    fn the_digest_names_the_eye_and_its_window() {
        let rows = [LEFT[0], LEFT[1], RIGHT[0], RIGHT[1]];
        let whole = digest(&rows);
        let swapped = rows.map(|(view, raster, origin, codes)| (1 - view, raster, origin, codes));
        assert_ne!(digest(&swapped), whole);
        for eye in [0, 1] {
            let moved = rows.map(|(view, raster, origin, codes)| {
                (view, raster, origin + u64::from(view == eye), codes)
            });
            let moved = digest(&moved);
            assert!(moved.is_some());
            assert_ne!(moved, whole);
        }
    }

    #[test]
    fn the_stream_is_the_documented_one() {
        let mut expected = Xxh64::new(0);
        expected.put(b"VMV1");
        expected.put(&[2]);
        for (view, at, codes) in [(0_u8, 4_000_u64, [1_u32, 2, 3]), (1, 8_000, [7, 8, 9])] {
            expected.put(&[view]);
            expected.put(&at.to_be_bytes());
            expected.put(b"VID2");
            // Progressive, aligned, one line of the source: raster 0, one span.
            expected.put(&[0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1]);
            expected.put(&[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 3]);
            for code in codes {
                expected.put(&code.to_be_bytes());
            }
            expected.put(&[0; 4]);
        }
        assert_eq!(digest(&[LEFT[0], RIGHT[0]]), Some(expected.finish()));
    }

    #[test]
    fn a_wide_view_uses_the_wide_stream_alone() {
        let start = 1_u64 << 33;
        let stream = |wide: bool| {
            let mut arenas = Arenas::new(4);
            let mut writer = arenas.writer();
            send(&mut writer, &[LEFT[0], RIGHT[0]]);
            if wide {
                let span = Span {
                    raster: 0,
                    start,
                    period: 1,
                };
                writer.view_span(ViewId::RIGHT, 9_000, span, &[PixelCode(1)]);
            }
            let fields = writer.finish(INFO, SourceId::MegaDrive);
            let mut expected = Xxh64::new(0);
            expected.put(b"VMV1");
            expected.put(&[2, 0]);
            expected.put(&4_000_u64.to_be_bytes());
            assert!(fields[0].write_vid2(&mut expected).is_some());
            expected.put(&[1]);
            expected.put(&8_000_u64.to_be_bytes());
            let right = if wide {
                assert!(fields[1].write_vid2(&mut Xxh64::new(0)).is_none());
                fields[1].write_video::<true>(&mut expected)
            } else {
                fields[1].write_video::<false>(&mut expected)
            };
            assert!(right.is_ok());
            (
                FrameSet::new(&fields).unwrap().digest(),
                Some(expected.finish()),
            )
        };
        for wide in [false, true] {
            let (actual, expected) = stream(wide);
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn a_set_without_every_whole_view_has_no_digest() {
        // One view only, in a two-view set.
        assert_eq!(digest(&LEFT), None);
        // The arena of the right eye is too short for its second row.
        let rows = [LEFT[0], RIGHT[0], RIGHT[1]];
        assert!(digest(&rows).is_some());
        assert_eq!(digest_with(INFO, 1, &rows), None);
        let partial = FieldInfo {
            complete: false,
            ..INFO
        };
        assert_eq!(digest_with(partial, 4, &rows), None);
        // A view the set does not have.
        assert_eq!(digest(&[LEFT[0], RIGHT[0], (2, 0, 9_500, [1; 3])]), None);
        // A window before the frame.
        assert_eq!(digest(&[(0, 0, 999, [1; 3]), RIGHT[0]]), None);

        let mut arenas = Arenas::new(4);
        let mut writer = arenas.writer();
        send(&mut writer, &[LEFT[0], RIGHT[0]]);
        let mut fields = writer.finish(INFO, SourceId::MegaDrive);
        assert!(FrameSet::new(&[]).is_none());
        assert_eq!(FrameSet::new(&fields[..1]).unwrap().digest(), None);
        fields[1].source = SourceId::MasterSystem;
        assert_eq!(FrameSet::new(&fields).unwrap().digest(), None);
        fields[1].source = SourceId::MegaDrive;
        fields[1].info.index += 1;
        assert_eq!(FrameSet::new(&fields).unwrap().digest(), None);
    }

    #[test]
    fn a_stop_between_or_inside_the_eyes_changes_nothing() {
        let rows = [LEFT[0], LEFT[1], RIGHT[0], RIGHT[1]];
        let straight = digest(&rows);
        for cut in 0..=rows.len() {
            for used in cut..=rows.len() {
                let mut arenas = Arenas::new(4);
                let mark = {
                    let mut writer = arenas.writer();
                    send(&mut writer, &rows[..cut]);
                    let mark = writer.mark();
                    // The part that the stop discards.
                    send(&mut writer, &rows[cut..used]);
                    mark
                };
                let mut writer = arenas.writer();
                writer.resume(mark);
                send(&mut writer, &rows[cut..]);
                let fields = writer.finish(INFO, SourceId::MegaDrive);
                assert_eq!(FrameSet::new(&fields).unwrap().digest(), straight);
            }
        }
    }

    #[test]
    fn a_sink_without_views_keeps_the_first() {
        let rows = [LEFT[0], RIGHT[0], LEFT[1], RIGHT[1]];
        let mut plain = Arenas::new(4);
        let [(lines, spans, codes), _] = &mut plain.0;
        let mut writer = FieldWriter::new(lines, spans, codes);
        send(&mut writer, &rows);
        let mut pair = Arenas::new(4);
        let mut views = pair.writer();
        send(&mut views, &rows);
        let [left, _] = views.finish(INFO, SourceId::MegaDrive);
        let plain = writer.finish(INFO);
        assert!(plain.digest().is_some());
        assert_eq!(plain.digest(), left.digest());
    }

    #[test]
    fn a_call_without_a_view_goes_to_the_first() {
        let mut arenas = Arenas::new(4);
        let mut writer = arenas.writer();
        for &(_, raster, start, codes) in &LEFT {
            let span = Span {
                raster,
                start,
                period: 1,
            };
            writer.span(span, &codes.map(PixelCode));
        }
        send(&mut writer, &RIGHT);
        let fields = writer.finish(INFO, SourceId::MegaDrive);
        assert_eq!(
            FrameSet::new(&fields).unwrap().digest(),
            digest(&[LEFT[0], LEFT[1], RIGHT[0], RIGHT[1]])
        );
    }

    #[test]
    fn view_counts() {
        assert_eq!(ViewSet::default().count(), 1);
        assert_eq!(ViewSet::StereoPair.count(), 2);
    }

    #[test]
    fn av_sink_forwards_views() {
        assert_forwards_views(|video, produce| {
            produce(&mut AvSink {
                video,
                audio: &mut (),
            });
        });
        // Through a sink that is itself behind a trait object.
        assert_forwards_views(|video, produce| {
            let video: &mut dyn FrameSink = video;
            produce(&mut AvSink {
                video,
                audio: &mut (),
            });
        });
    }

    #[test]
    #[should_panic(expected = "dropped or changed a view")]
    fn the_witness_sees_a_dropped_view() {
        struct Drops<'a, 'b>(&'a mut ViewWriter<'b, 2>);
        impl FrameSink for Drops<'_, '_> {
            fn span(&mut self, span: Span, codes: &[PixelCode]) {
                self.0.span(span, codes);
            }
        }
        assert_forwards_views(|video, produce| produce(&mut Drops(video)));
    }
}
