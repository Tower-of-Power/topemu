// SPDX-License-Identifier: MPL-2.0
//! MSU-1 revision 2 (FXPAK profile) cartridge device (`$2000–$2007` in banks
//! `$00–$3F` / `$80–$BF`), deterministic 44,100 Hz -> 48,000 Hz integer
//! box-integration resampler, and S-DSP mixing (`cart.rs` §§4–8, ADR-0028 §7).

use alloc::sync::Arc;
use top_audio::SnesMixer;
use top_cart::snes::{
    MSU1_MAX_DATA_LEN, MSU1_REVISION, MSU1_SIGNATURE, Msu1Manifest, Msu1ManifestError,
    Msu1ReadError, Msu1Source,
};
use top_state::pod_struct;
use top_time::Time;

use super::super::{Board, audio::AudioClock};

/// Common subticks per 48,000 Hz output interval (`44,100 / gcd(44,100, 48,000) = 147`).
pub(in crate::snes) const SUBTICKS_PER_OUT: u16 = 147;
/// Common subticks per 44,100 Hz MSU-1 input frame (`48,000 / gcd(44,100, 48,000) = 160`).
pub(in crate::snes) const SUBTICKS_PER_IN: u64 = 160;

const STATUS_DATA_BUSY: u8 = 0x80;
const STATUS_AUDIO_BUSY: u8 = 0x40;
const STATUS_REPEAT: u8 = 0x20;
const STATUS_PLAYING: u8 = 0x10;
const STATUS_TRACK_ERROR: u8 = 0x08;

/// Saved single-entry MSU-1 audio resume point (`$2007` bit 2 when play is clear).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Msu1Resume {
    pub track: u16,
    pub frame: u64,
}

pod_struct!(Msu1Resume {
    1 => track: u16,
    2 => frame: u64,
});

/// Complete deterministic mutable state of an attached MSU-1 device.
///
/// Serialized in `Scalars` under exclusive POD tag `33`. Host caches, file
/// handles, and read-ahead buffers are derived from immutable media and never
/// enter this struct (`cart.rs` §8).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Msu1Scalars {
    /// 32-bit data seek address latch (`$2000–$2003`); `$2003` commits to `data_cursor`.
    pub seek_latch: u32,
    /// Live 64-bit byte cursor into `.msu` data (avoids 32-bit EOF wrap on 4 GiB media).
    pub data_cursor: u64,
    /// 16-bit track selector latch (`$2004–$2005`); `$2005` commits selection.
    pub track_latch: u16,
    /// Currently selected 16-bit track number.
    pub current_track: u16,
    /// Next 44,100 Hz stereo frame index to consume on `current_track`.
    pub track_frame: u64,
    /// Single saved `(track, next_frame)` resume point, consumed once on matching selection.
    pub resume: Option<Msu1Resume>,
    /// Linear output volume (`0` silent, `255` unity).
    pub volume: u8,
    /// Audio playback active flag (`$2000` bit 4).
    pub playing: bool,
    /// Audio repeat flag (`$2000` bit 5).
    pub repeat: bool,
    /// Missing or invalid track flag (`$2000` bit 3).
    pub track_error: bool,
    /// Optional guest-visible data-seek completion master edge (`None` in immediate profile).
    pub data_busy_until: Option<u64>,
    /// Optional guest-visible audio-seek completion master edge (`None` in immediate profile).
    pub audio_busy_until: Option<u64>,
    /// Next 44,100 Hz sample edge index due to fire (`>= 1` after power-on).
    pub sample_edge: u64,
    /// Subticks (`0..=147`) integrated so far in the current open 48 kHz interval.
    pub resampler_elapsed: u16,
    /// Integrated stereo area (`held * dt`) over `0..resampler_elapsed` in `1/147` units.
    pub resampler_area: [i64; 2],
    /// Current scaled+muted stereo sample held from the latest 44,100 Hz edge.
    pub held: [i16; 2],
}

pod_struct!(Msu1Scalars {
    1 => seek_latch: u32,
    2 => data_cursor: u64,
    3 => track_latch: u16,
    4 => current_track: u16,
    5 => track_frame: u64,
    6 => resume: Option<Msu1Resume>,
    7 => volume: u8,
    8 => playing: bool,
    9 => repeat: bool,
    10 => track_error: bool,
    11 => data_busy_until: Option<u64>,
    12 => audio_busy_until: Option<u64>,
    13 => sample_edge: u64,
    14 => resampler_elapsed: u16,
    15 => resampler_area: [i64; 2],
    16 => held: [i16; 2],
});

