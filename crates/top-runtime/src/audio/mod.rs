// SPDX-License-Identifier: MPL-2.0
//! Host audio output: the playback queue and the rate at which it is filled.
//!
//! This is host work only. The guest never sees the queue, the ratio or the
//! band, and nothing here can change what the machine computes.
//!
//! # Rate control
//!
//! The device drains the queue at its own clock and the core fills it one
//! field at a time. The law reads only the queue: `fill` is the average fill
//! across one submitted field, `target` the requested average and
//! `error = 1 - fill / target`. The one-second speed average of the pacer is
//! not an input, because it lags a sudden slowdown by most of a second
//! (issue #230). It only selects fast-forward.
//!
//! 1. **Fill control, always on.** The number of output frames is scaled by
//!    `1 + c`, where `c` follows `FILL_GAIN * error`, limited to
//!    `±MAX_CORRECTION` and smoothed over about `1 / CORRECTION_STEP` fields.
//!    It is symmetric, and at full speed it is the only control. It saturates
//!    at an error of `MAX_CORRECTION / FILL_GAIN`, about 0.42.
//! 2. **Following a slow machine.** A machine below real time needs more than
//!    rule 1 can give. Following starts when `error`, smoothed over about
//!    `1 / TREND_STEP` fields, is above `FOLLOW_TREND` (rule 1 is saturated and
//!    the queue is still falling), or at once when one field leaves the queue
//!    below `LOW_FILL` of the target. A queue that is still priming is not
//!    read, and neither is a field submitted without an observation of its
//!    host time: a single step waits for the user, not for the machine. One
//!    late field meets neither condition: the pacer recovers it and
//!    the queue absorbs it.
//! 3. **The slowdown is learned from the queue.** While following, the output
//!    is stretched by `1 + slowdown`. Each field adds
//!    `(DRIFT_GAIN + DRIFT_BOOST * error²) * error` while the queue is below
//!    its target, so a small shortfall is corrected gently and a large one
//!    within a few fields. Above the target the slowdown shrinks by
//!    `UNWIND_STEP` of itself per field at an excess of `OVERFILL`, and in
//!    proportion below that. The followed pitch also returns to normal in
//!    proportion as the fill goes from the target to `1 + OVERFILL` times the
//!    target, so a machine that is fast again cannot overfill the queue while
//!    the slowdown unwinds. A slowdown below `REFOLLOW` also loses
//!    `RESIDUE_LEAK` per field while the smoothed error is negative.
//! 4. **A step is followed at once.** When the queue is below `LOW_FILL` and
//!    the pace over the last `PACE_FIELDS` fields (emulated seconds submitted
//!    per host second between submissions) is below
//!    [`AudioConfig::dynamic_threshold`], the slowdown is raised to
//!    `1 / pace - 1`. Above `LOW_FILL` this pace is not used: over a few
//!    fields it carries the jitter of single fields. The one exception is a
//!    machine that is slow over every recent interval. A short queue may
//!    prime in two fields. One slow interval can delay playback to cover a
//!    field at that pace plus one device pull, but it takes two to change
//!    pitch. At the first field after priming, follow the fastest of those
//!    slow intervals. While following, let fill control shorten a field only
//!    as far as that reserve allows. One on-time interval removes the floor.
//! 5. **The pitch change is bounded.** The slowdown stays in
//!    `0..=MAX_SLOWDOWN`. Fill control while following is stronger
//!    (`SLOW_FILL_GAIN`, `SLOW_MAX_CORRECTION`, `SLOW_CORRECTION_STEP`), so
//!    the playback pitch stays above
//!    `1 / ((1 + MAX_SLOWDOWN) * (1 + SLOW_MAX_CORRECTION))`, about 0.23.
//!    A machine slower than that runs the queue dry (rule 7).
//! 6. **Leaving.** After the slowdown has stayed below `QUIET_SLOWDOWN` for
//!    [`AudioConfig::hold`]. Until then the band is `Recovering`, and it
//!    returns to `PitchChanging` only when the slowdown reaches `REFOLLOW`.
//!    What is left of the stronger correction then glides back at
//!    `CORRECTION_STEP`, a time constant of about eight fields. Until it has,
//!    it can exceed `MAX_CORRECTION`.
//! 7. **A shortage is one gap, never a click train.** When a device pull
//!    finds too few frames, the last sample is faded to silence and the
//!    shortage is counted once. Playback then stays silent, without counting,
//!    until the queue holds half its target again, and fades in over the same
//!    ramp. Three shortages in two seconds raise the target by one tier
//!    even while following. Only clean time at normal speed lowers it.
//! 8. **The machine never waits for the device.** `submit` does not block.
//!    Frames that do not fit in the queue are dropped as a last resort, and
//!    counted in [`AudioStatus::dropped`].
//!
//! # The coupling capacitor
//!
//! Canonical PCM keeps the offset of the machine's mix. `AudioOutput::pull`
//! removes it from what the device plays, and from nothing else (`dc_block`).
//!
//! # What the status reports
//!
//! [`AudioStatus::band`] says what a player can hear, not what the law does.
//! The law can follow a slowdown that is far too small to notice.
//! `PitchChanging` and `Recovering` are reported while the playback pitch is
//! off by more than [`AUDIBLE`], which is what fill control alone may do at
//! any time without a report. After that, the report ends once the pitch has
//! stayed within [`INAUDIBLE`] for [`AudioConfig::hold`]. `Recovering` also
//! covers a law that is back to `Dynamic` while the rest of its stronger
//! correction still glides back (rule 6). A machine that is
//! really slow passes `AUDIBLE` with the first field that is stretched for it.
//!
//! The constants were chosen on a model of this loop and are not yet backed
//! by a listening test (see `SLOW_MAX_CORRECTION`). Known weak point: rule 2
//! starts late, because a clock mismatch that rule 1 absorbs and a machine
//! slightly below real time look the same from the queue until rule 1
//! saturates. The first fields of following therefore move the pitch more
//! than the steady state needs.

