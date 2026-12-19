// SPDX-License-Identifier: MPL-2.0
pub mod editor;
pub mod neogeo_soundtrack;
mod resampler;
mod ring;
mod volume;
pub use volume::{AudioFamily, MasterVolume};
use volume::{GainRamp, output_sample};

use std::{
    io,
    num::NonZeroU32,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use top_host_api::{AudioSink, PcmBatch, Ratio};

use resampler::Resampler;
use ring::{DRAINING, PLAYING, PRIMING, QUIET, Ring};

pub type StereoFrame = [i16; 2];

/// Owns the consumer endpoint. Hardware adapters can move it to their
/// callback during `start`; the core thread never waits for a pull.
/// `poll` is for devices driven by runtime time and must return promptly.
pub trait AudioDevice {
    fn sample_rate(&self) -> NonZeroU32;
    fn start(&mut self, output: AudioOutput);
    fn poll(&mut self, _now: Duration) {}
}

/// Virtual device with a nominal stereo rate and optional signed clock error.
pub struct NullAudioDevice {
    rate: NonZeroU32,
    clock_scale: u32,
    output: Option<AudioOutput>,
    last: Option<Duration>,
    remainder: u128,
    pending_frames: u128,
}

impl Default for NullAudioDevice {
    fn default() -> Self {
        Self::new(NonZeroU32::new(48_000).unwrap(), 0)
    }
}

impl NullAudioDevice {
    /// Clock error in parts per million. The physical clock must be positive.
    ///
    /// # Panics
    /// Panics if the error is at or below -1,000,000 ppm.
    #[must_use]
    pub fn new(rate: NonZeroU32, error_ppm: i32) -> Self {
        let clock_scale = u32::try_from(1_000_000 + i64::from(error_ppm))
            .ok()
            .filter(|&scale| scale > 0)
            .expect("positive device clock");
        Self {
            rate,
            clock_scale,
            output: None,
            last: None,
            remainder: 0,
            pending_frames: 0,
        }
    }

    pub(crate) fn advance(&mut self, now: Duration, mut observe: impl FnMut(&[StereoFrame])) {
        // Split seconds out to keep the nanosecond multiplication in u128
        // even at the largest Duration and nominal rate.
        const TICKS_PER_FRAME: u128 = 1_000_000_000 * 1_000_000;
        let Some(last) = self.last.replace(now) else {
            return;
        };
        let Some(output) = self.output.as_mut() else {
            return;
        };
        let elapsed = now.saturating_sub(last);
        let clock_rate = u128::from(self.rate.get()) * u128::from(self.clock_scale);
        let whole = u128::from(elapsed.as_secs()) * clock_rate;
        let ticks = (whole % 1_000_000) * 1_000_000_000
            + u128::from(elapsed.subsec_nanos()) * clock_rate
            + self.remainder;
        self.remainder = ticks % TICKS_PER_FRAME;
        let frames = whole / 1_000_000 + ticks / TICKS_PER_FRAME + self.pending_frames;
        let mut buffer = [[0; 2]; 256];
        let quantum = buffer.len() as u128;
        self.pending_frames = frames % quantum;
        let mut callbacks = frames / quantum;
        while callbacks > 0 {
            output.pull(&mut buffer);
            observe(&buffer);
            callbacks -= 1;
        }
    }
}

impl AudioDevice for NullAudioDevice {
    fn sample_rate(&self) -> NonZeroU32 {
        self.rate
    }

    fn start(&mut self, output: AudioOutput) {
        self.output = Some(output);
        self.last = None;
        self.remainder = 0;
        self.pending_frames = 0;
    }

    fn poll(&mut self, now: Duration) {
        self.advance(now, |_| {});
    }
}

/// Single consumer of the runtime PCM queue. A device calls `pull` at its
/// playback boundary and uses the returned buffer for that callback.
/// A pull racing a discontinuity is silenced if the epoch changes before
/// the pull completes. Device adapters must also discard any extra queues
/// they keep beyond this pull boundary.
pub struct AudioOutput {
    ring: Arc<Ring>,
    gate: u64,
    last: StereoFrame,
    fade_left: u32,
    fade_frames: u32,
    gain: GainRamp,
    family: AudioFamily,
}

impl AudioOutput {
    fn new(ring: Arc<Ring>, rate: NonZeroU32, volume: MasterVolume, family: AudioFamily) -> Self {
        ring.volume.store(volume.packed(), Relaxed);
        let ramp_frames = rate.get().div_ceil(200);
        Self {
            ring,
            gate: QUIET,
            last: [0; 2],
            fade_left: 0,
            fade_frames: ramp_frames,
            gain: GainRamp::new(volume.gain(family), ramp_frames),
            family,
        }
    }

    /// Skip PCM already queued by the producer and clear underrun history.
    /// Device adapters must also discard their own buffered audio.
    pub fn discard_pending(&mut self) {
        self.ring.discard_pending();
        self.last = [0; 2];
        self.fade_left = 0;
    }

    /// Fill a device buffer with PCM, fading to silence on a shortage.
    /// No allocations, locks or waits are needed by the callback.
    pub fn pull(&mut self, output: &mut [StereoFrame]) {
        let gate = self.ring.gate();
        let playing = matches!(Ring::mode(gate), PLAYING | DRAINING);
        if gate != self.gate {
            self.last = [0; 2];
            self.fade_left = 0;
            self.gate = gate;
        }
        let count = if playing {
            self.ring.pop(gate, output)
        } else {
            0
        };
        if Ring::epoch(self.ring.gate()) != Ring::epoch(gate) {
            output.fill([0; 2]);
            self.last = [0; 2];
            self.fade_left = 0;
            return;
        }
        if let Some(&last) = output[..count].last() {
            self.last = last;
            self.fade_left = self.fade_frames;
        }
        if Ring::mode(self.ring.gate()) == PLAYING && count < output.len() {
            self.ring.underruns.fetch_add(1, Relaxed);
            // Fade the last real sample across a device shortage. Keep
            // pulling on the next callback so playback can recover.
            for frame in &mut output[count..] {
                *frame = self
                    .last
                    .map(|sample| fade_sample(sample, self.fade_left, self.fade_frames));
                self.fade_left = self.fade_left.saturating_sub(1);
            }
        } else {
            output[count..].fill([0; 2]);
        }
        let volume = MasterVolume::unpacked(self.ring.volume.load(Relaxed));
        self.gain.target(volume.gain(self.family));
        for frame in output.iter_mut() {
            let gain = self.gain.next();
            *frame = frame.map(|sample| output_sample(sample, gain));
        }
        // A producer can also invalidate the buffer during the fade or fill.
        if Ring::epoch(self.ring.gate()) != Ring::epoch(gate) {
            output.fill([0; 2]);
            self.last = [0; 2];
            self.fade_left = 0;
        }
    }
}

fn fade_sample(sample: i16, left: u32, length: u32) -> i16 {
    // The gain is in [0, 1], so the result remains in i16 range.
    i16::try_from(i64::from(sample) * i64::from(left) / i64::from(length)).unwrap()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioBand {
    #[default]
    Dynamic,
    PitchChanging,
    /// Full-speed cadence has returned and the recovery hold is still running.
    Recovering,
    SpeedingUp,
    /// Playback is suspended by the runtime.
    Muted,
}

#[derive(Clone, Copy, Debug)]
pub struct AudioConfig {
    /// Lowest speed admitted to dynamic rate control.
    pub dynamic_threshold: f64,
    /// Initial host output gain; never submitted to the core or state writer.
    pub output: MasterVolume,
    /// Time at or above the threshold before returning to dynamic rate control.
    pub hold: Duration,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            dynamic_threshold: 0.995,
            output: MasterVolume::default(),
            hold: Duration::from_millis(250),
        }
    }
}

