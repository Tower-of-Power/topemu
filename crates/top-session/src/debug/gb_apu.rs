// SPDX-License-Identifier: MPL-2.0

use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    av::{FrameSink, GbApuSample, PcmBatch, PixelCode, Span, ViewId},
    gb::{ApuInspection, GbRetain},
};
use top_host_api::{
    AudioSink, GbApuEnvelope, GbApuMix, GbApuScope, GbApuSweep, GbApuView, GbApuVoice,
};

const SCOPE_SAMPLES: usize = 1_536;
const ALL_CHANNELS: u8 = 0x0f;

#[derive(Default)]
pub(crate) struct ApuMonitor {
    mix: GbApuMix,
    scope: Option<VecDeque<[u8; 4]>>,
    scope_next: u64,
    pending: Vec<GbApuSample>,
    filter: MonitorFilter,
}

pub(crate) fn voices(snapshot: ApuInspection) -> [GbApuVoice; 4] {
    core::array::from_fn(|index| {
        let channel = snapshot.channels[index];
        GbApuVoice {
            active: channel.active,
            dac_enabled: channel.dac_enabled,
            digital: channel.digital,
            length: channel.length,
            length_enabled: channel.length_enabled,
            frequency_register: channel.frequency_register,
            frequency_millihz: channel.frequency_millihz,
            note: (index != 3).then(|| nearest_note(channel.frequency_millihz)),
            envelope: channel.envelope.map(|env| GbApuEnvelope {
                initial_volume: env.initial_volume,
                volume: env.volume,
                increasing: env.increasing,
                pace: env.pace,
                remaining: env.remaining,
                locked: env.locked,
            }),
        }
    })
}

impl ApuMonitor {
    pub(crate) fn view(&self, snapshot: ApuInspection) -> GbApuView {
        let sweep = snapshot.sweep;
        GbApuView {
            powered: snapshot.powered,
            next_step: snapshot.next_step,
            voices: voices(snapshot),
            sweep: GbApuSweep {
                enabled: sweep.enabled,
                decreasing: sweep.decreasing,
                shift: sweep.shift,
                pace: sweep.pace,
                remaining: sweep.remaining,
                shadow: sweep.shadow,
            },
            wave_ram: snapshot.wave_ram,
            wave_position: snapshot.wave_position,
            wave_level: snapshot.wave_level,
            mix: self.mix,
            scope: self.scope.as_ref().map(|samples| GbApuScope {
                first: self.scope_next - u64::try_from(samples.len()).unwrap_or(0),
                samples: samples.iter().copied().collect(),
            }),
        }
    }

    pub(crate) fn set_mix(&mut self, mix: GbApuMix) {
        if self.mix.audible_mask() != mix.audible_mask() {
            self.filter = MonitorFilter::default();
        }
        self.mix = mix;
    }

    pub(crate) fn set_scope(&mut self, enabled: bool) {
        if enabled {
            self.scope.get_or_insert_with(VecDeque::new);
        } else {
            self.scope = None;
            self.scope_next = 0;
        }
    }

    #[must_use]
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn capture(&mut self, observe: bool) -> Option<&mut Vec<GbApuSample>> {
        (observe && (self.scope.is_some() || self.mix.audible_mask() != ALL_CHANNELS))
            .then_some(&mut self.pending)
    }

    pub(crate) fn retain_scope(&mut self, from: usize) {
        if let Some(scope) = &mut self.scope {
            for sample in self.pending.iter().skip(from) {
                if sample.index != self.scope_next {
                    scope.clear();
                }
                if scope.len() == SCOPE_SAMPLES {
                    scope.pop_front();
                }
                scope.push_back(sample.digital);
                self.scope_next = sample.index + 1;
            }
        }
    }

    pub(crate) fn frame_done(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn timeline_changed(&mut self) {
        self.frame_done();
        if let Some(scope) = &mut self.scope {
            scope.clear();
        }
        self.scope_next = 0;
        self.filter = MonitorFilter::default();
    }

    pub(crate) fn audio_sink<'a>(&'a mut self, out: &'a mut dyn AudioSink) -> impl AudioSink + 'a {
        MonitorSink { monitor: self, out }
    }
}

/// Nearest semitone in 12-tone equal temperament with A4 = 440 Hz.
/// Boundaries are the geometric midpoints between C4 through C5, in mHz.
fn nearest_note(mut millihz: u32) -> u8 {
    const C4: u32 = 261_626;
    const BOUNDARIES: [u32; 12] = [
        269_292, 285_305, 302_270, 320_244, 339_286, 359_461, 380_836, 403_482, 427_474, 452_893,
        479_823, 508_355,
    ];
    // The APU tone numerator is nonzero and the slowest programmed rate is 32 Hz.
    let mut octave_c = 60u8;
    while millihz < C4 {
        millihz *= 2;
        octave_c -= 12;
    }
    while millihz >= 2 * C4 {
        millihz /= 2;
        octave_c += 12;
    }
    octave_c + u8::try_from(BOUNDARIES.partition_point(|&limit| millihz >= limit)).unwrap_or(0)
}

/// Forward canonical output and stage optional stems with the same rollback mark.
pub(crate) struct ApuTap<'a, S> {
    sink: &'a mut S,
    samples: Option<&'a mut Vec<GbApuSample>>,
}