mod dc_block;
pub mod editor;
pub mod gba_gsf;
mod mixer;
pub mod neogeo_soundtrack;
pub mod nes_nsf;
mod resampler;
mod ring;
pub mod snes_spc;
mod volume;
pub(crate) use mixer::Mixer;
pub use mixer::{Balance, SeatMix};
pub use volume::{AudioFamily, MasterVolume};
use volume::{GainRamp, output_sample};

use std::{
    collections::VecDeque,
    io,
    num::NonZeroU32,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use top_host_api::{AudioSink, PcmBatch, Ratio};

use dc_block::DcBlocker;
use resampler::Resampler;
use ring::{DRAINING, PLAYING, PRIMING, QUIET, Ring};

pub type StereoFrame = [i16; 2];

/// Owns the consumer endpoint. Hardware adapters can move it to their
/// callback during `start`; the core thread never waits for a pull.
/// `poll` is for devices driven by runtime time and must return promptly.
pub trait AudioDevice {
    fn sample_rate(&self) -> NonZeroU32;
    /// The device's playback buffer size in frames, when known.
    fn buffer_frames(&self) -> Option<u32> {
        None
    }
    fn start(&mut self, output: AudioOutput);
    fn poll(&mut self, _now: Duration) {}
}

/// Virtual device with a nominal stereo rate and optional signed clock error.
pub struct NullAudioDevice {
    rate: NonZeroU32,
    buffer_frames: Option<u32>,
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
    const QUANTUM: u32 = 256;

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
            buffer_frames: Some(Self::QUANTUM),
            clock_scale,
            output: None,
            last: None,
            remainder: 0,
            pending_frames: 0,
        }
    }

    /// Override the buffer size reported to the runtime for validation.
    #[must_use]
    pub const fn with_buffer_frames(mut self, frames: u32) -> Self {
        self.buffer_frames = Some(frames);
        self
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
        let mut buffer = [[0; 2]; Self::QUANTUM as usize];
        let quantum = u128::from(Self::QUANTUM);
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

    fn buffer_frames(&self) -> Option<u32> {
        self.buffer_frames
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
    /// A shortage silenced playback and the queue has not refilled (rule 7).
    starved: bool,
    /// Frames left of the fade in after a shortage.
    rise_left: u32,
    /// Always present outside tests that follow single samples.
    dc: Option<DcBlocker>,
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
            starved: false,
            rise_left: 0,
            dc: Some(DcBlocker::new(rate)),
            gain: GainRamp::new(volume.gain(family), ramp_frames),
            family,
        }
    }

    /// Deliver the queued samples as they are, offset included.
    #[cfg(test)]
    pub(crate) fn without_dc_blocker(mut self) -> Self {
        self.dc = None;
        self
    }

    fn reset_dc(&mut self) {
        if let Some(dc) = &mut self.dc {
            dc.reset();
        }
    }

    /// Skip PCM already queued by the producer and clear underrun history.
    /// Device adapters must also discard their own buffered audio.
    pub fn discard_pending(&mut self) {
        self.ring.discard_pending();
        self.reset_dc();
        self.last = [0; 2];
        self.fade_left = 0;
        self.starved = false;
        self.rise_left = 0;
    }

    /// Fill a device buffer with PCM, fading to silence on a shortage.
    /// No allocations, locks or waits are needed by the callback.
    pub fn pull(&mut self, output: &mut [StereoFrame]) {
        self.ring.pull_frames.store(output.len(), Relaxed);
        let gate = self.ring.gate();
        let playing = matches!(Ring::mode(gate), PLAYING | DRAINING);
        if gate != self.gate {
            // A user pause changes the mode alone: the stream goes on after
            // it, and so does its offset.
            if Ring::epoch(gate) != Ring::epoch(self.gate) {
                self.reset_dc();
            }
            self.last = [0; 2];
            self.fade_left = 0;
            self.starved = false;
            self.rise_left = 0;
            self.gate = gate;
        }
        // Rule 7: after a shortage, stay silent until the queue is worth
        // playing again. A user pause still drains what is queued.
        let mut holding = false;
        if self.starved && Ring::mode(gate) == PLAYING {
            if self.ring.resumable() {
                self.starved = false;
                self.rise_left = self.fade_frames;
            } else {
                holding = true;
            }
        }
        let count = if playing && !holding {
            self.ring.pop(gate, output)
        } else {
            0
        };
        if Ring::epoch(self.ring.gate()) != Ring::epoch(gate) {
            output.fill([0; 2]);
            self.last = [0; 2];
            self.fade_left = 0;
            self.starved = false;
            self.rise_left = 0;
            return;
        }
        // Ahead of the fades, so that they end on silence and not on the offset.
        if let Some(dc) = &mut self.dc {
            dc.process(&mut output[..count]);
        }
        for frame in &mut output[..count] {
            if self.rise_left == 0 {
                break;
            }
            let risen = self.fade_frames - self.rise_left;
            *frame = frame.map(|sample| fade_sample(sample, risen, self.fade_frames));
            self.rise_left -= 1;
        }
        if let Some(&last) = output[..count].last() {
            self.last = last;
            self.fade_left = self.fade_frames;
        }
        if Ring::mode(gate) == PLAYING
            && Ring::mode(self.ring.gate()) == PLAYING
            && count < output.len()
        {
            if !holding {
                self.ring.underruns.fetch_add(1, Relaxed);
                self.starved = self.ring.resume.load(Relaxed) != 0;
            }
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
            self.starved = false;
            self.rise_left = 0;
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
    /// Full-speed cadence has returned and the pitch is still settling.
    Recovering,
    SpeedingUp,
    /// Playback is suspended by the runtime.
    Muted,
}

/// Nominal average fill of the host playback ring.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum AudioBufferTarget {
    #[default]
    #[serde(rename = "60")]
    Ms60,
    #[serde(rename = "40")]
    Ms40,
    #[serde(rename = "30")]
    Ms30,
}

