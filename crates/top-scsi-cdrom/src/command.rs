// SPDX-License-Identifier: MPL-2.0
//! The commands.

use alloc::vec::Vec;

use top_disc::CdMedia;
use top_scsi::{
    bus::ScsiPhase,
    cd,
    command::{address, address6, allocation, cdb_len, count, count6},
    sense::{CHECK_CONDITION, GOOD, Sense, fixed},
};

use crate::{
    Audio, BUFFER_BYTES, CdDrive, Cdb, HEADER, IDLE, READ, Reply, SEEK, Unit,
    profile::{last_track, lead_out, track},
};

const NO_SENSE: Sense = [0; 3];
const OPERATION_CODE: Sense = [5, 0x20, 0];
pub const ADDRESS_RANGE: Sense = [5, 0x21, 0];
pub const COMMAND_FIELD: Sense = [5, 0x24, 0];
const LOGICAL_UNIT: Sense = [5, 0x25, 0];
pub const LOCKED: Sense = [5, 0x53, 2];

const REQUEST_SENSE: u8 = 0x03;
const INQUIRY: u8 = 0x12;
const MODE_SELECT: u8 = 0x15;

fn cut(mut bytes: Vec<u8>, allocation: usize) -> Reply {
    bytes.truncate(allocation);
    Reply::Data(bytes)
}

impl CdDrive {
    fn finish(&mut self, status: u8) {
        self.state.status = status;
        self.state.advance(ScsiPhase::Status);
    }

    fn fail(&mut self, sense: Sense) {
        self.state.sense = sense;
        self.finish(CHECK_CONDITION);
    }

    /// Ends a job early. Blocks in the buffer still go to the host.
    pub(crate) fn stop(&mut self, sense: Sense) {
        self.state.job = IDLE;
        self.state.timer = 0;
        self.state.blocks = 0;
        self.state.sense = sense;
        self.state.status = CHECK_CONDITION;
        if self.state.fifo_len == 0 {
            self.finish(CHECK_CONDITION);
        }
    }

    pub(crate) fn answer(&mut self, reply: Reply) {
        match reply {
            Reply::Data(bytes) if !bytes.is_empty() => {
                self.push(&bytes[..bytes.len().min(BUFFER_BYTES)]);
                self.state.status = GOOD;
                self.state.advance(ScsiPhase::DataIn);
            }
            Reply::Receive(list) if list != 0 => {
                self.state.list = list;
                self.state.advance(ScsiPhase::DataOut);
            }
            Reply::Status(status) => self.finish(status),
            Reply::Done | Reply::Data(_) | Reply::Receive(_) => self.finish(GOOD),
            Reply::Error(sense) => self.fail(sense),
        }
    }

    /// Takes the bytes the host sent.
    fn take_list(&mut self) -> Vec<u8> {
        let start = usize::from(self.state.fifo_read);
        let bytes = self.buffer.bytes()[..BUFFER_BYTES]
            .iter()
            .cycle()
            .skip(start);
        let list = bytes.take(self.state.fifo_len as usize).copied().collect();
        self.state.fifo_len = 0;
        self.state.list_done = false;
        list
    }

    /// Carries out the command, or the second half of one with a list.
    pub(crate) fn execute(&mut self, disc: Option<&CdMedia>) {
        self.state.job = IDLE;
        let cdb = self.state.cdb;
        let op = cdb[0];
        let list = self.state.list_done.then(|| self.take_list());
        if list.is_none() {
            if !self.state.identified {
                self.state.lun = if self.profile.check_lun {
                    cdb[1] >> 5
                } else {
                    0
                };
            }
            if op != REQUEST_SENSE && !self.profile.keep_sense {
                self.state.sense = NO_SENSE;
                self.state.has_information = false;
            }
            if !matches!(op, INQUIRY | REQUEST_SENSE) {
                if self.profile.check_lun && self.state.lun != 0 {
                    return self.fail(LOGICAL_UNIT);
                }
                if self.state.attention != NO_SENSE {
                    let sense = core::mem::take(&mut self.state.attention);
                    return self.fail(sense);
                }
            }
        }
        let mut unit = Unit {
            profile: self.profile,
            state: &mut self.state,
            disc,
        };
        if let Some(reply) = (self.profile.vendor)(&mut unit, &cdb, list.as_deref()) {
            return self.answer(reply);
        }
        let result = match list {
            Some(list) if op == MODE_SELECT => self.mode_select(&list).map(|()| Some(Reply::Done)),
            Some(_) => Err(OPERATION_CODE),
            None => self.standard(&cdb, disc),
        };
        match result {
            Ok(Some(reply)) => self.answer(reply),
            Ok(None) => {}
            Err(sense) => self.fail(sense),
        }
    }

