// SPDX-License-Identifier: MPL-2.0
//! Canonical progressive raster and time-integrated mono PCM.

use top_audio::{PsgAyMix, RATE};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, SourceId, Span,
    VideoStandard,
};
use top_time::Time;
use top_vdp::{
    sms::pixel_code,
    ti::{ACTIVE_LINES, Event, PICTURE_DOTS},
};

use crate::{DOT_TICKS, FIELD_TICKS, LINE_TICKS, MAX_CUT, Machine, TICKS_PER_SECOND};

impl Machine {
    pub(crate) fn dot(&mut self, at: u64, sink: &mut impl FrameSink) {
        self.video
            .advance_through(at, |Event::Video(dot)| {
                if sink.wants_pixels() {
                    sink.raster_span(
                        dot.tick - u64::from(dot.x) * DOT_TICKS,
                        Span {
                            raster: dot.line,
                            start: dot.tick,
                            period: DOT_TICKS,
                        },
                        &[pixel_code(dot.signal)],
                    );
                }
            })
            .expect("ordered, bounded dot");
    }

    /// Hold the preceding level up to each chip edge, write or PCM sample.
    /// The sample on a write tick belongs to the interval before the write.
    pub(crate) fn sound_through(&mut self, tick: u64, sink: &mut impl FrameSink) {
        loop {
            let at = self.mixer.at();
            let sample = self.mixer.next_tick(TICKS_PER_SECOND);
            if sample == at {
                sink.pcm(PcmBatch {
                    first: self.mixer.index(),
                    rate: RATE,
                    frames: &[self.mixer.sample(TICKS_PER_SECOND)],
                });
            } else if at == tick {
                break;
            } else {
                let elapsed = (tick.min(sample) - at).min(self.sound.ticks_until_input());
                let levels = PsgAyMix::PSG_ONLY.levels(self.sound.output_milli(), 0);
                self.mixer.hold_until(at + elapsed, levels);
                self.sound.advance_master_ticks(elapsed);
            }
        }
    }
}

/// A full field, or the remaining part when capture begins inside one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldTarget {
    pub target: Time,
    start: u64,
}

impl FieldTarget {
    pub(crate) fn next(start: u64) -> Option<Self> {
        let end = (start / FIELD_TICKS + 1) * FIELD_TICKS;
        (end <= MAX_CUT).then_some(Self {
            target: Time::md(end),
            start,
        })
    }

    pub(crate) fn finish(self, writer: FieldWriter<'_>) -> Field<'_> {
        let into = self.start % FIELD_TICKS;
        let aligned = into == 0;
        let mut field = writer.finish(FieldInfo {
            index: self.start / FIELD_TICKS,
            complete: aligned,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start: self.start,
            end: self.target.edge,
            parity: Parity::Progressive,
            aligned,
            start_cut: (!aligned).then(|| FieldCut {
                raster: u16::try_from(into / LINE_TICKS).expect("NTSC raster"),
                offset: into % LINE_TICKS,
                line_ticks: LINE_TICKS,
            }),
        });
        field.source = SourceId::DiscreteTiVdp;
        field.info.complete &= field.lines.len() == usize::from(ACTIVE_LINES)
            && field.lines.iter().zip(0..).all(|(line, raster)| {
                line.raster == raster
                    && line.origin == self.start + u64::from(raster) * LINE_TICKS
                    && line.span_count == 1
                    && field
                        .spans
                        .get(line.first_span as usize)
                        .is_some_and(|span| {
                            (span.start, span.period, span.count) == (0, DOT_TICKS, PICTURE_DOTS)
                        })
            });
        field
    }
}
