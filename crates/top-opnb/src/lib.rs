// SPDX-License-Identifier: MPL-2.0
//! YM2610 sample-level model for Neo Geo CD (ADR-0016 and OPNB §§0–5).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod adpcm;
mod arithmetic;
mod fm;
mod ssg;
mod tables;

use adpcm::Adpcm;
use fm::Fm;
use ssg::Ssg;
use top_state::pod_struct;
use top_time::NgcdTimebase as Grid;

pub const FM_PERIOD: u64 = 144 * Grid::YM;
pub const SSG_PERIOD: u64 = 32 * Grid::YM;
pub const ADPCM_PERIOD: u64 = 432 * Grid::YM;

#[derive(Clone, Copy)]
struct Timers {
    a_load: u16,
    b_load: u8,
    control: u8,
    a_left: u16,
    b_left: u16,
    divider: u8,
    flags: u8,
}

pod_struct!(Timers {
    1 => a_load: u16 => 0..1024, 2 => b_load: u8, 3 => control: u8,
    4 => a_left: u16 => 0..1025, 5 => b_left: u16 => 0..4097,
    6 => divider: u8 => 0..16, 7 => flags: u8 => 0..4,
});

impl Timers {
    const RESET: Self = Self {
        a_load: 0,
        b_load: 0,
        control: 0,
        a_left: 0,
        b_left: 0,
        divider: 0,
        flags: 0,
    };

    fn control(&mut self, data: u8) {
        self.flags &= !(data >> 4 & 3);
        if data & 1 == 0 {
            self.a_left = 0;
        } else if self.a_left == 0 {
            self.a_left = 1024 - self.a_load;
        }
        if data & 2 == 0 {
            self.b_left = 0;
        } else if self.b_left == 0 {
            self.b_left = 16 * (256 - u16::from(self.b_load)) - u16::from(self.divider);
        }
        self.control = data;
    }

    fn clock(&mut self) -> bool {
        self.divider = (self.divider + 1) & 15;
        let mut csm = false;
        if self.a_left != 0 {
            self.a_left -= 1;
            if self.a_left == 0 {
                self.a_left = 1024 - self.a_load;
                self.flags |= (self.control >> 2) & 1;
                csm = self.control >> 6 == 2;
            }
        }
        if self.b_left != 0 {
            self.b_left -= 1;
            if self.b_left == 0 {
                self.b_left = 16 * (256 - u16::from(self.b_load));
                self.flags |= (self.control >> 2) & 2;
            }
        }
        csm
    }

    fn valid(self) -> bool {
        (self.a_left != 0) == (self.control & 1 != 0)
            && (self.b_left != 0) == (self.control & 2 != 0)
            && (self.b_left == 0 || (self.b_left + u16::from(self.divider)) % 16 == 0)
    }
}

/// Chip continuation at a board cut. PCM RAM belongs to the board.
#[derive(Clone, Copy)]
pub struct Opnb {
    select: u16,
    busy: u64,
    next_fm: u64,
    next_ssg: u64,
    next_adpcm: u64,
    timers: Timers,
    fm: Fm,
    ssg: Ssg,
    adpcm: Adpcm,
}

pod_struct!(Opnb {
    1 => select: u16 => 0..512, 2 => busy: u64, 3 => next_fm: u64, 4 => next_ssg: u64,
    5 => next_adpcm: u64, 6 => timers: Timers, 7 => fm: Fm, 8 => ssg: Ssg, 9 => adpcm: Adpcm,
});

#[derive(Clone, Copy, Default)]
pub struct Stems {
    pub dac: Option<[i16; 2]>,
    pub ssg: Option<[u16; 3]>,
}

impl Opnb {
    pub const PATH: [u8; 4] = *b"OPNB";
    pub const CHUNK: [u8; 4] = *b"OPNB";
    pub const VERSION: u16 = 1;
    #[must_use]
    pub const fn power_on(at: u64) -> Self {
        Self {
            select: 0,
            busy: 0,
            next_fm: at.saturating_add(FM_PERIOD),
            next_ssg: at.saturating_add(SSG_PERIOD),
            next_adpcm: at.saturating_add(ADPCM_PERIOD),
            timers: Timers::RESET,
            fm: Fm::RESET,
            ssg: Ssg::RESET,
            adpcm: Adpcm::RESET,
        }
    }

