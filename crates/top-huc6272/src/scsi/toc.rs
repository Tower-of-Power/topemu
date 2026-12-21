// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::{ADDRESS, CdDisc, CdDrive, INVALID, PAUSED, PW, STOPPED, Sense};

pub(super) fn bcd(value: u32) -> u8 {
    u8::try_from((value / 10) * 16 + value % 10).unwrap_or_default()
}

pub(super) const fn unbcd(byte: u8) -> Option<u8> {
    let (hi, lo) = (byte >> 4, byte & 15);
    if hi < 10 && lo < 10 {
        Some(hi * 10 + lo)
    } else {
        None
    }
}

pub(super) fn bcd_frames(bytes: [u8; 3]) -> Option<u32> {
    let [m, s, f] = bytes.map(unbcd);
    let (m, s, f) = (m?, s?, f?);
    (s < 60 && f < 75).then(|| frames([m, s, f]))
}

pub(super) fn frames([m, s, f]: [u8; 3]) -> u32 {
    (u32::from(m) * 60 + u32::from(s)) * 75 + u32::from(f)
}

fn msf(frame: u32) -> [u32; 3] {
    [frame / 4500, (frame / 75) % 60, frame % 75]
}

fn bcd_msf(frame: u32) -> [u8; 3] {
    msf(frame).map(bcd)
}

pub(super) fn position(lba: u32, as_msf: bool) -> [u8; 4] {
    if as_msf {
        let [m, s, f] = msf(lba + 150).map(|v| u8::try_from(v).unwrap_or_default());
        [0, m, s, f]
    } else {
        lba.to_be_bytes()
    }
}

fn set_length(reply: &mut [u8], offset: usize, excluded: usize) {
    let length = u16::try_from(reply.len() - excluded).unwrap_or_default();
    reply[offset..offset + 2].copy_from_slice(&length.to_be_bytes());
}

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
        let mut bytes = Vec::from([0, status, 0, 0]);
        if cdb[2] & 0x40 != 0 {
            let format = cdb[3];
            let control_adr = q[0].rotate_left(4);
            match format {
                0 | 1 => {
                    bytes.extend_from_slice(&[format, control_adr, q[1], q[2]]);
                    let rel = [q[3], q[4], q[5]];
                    let abs = [q[7], q[8], q[9]];
                    if cdb[1] & 2 != 0 {
                        for stamp in [abs, rel] {
                            let [m, s, f] = stamp.map(|x| unbcd(x).unwrap_or_default());
                            bytes.extend_from_slice(&[0, m, s, f]);
                        }
                    } else {
                        bytes.extend_from_slice(
                            &bcd_frames(abs)
                                .unwrap_or_default()
                                .wrapping_sub(150)
                                .to_be_bytes(),
                        );
                        bytes.extend_from_slice(&bcd_frames(rel).unwrap_or_default().to_be_bytes());
                    }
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
        set_length(&mut bytes, 2, 4);
        Ok(bytes)
    }
}

fn toc(disc: &impl CdDisc, cdb: &[u8; 12], allocation: usize) -> Result<Vec<u8>, Sense> {
    if allocation == 0 {
        return Ok(Vec::new());
    }
    let start = cdb[6].max(1);
    let last = disc.last_track();
    if cdb[1] & !2 != 0 || cdb[2..6] != [0; 4] || cdb[9] != 0 || (start > last && start != 0xaa) {
        return Err(INVALID);
    }
    let mut bytes = Vec::from([0, 0, 1, last]);
    let as_msf = cdb[1] & 2 != 0;
    for number in start..=last {
        let track = disc.track(number).ok_or(INVALID)?;
        bytes.extend_from_slice(&[0, track.adr_control(), number, 0]);
        bytes.extend_from_slice(&position(track.lba, as_msf));
    }
    let flags = disc.track(last).map_or(0x10, super::Track::adr_control);
    bytes.extend_from_slice(&[0, flags, 0xaa, 0]);
    bytes.extend_from_slice(&position(disc.lead_out(), as_msf));
    set_length(&mut bytes, 0, 2);
    Ok(bytes)
}

fn directory(disc: &impl CdDisc, kind: u8, select: u8) -> Result<Vec<u8>, Sense> {
    let last = disc.last_track();
    let mut bytes = Vec::new();
    match kind {
        0 => bytes.extend_from_slice(&[1, bcd(u32::from(last)), 0, 0]),
        1 => {
            bytes.extend_from_slice(&bcd_msf(disc.lead_out() + 150));
            bytes.push(0);
        }
        2 => {
            let track = disc.track(unbcd(select).ok_or(ADDRESS)?).ok_or(ADDRESS)?;
            bytes.extend_from_slice(&bcd_msf(track.lba + 150));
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
            (0xa2, bcd_msf(disc.lead_out() + 150)),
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
                    bcd_msf(track.lba + 150),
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
