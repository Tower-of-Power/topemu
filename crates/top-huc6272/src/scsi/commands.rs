// SPDX-License-Identifier: MPL-2.0
use super::{
    BAD_SECTOR, CHECK, CdDisc, CdDrive, END, FIFO, GOOD, HEADER, INVALID, MET, PW, RAW,
    SECTOR_CLOCKS, ScsiPhase, Sense, Track,
};

const INQUIRY: &[u8; 36] = b"\x05\x80\x02\x00\x1f\0\0\0NEC     CD-ROM DRIVE:FX 1.0 ";
const UNSUPPORTED: Sense = [5, 0x20, 0];
const REJECTED: Sense = [5, 0x27, 0];

pub(super) fn address(cdb: &[u8; 12]) -> u32 {
    u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]])
}

pub(super) fn count(cdb: &[u8; 12]) -> u32 {
    if matches!(cdb[0] >> 4, 10 | 11) {
        u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]])
    } else {
        u32::from(u16::from_be_bytes([cdb[7], cdb[8]]))
    }
}

pub(super) fn track_at(disc: &impl CdDisc, lba: u32) -> Option<Track> {
    (1..=disc.last_track())
        .rev()
        .filter_map(|n| disc.track(n))
        .find(|t| t.lba <= lba)
}

pub(super) fn first_lba(disc: &impl CdDisc) -> u32 {
    disc.track(1).map_or(0, |t| t.lba)
}

impl CdDrive {
    pub(super) fn command<D: CdDisc>(&mut self, disc: Option<&D>) {
        let cdb = self.state.cdb;
        let allocation = usize::from(cdb[4]);
        self.state.status = GOOD;
        match cdb[0] {
            0x01 | 0x0d => self.finish(GOOD),
            0x03 => {
                let [key, asc, ascq] = core::mem::take(&mut self.state.sense);
                self.reply(
                    &[
                        0x70, 0, key, 0, 0, 0, 0, 10, 0, 0, 0, 0, asc, ascq, 0, 0, 0, 0,
                    ],
                    18,
                );
            }
            0x12 => self.reply(INQUIRY, allocation),
            0x15 if allocation == 0 => {
                self.state.mode = super::modes::Mode::default();
                self.finish(GOOD);
            }
            0x15 => self.set_phase(ScsiPhase::DataOut),
            0x1a => match self.state.mode.sense(&cdb) {
                Ok(bytes) => self.reply(&bytes, allocation),
                Err(sense) => self.fail(sense),
            },
            0x1e => self.fail(REJECTED),
            0x00
            | 0x08
            | 0x0b
            | 0x1b
            | 0x25
            | 0x28
            | 0x2b
            | 0x34
            | 0x42..=0x45
            | 0x47..=0x49
            | 0x4b
            | 0xa5
            | 0xa8
            | 0xa9
            | 0xd2
            | 0xd8..=0xde => {
                match self
                    .ready(disc)
                    .and_then(|media| self.medium_command(media, &cdb))
                {
                    Ok(()) => {}
                    Err(sense) => self.fail(sense),
                }
            }
            _ => self.fail(UNSUPPORTED),
        }
    }

