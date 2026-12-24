// SPDX-License-Identifier: MPL-2.0
//! Playing audio tracks.
//!
//! A sector on its way out stands in the memory of the drive behind the
//! buffer. What is left of its time says which sample is at the outputs.

use alloc::vec::Vec;

use top_disc::{CdMedia, Frame, MediaFault, SectorKind};
use top_scsi::{
    cd,
    position::{LEAD_IN_FRAMES, field, frames, msf},
    sense::Sense,
};

use crate::{
    Audio, BUFFER_BYTES, CdDrive, Cdb, EXECUTE, IDLE, PLAY, Reply, SECTOR_CLOCKS, State,
    command::{ADDRESS_RANGE, COMMAND_FIELD},
    profile::{last_track, lead_out, track},
    read::WRONG_MODE,
};

/// Bytes of a sector, four for each stereo sample.
pub const SECTOR_BYTES: usize = 2352;
const SAMPLES: u32 = 588;
const SAMPLE_CLOCKS: u32 = SECTOR_CLOCKS / SAMPLES;
const _: () = assert!(SECTOR_BYTES == 4 * 588 && SAMPLE_CLOCKS * SAMPLES == SECTOR_CLOCKS);

const SEQUENCE: Sense = [5, 0x2C, 0];

/// The mode page of the audio outputs, and the bits of its first parameter.
const PAGE: u8 = 0x0E;
const IMMEDIATE: u8 = 4;
const STOP_AT_TRACK: u8 = 2;
/// Channel selection and volume of the first two outputs, in the parameters.
const PORTS: [usize; 2] = [6, 8];

/// Where a sector is on the disc.
struct Place {
    track: u8,
    index: u8,
    /// INDEX 01 as a frame of the disc timeline.
    index_one: u32,
    data: bool,
    /// First sector after the track.
    end: u32,
}

fn place(disc: &CdMedia, sector: u32) -> Option<Place> {
    let frame = sector + LEAD_IN_FRAMES;
    let tracks = disc.tracks();
    let at = tracks.iter().rposition(|track| track.start <= frame)?;
    let next = tracks.get(at + 1).map(|next| next.start - LEAD_IN_FRAMES);
    Some(Place {
        track: u8::try_from(at + 1).ok()?,
        index: u8::from(frame >= tracks[at].index_one),
        index_one: tracks[at].index_one,
        data: tracks[at].data,
        end: next.unwrap_or_else(|| lead_out(disc)),
    })
}

impl State {
    pub(crate) const fn audio(&self) -> Audio {
        match self.audio {
            1 => Audio::Playing,
            2 => Audio::Paused,
            3 => Audio::Completed,
            4 => Audio::Failed,
            _ => Audio::Stopped,
        }
    }

    pub(crate) const fn end_audio(&mut self, outcome: Audio) {
        self.audio = outcome as u8;
        self.audio_loaded = false;
        self.audio_timer = 0;
        self.audio_sector = 0;
        self.audio_end = 0;
    }

    pub(crate) const fn audio_is_valid(&self) -> bool {
        match self.audio() {
            Audio::Playing | Audio::Paused => {
                self.audio_sector < self.audio_end
                    && (!self.audio_loaded || self.audio_timer <= SECTOR_CLOCKS)
                    // A job that moves the head has ended the audio.
                    && match self.job {
                        IDLE | EXECUTE => true,
                        PLAY => matches!(self.audio(), Audio::Playing),
                        _ => false,
                    }
            }
            _ => {
                self.audio_sector == 0
                    && self.audio_end == 0
                    && self.audio_timer == 0
                    && !self.audio_loaded
                    && self.job != PLAY
            }
        }
    }
}

impl CdDrive {
    /// The parameters of the audio page, if the profile has one.
    fn audio_page(&self) -> Option<&[u8]> {
        let mut pages = self.profile.pages.iter().zip(&self.state.pages);
        let (page, current) = pages.find(|(page, _)| page.code == PAGE)?;
        Some(&current[..page.default.len()])
    }

