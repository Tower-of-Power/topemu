// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_state::pod_struct;

use super::{INVALID, Sense};

const PAGES: [(u8, &[u8]); 5] = [
    (0x28, &[0; 4]),
    (0x29, &[0]),
    (0x2a, &[0, 0x11]),
    (0x2b, &[0]),
    (0x0e, &[4, 0, 0, 0, 0, 0, 1, 255, 2, 255, 0, 0, 0, 0]),
];
const AUDIO_REPORT: [u8; 14] = [4, 0, 0, 1, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0];
const AUDIO_WRITE: [u8; 14] = [4, 0, 0, 1, 0, 0, 3, 0, 3, 0, 0, 0, 0, 0];

#[derive(Clone, Copy)]
pub(super) struct Mode {
    window: u16,
    offset: u8,
    density: u8,
    vendor: u8,
    retries: u8,
    pages: [[u8; 14]; 5],
    programmed: bool,
}

impl Default for Mode {
    fn default() -> Self {
        let mut pages = [[0; 14]; 5];
        for (page, (_, default)) in pages.iter_mut().zip(PAGES) {
            page[..default.len()].copy_from_slice(default);
        }
        Self {
            window: 2048,
            offset: 16,
            density: 0,
            vendor: 0,
            retries: 15,
            pages,
            programmed: false,
        }
    }
}

pod_struct!(Mode {
    1 => window: u16 => 2048..2341,
    2 => offset: u8 => 12..25,
    3 => density: u8,
    4 => vendor: u8,
    5 => retries: u8 => 0..16,
    6 => pages: [[u8; 14]; 5],
    7 => programmed: bool,
});

impl Mode {
    pub(super) const fn valid_window(self) -> bool {
        self.offset as u16 + self.window <= 2352
    }

    pub(super) const fn block_len(self) -> u16 {
        self.window
    }

    pub(super) fn window(self, mode: u8) -> (usize, usize) {
        let offset = if !self.programmed && mode == 2 {
            24
        } else {
            self.offset
        };
        (usize::from(offset), usize::from(self.window))
    }

    pub(super) fn pitch(self) -> i8 {
        i8::from_ne_bytes([self.pages[3][0]]).clamp(-32, 32)
    }

    pub(super) const fn ports(self) -> [u8; 2] {
        [self.pages[4][6], self.pages[4][8]]
    }

    pub(super) fn select(&mut self, list: &[u8], pf: bool) -> Result<(), Sense> {
        let mut next = *self;
        if !pf && list.len() == 10 {
            next.vendor = list[4];
            next.retries = list[9] & 15;
            let (offset, window) = match (list[4] & 3, list[4] & 0xc0) {
                (2, _) => (16, 2336),
                (3, _) => (12, 2340),
                (_, 0x80) => (16, 2056),
                (_, 0xc0) => (24, 2048),
                _ => (16, 2048),
            };
            next.programmed = true;
            next.offset = offset;
            next.window = window;
            next.density = if list[4] & 0x80 == 0 { 0 } else { 0x81 };
        } else {
            next.select_pages(list)?;
        }
        *self = next;
        Ok(())
    }

    fn select_pages(&mut self, list: &[u8]) -> Result<(), Sense> {
        let descriptor_len = usize::from(*list.get(3).ok_or(INVALID)?);
        if descriptor_len % 8 != 0 {
            return Err(INVALID);
        }
        let descriptors = list.get(4..4 + descriptor_len).ok_or(INVALID)?;
        if let Some(desc) = descriptors.get(..8) {
            let length = u16::from_be_bytes([desc[6], desc[7]]);
            let density = desc[0];
            self.offset = match (density, length, desc[5]) {
                (0, 2048, 0) | (0 | 0x81, 2336, 0) | (0x81, 2056 | 2332, 0) => 16,
                (0x81, 2048 | 2324, 0) => 24,
                (0 | 0x81, 2340, 0) => 12,
                _ => return Err(INVALID),
            };
            self.density = density;
            self.window = length;
            self.programmed = true;
        }

        let mut rest = &list[4 + descriptor_len..];
        while let Some(&code) = rest.first() {
            if code == 0 {
                rest = rest.get(6..).ok_or(INVALID)?;
                continue;
            }
            let idx = PAGES
                .iter()
                .position(|(id, _)| *id == code)
                .ok_or(INVALID)?;
            let len = PAGES[idx].1.len();
            if rest.get(1).copied().map(usize::from) != Some(len) {
                return Err(INVALID);
            }
            let payload = rest.get(2..2 + len).ok_or(INVALID)?;
            for (i, &byte) in payload.iter().enumerate() {
                let mask = if idx == 4 { AUDIO_WRITE[i] } else { 255 };
                self.pages[idx][i] = (self.pages[idx][i] & !mask) | (byte & mask);
            }
            rest = &rest[2 + len..];
        }
        Ok(())
    }

    pub(super) fn sense(self, cdb: &[u8; 12]) -> Result<Vec<u8>, Sense> {
        let allocation = usize::from(cdb[4]);
        let dbd = cdb[1] & 8 != 0;
        let page = cdb[2] & 0x3f;
        let control = cdb[2] >> 6;
        if allocation == 0 {
            return Ok(Vec::new());
        }
        if page == 0 {
            if dbd || control != 0 {
                return Err(INVALID);
            }
            return Ok(Vec::from([
                9,
                0,
                0x80,
                0,
                self.vendor,
                0,
                0,
                0,
                0,
                self.retries,
            ]));
        }
        if control == 3 || (page != 0x3f && !PAGES.iter().any(|(id, _)| *id == page)) {
            return Err(INVALID);
        }
        let mut bytes = Vec::from([0, 0, 0, if dbd { 0 } else { 8 }]);
        if !dbd {
            let [hi, lo] = self.window.to_be_bytes();
            bytes.extend_from_slice(&[self.density, 0, 0, 0x6e, 0, 0, hi, lo]);
        }
        for (idx, (id, default)) in PAGES.iter().copied().enumerate() {
            if page != 0x3f && page != id {
                continue;
            }
            let len = default.len();
            let data = match control {
                0 => &self.pages[idx][..len],
                1 if idx == 4 => &AUDIO_REPORT,
                1 => &[0; 14][..len],
                _ => default,
            };
            bytes.extend_from_slice(&[id, u8::try_from(len).unwrap_or_default()]);
            bytes.extend_from_slice(data);
        }
        bytes.truncate(allocation);
        bytes[0] = u8::try_from(bytes.len() - 1).unwrap_or_default();
        Ok(bytes)
    }
}