    fn ready<'a, D: CdDisc>(&mut self, disc: Option<&'a D>) -> Result<&'a D, Sense> {
        if self.state.tray_open {
            return Err([2, 0x0d, 0]);
        }
        let disc = disc.filter(|d| d.last_track() != 0).ok_or([2, 0x0b, 0])?;
        if core::mem::take(&mut self.state.changed) {
            return Err([6, 0x28, 0]);
        }
        Ok(disc)
    }

    fn medium_command(&mut self, disc: &impl CdDisc, cdb: &[u8; 12]) -> Result<(), Sense> {
        let op = cdb[0];
        let lba = if matches!(op, 8 | 0x0b) {
            u32::from_be_bytes([0, cdb[1] & 31, cdb[2], cdb[3]])
        } else {
            address(cdb)
        };
        let alloc = usize::from(u16::from_be_bytes([cdb[7], cdb[8]]));
        match op {
            0x00 | 0x1b | 0xdb => self.finish(GOOD),
            0x08 | 0x28 | 0xa8 => {
                let len = if op == 8 {
                    if cdb[4] == 0 { 256 } else { u32::from(cdb[4]) }
                } else {
                    count(cdb)
                };
                self.start_read(disc, lba, len)?;
            }
            0x0b | 0x2b | 0x34 => {
                if lba >= disc.lead_out() {
                    return Err(END);
                }
                if op == 0x34 {
                    self.finish(MET);
                } else {
                    self.stop_audio();
                    self.finish(GOOD);
                }
            }
            0x25 => self.capacity(disc, lba, cdb[8] & 1 != 0)?,
            0x42 | 0x43 | 0xdd | 0xde => self.toc_command(disc, cdb, alloc)?,
            0x44 => {
                if alloc == 0 {
                    self.stop_audio();
                    self.finish(GOOD);
                } else {
                    if lba < first_lba(disc) || lba >= disc.lead_out() {
                        return Err(INVALID);
                    }
                    self.state.read_lba = lba;
                    self.state.header_pending = true;
                }
            }
            0xdc => return Err(REJECTED),
            _ => self.audio_command(disc, cdb)?,
        }
        Ok(())
    }

    fn capacity(&mut self, disc: &impl CdDisc, lba: u32, pmi: bool) -> Result<(), Sense> {
        if lba > 0x05_ff69 {
            return Err(END);
        }
        let mut end = disc.lead_out();
        if pmi {
            if let Some(track) = track_at(disc, lba) {
                end = (1..=disc.last_track())
                    .filter_map(|n| disc.track(n))
                    .find(|next| next.lba > lba && next.data() != track.data())
                    .map_or(end, |next| next.lba);
            } else {
                end = first_lba(disc);
            }
        }
        let mut reply = [0; 8];
        reply[..4].copy_from_slice(&end.wrapping_sub(1).to_be_bytes());
        reply[4..].copy_from_slice(&u32::from(self.state.mode.block_len()).to_be_bytes());
        self.stop_audio();
        self.reply(&reply, 8);
        Ok(())
    }

    fn start_read(&mut self, disc: &impl CdDisc, lba: u32, count: u32) -> Result<(), Sense> {
        if lba > disc.lead_out() {
            return Err(END);
        }
        self.stop_audio();
        if lba < first_lba(disc) || (lba == disc.lead_out() && count == 0) {
            return Err(HEADER);
        }
        if count == 0 {
            self.finish(GOOD);
        } else {
            self.state.read_lba = lba;
            self.state.read_left = count;
            self.state.read_timer = SECTOR_CLOCKS;
        }
        Ok(())
    }

    pub(super) fn clock_read<D: CdDisc>(
        &mut self,
        disc: Option<&D>,
        observe: &mut Option<&mut impl FnMut(super::SectorRead)>,
    ) -> Result<(), D::Fault> {
        if self.phase() == ScsiPhase::MessageOut {
            return Ok(());
        }
        if self.state.header_pending {
            return self.read_header(disc, observe);
        }
        if self.state.read_left == 0 {
            return Ok(());
        }
        if self.state.read_timer > 1 {
            self.state.read_timer -= 1;
            return Ok(());
        }
        if self.state.fifo_len as usize > FIFO - RAW {
            return Ok(());
        }
        let lba = self.state.read_lba;
        let Some(disc) = disc.filter(|media| lba < media.lead_out()) else {
            self.end_read(END);
            return Ok(());
        };
        let mut raw = [0; RAW];
        let mut pw = [0; PW];
        let data = disc.read(lba, &mut raw, &mut pw)?;
        if let Some(emit) = observe.as_mut() {
            emit(super::SectorRead::Data(lba));
        }
        self.cache_q(&pw);
        let mode = raw[15];
        if !data || !valid_sector(&raw, self.state.mode.block_len()) {
            self.end_read(BAD_SECTOR);
            return Ok(());
        }
        let (offset, length) = self.state.mode.window(mode);
        self.push(&raw[offset..offset + length]);
        self.state.read_lba += 1;
        self.state.read_left -= 1;
        self.state.read_timer = SECTOR_CLOCKS;
        if self.phase() == ScsiPhase::Command && !self.state.awaiting_ack_low {
            self.set_phase(ScsiPhase::DataIn);
        }
        Ok(())
    }

    fn end_read(&mut self, sense: Sense) {
        self.state.read_left = 0;
        self.state.read_timer = 0;
        self.state.sense = sense;
        self.state.status = CHECK;
        if self.phase() == ScsiPhase::Command {
            self.finish(CHECK);
        }
    }

    fn read_header<D: CdDisc>(
        &mut self,
        disc: Option<&D>,
        observe: &mut Option<&mut impl FnMut(super::SectorRead)>,
    ) -> Result<(), D::Fault> {
        let lba = self.state.read_lba;
        let Some(disc) = disc else {
            self.state.header_pending = false;
            self.fail(HEADER);
            return Ok(());
        };
        let mut raw = [0; RAW];
        let mut pw = [0; PW];
        let data = disc.read(lba, &mut raw, &mut pw)?;
        if let Some(emit) = observe.as_mut() {
            emit(super::SectorRead::Header(lba));
        }
        self.state.header_pending = false;
        let header_lba = super::toc::bcd_frames([raw[12], raw[13], raw[14]])
            .and_then(|frame| frame.checked_sub(150));
        if let Some(header_lba) = header_lba.filter(|_| data && valid_sector(&raw, 2048)) {
            self.stop_audio();
            let mut reply = [0; 8];
            reply[0] = raw[15];
            reply[4..].copy_from_slice(&super::toc::position(
                header_lba,
                self.state.cdb[1] & 2 != 0,
            ));
            self.reply(&reply, 8);
        } else {
            self.fail(HEADER);
        }
        Ok(())
    }
}

