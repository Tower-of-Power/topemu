// SPDX-License-Identifier: MPL-2.0
//! Play of the audio tracks: the frame under the pickup, its samples, and the
//! pause (quirks 67-69 and 75).

use top_disc::{CdMedia, Frame, MediaFault, SectorKind};
use top_state::{Pod, StateError, pod_enum};

use super::deemphasis::Deemphasis;
use super::subcode::Subcode;
use super::{FIRST_FRAME, FRAMES, LONGEST_ACCESS};
use crate::clock::{CD_AUDIO_HZ, CD_SECTOR, GRID_HZ};

/// This many samples take a whole number of ticks, `SAMPLES_TIME`.
const SAMPLES: u64 = 49;
const SAMPLES_TIME: u64 = GRID_HZ * SAMPLES / CD_AUDIO_HZ as u64;
/// Control bit of a track with pre-emphasis.
const PRE_EMPHASIS: u8 = 1;
pub(super) const SAMPLE_BYTES: usize = 4;
pub(super) const FRAME_BYTES: usize = 2352;

const _: () = assert!(
    SAMPLES_TIME * CD_AUDIO_HZ as u64 == GRID_HZ * SAMPLES
        && SAMPLES_TIME * (FRAME_BYTES / SAMPLE_BYTES) as u64 == CD_SECTOR * SAMPLES
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    Off = 1,
    Plays = 2,
    Paused = 3,
}
pod_enum!(Mode: u8 { Off = 1, Plays = 2, Paused = 3 });

/// The player. Times are grid ticks since power-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Play {
    #[id(1)]
    mode: Mode,
    /// First frame of the range, and the one after its last.
    #[id(2)]
    pub(super) first: u32,
    #[id(3)]
    pub(super) end: u32,
    #[id(4)]
    pub(super) repeat: bool,
    /// The sound of the first frame came.
    #[id(5)]
    pub(super) begun: bool,
    /// Frame that sounds, or that the pickup looks for.
    #[id(6)]
    pub(super) frame: u32,
    /// When its sound starts, or started if there was no pause since.
    #[id(7)]
    pub(super) frame_at: u64,
    /// `samples` has that frame.
    #[id(8)]
    pub(super) loaded: bool,
    #[id(9)]
    pub(super) paused_at: u64,
    #[id(10)]
    pub(super) samples: [u8; FRAME_BYTES],
    /// Time up to which the samples went out.
    #[id(11)]
    pub(super) heard: u64,
    /// Time without sound between the end and the start of a repeated range.
    #[id(12)]
    pub(super) back: u64,
    #[id(13)]
    pub(super) subcode: Subcode,
    #[id(14)]
    pub(super) deemphasis: Deemphasis,
}

impl Play {
    pub(super) const fn new() -> Self {
        Self {
            mode: Mode::Off,
            first: 0,
            end: 0,
            repeat: false,
            begun: false,
            frame: 0,
            frame_at: 0,
            loaded: false,
            paused_at: 0,
            samples: [0; FRAME_BYTES],
            heard: 0,
            back: 0,
            subcode: Subcode::POWER_ON,
            deemphasis: Deemphasis::OFF,
        }
    }

    /// After a stop, play the frames from `first` to the one before `end`. The
    /// first one sounds at the time `at`. A way back to it takes the time
    /// `back`.
    pub(super) const fn start(&mut self, first: u32, end: u32, repeat: bool, at: u64, back: u64) {
        *self = Self {
            mode: Mode::Plays,
            first,
            end,
            repeat,
            frame: first,
            frame_at: at,
            back,
            heard: self.heard,
            subcode: self.subcode,
            ..Self::new()
        };
    }

    /// Stop, and tell whether that changed something.
    pub(super) fn stop(&mut self, now: u64) -> bool {
        let active = self.mode != Mode::Off;
        if let Some(time) = self.elapsed(now) {
            self.subcode.end(time);
        }
        *self = Self {
            heard: self.heard,
            subcode: self.subcode,
            ..Self::new()
        };
        active
    }

    /// How long the frame has sounded, without its pauses.
    fn elapsed(&self, now: u64) -> Option<u64> {
        let time = if self.paused() { self.paused_at } else { now };
        self.loaded.then(|| time.saturating_sub(self.frame_at))
    }

    pub(super) fn subcode_status(&self, now: u64) -> u8 {
        self.subcode.status(self.elapsed(now))
    }

    pub(super) fn subcode_symbol(&self, now: u64) -> u8 {
        self.subcode.symbol(self.elapsed(now))
    }

    pub(super) fn take_subcode(&mut self, now: u64) {
        self.subcode.take(self.elapsed(now));
    }

    /// Hold the sound, and tell whether there was one to hold.
    pub(super) fn pause(&mut self, now: u64) -> bool {
        let plays = self.mode == Mode::Plays;
        if plays {
            self.mode = Mode::Paused;
            self.paused_at = now;
        }
        plays
    }

