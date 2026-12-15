// SPDX-License-Identifier: MPL-2.0
//! Single interrupt controller, x86 vector mode. See the PIC section of
//! [the board contract](../../../docs/specs/m92-board.md).
#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Ready,
    Vector,
    Cascade,
    Mode,
}

#[derive(Default)]
pub(super) struct Pic {
    phase: Phase,
    config: u8,
    mode: u8,
    base: u8,
    first: u8,
    levels: u8,
    requests: u8,
    service: u8,
    mask: u8,
    read_mode: u8,
}

impl Pic {
    pub fn set(&mut self, line: u8, high: bool) {
        let bit = 1 << line;
        if high {
            if self.levels & bit == 0 || self.config & 8 != 0 {
                self.requests |= bit;
            }
            self.levels |= bit;
        } else {
            self.levels &= !bit;
            self.requests &= !bit;
        }
    }

    fn priority(&self) -> impl Iterator<Item = u8> + use<> {
        let first = self.first;
        (0..8).map(move |n| (first + n) & 7)
    }

    pub fn pending(&self) -> Option<(u8, u8)> {
        if self.phase != Phase::Ready {
            return None;
        }
        let eligible = self.requests & !self.mask;
        if eligible == 0 {
            return None;
        }
        for n in self.priority() {
            if self.service & (1 << n) != 0 {
                break;
            }
            if eligible & (1 << n) != 0 {
                return Some((n, self.base | n));
            }
        }
        None
    }

    pub fn accept(&mut self, line: u8) {
        if self.config & 8 == 0 {
            self.requests &= !(1 << line);
        }
        if self.mode & 2 == 0 {
            self.service |= 1 << line;
        }
    }

    pub fn read(&mut self, data: bool) -> u8 {
        if data {
            return self.mask;
        }
        if self.read_mode & 4 != 0 {
            self.read_mode &= !4;
            if let Some((line, _)) = self.pending() {
                self.accept(line);
                return 0x80 | line;
            }
            return 0;
        }
        if self.read_mode & 1 == 0 {
            self.requests
        } else {
            self.service & !self.mask
        }
    }

    pub fn command(&mut self, v: u8) {
        if v & 16 != 0 {
            *self = Self {
                levels: self.levels,
                config: v,
                phase: Phase::Vector,
                ..Self::default()
            };
        } else if v & 8 != 0 {
            if v & 2 != 0 {
                self.read_mode = v & 3;
            }
            self.read_mode |= v & 4;
        } else if v & 0x20 != 0 {
            let acknowledged = if v & 0x40 != 0 {
                Some(v & 7)
            } else {
                self.priority().find(|line| self.service & (1 << line) != 0)
            };
            if let Some(line) = acknowledged.filter(|line| self.service & (1 << line) != 0) {
                self.service &= !(1 << line);
                if v & 0x80 != 0 {
                    self.first = (if v & 0x40 != 0 { line } else { self.first } + 1) & 7;
                }
            }
        } else if v & 0xc0 == 0xc0 {
            self.first = v.wrapping_add(1) & 7;
        } else if v & 0x80 != 0 {
            self.first = (self.first + 1) & 7;
        } else {
            self.first = 0;
        }
    }

    pub fn data(&mut self, v: u8) {
        let last = if self.config & 1 == 0 {
            Phase::Ready
        } else {
            Phase::Mode
        };
        self.phase = match self.phase {
            Phase::Ready => {
                self.mask = v;
                Phase::Ready
            }
            Phase::Vector => {
                self.base = v & 0xf8;
                if self.config & 2 == 0 {
                    Phase::Cascade
                } else {
                    last
                }
            }
            Phase::Cascade => last,
            Phase::Mode => {
                self.mode = v;
                Phase::Ready
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_masking_and_nested_interrupts() {
        let mut p = Pic::default();
        p.command(0x13);
        p.data(0x23);
        p.data(1);
        p.data(1);
        p.set(3, true);
        p.set(0, true);
        assert_eq!(p.pending(), Some((3, 0x23)));
        p.accept(3);
        p.set(3, true);
        p.set(4, true);
        assert_eq!(p.pending(), None);
        p.data(0);
        p.command(0x0c);
        assert_eq!(p.read(false), 0x80);
        p.command(0x0b);
        assert_eq!(p.read(false), 9);
        p.command(0x20);
        assert_eq!(p.pending(), None);
        p.command(0x63);
        assert_eq!(p.pending(), Some((4, 0x24)));
    }

    #[test]
    fn level_stays_pending_until_source_clears() {
        let mut p = Pic::default();
        p.command(0x1b);
        p.data(0x40);
        p.data(3);
        p.set(2, true);
        p.accept(2);
        assert_eq!(p.pending(), Some((2, 0x42)));
        p.set(2, false);
        assert_eq!(p.pending(), None);
    }
}
