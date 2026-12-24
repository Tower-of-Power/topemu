// SPDX-License-Identifier: MPL-2.0
//! The living room's navigation sounds (UX-D5, ADR-0024 §10).
//!
//! Four short cues, one per [`NavSound`], made here from sine waves and an
//! envelope; no sound file ships and nothing is sampled from anywhere. They
//! are off by default ("Navigation sounds" on the Library page of
//! Settings), silent while the output is muted, and played at the app's
//! main volume through the shared output: the same logical device the game,
//! the soundtrack player and the music editor use (`audio`).
//!
//! # Cues
//!
//! | cue    | sound                                               |
//! |--------|-----------------------------------------------------|
//! | Move   | 35 ms at 1046.5 Hz, quiet                           |
//! | Select | 70 ms gliding up from 784 Hz to 1175 Hz             |
//! | Back   | 70 ms gliding down from 880 Hz to 587 Hz            |
//! | Error  | two 55 ms pulses at 196 Hz, 30 ms apart             |
//!
//! Every segment rises over 4 ms and falls to silence by its end, so a cue
//! never clicks. The waveform is a pure function of the cue: the same cue
//! gives the same samples on every run and every machine.
//!
//! # Playback
//!
//! 1. A pass's cues reduce to its last one: a burst of presses never builds
//!    a queue of tones behind the focus.
//! 2. The cue goes into a push stream at 44.1 kHz stereo (`CddaStream`),
//!    so SDL converts it for the device. Queuing never waits; a stream with
//!    more than [`BACKLOG`] sectors still queued skips the cue.
//! 3. The stream is dropped once it has played everything, and at once when
//!    the output it was made on is gone (a driver, device or latency change
//!    reopens the output, UX-A9), so it never holds an old device open.
//!
//! References: `docs/adr/0024-living-room.md` §10;
//! `crates/top-platform-sdl/src/audio.rs` (`CddaStream`).
use std::{f64::consts::TAU, io};

use top_platform_sdl::{CddaStream, SdlAudioOutput};
use top_runtime::MasterVolume;
use top_ui::living_room::NavSound;

use super::audio::DesktopAudio;

/// Samples per second of the generated cues.
const RATE: u32 = 44_100;
/// Stereo frames in one 2352-byte sector of the push stream.
const SECTOR_FRAMES: usize = 588;
/// Sectors still queued above which a new cue is skipped.
const BACKLOG: u32 = 12;
/// The rise at the start of every segment, in samples (4 ms).
const ATTACK: u32 = RATE * 4 / 1000;

/// One part of a cue: a sine gliding between two pitches, or silence.
#[derive(Clone, Copy, Debug)]
struct Segment {
    from_hz: f64,
    to_hz: f64,
    millis: u32,
    /// Peak level, as a fraction of full scale.
    level: f64,
}

const fn tone(from_hz: f64, to_hz: f64, millis: u32, level: f64) -> Segment {
    Segment {
        from_hz,
        to_hz,
        millis,
        level,
    }
}

const MOVE: [Segment; 1] = [tone(1_046.5, 1_046.5, 35, 0.14)];
const SELECT: [Segment; 1] = [tone(784., 1_175., 70, 0.2)];
const BACK: [Segment; 1] = [tone(880., 587., 70, 0.18)];
const ERROR: [Segment; 3] = [
    tone(196., 196., 55, 0.22),
    tone(196., 196., 30, 0.),
    tone(196., 196., 55, 0.22),
];

const fn segments(sound: NavSound) -> &'static [Segment] {
    match sound {
        NavSound::Move => &MOVE,
        NavSound::Select => &SELECT,
        NavSound::Back => &BACK,
        NavSound::Error => &ERROR,
    }
}