impl AudioBufferTarget {
    pub const ALL: [Self; 3] = [Self::Ms60, Self::Ms40, Self::Ms30];

    #[must_use]
    pub const fn ms(self) -> u32 {
        match self {
            Self::Ms60 => 60,
            Self::Ms40 => 40,
            Self::Ms30 => 30,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Ms60 => "60",
            Self::Ms40 => "40",
            Self::Ms30 => "30",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.key() == key)
    }

    #[must_use]
    pub fn from_ms(ms: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.ms() == ms)
    }

    #[must_use]
    pub const fn next_safer(self) -> Option<Self> {
        match self {
            Self::Ms60 => None,
            Self::Ms40 => Some(Self::Ms60),
            Self::Ms30 => Some(Self::Ms40),
        }
    }

    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Ms60)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioTargetFallback {
    DeviceBufferTooLarge,
    RecurrentUnderruns,
}

#[derive(Clone, Copy, Debug)]
pub struct AudioConfig {
    /// Pace over the last few fields below which an almost empty queue makes
    /// the pitch follow the machine at once (rule 4).
    pub dynamic_threshold: f64,
    /// Initial host output gain; never submitted to the core or state writer.
    pub output: MasterVolume,
    /// Requested host ring target, subject to device validation and recovery.
    pub buffer_target: AudioBufferTarget,
    /// Time with next to no learned slowdown before returning to dynamic rate
    /// control (rule 6).
    pub hold: Duration,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            dynamic_threshold: 0.995,
            output: MasterVolume::default(),
            buffer_target: AudioBufferTarget::default(),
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioStatus {
    pub device_rate: u32,
    pub band: AudioBand,
    pub fill: usize,
    /// Nominal average ring fill setpoint across field batches, in frames.
    pub target: usize,
    pub capacity: usize,
    pub primed: bool,
    /// Device pulls that were short while playback was enabled.
    pub underruns: u64,
    /// Output frames that did not fit in the queue.
    pub dropped: u64,
    pub requested_target_ms: u32,
    pub effective_target_ms: u32,
    pub fallback: Option<AudioTargetFallback>,
    pub device_buffer_frames: Option<u32>,
}

impl Default for AudioStatus {
    fn default() -> Self {
        let default_ms = AudioBufferTarget::default().ms();
        Self {
            device_rate: 0,
            band: AudioBand::default(),
            fill: 0,
            target: 0,
            capacity: 0,
            primed: false,
            underruns: 0,
            dropped: 0,
            requested_target_ms: default_ms,
            effective_target_ms: default_ms,
            fallback: None,
            device_buffer_frames: None,
        }
    }
}

/// Correction per unit of relative distance from the target fill.
const FILL_GAIN: f64 = 0.012;
/// Largest fill correction. Half a percent is about 9 cents of pitch.
const MAX_CORRECTION: f64 = 0.005;
/// Pitch deviation above which the status reports a pitch change: the largest
/// one that fill control applies unreported ([`MAX_CORRECTION`]).
const AUDIBLE: f64 = MAX_CORRECTION;
/// Pitch deviation below which the report ends. A choice, not a measurement:
/// far enough below `AUDIBLE` that a steady correction does not blink.
const INAUDIBLE: f64 = 0.003;
/// Part of the distance to the wanted correction covered in one field.
const CORRECTION_STEP: f64 = 0.125;
/// `FILL_GAIN` while following a slow game: a tenth more output at half the
/// target.
const SLOW_FILL_GAIN: f64 = 0.2;
/// `MAX_CORRECTION` while following, reached at half the target and at one
/// and a half times it. Chosen without a listening test, from replays shaped
/// like two slow 3DO games. Underruns of game 1 and game 2, for devices that
/// pull 256, 512 or 1024 frames at a time (the reference Mac pulls 1024 at
/// 48 kHz, from its session log):
///
/// | limit | 256 frames | 512 frames | 1024 frames | highest playback ratio |
/// |---|---|---|---|---|
/// | law before this one | 71, 63 | 56, 62 | 49, 71 | 1.005 |
/// | ±0.5%, at the normal gain | 153, 134 | 116, 123 | 117, 125 | 1.005 |
/// | ±10% | 52, 56 | 37, 47 | 23, 48 | 1.11 |
/// | ±20% | 38, 34 | 25, 26 | 16, 30 | 1.14 |
///
/// ±20% starves less, but its larger swing within a few fields is likely to
/// be heard as a warble on a pitch that is already off.
const SLOW_MAX_CORRECTION: f64 = 0.1;
/// `CORRECTION_STEP` while following: about four fields, a queue's worth.
const SLOW_CORRECTION_STEP: f64 = 0.25;
/// Part of the distance to the present fill error that the smoothed error
/// covers in one field: a horizon of about four fields.
const TREND_STEP: f64 = 0.25;
/// Smoothed fill error above which a slow machine is followed. It has to be
/// above `MAX_CORRECTION / FILL_GAIN`, where fill control saturates: a clock
/// mismatch that fill control still absorbs settles below that and is not a
/// slow machine.
const FOLLOW_TREND: f64 = 0.45;
/// Slowdown learned per field and per unit of fill error. With
/// `SLOW_FILL_GAIN` it gives a loop that settles without ringing for the
/// three queue targets.
const DRIFT_GAIN: f64 = 0.004;
/// Extra `DRIFT_GAIN` per squared unit of fill error, so that an almost empty
/// queue teaches the slowdown about a tenth per field.
const DRIFT_BOOST: f64 = 0.1;
/// Part of the slowdown given back per field at an excess of `OVERFILL`.
const UNWIND_STEP: f64 = 0.25;
/// Largest learned slowdown: four times the output, two octaves down. A
/// machine at a third of real time is still played without gaps.
const MAX_SLOWDOWN: f64 = 3.0;
/// Slowdown below which the machine counts as back at full speed. Fill
/// control alone covers five times as much.
const QUIET_SLOWDOWN: f64 = 0.001;
/// Slowdown that takes the band from `Recovering` back to `PitchChanging`.
const REFOLLOW: f64 = 0.004;
/// Slowdown given back per field below `REFOLLOW` while the smoothed fill is
/// above the target, so that a residue at full speed ends.
const RESIDUE_LEAK: f64 = 0.0002;
/// Fields the pace of rule 4 looks back over.
const PACE_FIELDS: usize = 8;
/// Fewest field intervals that give a pace.
const PACE_INTERVALS: usize = 2;
/// Pace that every field interval of a start has to stay below for the
/// machine to be followed from the first field after priming.
const START_PACE: f64 = 0.9;
/// At short targets even a 5% longer field can drain the reserve before
/// the trend catches up. Still leave room for ordinary clock drift.
const SHORT_START_PACE: f64 = 0.96;
/// Lowest pace taken at its word.
const MIN_PACE: f64 = 0.001;
/// Fraction of the target below which a slow game is followed at once. At
/// half the target, a single field of 40 ms is enough to get there on a device
/// that pulls 1024 frames at a time. At a third, no single field does before
/// it is 50 ms late, where the pacer gives up its deadline.
const LOW_FILL: f64 = 1.0 / 3.0;
/// Excess over the target, as a fraction of it, that cancels the followed
/// slowdown completely.
const OVERFILL: f64 = 0.5;

const UNDERRUN_WINDOW: Duration = Duration::from_secs(2);
const CLEAN_STEP_DOWN: Duration = Duration::from_secs(30);

fn target_frames(rate: NonZeroU32, target: AudioBufferTarget) -> usize {
    usize::try_from((u64::from(rate.get()) * u64::from(target.ms())).div_ceil(1000)).unwrap()
}

/// Queued frames at which playback resumes after a shortage: half the target.
fn resume_frames(target: usize) -> u64 {
    u64::try_from(target / 2).unwrap_or(u64::MAX)
}

fn min_safe_target_frames(rate: NonZeroU32, pull_frames: u32) -> u64 {
    let rate = u64::from(rate.get());
    // Reserve half a 60 Hz field and 2 ms of scheduling headroom.
    u64::from(pull_frames) + rate.div_ceil(120) + rate.div_ceil(500)
}

fn validate_target(
    rate: NonZeroU32,
    buffer_frames: Option<u32>,
    requested: AudioBufferTarget,
) -> AudioBufferTarget {
    let mut target = requested;
    if let Some(frames) = buffer_frames {
        let minimum = min_safe_target_frames(rate, frames);
        while (target_frames(rate, target) as u64) < minimum {
            let Some(safer) = target.next_safer() else {
                break;
            };
            target = safer;
        }
    }
    target
}

fn device_fallback(
    requested: AudioBufferTarget,
    validated: AudioBufferTarget,
) -> Option<AudioTargetFallback> {
    (validated != requested).then_some(AudioTargetFallback::DeviceBufferTooLarge)
}

/// Atomic observation at presentation time, including pulls while the core
/// is parked awaiting the presenter. Never locks the audio callback.
#[derive(Clone)]
pub struct AudioMonitor(Arc<Ring>);
impl AudioMonitor {
    /// A monitor of no device, for a session whose sound someone else plays.
    pub(crate) fn detached() -> Self {
        Self(Arc::new(Ring::new(1)))
    }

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
    /// Learned stretch of the output for a machine below real time.
    slowdown: f64,
    /// Fill error smoothed over a few fields.
    trend: f64,
    /// Host time and emulated seconds submitted, per recent field.
    fields: VecDeque<(Duration, f64)>,
    emulated: f64,
    observed: Option<Duration>,
    /// The last observed field was written to a queue still priming.
    starting: bool,
    dropped: u64,
    target: usize,
    capacity: usize,
    requested_target: AudioBufferTarget,
    validated_target: AudioBufferTarget,
    effective_target: AudioBufferTarget,
    fallback: Option<AudioTargetFallback>,
    device_buffer_frames: Option<u32>,
    last_underruns: u64,
    underrun_window_start: Option<Duration>,
    underrun_window_count: u64,
    clean_since: Option<Duration>,
    resampler: Resampler,
    correction: f64,
    /// Host time of the last observed field.
    clock: Duration,
    /// The pitch deviation is reported, and since when it has been small.
    audible: bool,
    quiet_since: Option<Duration>,
}

impl Audio {
    pub(crate) fn new(
        mut device: Box<dyn AudioDevice>,
        config: AudioConfig,
        family: AudioFamily,
    ) -> Self {
        let rate = device.sample_rate();
        let requested_target = config.buffer_target;
        let device_buffer_frames = device.buffer_frames();
        let validated_target = validate_target(rate, device_buffer_frames, requested_target);
        let target = target_frames(rate, validated_target);
        let capacity = target_frames(rate, AudioBufferTarget::Ms60) * 2;
        let ring = Arc::new(Ring::new(capacity));
        ring.resume.store(resume_frames(target), Relaxed);
        device.start(AudioOutput::new(ring.clone(), rate, config.output, family));
        Self {
            ring,
            device,
            rate,
            config,
            band: AudioBand::Dynamic,
            resume_band: None,
            full_speed_since: None,
            slowdown: 0.0,
            trend: 0.0,
            fields: VecDeque::with_capacity(PACE_FIELDS + 2),
            emulated: 0.0,
            observed: None,
            starting: false,
            dropped: 0,
            target,
            capacity,
            requested_target,
            validated_target,
            effective_target: validated_target,
            fallback: device_fallback(requested_target, validated_target),
            device_buffer_frames,
            last_underruns: 0,
            underrun_window_start: None,
            underrun_window_count: 0,
            clean_since: None,
            resampler: Resampler::default(),
            correction: 0.0,
            clock: Duration::ZERO,
            audible: false,
            quiet_since: None,
        }
    }