impl AudioConfig {
    pub(crate) fn validate(self) -> io::Result<()> {
        if 0.0 < self.dynamic_threshold && self.dynamic_threshold <= 1.0 && !self.hold.is_zero() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid audio threshold or hold time",
            ))
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioStatus {
    pub device_rate: u32,
    pub band: AudioBand,
    pub fill: usize,
    pub target: usize,
    pub capacity: usize,
    pub primed: bool,
    /// Device pulls that were short while playback was enabled.
    pub underruns: u64,
}

/// Atomic observation at presentation time, including pulls while the core
/// is parked awaiting the presenter. Never locks the audio callback.
#[derive(Clone)]
pub struct AudioMonitor(Arc<Ring>);
impl AudioMonitor {
    pub(crate) fn set_volume(&self, volume: MasterVolume) {
        self.0.volume.store(volume.packed(), Relaxed);
    }
    #[must_use]
    pub fn snapshot(&self) -> (usize, u64) {
        (self.0.observed_fill(), self.0.underruns.load(Relaxed))
    }
}

pub(crate) struct Audio {
    ring: Arc<Ring>,
    device: Box<dyn AudioDevice>,
    rate: NonZeroU32,
    config: AudioConfig,
    band: AudioBand,
    resume_band: Option<AudioBand>,
    full_speed_since: Option<Duration>,
    target: usize,
    capacity: usize,
    resampler: Resampler,
    correction: f64,
}

impl Audio {
    pub(crate) fn new(
        mut device: Box<dyn AudioDevice>,
        config: AudioConfig,
        family: AudioFamily,
    ) -> Self {
        let rate = device.sample_rate();
        let target = usize::try_from((u64::from(rate.get()) * 60).div_ceil(1000)).unwrap();
        let capacity = target * 2;
        let ring = Arc::new(Ring::new(capacity));
        device.start(AudioOutput::new(ring.clone(), rate, config.output, family));
        Self {
            ring,
            device,
            rate,
            config,
            band: AudioBand::Dynamic,
            resume_band: None,
            full_speed_since: None,
            target,
            capacity,
            resampler: Resampler::default(),
            correction: 0.0,
        }
    }

    pub(crate) fn set_volume(&self, volume: MasterVolume) {
        self.ring.volume.store(volume.packed(), Relaxed);
    }

