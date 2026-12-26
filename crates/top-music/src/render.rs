// SPDX-License-Identifier: MPL-2.0
//! Canonical offline 48 kHz playback through the shared board audio rigs
//! (Mega Drive, SMS/GG/SG-1000, Neo Geo CD/AES/MVS, Atari 2600 TIA, Neo Geo
//! Pocket, and Game Boy `top-gb-apu` via `top_sound_rig::gb::GbRig`).

mod resample;
pub mod wav;

pub use resample::resample_44100;

use crate::{Expansion, RenderProfile, Song, System, compiler};
use std::fmt;
use std::num::NonZeroU32;
pub use top_sound_rig::a2600::TiaChannel;
pub use top_sound_rig::gb::GbChannel;
pub use top_sound_rig::lynx::LynxChannel;
pub use top_sound_rig::neogeo::NeoGeoChannel;
pub use top_sound_rig::ngcd::NgcdChannel;
pub use top_sound_rig::sms::{OutputSource, SmsChannel};
use top_sound_rig::{
    BoardRig, EventLog, SoundRig,
    a2600::{BOOT_LINES, TiaRig, TiaWrite},
    a7800::{A7800Rig, A7800Write},
    gb::{self, GbRig, GbVariant, GbWrite},
    lynx::{Board as LynxBoard, LynxRig, LynxWrite},
    neogeo::{Board as NeoGeoBoard, NeoGeoRig, NeoGeoWrite},
    ngcd::{NgcdRig, NgcdWrite},
    ngp::{NgpRig, NgpWrite},
    sms::{SmsRig, SmsWrite},
};
pub use top_sound_rig::{ExpansionChannel, MdChannel, RATE};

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
    Stem,
    Allocation(std::collections::TryReserveError),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => error.fmt(out),
            Self::Stem => out.write_str("stem does not belong to the selected board"),
            Self::Length => out.write_str("render duration exceeds supported range"),
            Self::Allocation(error) => write!(out, "could not allocate render frames ({error})"),
        }
    }
}

impl std::error::Error for Error {}

/// Compiled schedule and exact output length, reusable for the mix and stems.
pub struct Renderer {
    events: Events,
    profile: RenderProfile,
    expansion: Expansion,
    end: u64,
    loop_start: u64,
    passes: u32,
    tail_ticks: u64,
    frames: u64,
    fade_samples: u64,
}

enum Events {
    Md(EventLog),
    Sms(EventLog<SmsWrite>),
    Ngcd(EventLog<NgcdWrite>, Vec<u8>),
    NeoGeo(EventLog<NeoGeoWrite>, NeoGeoBoard, Vec<u8>, Option<Vec<u8>>),
    Tia(EventLog<TiaWrite>),
    A7800(EventLog<A7800Write>),
    Ngp(EventLog<NgpWrite>),
    Lynx(EventLog<LynxWrite>, LynxBoard),
    Gb(EventLog<GbWrite>, GbVariant),
}

/// Source of one stem on the selected board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    Md(MdChannel),
    Sms(SmsChannel),
    Expansion(ExpansionChannel),
    Ngcd(NgcdChannel),
    NeoGeo(NeoGeoChannel),
    Tia(TiaChannel),
    A7800(u8),
    Lynx(LynxChannel),
    Gb(GbChannel),
}

/// The board rig over one compiled event stream.
type EventRig<'a> = BoardRig<
    &'a EventLog,
    &'a EventLog<SmsWrite>,
    &'a EventLog<NgcdWrite>,
    &'a EventLog<TiaWrite>,
    &'a EventLog<NgpWrite>,
    &'a EventLog<NeoGeoWrite>,
    &'a EventLog<LynxWrite>,
    &'a EventLog<GbWrite>,
    &'a EventLog<A7800Write>,
>;

