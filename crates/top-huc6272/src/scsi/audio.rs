// SPDX-License-Identifier: MPL-2.0
use top_scsi::{
    cd::Track,
    command::{address, count},
    position::{LEAD_IN_FRAMES, bcd_frames, frames, unbcd},
    sense::{GOOD, Sense},
};

use super::{
    ADDRESS, CdDisc, CdDrive, DriveOutput, END, FIFO, INACTIVE, INVALID, PAUSED, PLAYING, PW, RAW,
    SAMPLE_PERIOD, SCANNING, STOPPED,
    commands::{first_lba, track_at},
};

const PAIRS: u16 = 588;

fn nec_address(disc: &impl CdDisc, cdb: &[u8; 12]) -> Result<u32, Sense> {
    match cdb[9] >> 6 {
        0 => Ok(u32::from_be_bytes([0, cdb[3], cdb[4], cdb[5]])),
        1 => bcd_frames([cdb[2], cdb[3], cdb[4]])
            .ok_or(INVALID)?
            .checked_sub(LEAD_IN_FRAMES)
            .ok_or(END),
        2 => track_address(disc, unbcd(cdb[2]).ok_or(INVALID)?),
        _ => Err(INVALID),
    }
}

fn track_address(disc: &impl CdDisc, number: u8) -> Result<u32, Sense> {
    if number == disc.last_track() + 1 {
        Ok(disc.lead_out())
    } else if number == 0 {
        Err(INVALID)
    } else {
        disc.track(number).map(|t| t.lba).ok_or(END)
    }
}