/// The cue as levels in `-1.0..=1.0`, mono, at [`RATE`].
fn wave(sound: NavSound) -> Vec<f64> {
    let mut levels = Vec::new();
    for segment in segments(sound) {
        let count = RATE * segment.millis / 1000;
        let length = f64::from(count.max(1));
        let mut phase = 0.;
        for at in 0..count {
            let done = f64::from(at) / length;
            let rise = (f64::from(at) / f64::from(ATTACK)).min(1.);
            let fall = (1. - done).powi(2);
            let hz = segment.from_hz + (segment.to_hz - segment.from_hz) * done;
            levels.push(segment.level * rise * fall * f64::sin(phase));
            phase = (phase + TAU * hz / f64::from(RATE)) % TAU;
        }
    }
    levels
}

/// One level as a 16-bit sample.
#[allow(clippy::cast_possible_truncation)] // Clamped to the i16 range first.
fn sample(level: f64) -> i16 {
    (level.clamp(-1., 1.) * f64::from(i16::MAX)).round() as i16
}

/// The cue as 16-bit samples, mono, at [`RATE`].
fn samples(sound: NavSound) -> Vec<i16> {
    wave(sound).into_iter().map(sample).collect()
}

/// Mono samples as whole stereo sectors of little-endian 16-bit frames,
/// the last one padded with silence.
fn sectors(samples: &[i16]) -> Vec<[u8; 2352]> {
    samples
        .chunks(SECTOR_FRAMES)
        .map(|chunk| {
            let mut sector = [0_u8; 2352];
            for (frame, sample) in sector.as_chunks_mut::<4>().0.iter_mut().zip(chunk) {
                let [low, high] = sample.to_le_bytes();
                frame.copy_from_slice(&[low, high, low, high]);
            }
            sector
        })
        .collect()
}

/// What a pass queues for its cues: the last cue's sectors, or nothing
/// when the sounds are off or the output is muted or at zero.
fn pass_sectors(sounds: &[NavSound], enabled: bool, volume: MasterVolume) -> Vec<[u8; 2352]> {
    if !enabled || volume.muted || volume.percent() == 0 {
        return Vec::new();
    }
    sounds
        .last()
        .map_or_else(Vec::new, |sound| sectors(&samples(*sound)))
}

/// The cue player: one push stream on the shared output, kept only while
/// it has something to play.
#[derive(Default)]
pub(super) struct NavSounds {
    /// The stream and the output device it was made on.
    stream: Option<(u32, CddaStream)>,
    /// A failure was logged already; the next ones stay quiet.
    failed: bool,
}

impl NavSounds {
    /// Queues this pass's cue. Never waits for the device.
    /// # Errors
    /// Returns SDL errors opening the output or queuing the cue.
    fn queue(
        &mut self,
        audio: &mut DesktopAudio,
        sounds: &[NavSound],
        enabled: bool,
        volume: MasterVolume,
    ) -> io::Result<()> {
        let sectors = pass_sectors(sounds, enabled, volume);
        let Some(last) = sectors.len().checked_sub(1) else {
            return Ok(());
        };
        self.tick(audio);
        if self.stream.is_none() {
            let output = audio.ensure_output()?;
            let device = output.device_id();
            self.stream = Some((device, output.cdda_stream()?));
        }
        let Some((_, stream)) = &self.stream else {
            return Ok(());
        };
        if stream.queued_sectors()? > BACKLOG {
            return Ok(());
        }
        stream.set_volume(volume, 100)?;
        for (index, sector) in sectors.iter().enumerate() {
            stream.put(sector, index == last)?;
        }
        Ok(())
    }

    /// Drops the stream now, cue or not. A live stream holds the output
    /// open and counts as busy, so this comes before every reopen or
    /// driver switch (UX-A9).
    pub(super) fn close(&mut self) {
        self.stream = None;
    }