impl Renderer {
    /// Prepare a zero-based subsong using the song's render profile.
    ///
    /// # Errors
    /// Returns compiler diagnostics or a duration overflow.
    pub fn new(song: &Song, subsong: usize, options: Options) -> Result<Self, Error> {
        let profile = song.render_profile;
        let hz = u128::from(profile.tick_hz());
        let (events, end, loop_start) = compile_events(song, subsong)?;
        let passes = loop_start.map_or(1, |_| options.loops.get());
        let loop_start = loop_start.unwrap_or(0);
        let music_end = (end - loop_start)
            .checked_mul(u64::from(passes))
            .and_then(|length| loop_start.checked_add(length))
            .ok_or(Error::Length)?;
        let rate = u128::from(RATE);
        let (frames, tail_ticks) = if song.target == System::Gb {
            let base_frames = gb::closed_sample_count(music_end);
            let total_frames = base_frames
                .checked_add(options.tail_samples)
                .ok_or(Error::Length)?;
            let tail_ticks = if options.tail_samples == 0 {
                0
            } else {
                let tail_end = gb::boundary_tick(total_frames)
                    .and_then(|tick| tick.checked_add(1))
                    .ok_or(Error::Length)?;
                tail_end - music_end
            };
            (total_frames, tail_ticks)
        } else if song.target == System::Lynx {
            // Lynx closes sample `i` at B(i + 1) = floor((i + 1) * 1_000 / 3)
            // strictly before the exclusive cut (ADR-0027 §1.5).
            let base = (u128::from(music_end) * 3)
                .div_ceil(1_000)
                .saturating_sub(1);
            let total = base + u128::from(options.tail_samples);
            let tail_ticks = if options.tail_samples == 0 {
                0
            } else {
                let tail_end = u64::try_from(total * 1_000 / 3 + 1).map_err(|_| Error::Length)?;
                tail_end - music_end
            };
            let frames = u64::try_from(total).map_err(|_| Error::Length)?;
            (frames, tail_ticks)
        } else {
            // The frame at floor(index * hz / rate) is pending at an exact cut.
            let total =
                (u128::from(music_end) * rate).div_ceil(hz) + u128::from(options.tail_samples);
            let tail_ticks = if options.tail_samples == 0 {
                0
            } else {
                let tail_end = u64::try_from(total * hz / rate).map_err(|_| Error::Length)?;
                tail_end - music_end
            };
            let frames = u64::try_from(total).map_err(|_| Error::Length)?;
            (frames, tail_ticks)
        };
        Ok(Self {
            events,
            profile,
            expansion: song.expansion,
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
        self.render_source(channel.map(Channel::Md))
    }

    /// Return the mix or a board-specific stem at 48 kHz.
    ///
    /// # Errors
    /// Returns an error for an incompatible stem or an unallocatable buffer.
    ///
    /// # Panics
    /// Panics if the prepared profile has no matching audio board.
    pub fn render_source(&self, channel: Option<Channel>) -> Result<Vec<Frame>, Error> {
        let mut rig = self.build_rig(channel)?;
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(usize::try_from(self.frames).map_err(|_| Error::Length)?)
            .map_err(Error::Allocation)?;
        // Board rigs disagree on the emit index (frame ordinal vs absolute
        // tick for NGCD), so the fade position is the push ordinal.
        let mut emit = |_index, frame| {
            let index = frames.len() as u64;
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

    fn build_rig(&self, channel: Option<Channel>) -> Result<EventRig<'_>, Error> {
        Ok(match &self.events {
            Events::Md(events) => {
                let mut rig =
                    SoundRig::with_expansion(events, self.profile.is_pal(), self.expansion.audio());
                match channel {
                    Some(Channel::Md(source)) => rig.solo(Some(source)),
                    Some(Channel::Expansion(source)) if rig.solo_expansion(source) => (),
                    Some(_) => return Err(Error::Stem),
                    None => (),
                }
                BoardRig::Md(Box::new(rig))
            }
            Events::Sms(events) => {
                let mut rig = SmsRig::new(events, self.profile.sms_board().expect("8-bit board"));
                rig.solo(match channel {
                    Some(Channel::Sms(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::Sms(Box::new(rig))
            }
            Events::Ngcd(events, pcm) => {
                let mut rig = NgcdRig::new(events, pcm);
                rig.solo(match channel {
                    Some(Channel::Ngcd(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::Ngcd(Box::new(rig))
            }
            Events::NeoGeo(events, board, va, vb) => {
                let mut rig = NeoGeoRig::new(events, *board, va, vb.as_deref());
                rig.solo(match channel {
                    Some(Channel::NeoGeo(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::NeoGeo(Box::new(rig))
            }
            Events::Tia(events) => {
                let mut rig = TiaRig::with_boot(events, self.profile.is_pal(), BOOT_LINES);
                rig.solo(match channel {
                    Some(Channel::Tia(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::A2600(Box::new(rig))
            }
            Events::A7800(events) => {
                let mut rig = A7800Rig::new(events, self.profile.is_pal());
                match channel {
                    Some(Channel::A7800(column)) if rig.solo(column) => (),
                    Some(_) => return Err(Error::Stem),
                    None => (),
                }
                BoardRig::A7800(Box::new(rig))
            }
            Events::Ngp(events) => {
                if channel.is_some() {
                    return Err(Error::Stem);
                }
                BoardRig::Ngp(Box::new(NgpRig::new(events)))
            }
            Events::Lynx(events, board) => {
                let mut rig = LynxRig::new(events, *board);
                rig.solo(match channel {
                    Some(Channel::Lynx(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::Lynx(Box::new(rig))
            }
            Events::Gb(events, variant) => {
                let mut rig = GbRig::new(events, *variant);
                rig.solo(match channel {
                    Some(Channel::Gb(source)) => Some(source),
                    Some(_) => return Err(Error::Stem),
                    None => None,
                });
                BoardRig::Gb(Box::new(rig))
            }
        })
    }
}

fn compile_events(song: &Song, subsong: usize) -> Result<(Events, u64, Option<u64>), Error> {
    let profile = song.render_profile;
    let opts = compiler::Options::default();
    if song.target == System::Md {
        let compiled = compiler::compile(song, subsong, opts).map_err(Error::Compile)?;
        let end = compiled.driver.end_time();
        let start = compiled
            .driver
            .loop_tick()
            .map(|field| field as u64 * profile.field_ticks());
        Ok((Events::Md(compiled.events), end, start))
    } else if song.target == System::Ngcd {
        let compiled = compiler::ngcd::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Ngcd(compiled.events, compiled.pcm), end, start))
    } else if song.target == System::NeoGeo {
        let compiled = compiler::neogeo::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        let vb = (!compiled.vb.is_empty()).then_some(compiled.vb);
        Ok((
            Events::NeoGeo(compiled.events, compiled.board, compiled.va, vb),
            end,
            start,
        ))
    } else if song.target == System::A2600 {
        let compiled = compiler::tia::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Tia(compiled.events), end, start))
    } else if song.target == System::A7800 {
        let compiled = compiler::a7800::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::A7800(compiled.events), end, start))
    } else if song.target == System::Ngp {
        let compiled = compiler::ngp::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Ngp(compiled.events), end, start))
    } else if song.target == System::Lynx {
        let compiled = compiler::lynx::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Lynx(compiled.events, compiled.board), end, start))
    } else if song.target == System::Gb {
        let compiled = compiler::gb::compile(song, subsong, opts).map_err(Error::Compile)?;
        let variant = profile
            .gb_variant()
            .ok_or(Error::Compile(compiler::Error::Target))?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Gb(compiled.events, variant), end, start))
    } else {
        let compiled = compiler::sms::compile(song, subsong, opts).map_err(Error::Compile)?;
        let (end, start) = (compiled.end_time(), compiled.loop_time());
        Ok((Events::Sms(compiled.events), end, start))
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