    /// The samples at the first two audio outputs, left and right. They hold
    /// for 384 clocks. An owner reads them at its own times.
    #[must_use]
    pub fn output(&self) -> [i16; 2] {
        let state = &self.state;
        if state.audio() != Audio::Playing || !state.audio_loaded {
            return [0; 2];
        }
        let sample = SAMPLES - state.audio_timer.div_ceil(SAMPLE_CLOCKS).clamp(1, SAMPLES);
        let at = BUFFER_BYTES + 4 * sample as usize;
        let bytes = &self.buffer.bytes()[at..at + 4];
        let channels = [[bytes[0], bytes[1]], [bytes[2], bytes[3]]].map(i16::from_le_bytes);
        let page = self.audio_page().filter(|page| page.len() > PORTS[1] + 1);
        let Some(page) = page else {
            return channels;
        };
        PORTS.map(|port| {
            let [left, right] = channels.map(i32::from);
            let sample = match page[port] & 3 {
                0 => 0,
                1 => left,
                2 => right,
                _ => (left + right) / 2,
            };
            i16::try_from(sample * i32::from(page[port + 1]) / 255).unwrap_or_default()
        })
    }

    /// The sector under the head, on the disc.
    fn position(&self, disc: &CdMedia) -> u32 {
        match self.state.audio() {
            Audio::Playing | Audio::Paused => self.state.audio_sector,
            _ => self.state.head.min(lead_out(disc).saturating_sub(1)),
        }
    }

    /// Plays from a sector up to another. `None` when the status waits for the
    /// end.
    fn play(&mut self, disc: &CdMedia, start: u32, end: u32) -> Result<Option<Reply>, Sense> {
        let mut end = end.min(lead_out(disc));
        if start >= end {
            return Ok(Some(Reply::Done));
        }
        let place = place(disc, start).ok_or(ADDRESS_RANGE)?;
        if place.data {
            return Err(WRONG_MODE);
        }
        let flags = self
            .audio_page()
            .and_then(|page| page.first().copied())
            .unwrap_or(IMMEDIATE);
        if flags & STOP_AT_TRACK != 0 {
            end = end.min(place.end);
        }
        let access = self.access(start);
        let state = &mut self.state;
        state.audio = Audio::Playing as u8;
        state.audio_timer = access;
        state.audio_sector = start;
        state.audio_end = end;
        if flags & IMMEDIATE != 0 {
            return Ok(Some(Reply::Done));
        }
        state.job = PLAY;
        Ok(None)
    }

    /// PLAY AUDIO with a block address. All ones stand for the place of the
    /// head.
    pub(crate) fn play_blocks(
        &mut self,
        disc: &CdMedia,
        block: u32,
        blocks: u32,
    ) -> Result<Option<Reply>, Sense> {
        let per_sector = self.blocks_per_sector();
        if block == u32::MAX {
            let start = self.position(disc);
            let end = start.saturating_add(blocks.div_ceil(per_sector));
            return self.play(disc, start, end);
        }
        let start = self.range(disc, block, blocks)?;
        if blocks == 0 {
            return Ok(Some(Reply::Done));
        }
        self.play(disc, start, (block + blocks).div_ceil(per_sector))
    }

    /// PLAY AUDIO MSF. The end is the first sector that is not played.
    pub(crate) fn play_times(&mut self, disc: &CdMedia, cdb: &Cdb) -> Result<Option<Reply>, Sense> {
        let sector = |time: [u8; 3]| {
            if time[1] >= 60 || time[2] >= 75 {
                return Err(COMMAND_FIELD);
            }
            let sector = frames(time).checked_sub(LEAD_IN_FRAMES);
            sector.ok_or(ADDRESS_RANGE)
        };
        let start = match [cdb[3], cdb[4], cdb[5]] {
            [0xFF, 0xFF, 0xFF] => self.position(disc),
            time => sector(time)?,
        };
        let end = sector([cdb[6], cdb[7], cdb[8]])?;
        if start > end {
            return Err(COMMAND_FIELD);
        }
        if start >= lead_out(disc) {
            return Err(ADDRESS_RANGE);
        }
        self.play(disc, start, end)
    }

    /// PLAY AUDIO TRACK/INDEX. The disc has no indices above 1 here, so a
    /// track plays from INDEX 01 to its end.
    pub(crate) fn play_tracks(
        &mut self,
        disc: &CdMedia,
        first: u8,
        last: u8,
    ) -> Result<Option<Reply>, Sense> {
        let start = track(disc, first).ok_or(ADDRESS_RANGE)?.lba;
        if last < first {
            return Err(COMMAND_FIELD);
        }
        let end = track(disc, last.min(last_track(disc)))
            .and_then(|last| place(disc, last.lba))
            .ok_or(ADDRESS_RANGE)?
            .end;
        self.play(disc, start, end)
    }