impl Default for Msu1Scalars {
    fn default() -> Self {
        Self {
            seek_latch: 0,
            data_cursor: 0,
            track_latch: 0,
            current_track: 0,
            track_frame: 0,
            resume: None,
            volume: 0,
            playing: false,
            repeat: false,
            track_error: true,
            data_busy_until: None,
            audio_busy_until: None,
            sample_edge: 1,
            resampler_elapsed: 0,
            resampler_area: [0; 2],
            held: [0; 2],
        }
    }
}

impl Msu1Scalars {
    /// Cold power-on state for an attached MSU-1 manifest (`cart.rs` §6).
    #[must_use]
    pub fn power_on(manifest: &Msu1Manifest) -> Self {
        Self {
            seek_latch: 0,
            data_cursor: 0,
            track_latch: 0,
            current_track: 0,
            track_frame: 0,
            resume: None,
            volume: 0,
            playing: false,
            repeat: false,
            track_error: !manifest.has_track(0),
            data_busy_until: None,
            audio_busy_until: None,
            sample_edge: 1,
            resampler_elapsed: 0,
            resampler_area: [0; 2],
            held: [0; 2],
        }
    }

    /// Warm reset preserving the power-on 44.1 kHz / 48 kHz audio timeline.
    pub(in crate::snes) fn reset(&mut self, manifest: &Msu1Manifest) {
        let sample_edge = self.sample_edge;
        let resampler_elapsed = self.resampler_elapsed;
        let resampler_area = self.resampler_area;
        *self = Self {
            track_error: !manifest.has_track(0),
            sample_edge,
            resampler_elapsed,
            resampler_area,
            ..Self::default()
        };
    }

    #[must_use]
    pub const fn data_busy(&self) -> bool {
        self.data_busy_until.is_some()
    }

    #[must_use]
    pub const fn audio_busy(&self) -> bool {
        self.audio_busy_until.is_some()
    }

    /// Guest-visible `$2000` status register byte (`cart.rs` register map).
    #[must_use]
    pub const fn status(&self) -> u8 {
        (if self.data_busy() {
            STATUS_DATA_BUSY
        } else {
            0
        }) | (if self.audio_busy() {
            STATUS_AUDIO_BUSY
        } else {
            0
        }) | (if self.repeat { STATUS_REPEAT } else { 0 })
            | (if self.playing { STATUS_PLAYING } else { 0 })
            | (if self.track_error {
                STATUS_TRACK_ERROR
            } else {
                0
            })
            | MSU1_REVISION
    }

    /// Side-effect-free peek of `$2000..=$2007` (never consumes data or performs I/O).
    ///
    /// # Panics
    /// Never panics by construction: constant indices `0..=5` lie within the 6-byte `MSU1_SIGNATURE` array.
    #[must_use]
    pub const fn peek(&self, reg: u16) -> u8 {
        match reg {
            0x2000 => self.status(),
            0x2002 => MSU1_SIGNATURE[0],
            0x2003 => MSU1_SIGNATURE[1],
            0x2004 => MSU1_SIGNATURE[2],
            0x2005 => MSU1_SIGNATURE[3],
            0x2006 => MSU1_SIGNATURE[4],
            0x2007 => MSU1_SIGNATURE[5],
            _ => 0,
        }
    }

    /// Apply one guest write to `$2000..=$2007` (`cart.rs` §§5–6).
    pub(in crate::snes) fn write_register(&mut self, reg: u16, data: u8, manifest: &Msu1Manifest) {
        match reg {
            0x2000..=0x2003 => {
                let mut bytes = self.seek_latch.to_le_bytes();
                bytes[usize::from(reg - 0x2000)] = data;
                self.seek_latch = u32::from_le_bytes(bytes);
                if reg == 0x2003 {
                    // Immediate-readiness deterministic profile (cart.rs §5, U-1580).
                    self.data_cursor = u64::from(self.seek_latch);
                    self.data_busy_until = None;
                }
            }
            0x2004 => {
                let [_, hi] = self.track_latch.to_le_bytes();
                self.track_latch = u16::from_le_bytes([data, hi]);
            }
            0x2005 => {
                let [lo, _] = self.track_latch.to_le_bytes();
                self.track_latch = u16::from_le_bytes([lo, data]);
                self.select_track(self.track_latch, manifest);
            }
            0x2006 => {
                self.volume = data;
            }
            0x2007 => {
                if self.audio_busy() || self.track_error {
                    return;
                }
                let play = data & 0x01 != 0;
                let rep = data & 0x02 != 0;
                let save_resume = data & 0x04 != 0;
                self.playing = play;
                self.repeat = rep;
                if !play && save_resume {
                    self.resume = Some(Msu1Resume {
                        track: self.current_track,
                        frame: self.track_frame,
                    });
                }
            }
            _ => {}
        }
    }

