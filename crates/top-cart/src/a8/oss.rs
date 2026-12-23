// SPDX-License-Identifier: MPL-2.0
//! OSS split 4 KiB apertures and simultaneous EPROM selects (quirk 4).

use top_state::StateError;

use super::cartridge::OFF;

#[derive(Clone, Copy, Debug)]
pub(super) enum Wiring {
    Oss034M,
    Oss043M,
    M091,
    Oss8,
}

#[derive(Clone, Copy, Debug)]
enum Page {
    Off,
    High,
    One(usize),
    And(usize, usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Oss {
    wiring: Wiring,
    lower: Page,
}

impl Oss {
    pub(super) const fn new(wiring: Wiring) -> Self {
        let lower = match wiring {
            Wiring::Oss034M | Wiring::Oss043M => 2,
            Wiring::M091 => 3,
            Wiring::Oss8 => 1,
        };
        Self {
            wiring,
            lower: Page::One(lower),
        }
    }

    pub(super) const fn enabled(self) -> bool {
        !matches!(self.lower, Page::Off)
    }

    pub(super) const fn latch(self) -> u8 {
        match self.lower {
            Page::Off => OFF,
            Page::High => 4,
            Page::One(page) => page.to_le_bytes()[0],
            Page::And(0, 1) => 5,
            Page::And(0, 2) => 6,
            Page::And(_, _) => 7,
        }
    }

    pub(super) fn restore_latch(&mut self, latch: u8) -> Result<(), StateError> {
        let lower = (0..=15)
            .map(|address| Self {
                wiring: self.wiring,
                lower: self.decode(address),
            })
            .find(|candidate| candidate.latch() == latch)
            .ok_or(StateError::InvalidScalar)?;
        *self = lower;
        Ok(())
    }

    pub(super) fn select(&mut self, address: u16) {
        self.lower = self.decode(address);
    }

    fn decode(self, address: u16) -> Page {
        match self.wiring {
            Wiring::Oss034M | Wiring::Oss043M => {
                let (a, b) = if matches!(self.wiring, Wiring::Oss034M) {
                    (1, 2)
                } else {
                    (2, 1)
                };
                match address & 0x0f {
                    0 => Page::One(0),
                    1 => Page::And(0, a),
                    2 | 6 => Page::High,
                    3 | 7 => Page::One(a),
                    4 => Page::One(b),
                    5 => Page::And(1, 2),
                    _ => Page::Off,
                }
            }
            Wiring::M091 => match address & 9 {
                0 => Page::One(1),
                1 => Page::One(3),
                9 => Page::One(2),
                _ => Page::Off,
            },
            Wiring::Oss8 => match address & 9 {
                0 | 1 => Page::One(1),
                9 => Page::One(0),
                _ => Page::Off,
            },
        }
    }

    /// The 4 KiB page and ROM offset driven alone at an aperture offset.
    pub(super) const fn window(self, offset: usize) -> Option<(usize, usize)> {
        const PAGE_BYTES: usize = 0x1000;
        let page = if offset >= PAGE_BYTES {
            match self.wiring {
                Wiring::Oss034M | Wiring::Oss043M => 3,
                Wiring::M091 | Wiring::Oss8 => 0,
            }
        } else if let Page::One(page) = self.lower {
            page
        } else {
            return None;
        };
        Some((page, page * PAGE_BYTES + offset % PAGE_BYTES))
    }

    pub(super) fn read(self, rom: &[u8], offset: usize) -> u8 {
        const PAGE_BYTES: usize = 0x1000;
        let byte = |page| rom[page * PAGE_BYTES + offset % PAGE_BYTES];
        if offset >= PAGE_BYTES {
            return byte(match self.wiring {
                Wiring::Oss034M | Wiring::Oss043M => 3,
                Wiring::M091 | Wiring::Oss8 => 0,
            });
        }
        match self.lower {
            Page::Off | Page::High => 0xff,
            Page::One(page) => byte(page),
            Page::And(a, b) => byte(a) & byte(b),
        }
    }
}