impl<'a, S> ApuTap<'a, S> {
    pub(crate) const fn new(sink: &'a mut S, samples: Option<&'a mut Vec<GbApuSample>>) -> Self {
        Self { sink, samples }
    }
}

impl<S: FrameSink> FrameSink for ApuTap<'_, S> {
    fn wants_palette(&self) -> bool {
        self.sink.wants_palette()
    }

    fn palette_span(&mut self, codes: &[PixelCode]) {
        self.sink.palette_span(codes);
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.sink.span(span, codes);
    }

    fn view_span(&mut self, view: ViewId, origin: u64, span: Span, codes: &[PixelCode]) {
        self.sink.view_span(view, origin, span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.sink.pcm(batch);
    }

    fn wants_gb_apu_samples(&self) -> bool {
        self.samples.is_some()
    }

    fn gb_apu_sample(&mut self, sample: GbApuSample) {
        if let Some(samples) = &mut self.samples {
            samples.push(sample);
        }
    }
}

impl<S: GbRetain> GbRetain for ApuTap<'_, S> {
    type Mark = (S::Mark, usize);

    fn mark(&self) -> Self::Mark {
        (
            self.sink.mark(),
            self.samples.as_deref().map_or(0, Vec::len),
        )
    }

    fn resume(&mut self, (mark, sample_count): Self::Mark) {
        self.sink.resume(mark);
        if let Some(samples) = &mut self.samples {
            samples.truncate(sample_count);
        }
    }
}

struct MonitorSink<'a> {
    monitor: &'a mut ApuMonitor,
    out: &'a mut dyn AudioSink,
}

impl AudioSink for MonitorSink<'_> {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        let mask = self.monitor.mix.audible_mask();
        if mask == ALL_CHANNELS {
            self.out.push(batch);
            return;
        }

        let mut samples = self.monitor.pending.iter().peekable();
        let frames: Vec<_> = (batch.first..)
            .zip(batch.frames)
            .map(|(index, _)| {
                while samples.peek().is_some_and(|sample| sample.index < index) {
                    samples.next();
                }
                if let Some(sample) = samples.next_if(|sample| sample.index == index) {
                    self.monitor.filter.sample(sample, mask)
                } else {
                    // A prefix produced before stem capture cannot be remixed.
                    [0; 2]
                }
            })
            .collect();
        self.out.push(top_host_api::PcmBatch {
            frames: &frames,
            ..batch
        });
    }
}

#[derive(Default)]
struct MonitorFilter {
    charge: [i64; 2],
    next: Option<u64>,
}

impl MonitorFilter {
    fn sample(&mut self, sample: &GbApuSample, mask: u8) -> [i16; 2] {
        // Same Q24 pole at 48 kHz as the canonical Game Boy mixer.
        const POLE_SCALE: i64 = 1 << 24;
        const POLE: i64 = 16_715_755;
        const FRACTION: i64 = 1 << 16;
        if self.next != Some(sample.index) {
            self.charge = [0; 2];
        }
        self.next = Some(sample.index + 1);
        if !sample.connected {
            return [0; 2];
        }
        core::array::from_fn(|side| {
            let input: i64 = sample
                .input
                .iter()
                .enumerate()
                .filter(|&(index, _)| mask & (1 << index) != 0)
                .map(|(_, stem)| stem[side])
                .sum();
            let filtered = input - self.charge[side];
            self.charge[side] = input - (filtered * POLE + POLE_SCALE / 2).div_euclid(POLE_SCALE);
            let pcm = (filtered + FRACTION / 2).div_euclid(FRACTION);
            i16::try_from(pcm.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ApuTap;
    use top_core::av::assert_forwards_views;

    #[test]
    fn the_tap_forwards_views() {
        assert_forwards_views(|sink, produce| produce(&mut ApuTap::new(sink, None)));
    }
}