    /// PAUSE/RESUME.
    pub(crate) const fn pause(&mut self, resume: bool) -> Result<Reply, Sense> {
        if !matches!(self.state.audio(), Audio::Playing | Audio::Paused) {
            return Err(SEQUENCE);
        }
        self.state.audio = if resume {
            Audio::Playing
        } else {
            Audio::Paused
        } as u8;
        Ok(Reply::Done)
    }

    /// READ SUB-CHANNEL.
    pub(crate) fn subchannel(&mut self, disc: &CdMedia, cdb: &Cdb) -> Result<Vec<u8>, Sense> {
        let as_msf = cdb[1] & 2 != 0;
        let format = cdb[3];
        let mut data = Vec::new();
        if cdb[2] & 0x40 != 0 {
            let sector = self.position(disc);
            let place = place(disc, sector).ok_or(ADDRESS_RANGE)?;
            let flags = |number| track(disc, number).map(cd::Track::adr_control);
            let here = flags(place.track).unwrap_or_default();
            // Before INDEX 01 the time counts down and the address is negative.
            let frame = sector + LEAD_IN_FRAMES;
            let relative = if as_msf {
                let time = msf(frame.abs_diff(place.index_one));
                let [m, s, f] = time.map(|value| u8::try_from(value).unwrap_or_default());
                [0, m, s, f]
            } else {
                frame.wrapping_sub(place.index_one).to_be_bytes()
            };
            let current = cd::current_position(
                format,
                [here, place.track, place.index],
                field(sector, as_msf),
                relative,
            );
            // The catalogue number and the code of the track: not there.
            match format {
                0 => {
                    data.extend_from_slice(&current);
                    data.resize(44, 0);
                }
                1 => data.extend_from_slice(&current),
                2 => {
                    data.push(2);
                    data.resize(20, 0);
                }
                3 => {
                    let flags = flags(cdb[6]).ok_or(COMMAND_FIELD)?;
                    data.extend_from_slice(&[3, flags, cdb[6]]);
                    data.resize(20, 0);
                }
                _ => return Err(COMMAND_FIELD),
            }
        }
        let status = match self.state.audio() {
            Audio::Playing => 0x11,
            Audio::Paused => 0x12,
            Audio::Completed => 0x13,
            Audio::Failed => 0x14,
            Audio::Stopped => 0x15,
        };
        // How it ended is told once.
        if matches!(self.state.audio(), Audio::Completed | Audio::Failed) {
            self.state.end_audio(Audio::Stopped);
        }
        Ok(cd::subchannel(status, &data))
    }

    /// The time of the present sector, or of the seek before the first one, is
    /// over.
    pub(crate) fn next_audio(&mut self, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        let state = &self.state;
        let sector = state.audio_sector + u32::from(state.audio_loaded);
        if sector >= state.audio_end {
            self.audio_over(Audio::Completed, sector);
            return Ok(());
        }
        let Some(disc) = disc.filter(|disc| sector < lead_out(disc)) else {
            self.audio_over(Audio::Failed, sector);
            return Ok(());
        };
        let mut frame = Frame::default();
        disc.read_normalized(sector + LEAD_IN_FRAMES, &mut frame)?;
        if frame.kind != SectorKind::Audio {
            self.audio_over(Audio::Failed, sector);
            return Ok(());
        }
        let written = self.buffer.write(BUFFER_BYTES, &frame.raw);
        debug_assert!(written, "the memory has room for a sector");
        let state = &mut self.state;
        state.head = sector + 1;
        state.audio_sector = sector;
        state.audio_loaded = true;
        state.audio_timer = SECTOR_CLOCKS;
        Ok(())
    }

    fn audio_over(&mut self, outcome: Audio, sector: u32) {
        let waits = self.state.job == PLAY;
        self.state.end_audio(outcome);
        if !waits {
            return;
        }
        if outcome == Audio::Failed {
            self.state.block = sector * self.blocks_per_sector();
            self.stop_here(WRONG_MODE);
        } else {
            self.seek_done();
        }
    }
}