impl CdDrive {
    pub(super) fn audio_command(
        &mut self,
        disc: &impl CdDisc,
        cdb: &[u8; 12],
    ) -> Result<(), Sense> {
        match cdb[0] {
            0x45 | 0xa5 => {
                let start = address(cdb);
                self.start_play(disc, start, start.saturating_add(count(cdb)), PLAYING, true)?;
            }
            0x47 => {
                let start = frames([cdb[3], cdb[4], cdb[5]])
                    .checked_sub(LEAD_IN_FRAMES)
                    .ok_or(END)?;
                let end = frames([cdb[6], cdb[7], cdb[8]])
                    .checked_sub(LEAD_IN_FRAMES)
                    .ok_or(END)?;
                if start >= disc.lead_out() {
                    return Err(END);
                }
                self.start_play(disc, start, end, PLAYING, false)?;
            }
            0x48 => {
                let start = disc.track(cdb[4]).ok_or(END)?.lba;
                let end = track_address(disc, cdb[7])?;
                self.start_play(disc, start, end, PLAYING, true)?;
            }
            0x49 | 0xa9 => {
                let track = cdb[if cdb[0] == 0x49 { 6 } else { 10 }];
                let relative = i32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]);
                let start = disc
                    .track(track)
                    .ok_or(END)?
                    .lba
                    .checked_add_signed(relative)
                    .ok_or(END)?;
                if start >= disc.lead_out() {
                    return Err(END);
                }
                self.start_play(disc, start, start.saturating_add(count(cdb)), PLAYING, true)?;
            }
            0xd8 => {
                let start = nec_address(disc, cdb)?;
                let state = if cdb[1] & 1 == 0 { PAUSED } else { PLAYING };
                self.start_play(disc, start, disc.lead_out(), state, true)?;
            }
            0xd9 => {
                let end = nec_address(disc, cdb)?;
                self.require_audio()?;
                self.state.audio_end = end;
                self.state.audio_mode = cdb[1] & 7;
                self.state.audio_state = PLAYING;
            }
            0xd2 => {
                if cdb[1] & 3 != 0 && self.state.audio_state != STOPPED {
                    self.state.scan_end = nec_address(disc, cdb).unwrap_or_default();
                    self.state.audio_reverse = cdb[1] & 1 != 0;
                    self.state.audio_state = SCANNING;
                }
            }
            0x4b | 0xda => {
                self.require_audio()?;
                self.state.audio_state = if cdb[0] == 0x4b && cdb[8] & 1 != 0 {
                    PLAYING
                } else {
                    PAUSED
                };
                self.state.mute_pending = self.state.audio_state == PAUSED;
            }
            _ => return Err(INVALID),
        }
        self.finish(GOOD);
        Ok(())
    }

    const fn require_audio(&self) -> Result<(), Sense> {
        if self.state.audio_state == STOPPED {
            Err(INACTIVE)
        } else {
            Ok(())
        }
    }

    fn start_play(
        &mut self,
        disc: &impl CdDisc,
        start: u32,
        end: u32,
        state: u8,
        check_track: bool,
    ) -> Result<(), Sense> {
        if start > disc.lead_out() || (check_track && start < first_lba(disc)) {
            return Err(END);
        }
        if start > end {
            return Err(ADDRESS);
        }
        if start != end {
            if check_track && track_at(disc, start).is_some_and(Track::data) {
                return Err([3, 0x1c, 0]);
            }
            self.state.audio_start = start;
            self.state.audio_next = start;
            self.state.audio_end = end;
            self.state.audio_mode = 1;
            self.state.audio_state = state;
            self.state.sample_index = PAIRS;
            self.state.sample_acc = 0;
            self.state.filter_in = [0; 2];
            self.state.filter_out = [0; 2];
        }
        Ok(())
    }

    pub(super) const fn stop_audio(&mut self) {
        self.state.mute_pending |= matches!(self.state.audio_state, PLAYING | SCANNING);
        self.state.audio_state = STOPPED;
    }

    /// What one clock adds to the sample accumulator while audio runs.
    pub(super) fn sample_step(&self) -> Option<u32> {
        let rate = i32::from(self.state.mode.pitch()) + 100;
        matches!(self.state.audio_state, PLAYING | SCANNING)
            .then(|| 1232 * u32::try_from(rate).unwrap_or_default())
    }

    pub(super) fn clock_audio<D: CdDisc>(
        &mut self,
        disc: Option<&D>,
        observe: &mut Option<&mut impl FnMut(super::SectorRead)>,
    ) -> Result<DriveOutput, D::Fault> {
        let Some(step) = self.sample_step() else {
            let pcm = core::mem::take(&mut self.state.mute_pending).then_some([0; 2]);
            return Ok(DriveOutput { pcm, subcode: None });
        };
        let acc = self.state.sample_acc + step;
        if acc < SAMPLE_PERIOD {
            self.state.sample_acc = acc;
            return Ok(DriveOutput::default());
        }
        if self.state.sample_index == PAIRS && !self.load_audio(disc, observe)? {
            self.stop_audio();
            return Ok(DriveOutput {
                pcm: Some([0; 2]),
                subcode: None,
            });
        }
        self.state.mute_pending = false;
        self.state.sample_acc = acc - SAMPLE_PERIOD;
        let index = usize::from(self.state.sample_index);
        self.state.sample_index += 1;
        let subcode = match index % 6 {
            0 => Some(match index / 6 {
                0 => 0,
                1 => 0x80,
                symbol => self.buffer.bytes()[FIFO + RAW + symbol - 2] & 0x7f,
            }),
            _ => None,
        };
        let pcm = self.pcm(index);
        Ok(DriveOutput {
            pcm: Some(pcm),
            subcode,
        })
    }

    fn load_audio<D: CdDisc>(
        &mut self,
        disc: Option<&D>,
        observe: &mut Option<&mut impl FnMut(super::SectorRead)>,
    ) -> Result<bool, D::Fault> {
        let next = self.state.audio_next;
        let scan = self.state.audio_state == SCANNING;
        let lba = if scan && next == self.state.scan_end {
            return Ok(false);
        } else if !scan && next >= self.state.audio_end {
            if self.state.audio_mode != 4 || self.state.audio_start >= self.state.audio_end {
                return Ok(false);
            }
            self.state.audio_start
        } else {
            next
        };
        let Some(disc) = disc.filter(|d| lba < d.lead_out()) else {
            return Ok(false);
        };
        let mut raw = [0; RAW];
        let mut pw = [0; PW];
        let data = disc.read(lba, &mut raw, &mut pw)?;
        if let Some(emit) = observe.as_mut() {
            emit(super::SectorRead::Audio(lba));
        }
        self.cache_q(&pw);
        let _ = self.buffer.write(FIFO, &raw);
        let _ = self.buffer.write(FIFO + RAW, &pw);
        self.state.audio_data = data;
        self.state.sample_index = 0;
        self.state.audio_next = if !scan {
            lba + 1
        } else if self.state.audio_reverse {
            lba.saturating_sub(24).max(self.state.scan_end.min(lba))
        } else {
            lba.saturating_add(24).min(self.state.scan_end.max(lba))
        };
        Ok(true)
    }

    fn pcm(&mut self, index: usize) -> [i16; 2] {
        let offset = FIFO + 4 * index;
        let mut pair = [
            i16::from_le_bytes([self.buffer.bytes()[offset], self.buffer.bytes()[offset + 1]]),
            i16::from_le_bytes([
                self.buffer.bytes()[offset + 2],
                self.buffer.bytes()[offset + 3],
            ]),
        ];
        if self.state.audio_data || self.state.audio_mode == 0 {
            pair = [0; 2];
        }
        for (channel, sample) in pair.iter_mut().enumerate() {
            if self.state.q_by_adr[1][0] & 0x10 != 0 {
                // Bilinear transform of (1 + 15 us s)/(1 + 50 us s) at
                // 44.1 kHz. Keep the output history in Q8 between pairs.
                let input = i32::from(*sample);
                let old = i32::from(self.state.filter_in[channel]);
                let value = (2323 * i64::from(input) - 323 * i64::from(old)) * 256
                    + 3410 * i64::from(self.state.filter_out[channel]);
                let filtered = i32::try_from(value / 5410).unwrap_or_default();
                self.state.filter_in[channel] = *sample;
                self.state.filter_out[channel] = filtered;
                *sample = i16::try_from((filtered / 256).clamp(-32768, 32767)).unwrap_or_default();
            } else {
                self.state.filter_in[channel] = *sample;
                self.state.filter_out[channel] = i32::from(*sample) * 256;
            }
        }
        self.state.mode.ports().map(|port| {
            if port & 1 != 0 {
                pair[0]
            } else if port & 2 != 0 {
                pair[1]
            } else {
                0
            }
        })
    }
}