    pub(crate) fn set_volume(&self, volume: MasterVolume) {
        self.ring.volume.store(volume.packed(), Relaxed);
    }

    pub(crate) fn set_buffer_target(&mut self, target: AudioBufferTarget) {
        self.requested_target = target;
        self.validated_target = validate_target(self.rate, self.device_buffer_frames, target);
        self.fallback = device_fallback(target, self.validated_target);
        self.apply_effective_target(self.validated_target);
        self.reset_target_recovery();
    }

    fn apply_effective_target(&mut self, target: AudioBufferTarget) {
        self.effective_target = target;
        self.target = target_frames(self.rate, target);
        self.ring.resume.store(resume_frames(self.target), Relaxed);
    }

    fn reset_target_recovery(&mut self) {
        self.last_underruns = self.ring.underruns.load(Relaxed);
        self.underrun_window_start = None;
        self.underrun_window_count = 0;
        self.clean_since = None;
    }

    fn update_target_recovery(&mut self, now: Duration) {
        let underruns = self.ring.underruns.load(Relaxed);
        let delta = underruns.wrapping_sub(std::mem::replace(&mut self.last_underruns, underruns));
        if Ring::mode(self.ring.gate()) != PLAYING || self.band == AudioBand::SpeedingUp {
            self.clean_since = None;
            return;
        }
        if delta != 0 {
            self.clean_since = None;
            if self
                .underrun_window_start
                .is_none_or(|start| now.saturating_sub(start) > UNDERRUN_WINDOW)
            {
                self.underrun_window_start = Some(now);
                self.underrun_window_count = 0;
            }
            self.underrun_window_count = self.underrun_window_count.saturating_add(delta);
            if self.underrun_window_count >= 3
                && let Some(safer) = self.effective_target.next_safer()
            {
                self.apply_effective_target(safer);
                self.fallback = Some(AudioTargetFallback::RecurrentUnderruns);
                self.underrun_window_start = None;
                self.underrun_window_count = 0;
            }
        } else if self.band != AudioBand::Dynamic {
            self.clean_since = None;
        } else if self.effective_target != self.validated_target {
            let clean = *self.clean_since.get_or_insert(now);
            if now.saturating_sub(clean) >= CLEAN_STEP_DOWN {
                // Every temporary increase is at least one tier above validation.
                let next = if self.effective_target == AudioBufferTarget::Ms60 {
                    AudioBufferTarget::Ms40
                } else {
                    AudioBufferTarget::Ms30
                };
                self.apply_effective_target(next);
                self.clean_since = Some(now);
                if next == self.validated_target {
                    self.fallback = device_fallback(self.requested_target, self.validated_target);
                }
            }
        }
    }