    /// Drops the stream once it has played everything, or when the output
    /// it was made on is no longer the open one.
    pub(super) fn tick(&mut self, audio: &DesktopAudio) {
        let current = audio.output().map(SdlAudioOutput::device_id);
        let keep = self.stream.as_ref().is_some_and(|(device, stream)| {
            Some(*device) == current && stream.queued_sectors().is_ok_and(|queued| queued > 0)
        });
        if !keep {
            self.stream = None;
        }
    }
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> super::Desktop<I> {
    /// Plays the living room's cues of this pass when the player turned
    /// navigation sounds on. A failure is logged once and never shown: a
    /// missing sound must not interrupt the sofa.
    pub(super) fn play_nav_sounds(&mut self, sounds: &[NavSound]) {
        let enabled = self.config.settings.living_room_sounds;
        let volume = self.config.settings.master_volume;
        if let Err(error) = self
            .nav_sounds
            .queue(&mut self.audio, sounds, enabled, volume)
            && !std::mem::replace(&mut self.nav_sounds.failed, true)
        {
            self.diagnostic(format_args!("Navigation sound failed: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [NavSound; 4] = [
        NavSound::Move,
        NavSound::Select,
        NavSound::Back,
        NavSound::Error,
    ];

    #[test]
    fn closing_drops_a_cue_still_playing() {
        crate::sdl_tests::on_sdl_thread(|| {
            let _headless = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let mut sounds = NavSounds::default();
            let full = MasterVolume::new(100, false);
            sounds
                .queue(&mut audio, &[NavSound::Select], true, full)
                .unwrap();
            assert!(sounds.stream.is_some(), "the cue holds a stream");
            sounds.close();
            assert!(sounds.stream.is_none(), "closing lets the output go");
            // Closing twice, or with nothing open, is harmless.
            sounds.close();
            sounds.tick(&audio);
            assert!(sounds.stream.is_none());
        });
    }

    #[test]
    fn every_cue_is_short_finite_bounded_and_deterministic() {
        for sound in ALL {
            let levels = wave(sound);
            assert!(!levels.is_empty(), "{sound:?}");
            // At most a fifth of a second.
            assert!(
                levels.len() <= usize::try_from(RATE / 5).unwrap(),
                "{sound:?}"
            );
            assert!(levels.iter().all(|level| level.is_finite()), "{sound:?}");
            assert!(
                levels.iter().all(|level| level.abs() <= 0.25),
                "{sound:?} is too loud"
            );
            // It starts and ends in silence, so it never clicks.
            assert!(levels[0].abs() < 1e-9, "{sound:?}");
            assert!(levels.last().unwrap().abs() < 0.01, "{sound:?}");
            assert_eq!(samples(sound), samples(sound), "{sound:?}");
            assert!(
                samples(sound).iter().any(|sample| *sample != 0),
                "{sound:?}"
            );
        }
    }

    #[test]
    fn the_four_cues_differ() {
        for (index, a) in ALL.iter().enumerate() {
            for b in &ALL[index + 1..] {
                assert_ne!(samples(*a), samples(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn sectors_are_whole_stereo_frames_padded_with_silence() {
        let mono = samples(NavSound::Move);
        let packed = sectors(&mono);
        assert_eq!(packed.len(), mono.len().div_ceil(SECTOR_FRAMES));
        let frames: Vec<[i16; 2]> = packed
            .iter()
            .flat_map(|sector| sector.as_chunks::<4>().0)
            .map(|frame| {
                [
                    i16::from_le_bytes([frame[0], frame[1]]),
                    i16::from_le_bytes([frame[2], frame[3]]),
                ]
            })
            .collect();
        for (index, [left, right]) in frames.iter().enumerate() {
            assert_eq!(left, right, "both channels carry the cue");
            assert_eq!(*left, mono.get(index).copied().unwrap_or(0));
        }
    }

    #[test]
    fn nothing_plays_when_off_muted_or_silent() {
        let cues = [NavSound::Move, NavSound::Select];
        let full = MasterVolume::new(100, false);
        assert!(pass_sectors(&cues, false, full).is_empty());
        assert!(pass_sectors(&cues, true, MasterVolume::new(100, true)).is_empty());
        assert!(pass_sectors(&cues, true, MasterVolume::new(0, false)).is_empty());
        assert!(pass_sectors(&[], true, full).is_empty());
        // A burst plays its last cue only.
        assert_eq!(
            pass_sectors(&cues, true, full),
            sectors(&samples(NavSound::Select))
        );
    }
}
