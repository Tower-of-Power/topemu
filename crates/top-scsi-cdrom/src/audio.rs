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
    Audio, BUFFER_BYTES, CdDrive, Cdb, EXECUTE, IDLE, PLAY, Reply, SECTOR_CLOCKS, SUBCODE_BYTES,
    SectorRead, State,
    command::{ADDRESS_RANGE, COMMAND_FIELD},
    profile::{last_track, lead_out, track},
    read::WRONG_MODE,
};

/// Bytes of a sector, four for each stereo sample.
pub const SECTOR_BYTES: usize = 2352;
const SAMPLES: u32 = 588;
const SAMPLES_U16: u16 = 588;
/// Drive clocks per 44.1 kHz stereo audio sample.
pub const SAMPLE_CLOCKS: u32 = SECTOR_CLOCKS / SAMPLES;
const _: () = assert!(SECTOR_BYTES == 4 * 588 && SAMPLE_CLOCKS * SAMPLES == SECTOR_CLOCKS);

/// One stepped 44.1 kHz stereo audio sample and optional P–W subcode symbol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioSample {
    pub index: u16,
    pub pcm: [i16; 2],
    pub subcode: Option<u8>,
}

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
    let frame = sector.checked_add(LEAD_IN_FRAMES)?;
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
            5 => Audio::Scanning,
            _ => Audio::Stopped,
        }
    }

    pub(crate) const fn audio_active(&self) -> bool {
        matches!(self.audio(), Audio::Playing | Audio::Scanning)
    }

    pub(crate) const fn end_audio(&mut self, outcome: Audio) {
        self.audio = outcome as u8;
        self.audio_loaded = false;
        self.audio_timer = 0;
        self.audio_sector = 0;
        self.audio_end = 0;
        self.audio_start = 0;
        self.audio_loop = false;
        self.audio_mute = false;
        self.audio_data = false;
        self.audio_scan_step = 0;
        self.audio_scan_end = 0;
    }

    pub(crate) const fn audio_sample_index(&self) -> u16 {
        if !matches!(
            self.audio(),
            Audio::Playing | Audio::Paused | Audio::Scanning
        ) {
            return 0;
        }
        if !self.audio_loaded {
            return SAMPLES_U16;
        }
        let remaining = self.audio_timer.div_ceil(SAMPLE_CLOCKS);
        let clamped = if remaining == 0 {
            0
        } else if remaining > SAMPLES {
            SAMPLES
        } else {
            remaining
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "SAMPLES - clamped is in 0..=588"
        )]
        let index = (SAMPLES - clamped) as u16;
        index
    }

    pub(crate) fn cache_q(&mut self, pw: &[u8; SUBCODE_BYTES]) {
        let mut q = [0u8; 12];
        for (byte, symbols) in q.iter_mut().zip(pw.chunks_exact(8)) {
            for symbol in symbols {
                *byte = (*byte << 1) | ((symbol >> 6) & 1);
            }
        }
        let mut crc = 0u16;
        for &byte in &q[..10] {
            crc ^= u16::from(byte) << 8;
            for _ in 0..8 {
                crc = (crc << 1) ^ if crc & 0x8000 == 0 { 0 } else { 0x1021 };
            }
        }
        if q[10..] == (!crc).to_be_bytes() && q[0] & 0x0F == 1 {
            self.q_adr1 = q;
        }
    }

    pub(crate) const fn audio_is_valid(&self) -> bool {
        match self.audio() {
            Audio::Playing | Audio::Paused => {
                self.audio_sector < self.audio_end
                    && (!self.audio_loaded || self.audio_timer <= SECTOR_CLOCKS)
                    && self.audio_scan_step == 0
                    // A job that moves the head has ended the audio.
                    && match self.job {
                        IDLE | EXECUTE => true,
                        PLAY => matches!(self.audio(), Audio::Playing),
                        _ => false,
                    }
            }
            Audio::Scanning => {
                self.audio_scan_step != 0
                    && (!self.audio_loaded || self.audio_timer <= SECTOR_CLOCKS)
                    && matches!(self.job, IDLE | EXECUTE)
            }
            _ => {
                self.audio_sector == 0
                    && self.audio_end == 0
                    && self.audio_start == 0
                    && self.audio_timer == 0
                    && !self.audio_loaded
                    && !self.audio_loop
                    && !self.audio_mute
                    && !self.audio_data
                    && self.audio_scan_step == 0
                    && self.audio_scan_end == 0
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

    /// Raw stereo pair at `sample_index` within the staged audio sector,
    /// before mode-page routing or volume scaling.
    #[must_use]
    pub fn raw_audio_sample(&self, sample_index: u16) -> [i16; 2] {
        let state = &self.state;
        if !state.audio_active()
            || !state.audio_loaded
            || state.audio_data
            || state.audio_mute
            || u32::from(sample_index) >= SAMPLES
        {
            return [0; 2];
        }
        let at = BUFFER_BYTES + 4 * usize::from(sample_index);
        let bytes = &self.buffer.bytes()[at..at + 4];
        [[bytes[0], bytes[1]], [bytes[2], bytes[3]]].map(i16::from_le_bytes)
    }

    /// The samples at the first two audio outputs, left and right. They hold
    /// for 384 clocks. An owner reads them at its own times.
    #[must_use]
    pub fn output(&self) -> [i16; 2] {
        let state = &self.state;
        if !state.audio_active() || !state.audio_loaded || state.audio_data || state.audio_mute {
            return [0; 2];
        }
        let sample = SAMPLES - state.audio_timer.div_ceil(SAMPLE_CLOCKS).clamp(1, SAMPLES);
        let channels = self.raw_audio_sample(u16::try_from(sample).unwrap_or(SAMPLES_U16));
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

    /// Advances audio playback by one 44.1 kHz stereo sample, loading the next
    /// sector when due. Any unconsumed seek or spin-up delay before the first
    /// sector is skipped; callers whose profile configures non-zero seek times
    /// should pace seeks before stepping samples. Returns
    /// `(sample_index, raw_pcm, subcode_symbol)` while audio is active, or
    /// `None` once playback stops or completes.
    ///
    /// # Errors
    /// Propagates any failure from the host's disc provider without consuming
    /// the sample.
    pub fn step_audio_sample(
        &mut self,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<Option<AudioSample>, MediaFault> {
        if !self.state.audio_active() {
            return Ok(None);
        }
        if !self.state.audio_loaded || self.state.audio_timer == 0 {
            self.next_audio(disc, observe)?;
            self.offer();
            if !self.state.audio_active() {
                return Ok(None);
            }
        }
        let sample = SAMPLES
            - self
                .state
                .audio_timer
                .div_ceil(SAMPLE_CLOCKS)
                .clamp(1, SAMPLES);
        let index = u16::try_from(sample).unwrap_or(SAMPLES_U16);
        let pcm = self.raw_audio_sample(index);
        let subcode = match index % 6 {
            0 => Some(match index / 6 {
                0 => 0,
                1 => 0x80,
                symbol => self.audio_subcode()[usize::from(symbol) - 2] & 0x7F,
            }),
            _ => None,
        };
        self.state.audio_timer = self.state.audio_timer.saturating_sub(SAMPLE_CLOCKS);
        Ok(Some(AudioSample {
            index,
            pcm,
            subcode,
        }))
    }

    /// The sector under the head, on the disc.
    fn position(&self, disc: &CdMedia) -> u32 {
        match self.state.audio() {
            Audio::Playing | Audio::Paused | Audio::Scanning => self.state.audio_sector,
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
        state.audio_start = start;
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
        if !matches!(
            self.state.audio(),
            Audio::Playing | Audio::Paused | Audio::Scanning
        ) {
            return Err(SEQUENCE);
        }
        if resume {
            self.state.audio = if self.state.audio_scan_step != 0 {
                Audio::Scanning
            } else {
                Audio::Playing
            } as u8;
        } else {
            self.state.audio_scan_step = 0;
            self.state.audio_scan_end = 0;
            if self.state.audio_sector >= self.state.audio_end {
                self.state.audio_end = self.state.audio_sector.saturating_add(1);
            }
            self.state.audio = Audio::Paused as u8;
        }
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
            Audio::Playing | Audio::Scanning => 0x11,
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
    pub(crate) fn next_audio(
        &mut self,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<(), MediaFault> {
        let state = &self.state;
        let sector = if state.audio() == Audio::Scanning {
            let next = if !state.audio_loaded {
                state.audio_sector
            } else if state.audio_scan_step < 0 {
                let delta = u32::from(state.audio_scan_step.unsigned_abs());
                state
                    .audio_sector
                    .saturating_sub(delta)
                    .max(state.audio_scan_end.min(state.audio_sector))
            } else {
                let delta = u32::from(state.audio_scan_step.unsigned_abs());
                state
                    .audio_sector
                    .saturating_add(delta)
                    .min(state.audio_scan_end.max(state.audio_sector))
            };
            if next == state.audio_scan_end {
                self.audio_over(Audio::Completed, next);
                return Ok(());
            }
            next
        } else {
            let next = state
                .audio_sector
                .saturating_add(u32::from(state.audio_loaded));
            if next >= state.audio_end {
                if state.audio_loop && state.audio_start < state.audio_end {
                    state.audio_start
                } else {
                    self.audio_over(Audio::Completed, next);
                    return Ok(());
                }
            } else {
                next
            }
        };
        let Some(disc) = disc.filter(|disc| sector < lead_out(disc)) else {
            self.audio_over(Audio::Failed, sector);
            return Ok(());
        };
        let mut frame = Frame::default();
        disc.read_normalized(sector + LEAD_IN_FRAMES, &mut frame)?;
        observe(SectorRead::Audio(sector));
        self.state.cache_q(&frame.subcode);
        let is_data = frame.kind != SectorKind::Audio;
        if is_data && self.profile.stop_audio_on_data {
            self.audio_over(Audio::Failed, sector);
            return Ok(());
        }
        let written = self.buffer.write(BUFFER_BYTES, &frame.raw)
            && self
                .buffer
                .write(BUFFER_BYTES + SECTOR_BYTES, &frame.subcode);
        debug_assert!(written, "the memory has room for a sector and subcode");
        let state = &mut self.state;
        state.head = sector + 1;
        state.audio_sector = sector;
        state.audio_loaded = true;
        state.audio_data = is_data;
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
            self.state.block = sector.saturating_mul(self.blocks_per_sector());
            self.stop_here(WRONG_MODE);
        } else {
            self.seek_done();
        }
    }
}