    fn select_track(&mut self, track: u16, manifest: &Msu1Manifest) {
        self.playing = false;
        self.repeat = false;
        self.audio_busy_until = None;
        self.current_track = track;
        let Some(desc) = manifest.track(track) else {
            self.track_error = true;
            self.track_frame = 0;
            return;
        };
        self.track_error = false;
        if let Some(saved) = self.resume
            && saved.track == track
        {
            self.resume = None;
            self.track_frame = if saved.frame < desc.frame_count {
                saved.frame
            } else {
                0
            };
        } else {
            self.track_frame = 0;
        }
    }

    fn integrate_to(&mut self, elapsed: u16) {
        let span = i64::from(elapsed.saturating_sub(self.resampler_elapsed));
        for (area, value) in self.resampler_area.iter_mut().zip(self.held) {
            *area += i64::from(value) * span;
        }
        self.resampler_elapsed = elapsed;
    }

    /// Execute one exact 44,100 Hz sample edge at subtick offset `subtick` (`0..147`)
    /// inside the current open 48 kHz output interval.
    ///
    /// Reads PCM from `source` BEFORE mutating any guest or resampler state so
    /// a host cache miss or I/O error leaves the machine 100% unchanged.
    pub(in crate::snes) fn step_sample_edge(
        &mut self,
        subtick: u16,
        dsp_muted: bool,
        source: &dyn Msu1Source,
    ) -> Result<(), Msu1ReadError> {
        let next_frame = if self.playing && !self.track_error && !self.audio_busy() {
            if let Some(track) = source.manifest().track(self.current_track) {
                if self.track_frame < track.frame_count {
                    let raw = source.read_pcm_frame(self.current_track, self.track_frame)?;
                    Some((raw, track.frame_count, track.loop_frame))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        self.integrate_to(subtick);

        if let Some((raw, frame_count, loop_frame)) = next_frame {
            self.track_frame += 1;
            if self.track_frame >= frame_count {
                if self.repeat {
                    self.track_frame = u64::from(loop_frame);
                } else {
                    self.playing = false;
                    self.track_frame = 0;
                }
            }
            self.held = if dsp_muted {
                [0, 0]
            } else {
                scale_volume(raw, self.volume)
            };
        } else {
            self.held = [0, 0];
        }

        self.sample_edge += 1;
        Ok(())
    }

    /// Close the current 48 kHz output interval (`147` subticks) and return the
    /// box-integrated MSU-1 stereo sample before final summing with S-DSP.
    #[must_use]
    pub(in crate::snes) fn close_output_interval(&mut self) -> [i16; 2] {
        self.integrate_to(SUBTICKS_PER_OUT);
        let divisor = i64::from(SUBTICKS_PER_OUT);
        let stereo = self.resampler_area.map(|area| {
            let mean = (area / divisor).clamp(i64::from(i16::MIN), i64::from(i16::MAX));
            i16::try_from(mean).unwrap_or_default()
        });
        self.resampler_elapsed = 0;
        self.resampler_area = [0; 2];
        stereo
    }

    /// Structural scalar invariants checked on savestate validation.
    #[must_use]
    pub(in crate::snes) fn valid(&self, master: u64) -> bool {
        self.data_cursor <= MSU1_MAX_DATA_LEN
            && !(self.track_error && self.playing)
            && self.sample_edge >= 1
            && self.resampler_elapsed <= SUBTICKS_PER_OUT
            && self
                .resampler_area
                .iter()
                .all(|area| area.unsigned_abs() <= u64::from(self.resampler_elapsed) * 32_768)
            && self.data_busy_until.is_none_or(|at| at >= master)
            && self.audio_busy_until.is_none_or(|at| at >= master)
    }

    /// Cut-time audio phase consistency against the board clock and S-DSP mixer.
    #[must_use]
    pub(in crate::snes) fn valid_cut(&self, board: Board, mixer: SnesMixer, cut: Time) -> bool {
        let clock = AudioClock::new(board);
        let width = u128::from(clock.width());
        let cut_coord = clock.position(cut) * u128::from(SUBTICKS_PER_OUT);
        let prev_edge = self.sample_edge.saturating_sub(1);
        let prev_coord = u128::from(prev_edge) * width * u128::from(SUBTICKS_PER_IN);
        let interval_start = u128::from(mixer.index()) * u128::from(SUBTICKS_PER_OUT);
        let interval_end = interval_start + u128::from(SUBTICKS_PER_OUT);
        let prev_subtick = u128::from(prev_edge) * u128::from(SUBTICKS_PER_IN);
        let next_subtick = u128::from(self.sample_edge) * u128::from(SUBTICKS_PER_IN);
        let expected_elapsed = prev_subtick.saturating_sub(interval_start);
        prev_coord <= cut_coord
            && (prev_edge == 0 || prev_coord < cut_coord)
            && prev_subtick < interval_end
            && next_subtick >= interval_start
            && u128::from(self.resampler_elapsed) == expected_elapsed
    }
}

/// Non-serialized host attachment holding the immutable [`Msu1Source`] and
/// single-edge pre-flight scratch (never live at any cut).
pub(in crate::snes) struct Msu1Device {
    source: Arc<dyn Msu1Source>,
    preflight_data: Option<(u64, u8)>,
}

impl Msu1Device {
    pub(in crate::snes) fn new(source: Arc<dyn Msu1Source>) -> Result<Self, Msu1ManifestError> {
        source.manifest().validate()?;
        Ok(Self {
            source,
            preflight_data: None,
        })
    }

    #[must_use]
    pub(in crate::snes) fn manifest(&self) -> &Msu1Manifest {
        self.source.manifest()
    }

    #[must_use]
    pub(in crate::snes) fn source(&self) -> &dyn Msu1Source {
        &*self.source
    }

    /// Replace the host media provider after verifying exact immutable manifest
    /// identity, with zero guest-visible side effects (`cart.rs` §8).
    pub(in crate::snes) fn rebind(
        &mut self,
        source: Arc<dyn Msu1Source>,
    ) -> Result<(), Msu1ManifestError> {
        source.manifest().validate()?;
        if source.manifest() != self.source.manifest() {
            return Err(Msu1ManifestError::ManifestMismatch);
        }
        self.source = source;
        self.preflight_data = None;
        Ok(())
    }

    /// Pre-flight the imminent `$2001` read BEFORE any master-edge side effect
    /// commits, so a host cache miss pauses cleanly without partial-edge mutation.
    pub(in crate::snes) fn preflight_data_read(
        &mut self,
        state: &Msu1Scalars,
    ) -> Result<(), Msu1ReadError> {
        if state.data_busy() || state.data_cursor >= self.source.manifest().data().len {
            self.preflight_data = None;
            return Ok(());
        }
        if let Some((offset, _)) = self.preflight_data
            && offset == state.data_cursor
        {
            return Ok(());
        }
        let byte = self.source.read_data_byte(state.data_cursor)?;
        self.preflight_data = Some((state.data_cursor, byte));
        Ok(())
    }

    pub(in crate::snes) fn clear_preflight(&mut self) {
        self.preflight_data = None;
    }

    /// Consume one byte from `$2001`, advancing `data_cursor` only when in-range
    /// and ready (`cart.rs` §5).
    pub(in crate::snes) fn read_data(&mut self, state: &mut Msu1Scalars) -> u8 {
        if state.data_busy() || state.data_cursor >= self.source.manifest().data().len {
            self.preflight_data = None;
            return 0;
        }
        let offset = state.data_cursor;
        let result = match self.preflight_data.take() {
            Some((cached_offset, byte)) if cached_offset == offset => Ok(byte),
            _ => self.source.read_data_byte(offset),
        };
        if let Ok(byte) = result {
            state.data_cursor += 1;
            byte
        } else {
            0
        }
    }
}

/// Linear integer volume scaling (`sample * volume / 255`, truncating toward zero).
#[must_use]
fn scale_volume(sample: [i16; 2], volume: u8) -> [i16; 2] {
    if volume == 0 {
        return [0, 0];
    }
    if volume == u8::MAX {
        return sample;
    }
    let scale = i32::from(volume);
    sample.map(|ch| {
        let scaled = (i32::from(ch) * scale) / 255;
        i16::try_from(scaled).unwrap_or_default()
    })
}

/// Wide stereo accumulation of S-DSP and MSU-1 with a single final `i16` saturation
/// (`cart.rs` §7).
#[must_use]
pub(in crate::snes) fn mix_stereo(sdsp: [i16; 2], msu1: [i16; 2]) -> [i16; 2] {
    [0, 1].map(|ch| {
        let sum = i32::from(sdsp[ch]) + i32::from(msu1[ch]);
        let clamped = sum.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        i16::try_from(clamped).unwrap_or_default()
    })
}