    pub(crate) fn poll(&mut self, now: Duration) {
        self.device.poll(now);
    }

    pub(crate) fn monitor(&self) -> AudioMonitor {
        AudioMonitor(self.ring.clone())
    }
    pub(crate) const fn rate(&self) -> NonZeroU32 {
        self.rate
    }
    pub(crate) fn status(&self) -> AudioStatus {
        AudioStatus {
            device_rate: self.rate.get(),
            band: self.heard(),
            fill: self.ring.fill(),
            target: self.target,
            capacity: self.capacity,
            primed: Ring::mode(self.ring.gate()) == PLAYING,
            underruns: self.ring.underruns.load(Relaxed),
            dropped: self.dropped,
            requested_target_ms: self.requested_target.ms(),
            effective_target_ms: self.effective_target.ms(),
            fallback: self.fallback,
            device_buffer_frames: self.device_buffer_frames,
        }
    }

    /// The band as a player hears it (see "What the status reports").
    const fn heard(&self) -> AudioBand {
        match self.band {
            AudioBand::Dynamic | AudioBand::PitchChanging | AudioBand::Recovering
                if !self.audible =>
            {
                AudioBand::Dynamic
            }
            // What is left of the stronger correction is still gliding back.
            AudioBand::Dynamic => AudioBand::Recovering,
            band => band,
        }
    }

