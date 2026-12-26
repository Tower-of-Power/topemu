// SPDX-License-Identifier: MPL-2.0
//! Time and the disc.

use top_disc::{
    CdMedia, Frame, MediaFault, SectorKind, cdrom,
    mode2::{self, Form, Repair, SectorFormat},
};
use top_scsi::{
    bus::ScsiPhase,
    cd,
    position::{LEAD_IN_FRAMES, field},
    sense::Sense,
};

use crate::{
    CdDrive, EXECUTE, HEADER, IDLE, PLAY, READ, Reply, SEEK, SectorRead, Window, profile::lead_out,
};

const UNREADABLE: Sense = [3, 0x11, 0];
pub const WRONG_MODE: Sense = [5, 0x64, 0];

/// Offset and length of the user data of a Mode 1 sector, and its code.
const MODE1_DATA: core::ops::Range<usize> = 16..2064;
/// Rounds of correction. Real damage settles in a few.
const ROUNDS: u32 = 8;

fn good_mode1(raw: &[u8; 2352]) -> bool {
    raw[MODE1_DATA.end..MODE1_DATA.end + 4] == cdrom::edc(&raw[..MODE1_DATA.end]).to_le_bytes()
}

/// The user data of a data sector, corrected if it has to be.
fn user_data(raw: &mut [u8; 2352]) -> Result<&[u8], Sense> {
    match mode2::format(raw) {
        SectorFormat::Mode1 => {
            for _ in 0..ROUNDS {
                if good_mode1(raw) || !cdrom::correct(raw, true, true) {
                    break;
                }
            }
            if good_mode1(raw) {
                Ok(&raw[MODE1_DATA])
            } else {
                Err(UNREADABLE)
            }
        }
        SectorFormat::Mode2Form1 => match mode2::correct_form1(raw) {
            Repair::Failed => Err(UNREADABLE),
            _ => Ok(mode2::data(raw, Form::One)),
        },
        SectorFormat::NoSync => Err(UNREADABLE),
        SectorFormat::Mode2Formless | SectorFormat::Mode2Form2 | SectorFormat::Other(_) => {
            Err(WRONG_MODE)
        }
    }
}

impl CdDrive {
    /// Whether the buffer takes another sector.
    fn room(&self) -> bool {
        let sector = u32::from(self.format().length) * self.blocks_per_sector();
        self.state.fifo_len + sector <= self.profile.buffer
    }

    /// Clocks until the job goes on. `None` without one, with a full buffer,
    /// and while it waits for the audio.
    #[must_use]
    pub fn clocks_to_job(&self) -> Option<u32> {
        match self.state.job {
            IDLE | PLAY => None,
            READ if self.state.timer == 0 && !self.room() => None,
            _ => Some(self.state.timer),
        }
    }

    /// Clocks until the drive does something by itself. `None` while it is
    /// idle or its buffer is full: only the host can change that. The next
    /// sample of the audio is not an event, the next sector is.
    #[must_use]
    pub fn clocks_to_event(&self) -> Option<u32> {
        let job = self.clocks_to_job();
        if !self.state.audio_active() {
            return job;
        }
        let audio = self.state.audio_timer;
        Some(job.map_or(audio, |job| job.min(audio)))
    }

    /// Time without an event before its end.
    fn pass(&mut self, clocks: u32) {
        self.state.timer = self.state.timer.saturating_sub(clocks);
        if self.state.audio_active() {
            self.state.audio_timer -= clocks;
        }
    }

    /// Executes a pending command when its command delay is already zero.
    /// Infallible: command execution never reads sectors from the disc.
    pub fn run_command(&mut self, disc: Option<&CdMedia>) {
        if self.state.job == EXECUTE && self.state.timer == 0 {
            self.execute(disc);
            self.offer();
        }
    }

    /// Fast-forwards the active job timer by `clocks`, which must not exceed
    /// [`CdDrive::clocks_to_job`].
    pub const fn coast_jobs(&mut self, clocks: u32) {
        self.state.timer = self.state.timer.saturating_sub(clocks);
    }