    /// The commands of the standard. `None` when the answer comes later.
    fn standard(&mut self, cdb: &Cdb, disc: Option<&CdMedia>) -> Result<Option<Reply>, Sense> {
        // A linked command would need the messages of a chain.
        if cdb[usize::from(cdb_len(cdb[0])) - 1] & 1 != 0 {
            return Err(COMMAND_FIELD);
        }
        let ready = if self.state.tray_open {
            Err(self.profile.tray_open.unwrap_or(self.profile.no_medium))
        } else {
            disc.filter(|disc| last_track(disc) != 0)
                .ok_or(self.profile.no_medium)
        };
        let long = usize::from(allocation(cdb));
        let short = usize::from(cdb[4]);
        Ok(Some(match cdb[0] {
            0x00 => ready.map(|_| Reply::Done)?,
            0x01 => return self.seek(ready?, 0),
            REQUEST_SENSE => cut(self.request_sense(), short),
            0x08 => return self.read(ready?, address6(cdb), count6(cdb)),
            0x0B => return self.seek(ready?, address6(cdb)),
            INQUIRY => cut(self.inquiry(cdb)?, short),
            MODE_SELECT => Reply::Receive(cdb[4]),
            // There is one host, so nobody can hold a reservation.
            0x16 | 0x17 => Reply::Done,
            0x1A => Reply::Data(self.mode_sense(cdb)?),
            0x1B => self.start_stop(cdb[4])?,
            0x1D if cdb[1] & 4 != 0 => Reply::Done,
            0x1D => return Err(COMMAND_FIELD),
            0x1E => {
                self.state.locked = cdb[4] & 1 != 0;
                Reply::Done
            }
            0x25 => {
                let blocks = lead_out(ready?) * self.blocks_per_sector();
                let length = self.format().length.into();
                Reply::Data(cd::capacity(blocks.saturating_sub(1), length).to_vec())
            }
            0x28 | 0xA8 => return self.read(ready?, address(cdb), count(cdb)),
            0x2B => return self.seek(ready?, address(cdb)),
            0x42 => cut(self.subchannel(ready?, cdb)?, long),
            0x43 => {
                let disc = ready?;
                let toc = cd::toc(
                    cdb[6],
                    last_track(disc),
                    |number| track(disc, number),
                    lead_out(disc),
                    cdb[1] & 2 != 0,
                );
                cut(toc.ok_or(COMMAND_FIELD)?, long)
            }
            0x44 => return self.header(ready?, address(cdb)),
            0x45 | 0xA5 => return self.play_blocks(ready?, address(cdb), count(cdb)),
            0x47 => return self.play_times(ready?, cdb),
            0x48 => return self.play_tracks(ready?, cdb[4], cdb[7]),
            0x4B => self.pause(cdb[8] & 1 != 0)?,
            _ => return Err(OPERATION_CODE),
        }))
    }

    fn inquiry(&self, cdb: &Cdb) -> Result<Vec<u8>, Sense> {
        if cdb[1] & 1 != 0 || cdb[2] != 0 {
            return Err(COMMAND_FIELD);
        }
        let mut bytes = Vec::from(self.profile.inquiry);
        if let Some(first) = bytes.first_mut().filter(|_| self.state.lun != 0) {
            *first = 0x7F;
        }
        Ok(bytes)
    }

    fn request_sense(&mut self) -> Vec<u8> {
        let check_lun = self.profile.check_lun;
        let state = &mut self.state;
        if check_lun && state.lun != 0 {
            return fixed(LOGICAL_UNIT).to_vec();
        }
        let mut sense = core::mem::take(&mut state.sense);
        if sense == NO_SENSE {
            sense = core::mem::take(&mut state.attention);
        }
        let mut bytes = fixed(sense).to_vec();
        if core::mem::take(&mut state.has_information) {
            bytes[0] |= 0x80;
            bytes[3..7].copy_from_slice(&state.information.to_be_bytes());
        }
        bytes
    }

    fn start_stop(&mut self, action: u8) -> Result<Reply, Sense> {
        if action & 1 == 0 {
            if action & 2 != 0 {
                Unit {
                    profile: self.profile,
                    state: &mut self.state,
                    disc: None,
                }
                .eject()?;
            }
            self.state.end_audio(Audio::Stopped);
            self.state.spinning = false;
        }
        Ok(Reply::Done)
    }

    /// Clocks until the head is over `sector` on a turning disc. Audio ends.
    pub(crate) fn access(&mut self, sector: u32) -> u32 {
        let timing = &self.profile.timing;
        let seek = timing.seek(self.state.head, sector);
        let start = if self.state.spinning { 0 } else { timing.start };
        self.state.end_audio(Audio::Stopped);
        self.state.spinning = true;
        self.state.head = sector;
        seek.saturating_add(start)
    }

    /// Checks a range of blocks and returns the sector of the first one.
    pub(crate) fn range(&self, disc: &CdMedia, block: u32, blocks: u32) -> Result<u32, Sense> {
        let per_sector = self.blocks_per_sector();
        let end = lead_out(disc) * per_sector;
        if block >= end || blocks > end - block {
            return Err(ADDRESS_RANGE);
        }
        Ok(block / per_sector)
    }

    fn seek(&mut self, disc: &CdMedia, block: u32) -> Result<Option<Reply>, Sense> {
        let sector = self.range(disc, block, 1)?;
        self.state.timer = self.access(sector);
        self.state.job = SEEK;
        Ok(None)
    }

    fn read(&mut self, disc: &CdMedia, block: u32, blocks: u32) -> Result<Option<Reply>, Sense> {
        let sector = self.range(disc, block, blocks)?;
        if blocks == 0 {
            return Ok(Some(Reply::Done));
        }
        let access = self.access(sector);
        let state = &mut self.state;
        state.timer = access.saturating_add(self.profile.timing.sector);
        state.status = GOOD;
        state.block = block;
        state.blocks = blocks;
        state.job = READ;
        Ok(None)
    }

    fn header(&mut self, disc: &CdMedia, block: u32) -> Result<Option<Reply>, Sense> {
        let sector = self.range(disc, block, 1)?;
        let access = self.access(sector);
        self.state.timer = access.saturating_add(self.profile.timing.sector);
        self.state.block = block;
        self.state.job = HEADER;
        Ok(None)
    }

    /// The head reached the target of SEEK, or the audio its end.
    pub(crate) fn seek_done(&mut self) {
        self.state.job = IDLE;
        self.finish(GOOD);
    }
}