    /// Note the source step per output sample of the field being written.
    fn note_pitch(&mut self, step: f64) {
        // Output frames per source frame, which is what the limits are about.
        let deviation = (1.0 / step - 1.0).abs();
        // The margin keeps rounding at the limit of fill control silent.
        if deviation > AUDIBLE + 1e-9 {
            self.audible = true;
            self.quiet_since = None;
        } else if self.audible {
            if deviation >= INAUDIBLE {
                self.quiet_since = None;
            } else {
                let since = *self.quiet_since.get_or_insert(self.clock);
                self.audible = self.clock.saturating_sub(since) < self.config.hold;
            }
        }
    }

    /// Drain all already-produced audio in order, even below the priming
    /// target. Keep the resampler's pending interval for seamless resume.
    pub(crate) fn pause_after_pending(&mut self) {
        if self.band != AudioBand::Muted {
            self.resume_band = Some(self.band);
            self.band = AudioBand::Muted;
            self.ring.set_mode(DRAINING);
            self.reset_target_recovery();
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
            // The pause is not a slow machine.
            self.forget_pace();
            self.ring.set_mode(if self.ring.fill() == 0 {
                PRIMING
            } else {
                PLAYING
            });
            self.reset_target_recovery();
        }
        true
    }

    pub(crate) fn discontinuity(&mut self, suspended: bool) {
        self.resume_band = None;
        self.full_speed_since = None;
        self.slowdown = 0.0;
        self.trend = 0.0;
        self.forget_pace();
        self.band = if suspended {
            AudioBand::Muted
        } else {
            AudioBand::Dynamic
        };
        self.ring.flush(if suspended { QUIET } else { PRIMING });
        self.resampler = Resampler::default();
        self.correction = 0.0;
        self.audible = false;
        self.quiet_since = None;
        // Keep the safer effective target across a discontinuity.
        self.reset_target_recovery();
    }

    /// Note the host time of the field about to be submitted and move the
    /// band. `speed` only selects fast-forward; the queue is read in `submit`.
    pub(crate) fn observe_speed(
        &mut self,
        now: Duration,
        speed: Option<f64>,
        fast_forward: bool,
        _pcm: &PcmQueue,
    ) {
        let previous = self.band;
        self.observed = Some(now);
        self.clock = now;
        self.update_band(now, speed, fast_forward);
        if previous == AudioBand::SpeedingUp && self.band == AudioBand::Dynamic {
            // Pulls before this transition belonged to the previous band.
            self.last_underruns = self.ring.underruns.load(Relaxed);
        }
        self.update_target_recovery(now);
    }

    fn update_band(&mut self, now: Duration, speed: Option<f64>, fast_forward: bool) {
        if self.band == AudioBand::Muted {
            return;
        }
        if fast_forward && speed.is_some_and(|speed| speed > 1.0) {
            self.band = AudioBand::SpeedingUp;
            self.full_speed_since = None;
            self.slowdown = 0.0;
            self.trend = 0.0;
            // Fast-forward submits without `follow`, so its fields are not
            // in the pace.
            self.forget_pace();
            return;
        }
        if self.band == AudioBand::SpeedingUp {
            self.band = AudioBand::Dynamic;
        }
        if !self.following() {
            return;
        }
        let followed = if self.band == AudioBand::Recovering {
            REFOLLOW
        } else {
            QUIET_SLOWDOWN
        };
        if self.slowdown >= followed {
            self.band = AudioBand::PitchChanging;
            self.full_speed_since = None;
        } else {
            let since = *self.full_speed_since.get_or_insert(now);
            if now.saturating_sub(since) >= self.config.hold {
                self.band = AudioBand::Dynamic;
                self.full_speed_since = None;
                self.slowdown = 0.0;
            } else {
                self.band = AudioBand::Recovering;
            }
        }
    }