    /// Go on at the same sample, and tell whether there was a pause. The pause
    /// did not stop a pickup on its way to the start of the range.
    pub(super) fn resume(&mut self, now: u64) -> bool {
        let paused = self.mode == Mode::Paused;
        if paused {
            self.mode = Mode::Plays;
            self.frame_at = if self.loaded {
                self.frame_at.saturating_add(now - self.paused_at)
            } else {
                self.frame_at.max(now)
            };
        }
        paused
    }

    pub(super) fn plays(&self) -> bool {
        self.mode == Mode::Plays
    }

    pub(super) fn paused(&self) -> bool {
        self.mode == Mode::Paused
    }

    /// Frame under the pickup while audio plays.
    pub(super) fn position(&self) -> Option<u32> {
        self.plays().then_some(self.frame)
    }

    /// Before this time the drive takes no command.
    pub(super) fn begins_at(&self) -> Option<u64> {
        (self.plays() && !self.begun).then_some(self.frame_at)
    }

    pub(super) fn next_event(&self) -> Option<u64> {
        if !self.plays() {
            None
        } else if self.loaded {
            self.frame_at.checked_add(CD_SECTOR)
        } else {
            Some(self.frame_at)
        }
    }

    /// Run the event of [`Self::next_event`]. True: the range ended.
    pub(super) fn run_event(&mut self, disc: Option<&CdMedia>) -> Result<bool, MediaFault> {
        if !self.loaded {
            self.load(disc)?;
            return Ok(false);
        }
        self.subcode.end(CD_SECTOR);
        self.loaded = false;
        self.frame += 1;
        self.frame_at = self.frame_at.saturating_add(CD_SECTOR);
        if self.frame < self.end {
            return Ok(false);
        }
        if self.repeat {
            self.frame = self.first;
            self.deemphasis = Deemphasis::OFF;
            self.frame_at = self.frame_at.saturating_add(self.back);
            return Ok(false);
        }
        Ok(self.stop(self.frame_at))
    }

    /// Everything that is not audio is silent. `samples` has the frame as it
    /// sounds, after the de-emphasis.
    fn load(&mut self, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        let mut sector = Frame::default();
        let mut control = 0;
        if let Some(disc) = disc.filter(|disc| self.frame < disc.lead_out()) {
            disc.read_normalized(self.frame, &mut sector)?;
            let track = disc.track(self.frame).checked_sub(1);
            control = track.and_then(|track| disc.control(track)).unwrap_or(0);
        }
        if sector.kind != SectorKind::Audio {
            sector.raw = [0; FRAME_BYTES];
            control = 0;
        }
        self.samples = sector.raw;
        if control & PRE_EMPHASIS != 0 {
            self.deemphasis.run(&mut self.samples);
        } else {
            self.deemphasis = Deemphasis::OFF;
        }
        self.subcode.begin(sector.subcode);
        self.loaded = true;
        self.begun = true;
        Ok(())
    }

    /// Give out each new level up to `until`, which is not after the next event.
    pub(super) fn sound(&mut self, until: u64, mut out: impl FnMut(u64, [i16; 2])) {
        let from = self.heard;
        if until <= from {
            return;
        }
        self.heard = until;
        if !self.plays() || !self.loaded {
            out(from, [0; 2]);
            return;
        }
        let end = until.min(self.frame_at.saturating_add(CD_SECTOR));
        let mut time = from.max(self.frame_at);
        // The last sample that began by then.
        let mut index = (time - self.frame_at) * SAMPLES / SAMPLES_TIME;
        while time < end {
            let [a, b, c, d] =
                core::array::from_fn(|byte| self.samples[index as usize * SAMPLE_BYTES + byte]);
            out(time, [[a, b], [c, d]].map(i16::from_le_bytes));
            index += 1;
            let offset = (index * SAMPLES_TIME).div_ceil(SAMPLES);
            time = self.frame_at.saturating_add(offset);
        }
    }

    /// Whether some sequence of commands leads to the state at the time `now`.
    pub(super) fn validate(&self, now: u64) -> Result<(), StateError> {
        let held = if self.paused() { self.paused_at } else { now };
        let frame = if self.loaded {
            self.begun && self.frame_at <= held && held - self.frame_at < CD_SECTOR
        } else {
            // A frame that the host could not read is still due.
            self.frame_at >= held && self.frame_at - held <= LONGEST_ACCESS
        };
        let range = (FIRST_FRAME..=self.frame).contains(&self.first)
            && self.frame < self.end
            && self.end <= FRAMES
            && self.back <= LONGEST_ACCESS;
        let active = range && frame && held <= now && (self.plays() || self.begun);
        if self.heard <= now && (self.mode == Mode::Off && !self.loaded || active) {
            self.deemphasis.validate()?;
            self.subcode.validate(self.elapsed(now))
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