    /// Advances only command, seek, header and data-read jobs, leaving audio
    /// pacing to callers that step audio separately with
    /// [`CdDrive::step_audio_sample`].
    ///
    /// # Errors
    /// Propagates any failure from the host's disc provider.
    pub fn run_jobs(
        &mut self,
        mut clocks: u32,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<(), MediaFault> {
        while let Some(due) = self.clocks_to_job() {
            if due > clocks {
                self.state.timer -= clocks;
                return Ok(());
            }
            clocks -= due;
            self.state.timer = 0;
            match self.state.job {
                EXECUTE => self.execute(disc),
                SEEK => self.seek_done(),
                HEADER => self.header_read(disc, observe)?,
                _ => self.sector(disc, observe)?,
            }
            self.offer();
        }
        Ok(())
    }

    /// Advances the drive with the disc that is in it.
    ///
    /// # Errors
    /// A failure of the host's disc provider. The event that failed is still
    /// due, so the call can be repeated; time after it is lost unless the
    /// owner never runs beyond [`CdDrive::clocks_to_event`].
    pub fn run(&mut self, clocks: u32, disc: Option<&CdMedia>) -> Result<(), MediaFault> {
        self.run_observed(clocks, disc, &mut |_| {})
    }

    /// Advances the drive and reports each normalized sector read.
    ///
    /// # Errors
    /// As [`CdDrive::run`].
    pub fn run_observed(
        &mut self,
        mut clocks: u32,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<(), MediaFault> {
        while let Some(due) = self.clocks_to_event() {
            if due > clocks {
                self.pass(clocks);
                return Ok(());
            }
            clocks -= due;
            self.pass(due);
            // Audio first: a command at the same time finds the new sector.
            if self.state.audio_active() && self.state.audio_timer == 0 {
                self.next_audio(disc, observe)?;
            }
            if self.clocks_to_job() == Some(0) {
                match self.state.job {
                    EXECUTE => self.execute(disc),
                    SEEK => self.seek_done(),
                    HEADER => self.header_read(disc, observe)?,
                    _ => self.sector(disc, observe)?,
                }
            }
            self.offer();
        }
        Ok(())
    }

    /// Reads the raw sector that holds the next block.
    fn fetch(
        &mut self,
        disc: Option<&CdMedia>,
        frame: &mut Frame,
        kind: fn(u32) -> SectorRead,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<Result<u32, Sense>, MediaFault> {
        let sector = self.state.block / self.blocks_per_sector();
        let Some(disc) = disc.filter(|disc| sector < lead_out(disc)) else {
            return Ok(Err(self.profile.no_medium));
        };
        disc.read_normalized(sector + LEAD_IN_FRAMES, frame)?;
        observe(kind(sector));
        self.state.cache_q(&frame.subcode);
        self.state.head = sector + 1;
        Ok(if frame.kind == SectorKind::Audio {
            Err(WRONG_MODE)
        } else {
            Ok(sector)
        })
    }

    /// Ends a job at the next block, which the sense data names.
    pub(crate) fn stop_here(&mut self, sense: Sense) {
        self.state.information = self.state.block;
        self.state.has_information = true;
        self.stop(sense);
    }

    fn header_read(
        &mut self,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<(), MediaFault> {
        let mut frame = Frame::default();
        let sector = match self.fetch(disc, &mut frame, SectorRead::Header, observe)? {
            Ok(sector) if frame.raw[..12] == mode2::SYNC => sector,
            Ok(_) => {
                self.stop_here(UNREADABLE);
                return Ok(());
            }
            Err(sense) => {
                self.stop_here(sense);
                return Ok(());
            }
        };
        let header = cd::header(frame.raw[15], field(sector, self.state.cdb[1] & 2 != 0));
        let allocation = usize::from(top_scsi::command::allocation(&self.state.cdb));
        self.state.job = IDLE;
        self.answer(Reply::Data(header[..header.len().min(allocation)].to_vec()));
        Ok(())
    }

    fn sector(
        &mut self,
        disc: Option<&CdMedia>,
        observe: &mut impl FnMut(SectorRead),
    ) -> Result<(), MediaFault> {
        let mut frame = Frame::default();
        let format = self.format();
        let length = usize::from(format.length);
        let per_sector = self.blocks_per_sector();
        if let Err(sense) = self.fetch(disc, &mut frame, SectorRead::Data, observe)? {
            self.stop_here(sense);
            return Ok(());
        }
        let data = match format.window {
            Window::User => user_data(&mut frame.raw),
            Window::Raw(offset) => Ok(&frame.raw[usize::from(offset)..][..length]),
        };
        let data = match data {
            Ok(data) => data,
            Err(sense) => {
                self.stop_here(sense);
                return Ok(());
            }
        };
        let first = self.state.block % per_sector;
        let blocks = self.state.blocks.min(per_sector - first);
        self.push(&data[first as usize * length..][..blocks as usize * length]);
        let state = &mut self.state;
        state.block += blocks;
        state.blocks -= blocks;
        if state.blocks == 0 {
            state.job = IDLE;
        } else {
            state.timer = self.profile.timing.sector;
        }
        let (phase, resume) = (state.phase(), state.resume);
        let messages = matches!(phase, ScsiPhase::MessageOut | ScsiPhase::MessageIn);
        if phase == ScsiPhase::Command || (messages && resume == ScsiPhase::Command as u8) {
            state.advance(ScsiPhase::DataIn);
        }
        Ok(())
    }
}