    /// Whether the pitch follows a machine below real time.
    const fn following(&self) -> bool {
        matches!(self.band, AudioBand::PitchChanging | AudioBand::Recovering)
    }

    fn forget_pace(&mut self) {
        self.fields.clear();
        self.observed = None;
    }

    /// Record the observed field about to be submitted.
    fn note_pace(&mut self, now: Duration, pcm: &PcmQueue) {
        self.emulated += pcm.seconds();
        if let Some(last) = self.fields.back_mut().filter(|last| last.0 == now) {
            last.1 = self.emulated;
        } else {
            self.fields.push_back((now, self.emulated));
            if self.fields.len() > PACE_FIELDS + 1 {
                self.fields.pop_front();
            }
        }
    }

    /// Emulated seconds submitted per host second over the last fields.
    fn pace(&self) -> Option<f64> {
        if self.fields.len() <= PACE_INTERVALS {
            return None;
        }
        let (&(start, before), &(end, after)) = (self.fields.front()?, self.fields.back()?);
        let host = end.saturating_sub(start).as_secs_f64();
        (host > 0.0).then(|| (after - before) / host)
    }

    /// One interval can size the priming reserve. Learning a slowdown
    /// still takes at least `PACE_INTERVALS` intervals.
    fn slow_pace(&self, priming: bool) -> Option<f64> {
        if !priming && (self.fields.len() <= PACE_INTERVALS || !(self.starting || self.following()))
        {
            return None;
        }
        let threshold = if self.effective_target == AudioBufferTarget::Ms60 {
            START_PACE
        } else {
            SHORT_START_PACE
        };
        self.fields
            .iter()
            .zip(self.fields.iter().skip(1))
            .map(|(&(start, before), &(end, after))| {
                (after - before) / end.saturating_sub(start).as_secs_f64()
            })
            .reduce(f64::max)
            .filter(|&pace| pace < threshold)
            .map(|pace| pace.max(1.0 / (1.0 + MAX_SLOWDOWN)))
    }

    /// A callback can land just after submission. Cover that pull as well
    /// as the time to the next field, with the same 2 ms as validation.
    fn slow_reserve(&self, field: f64) -> f64 {
        let observed = self.ring.pull_frames.load(Relaxed).min(self.capacity);
        let pull = frames_as_f64(observed).max(f64::from(self.device_buffer_frames.unwrap_or(0)));
        (field + pull + f64::from(self.rate.get().div_ceil(500))).min(frames_as_f64(self.capacity))
    }

    /// Rules 2 to 5: the source step per output sample that the learned
    /// slowdown asks for before fill control, and the fastest consistently
    /// slow pace, if any, for the reserve after fill control.
    fn follow(&mut self, pcm: &PcmQueue, priming: bool) -> (f64, Option<f64>) {
        let target = frames_as_f64(self.target);
        // A field submitted without an observation of its host time, as a
        // single step is, teaches nothing: the time between steps is the
        // user's, not the machine's.
        let slow = self.observed.take().and_then(|now| {
            self.note_pace(now, pcm);
            let slow = self.slow_pace(priming);
            self.learn(pcm, priming, target, slow);
            slow
        });
        if !self.following() {
            return (1.0, slow);
        }
        let base = 1.0 / (1.0 + self.slowdown);
        let excess = self.average_fill(pcm, base) / target - 1.0;
        (
            base + (1.0 - base) * (excess / OVERFILL).clamp(0.0, 1.0),
            slow,
        )
    }

    /// Rules 2 to 4: read the queue before one observed field is written.
    fn learn(&mut self, pcm: &PcmQueue, priming: bool, target: f64, slow: Option<f64>) {
        // A queue that is still priming says nothing about the machine.
        let error = if priming {
            0.0
        } else {
            1.0 - self.average_fill(pcm, 1.0 / (1.0 + self.slowdown)) / target
        };
        self.trend += (error - self.trend) * TREND_STEP;
        let danger = 1.0 - error < LOW_FILL;
        if !self.following() && (danger || self.trend > FOLLOW_TREND) {
            self.band = AudioBand::PitchChanging;
            self.full_speed_since = None;
        }
        if std::mem::replace(&mut self.starting, priming)
            && !priming
            && let Some(pace) = slow
        {
            self.band = AudioBand::PitchChanging;
            self.full_speed_since = None;
            self.slowdown = self.slowdown.max(1.0 / pace.max(MIN_PACE) - 1.0);
        }
        if !self.following() {
            return;
        }
        if danger
            && let Some(pace) = self
                .pace()
                .filter(|&pace| pace < self.config.dynamic_threshold)
        {
            self.slowdown = self.slowdown.max(1.0 / pace.max(MIN_PACE) - 1.0);
        }
        if error > 0.0 {
            self.slowdown += (DRIFT_GAIN + DRIFT_BOOST * error * error) * error;
        } else {
            let unwind = self.slowdown * UNWIND_STEP * (-error / OVERFILL).min(1.0);
            self.slowdown -= unwind.max(DRIFT_GAIN * -error);
        }
        if self.trend < 0.0 && self.slowdown < REFOLLOW {
            // A residue this small would otherwise wander without leaving.
            self.slowdown -= RESIDUE_LEAK;
        }
        self.slowdown = self.slowdown.clamp(0.0, MAX_SLOWDOWN);
    }