    /// The sound-only strobe resets the engines while keeping the board clock
    /// deadlines, address selection and wrapper busy countdown (§1.3).
    pub fn reset_sound(&mut self) {
        self.timers = Timers::RESET;
        self.fm = Fm::RESET;
        self.ssg = Ssg::RESET;
        self.adpcm = Adpcm::RESET;
    }

    #[must_use]
    pub const fn irq(&self) -> bool {
        self.timers.flags != 0
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        self.next_fm.min(self.next_ssg).min(self.next_adpcm)
    }

    #[must_use]
    pub fn read(&self, port: u8) -> u8 {
        match port {
            4 => self.timers.flags | (u8::from(self.busy != 0) << 7),
            5 => match self.select {
                0..=13 => self.ssg.read(self.select.to_le_bytes()[0]),
                14 | 15 => 0xff,
                0xff => 1,
                _ => 0,
            },
            6 => self.adpcm.status(),
            _ => 0,
        }
    }

    /// Apply a port strobe after the device deadlines at the same tick.
    pub fn write(&mut self, port: u8, data: u8) {
        match port {
            4 | 6 => self.select = u16::from_le_bytes([data, (port - 4) / 2]),
            5 | 7 => {
                let [addr, bank] = self.select.to_le_bytes();
                if bank == (port - 5) / 2 {
                    self.busy = self.busy.saturating_add(192);
                    self.write_data(bank, addr, data);
                }
            }
            _ => {}
        }
    }

    fn write_data(&mut self, bank: u8, addr: u8, data: u8) {
        match (bank, addr) {
            (0, 0..=13) => self.ssg.write(addr, data),
            // OPNB §5: Neo Geo CD has no source for ADPCM-B.
            (0, 0x10..=0x1b) => {}
            (0, 0x1c) => self.adpcm.mask(data),
            (0, 0x24) => self.timers.a_load = (self.timers.a_load & 3) | (u16::from(data) << 2),
            (0, 0x25) => self.timers.a_load = (self.timers.a_load & !3) | u16::from(data & 3),
            (0, 0x26) => self.timers.b_load = data,
            (0, 0x27) => self.timers.control(data),
            (1, 0..=0x2d) => self.adpcm.write(addr, data),
            _ => self.fm.write(usize::from(bank), addr, data),
        }
    }

    /// Service the producer and timer edges due at this tick, before any
    /// same-tick CPU access. The caller schedules `next()` as a board event.
    pub fn service(&mut self, at: u64, pcm: &[u8]) -> Stems {
        debug_assert!(at <= self.next());
        let mut stems = Stems::default();
        let fm_due = at == self.next_fm;
        let csm = fm_due && self.timers.clock();
        if at == self.next_ssg {
            self.next_ssg = at.saturating_add(SSG_PERIOD);
            stems.ssg = Some(self.ssg.clock());
        }
        if at == self.next_adpcm {
            self.next_adpcm = at.saturating_add(ADPCM_PERIOD);
            self.adpcm.clock(pcm);
        }
        if fm_due {
            self.next_fm = at.saturating_add(FM_PERIOD);
            self.busy = self.busy.saturating_sub(144);
            let mut stereo = self.fm.clock(self.timers.control >> 6, csm);
            self.adpcm.mix(&mut stereo);
            stems.dac = Some(
                stereo.map(|x| i16::try_from(x).unwrap_or(if x < 0 { i16::MIN } else { i16::MAX })),
            );
        }
        stems
    }

    #[must_use]
    pub fn valid_at(&self, cut: u64) -> bool {
        let valid_edge = |next: u64, period: u64| next >= cut && next - cut <= period;
        valid_edge(self.next_fm, FM_PERIOD)
            && valid_edge(self.next_ssg, SSG_PERIOD)
            && valid_edge(self.next_adpcm, ADPCM_PERIOD)
            && self.timers.valid()
            && self.fm.valid()
            && self.ssg.valid()
    }
}

#[cfg(test)]
mod tests;