pub(super) fn edc(bytes: &[u8]) -> u32 {
    let mut crc = 0;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xd801_8001 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

fn valid_sector(raw: &[u8; RAW], window: u16) -> bool {
    if raw[..12] != [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0] {
        return false;
    }
    let (begin, end) = match raw[15] {
        1 => (0, 2064),
        2 if raw[16..20] != raw[20..24] => return false,
        2 if raw[18] & 0x20 == 0 => (16, 2072),
        2 if window >= 2324 => (16, 2348),
        _ => return false,
    };
    raw[end..end + 4] == edc(&raw[begin..end]).to_le_bytes()
        && (end == 2348 || valid_ecc(raw, begin != 0))
}

fn valid_ecc(raw: &[u8; RAW], xa: bool) -> bool {
    let byte = |index| if xa && index < 16 { 0 } else { raw[index] };
    (0..2).all(|lane| {
        (0..43).all(|column| {
            let start = 12 + lane + 2 * column;
            let p = 2 * column + lane;
            parity_ok(
                (0..24).map(|row| byte(start + 86 * row)),
                raw[2076 + p],
                raw[2162 + p],
            )
        }) && (0..26).all(|row| {
            let q = 2 * row + lane;
            let word = (0..43).map(|i| byte(12 + lane + 2 * ((44 * i + 43 * row) % 1118)));
            parity_ok(word, raw[2248 + q], raw[2300 + q])
        })
    })
}

fn parity_ok(bytes: impl Iterator<Item = u8>, a: u8, b: u8) -> bool {
    let (sum, weighted) = bytes.chain([a, b]).fold((0, 0), |(sum, weighted), byte| {
        let doubled = (weighted << 1) ^ if weighted & 0x80 == 0 { 0 } else { 0x1d };
        (sum ^ byte, doubled ^ byte)
    });
    sum == 0 && weighted == 0
}