    /// Average fill across the field about to be submitted, if it were
    /// resampled at `base`.
    fn average_fill(&self, pcm: &PcmQueue, base: f64) -> f64 {
        let before = frames_as_f64(self.ring.fill().min(self.capacity));
        let after =
            (before + pcm.expected_output(self.rate, base)).min(frames_as_f64(self.capacity));
        f64::midpoint(before, after)
    }

    /// Queue host output while centering the nominal average fill across
    /// the submitted field batches on the current ring target.
    pub(crate) fn submit(&mut self, speed: Option<f64>, pcm: &PcmQueue) {
        if self.band == AudioBand::Muted {
            return;
        }
        let priming = Ring::mode(self.ring.gate()) == PRIMING;
        let (base, slow) = if self.band == AudioBand::SpeedingUp {
            (speed.unwrap_or(1.0).max(1.0), None)
        } else {
            self.follow(pcm, priming)
        };
        let fill = self.average_fill(pcm, base) / frames_as_f64(self.target);
        let (gain, limit, step) = if self.following() {
            (SLOW_FILL_GAIN, SLOW_MAX_CORRECTION, SLOW_CORRECTION_STEP)
        } else {
            (FILL_GAIN, MAX_CORRECTION, CORRECTION_STEP)
        };
        let desired = (gain * (1.0 - fill)).clamp(-limit, limit);
        self.correction += (desired - self.correction) * step;
        // This is the source step per output sample. Increasing the output
        // rate when the ring runs low therefore means a smaller step.
        let mut adjustment = (base / (1.0 + self.correction)).max(1.0 / f64::from(1 << 24));
        let mut prime = frames_as_f64(self.target);
        if let Some(pace) = slow {
            let nominal = pcm.expected_output(self.rate, 1.0);
            let reserve = self.slow_reserve(nominal / pace);
            if priming {
                prime = prime.max(reserve);
            } else if self.following() {
                // Top up only the missing part of the reserve. Never ask
                // for more stretch here than the fastest interval needs.
                let needed = reserve - frames_as_f64(self.ring.fill());
                if needed > 0.0 {
                    adjustment = adjustment.min((nominal / needed).max(pace));
                }
            }
        }
        self.note_pitch(if self.band == AudioBand::SpeedingUp {
            1.0
        } else {
            adjustment
        });
        {
            let mut writer = self.ring.writer();
            for (rate, frames) in pcm.batches() {
                self.dropped +=
                    self.resampler
                        .write(rate, frames, self.rate, adjustment, &mut writer);
            }
        }
        if priming && frames_as_f64(self.ring.fill()) >= prime {
            self.ring.unmute();
        }
    }
}

fn frames_as_f64(frames: usize) -> f64 {
    // Ring sizes are bounded by 120 ms at a u32 sample rate.
    f64::from(u32::try_from(frames).unwrap())
}

/// A run's canonical batches, staged until its playback rate is known.
/// Storage is reused across runs.
#[derive(Debug, Default)]
pub(crate) struct PcmQueue {
    batches: Vec<(Ratio, usize)>,
    frames: Vec<StereoFrame>,
}

impl PcmQueue {
    pub(crate) fn clear(&mut self) {
        self.batches.clear();
        self.frames.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The present end, for [`Self::truncate`].
    pub(crate) fn mark(&self) -> (usize, usize) {
        (self.batches.len(), self.frames.len())
    }

    /// Forget what was pushed after `mark`.
    pub(crate) fn truncate(&mut self, (batches, frames): (usize, usize)) {
        self.batches.truncate(batches);
        self.frames.truncate(frames);
    }

    pub(crate) fn batches(&self) -> impl Iterator<Item = (Ratio, &[StereoFrame])> {
        let ends = self
            .batches
            .iter()
            .skip(1)
            .map(|&(_, start)| start)
            .chain(std::iter::once(self.frames.len()));
        self.batches
            .iter()
            .zip(ends)
            .map(move |(&(rate, start), end)| (rate, &self.frames[start..end]))
    }

    /// Emulated seconds held, for the pace of the rate law.
    #[allow(clippy::cast_precision_loss)] // Host estimate only.
    fn seconds(&self) -> f64 {
        self.batches()
            .filter(|(rate, _)| rate.numerator != 0)
            .map(|(rate, frames)| {
                frames.len() as f64 * rate.denominator.get() as f64 / rate.numerator as f64
            })
            .sum()
    }

    #[allow(clippy::cast_precision_loss)] // Host estimate only. Resampler phase remains exact.
    fn expected_output(&self, device_rate: NonZeroU32, base: f64) -> f64 {
        // Excludes the live rate correction intentionally; it is second-order.
        if base <= 0.0 {
            return 0.0;
        }
        self.batches()
            .filter(|(rate, frames)| rate.numerator != 0 && !frames.is_empty())
            .map(|(rate, frames)| {
                frames.len() as f64 * f64::from(device_rate.get()) * rate.denominator.get() as f64
                    / rate.numerator as f64
                    / base
            })
            .sum()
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
