// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_scsi::{
    cd::{self, set_length},
    position::{LEAD_IN_FRAMES, bcd, bcd_frames, bcd_msf, unbcd},
    sense::Sense,
};

use super::{ADDRESS, CdDisc, CdDrive, INVALID, PAUSED, PW, STOPPED};

impl CdDrive {
    pub(super) fn cache_q(&mut self, pw: &[u8; PW]) {
        let mut q = [0; 12];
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
        if q[10..] == (!crc).to_be_bytes() {
            self.state.q_last = q;
            self.state.q_by_adr[usize::from(q[0] & 15)] = q;
        }
    }

    pub(super) fn toc_command(
        &mut self,
        disc: &impl CdDisc,
        cdb: &[u8; 12],
        allocation: usize,
    ) -> Result<(), Sense> {
        match cdb[0] {
            0x42 => {
                let bytes = self.subchannel(disc, cdb, allocation)?;
                self.reply(&bytes, allocation);
            }
            0x43 => {
                let bytes = toc(disc, cdb, allocation)?;
                self.reply(&bytes, allocation);
            }
            0xdd => {
                let status = match self.state.audio_state {
                    STOPPED => 3,
                    PAUSED => 2,
                    _ => 0,
                };
                let q = self.state.q_by_adr[1];
                self.reply(
                    &[status, q[0], q[1], q[2], q[3], q[4], q[5], q[7], q[8], q[9]],
                    usize::from(cdb[1]),
                );
            }
            _ => self.reply(&directory(disc, cdb[1] & 3, cdb[2])?, usize::MAX),
        }
        Ok(())
    }

    fn subchannel(
        &self,
        disc: &impl CdDisc,
        cdb: &[u8; 12],
        allocation: usize,
    ) -> Result<Vec<u8>, Sense> {
        if allocation == 0 {
            return Ok(Vec::new());
        }
        let q = self.state.q_by_adr[1];
        let status = match self.state.audio_state {
            STOPPED => 0x13,
            PAUSED => 0x12,
            _ => 0x11,
        };
        let mut bytes = Vec::new();
        if cdb[2] & 0x40 != 0 {
            let format = cdb[3];
            let control_adr = q[0].rotate_left(4);
            match format {
                0 | 1 => {
                    let rel = [q[3], q[4], q[5]];
                    let abs = [q[7], q[8], q[9]];
                    let [abs, rel] = if cdb[1] & 2 != 0 {
                        [abs, rel].map(|stamp| {
                            let [m, s, f] = stamp.map(|x| unbcd(x).unwrap_or_default());
                            [0, m, s, f]
                        })
                    } else {
                        let [abs, rel] =
                            [abs, rel].map(|stamp| bcd_frames(stamp).unwrap_or_default());
                        [abs.wrapping_sub(LEAD_IN_FRAMES), rel].map(u32::to_be_bytes)
                    };
                    let id = [control_adr, q[1], q[2]];
                    bytes.extend_from_slice(&cd::current_position(format, id, abs, rel));
                    if format == 0 {
                        bytes.extend_from_slice(&[0; 32]);
                    }
                }
                2 => {
                    bytes.extend_from_slice(&[2, 0, 0, 0]);
                    bytes.extend_from_slice(&[0; 16]);
                }
                3 if disc.track(cdb[6]).is_some() => {
                    bytes.extend_from_slice(&[3, control_adr, cdb[6], 0]);
                    bytes.extend_from_slice(&[0; 16]);
                }
                _ => return Err(INVALID),
            }
        }
        Ok(cd::subchannel(status, &bytes))
    }
}

fn toc(disc: &impl CdDisc, cdb: &[u8; 12], allocation: usize) -> Result<Vec<u8>, Sense> {
    if allocation == 0 {
        return Ok(Vec::new());
    }
    if cdb[1] & !2 != 0 || cdb[2..6] != [0; 4] || cdb[9] != 0 {
        return Err(INVALID);
    }
    let as_msf = cdb[1] & 2 != 0;
    let track = |number| disc.track(number);
    cd::toc(cdb[6], disc.last_track(), track, disc.lead_out(), as_msf).ok_or(INVALID)
}

fn directory(disc: &impl CdDisc, kind: u8, select: u8) -> Result<Vec<u8>, Sense> {
    let last = disc.last_track();
    let mut bytes = Vec::new();
    match kind {
        0 => bytes.extend_from_slice(&[1, bcd(u32::from(last)), 0, 0]),
        1 => {
            bytes.extend_from_slice(&bcd_msf(disc.lead_out() + LEAD_IN_FRAMES));
            bytes.push(0);
        }
        2 => {
            let track = disc.track(unbcd(select).ok_or(ADDRESS)?).ok_or(ADDRESS)?;
            bytes.extend_from_slice(&bcd_msf(track.lba + LEAD_IN_FRAMES));
            bytes.push(track.control);
        }
        _ => return raw_toc(disc, select),
    }
    Ok(bytes)
}

fn raw_toc(disc: &impl CdDisc, select: u8) -> Result<Vec<u8>, Sense> {
    let last = disc.last_track();
    let mut bytes = Vec::from([0, 0]);
    if select == 0xb0 {
        bytes.extend_from_slice(&[0; 20]);
    } else if matches!(select, 0 | 0xa0..=0xa2) {
        let flags = disc.track(1).map_or(0, |track| track.control);
        let mut lead_in = RawToc {
            bytes: &mut bytes,
            frame: 0,
        };
        for (point, p) in [
            (0xa0, [1, 0, 0]),
            (0xa1, [bcd(u32::from(last)), 0, 0]),
            (0xa2, bcd_msf(disc.lead_out() + LEAD_IN_FRAMES)),
        ] {
            if select == 0 || select == point {
                lead_in.push(flags, point, p);
            }
        }
        if select == 0 {
            for number in 1..=last {
                let track = disc.track(number).ok_or(ADDRESS)?;
                lead_in.push(
                    track.control,
                    bcd(u32::from(number)),
                    bcd_msf(track.lba + LEAD_IN_FRAMES),
                );
            }
        }
    } else {
        return Err(ADDRESS);
    }
    set_length(&mut bytes, 0, 2);
    Ok(bytes)
}

struct RawToc<'a> {
    bytes: &'a mut Vec<u8>,
    frame: u32,
}

impl RawToc<'_> {
    fn push(&mut self, control: u8, point: u8, [pm, ps, pf]: [u8; 3]) {
        let [m, s, f] = bcd_msf(self.frame);
        self.bytes
            .extend_from_slice(&[control << 4, 0, point, m, s, f, 0, pm, ps, pf]);
        self.frame += 1;
    }
}
