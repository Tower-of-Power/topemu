// SPDX-License-Identifier: MPL-2.0
//! Canonical offline playback through the shared Mega Drive audio front end.

mod resample;
pub mod wav;

pub use resample::resample_44100;

use crate::{RenderProfile, Song, compiler};
use std::fmt;
use std::num::NonZeroU32;
pub use top_sound_rig::{MdChannel, RATE};
use top_sound_rig::{SoundRig, ticks_per_second};

pub type Frame = [i16; 2];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Options {
    /// Total passes over the loop body. A one-shot song always plays once.
    pub loops: NonZeroU32,
    /// Fade over the last frames of the output, including any tail.
    pub fade_samples: u64,
    /// Additional 48 kHz frames with the chips running and no writes.
    pub tail_samples: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            loops: NonZeroU32::MIN,
            fade_samples: 0,
            tail_samples: 0,
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Compile(compiler::Error),
    Length,
    Allocation(std::collections::TryReserveError),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::Length => out.write_str("render duration exceeds supported range"),
            Self::Allocation(error) => write!(out, "could not allocate render frames ({error})"),
        }
    }
}

impl std::error::Error for Error {}

/// Compiled schedule and exact output length, reusable for the mix and stems.
pub struct Renderer {
    compiled: compiler::Compiled,
    pal: bool,
    end: u64,
    loop_start: u64,
    passes: u32,
    tail_ticks: u64,
    frames: u64,
    fade_samples: u64,
}

impl Renderer {
    /// Prepare a zero-based subsong using the song's render profile.
    ///
    /// # Errors
    /// Returns compiler diagnostics or a duration overflow.
    pub fn new(song: &Song, subsong: usize, options: Options) -> Result<Self, Error> {
        let compiled = compiler::compile(song, subsong, compiler::Options::default())
            .map_err(Error::Compile)?;
        let pal = song.render_profile == RenderProfile::Pal;
        let hz = u128::from(ticks_per_second(pal));
        let end = compiled.driver.end_time();
        let passes = compiled
            .driver
            .loop_tick()
            .map_or(1, |_| options.loops.get());
        let loop_start = compiled.driver.loop_tick().map_or(0, |field| {
            field as u64 * song.render_profile.field_mclk() * 3
        });
        let music_end = (end - loop_start)
            .checked_mul(u64::from(passes))
            .and_then(|length| loop_start.checked_add(length))
            .ok_or(Error::Length)?;
        let rate = u128::from(RATE);
        // The frame at floor(index * hz / rate) is pending at an exact cut.
        let frames = (u128::from(music_end) * rate).div_ceil(hz) + u128::from(options.tail_samples);
        let tail_ticks = if options.tail_samples == 0 {
            0
        } else {
            let tail_end = u64::try_from(frames * hz / rate).map_err(|_| Error::Length)?;
            tail_end - music_end
        };
        let frames = u64::try_from(frames).map_err(|_| Error::Length)?;
        Ok(Self {
            compiled,
            pal,
            end,
            loop_start,
            passes,
            tail_ticks,
            frames,
            fade_samples: options.fade_samples.min(frames),
        })
    }

    #[must_use]
    pub const fn frame_count(&self) -> u64 {
        self.frames
    }

    /// Return the mix or one soloed source as pre-device 48 kHz stereo PCM.
    ///
    /// # Errors
    /// Returns an error if the requested PCM buffer cannot be allocated.
    pub fn render(&self, channel: Option<MdChannel>) -> Result<Vec<Frame>, Error> {
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(usize::try_from(self.frames).map_err(|_| Error::Length)?)
            .map_err(Error::Allocation)?;
        let mut rig = SoundRig::new(&self.compiled.events, self.pal);
        rig.solo(channel);
        let mut emit = |index, frame| {
            frames.push(if index >= self.frames - self.fade_samples {
                fade(frame, self.frames - 1 - index, self.fade_samples)
            } else {
                frame
            });
        };
        rig.replay_window(0..self.end, &mut emit);
        for _ in 1..self.passes {
            rig.replay_window(self.loop_start..self.end, &mut emit);
        }
        if self.tail_ticks != 0 {
            rig.render_tail(self.tail_ticks, &mut emit);
        }
        if frames.len() as u64 != self.frame_count() {
            return Err(Error::Length);
        }
        Ok(frames)
    }
}

fn fade(frame: Frame, remaining: u64, length: u64) -> Frame {
    if length == 1 {
        return [0; 2];
    }
    frame.map(|sample| {
        let scaled = i128::from(sample) * i128::from(remaining) / i128::from(length - 1);
        i16::try_from(scaled).expect("fade cannot increase amplitude")
    })
}