    pub(crate) fn poll(&mut self, now: Duration) {
        self.device.poll(now);
    }

    pub(crate) fn monitor(&self) -> AudioMonitor {
        AudioMonitor(self.ring.clone())
    }
    pub(crate) fn status(&self) -> AudioStatus {
        AudioStatus {
            device_rate: self.rate.get(),
            band: self.band,
            fill: self.ring.fill(),
            target: self.target,
            capacity: self.capacity,
            primed: Ring::mode(self.ring.gate()) == PLAYING,
            underruns: self.ring.underruns.load(Relaxed),
        }
    }

    /// Drain all already-produced audio in order, even below the priming
    /// target. Keep the resampler's pending interval for seamless resume.
    pub(crate) fn pause_after_pending(&mut self) {
        if self.band != AudioBand::Muted {
            self.resume_band = Some(self.band);
            self.band = AudioBand::Muted;
            self.ring.set_mode(DRAINING);
        }
    }

    pub(crate) fn resume_after_user_pause(&mut self, suspended: bool) -> bool {
        let Some(band) = self.resume_band else {
            return false;
        };
        if !suspended {
            self.resume_band = None;
            self.band = band;
            self.full_speed_since = None;
            self.ring.set_mode(if self.ring.fill() == 0 {
                PRIMING
            } else {
                PLAYING
            });
        }
        true
    }

    pub(crate) fn discontinuity(&mut self, suspended: bool) {
        self.resume_band = None;
        self.full_speed_since = None;
        self.band = if suspended {
            AudioBand::Muted
        } else {
            AudioBand::Dynamic
        };
        self.ring.flush(if suspended { QUIET } else { PRIMING });
        self.resampler = Resampler::default();
        self.correction = 0.0;
    }

    pub(crate) fn observe_speed(&mut self, now: Duration, speed: Option<f64>, fast_forward: bool) {
        let Some(speed) = speed.filter(|_| self.band != AudioBand::Muted) else {
            return;
        };
        if fast_forward && speed > 1.0 {
            self.band = AudioBand::SpeedingUp;
            self.full_speed_since = None;
        } else if speed < self.config.dynamic_threshold {
            // Match the incoming rate before a slowdown depletes the ring.
            self.band = AudioBand::PitchChanging;
            self.full_speed_since = None;
        } else if self.band == AudioBand::SpeedingUp {
            self.band = AudioBand::Dynamic;
        } else if matches!(self.band, AudioBand::PitchChanging | AudioBand::Recovering) {
            let since = *self.full_speed_since.get_or_insert(now);
            if now.saturating_sub(since) >= self.config.hold {
                self.band = AudioBand::Dynamic;
                self.full_speed_since = None;
            } else {
                self.band = AudioBand::Recovering;
            }
        }
    }

    pub(crate) fn submit(&mut self, speed: Option<f64>, pcm: &PcmQueue) {
        if self.band == AudioBand::Muted {
            return;
        }
        let fill = self.ring.fill();
        let fill = f64::from(u32::try_from(fill).unwrap());
        let target = f64::from(u32::try_from(self.target).unwrap());
        let desired = (0.012 * (1.0 - fill / target)).clamp(-0.005, 0.005);
        self.correction += (desired - self.correction) * 0.125;
        let base = match self.band {
            AudioBand::SpeedingUp => speed.unwrap_or(1.0).max(1.0),
            AudioBand::PitchChanging | AudioBand::Recovering => speed.unwrap_or(1.0).min(1.0),
            _ => 1.0,
        };
        // This is the source step per output sample. Increasing the output
        // rate when the ring runs low therefore means a smaller step.
        let adjustment = (base / (1.0 + self.correction)).max(1.0 / f64::from(1 << 24));
        {
            let mut writer = self.ring.writer();
            for ((rate, start), end) in pcm.batches.iter().zip(
                pcm.batches
                    .iter()
                    .skip(1)
                    .map(|&(_, start)| start)
                    .chain(std::iter::once(pcm.frames.len())),
            ) {
                self.resampler.write(
                    *rate,
                    &pcm.frames[*start..end],
                    self.rate,
                    adjustment,
                    &mut writer,
                );
            }
        }
        if Ring::mode(self.ring.gate()) == PRIMING && self.ring.fill() >= self.target {
            self.ring.unmute();
        }
    }
}

/// A run's canonical batches, staged until its playback rate is known.
/// Storage is reused across runs.
#[derive(Default)]
pub(crate) struct PcmQueue {
    batches: Vec<(Ratio, usize)>,
    frames: Vec<StereoFrame>,
}

impl PcmQueue {
    pub(crate) fn clear(&mut self) {
        self.batches.clear();
        self.frames.clear();
    }
}

impl AudioSink for PcmQueue {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if !batch.frames.is_empty() {
            if self
                .batches
                .last()
                .is_none_or(|&(rate, _)| rate != batch.rate)
            {
                self.batches.push((batch.rate, self.frames.len()));
            }
            self.frames.extend_from_slice(batch.frames);
        }
    }
}

#[cfg(test)]
mod tests;
