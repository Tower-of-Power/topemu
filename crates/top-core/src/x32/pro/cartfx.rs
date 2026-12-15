// SPDX-License-Identifier: MPL-2.0
//! CartFX-HUR v4, Mega `EverDrive` PRO.
//!
//! Used in 32X and 32X CD Mode 1. SH-2 reads in the last two logical
//! 64 KiB windows address a picture and a packet port respectively.
//! Commands composite indexed pixels from physical PSRAM into private
//! double-buffered SRAM. The 50 MHz estimates are single-source. See
//! docs/specs/pro-cartfx-hur.md (A867–945, C5–275, R84–160) for the
//! register map, timing, unknown bus contention and pinned sources.

use alloc::{collections::VecDeque, vec, vec::Vec};
mod paint;

const MASK: usize = 0x3_ffff;
const KEY: [u16; 3] = [0x4346, 0x5848, 0x0c01];
const LENGTH: [usize; 16] = [0, 1, 9, 11, 3, 3, 5, 6, 3, 7, 1, 1, 0, 0, 0, 1];
type Packet = [usize; 11];

fn pair(data: &[usize]) -> usize {
    data[0] * 8192 + data[1]
}
fn byte(ram: &[u8], addr: usize) -> u8 {
    ram[addr & 0xff_ffff]
}
fn word(ram: &[u8], addr: usize) -> u16 {
    u16::from_be_bytes([byte(ram, addr & !1), byte(ram, addr | 1)])
}

#[derive(Default, Clone)]
struct Scene {
    columns: usize,
    rows: usize,
    blend: usize,
    breaks: usize,
    full: bool,
    marks: [usize; 24],
    layers: [Packet; 4],
    sprites: Vec<Packet>,
    shade: Vec<u8>,
}
#[derive(Clone)]
struct Engine {
    enabled: bool,
    key: usize,
    error: bool,
    shown: usize,
    counters: [u16; 16],
    queue: VecDeque<u16>,
    deadline: u64,
    packet: Packet,
    used: usize,
    scene: Scene,
}
impl Default for Engine {
    fn default() -> Self {
        let mut counters = [0; 16];
        counters[8..=10].copy_from_slice(&[0x0c01, 5, 4]);
        Self {
            enabled: false,
            key: 0,
            error: false,
            shown: 0,
            counters,
            queue: VecDeque::new(),
            deadline: 0,
            packet: [0; 11],
            used: 0,
            scene: Scene {
                columns: 20,
                rows: 22,
                shade: vec![0; 4096],
                ..Scene::default()
            },
        }
    }
}

#[derive(Clone)]
pub(super) struct Board {
    sram: Vec<u16>,
    engine: Engine,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            sram: (0..=MASK)
                .map(|i| {
                    u16::try_from(i & 65535)
                        .unwrap()
                        .wrapping_mul(40503)
                        .wrapping_add(23130)
                })
                .collect(),
            engine: Engine::default(),
        }
    }
}
impl Board {
    pub(super) fn reset(&mut self) {
        self.engine = Engine::default();
    }

    fn status(&self) -> u16 {
        let e = &self.engine;
        0xc100
            | u16::from(e.deadline != 0 || !e.queue.is_empty())
            | (u16::from(e.queue.len() >= 768) << 1)
            | ((u16::try_from(e.shown).unwrap()) << 2)
            | (u16::from(e.error) << 3)
    }
    pub(super) fn peek(&self, offset: u32) -> Option<u16> {
        let e = &self.engine;
        if !e.enabled {
            return None;
        }
        let w = (offset as usize & 65535) / 2;
        match offset >> 16 {
            0x3e => Some(self.sram[e.shown * 0x8000 + w]),
            0x3f => Some(match w {
                13 => u16::try_from(e.queue.len()).unwrap(),
                1..=15 => e.counters[w],
                _ => self.status(),
            }),
            _ => None,
        }
    }

    pub(super) fn advance(&mut self, ram: &[u8], at: u64, hz: u64) -> u64 {
        let now =
            u64::try_from((u128::from(at) * 1_000_000_000) / u128::from(hz)).unwrap_or(u64::MAX);
        while self.engine.deadline != 0 && self.engine.deadline <= now {
            let when = self.engine.deadline;
            self.engine.deadline = 0;
            while self.engine.deadline == 0 {
                let Some(next) = self.engine.queue.pop_front() else {
                    break;
                };
                self.accept(next, ram, when);
            }
        }
        now
    }

    pub(super) fn read(&mut self, offset: u32, ram: &[u8], at: u64, hz: u64) -> Option<u16> {
        if offset < 0x3e_0000 {
            return None;
        }
        let now = self.advance(ram, at, hz);
        if offset < 0x3f_0000 {
            return self.peek(offset);
        }
        let w = u16::try_from(offset & 65535).unwrap() >> 1;
        let e = &mut self.engine;
        if !e.enabled {
            e.key = if w == KEY[e.key] {
                e.key + 1
            } else {
                usize::from(w == KEY[0])
            };
            if e.key != 3 {
                return None;
            }
            e.key = 0;
            e.enabled = true;
            e.used = 0;
        } else if w < 0x2000 {
            return self.peek(offset);
        } else if e.queue.len() == 1024 {
            e.counters[7] = e.counters[7].wrapping_add(1);
        } else {
            e.counters[11] = e.counters[11].wrapping_add(1);
            if e.deadline != 0 {
                e.queue.push_back(w);
            } else {
                self.accept(w, ram, now);
            }
        }
        Some(if self.engine.enabled {
            self.status()
        } else {
            0xc100
        })
    }

    fn accept(&mut self, w: u16, ram: &[u8], now: u64) {
        let e = &mut self.engine;
        if w >= 0x4000 {
            e.used = 0;
        } else if e.used == 0 {
            e.error = true;
            e.counters[12] = e.counters[12].wrapping_add(1);
            return;
        }
        e.packet[e.used] = usize::from(w & 0x1fff);
        if e.used == 0 {
            e.packet[0] = usize::from(w);
        }
        e.used += 1;
        let op = (e.packet[0] >> 10) & 15;
        if e.used < LENGTH[op] {
            return;
        }
        e.used = 0;
        let mut p = e.packet;
        p[0] &= 1023;
        let f = p[0];
        let scene = &mut e.scene;
        match op {
            1 => {
                scene.sprites.clear();
                scene.marks.fill(0);
                scene.full = f & 1 != 0;
                e.error = false;
            }
            2 => {
                if scene.sprites.len() >= 256 {
                    e.error = true;
                } else {
                    scene.sprite(p);
                }
            }
            3 => scene.layers[f & 3] = p,
            4 => scene.layers[f & 3][9..11].copy_from_slice(&p[1..3]),
            5 => {
                if f < 24 {
                    scene.marks[f] |= p[1] | ((p[2] & 255) << 13);
                }
            }
            6 => {
                self.sram[pair(&p[1..]) & MASK] =
                    u16::from_be_bytes([p[3].to_le_bytes()[0], p[4].to_le_bytes()[0]]);
            }
            7 => {
                let src = pair(&p[1..]);
                let dst = pair(&p[3..]);
                for i in 0..p[5] {
                    self.sram[(dst + i) & MASK] = word(ram, src + 2 * i);
                }
                if p[5] > 0 {
                    e.deadline = now.saturating_add(p[5] as u64 * 125);
                }
            }
            8 => {
                for (i, c) in scene.shade.iter_mut().enumerate() {
                    *c = byte(ram, pair(&p[1..]) + i);
                }
            }
            9 => {
                scene.columns = p[1].clamp(1, 21);
                scene.rows = p[2].clamp(1, 24);
                scene.blend = pair(&p[3..]);
                scene.breaks = pair(&p[5..]);
            }
            10 => e.shown = f & 1,
            11 => {
                let (cells, clocks) = scene.paint(ram, &mut self.sram, e.shown ^ 1);
                e.counters[1] = e.counters[1].wrapping_add(1);
                e.counters[2] = cells;
                e.counters[3] = u16::try_from(scene.sprites.len()).unwrap();
                e.counters[4] = u16::try_from(clocks / 64).unwrap_or(u16::MAX);
                e.deadline = now.saturating_add(u64::from(clocks) * 20);
            }
            15 => {
                e.enabled = false;
                e.key = 0;
                e.queue.clear();
            }
            _ => e.error = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Single-source protocol vectors in docs/specs/pro-cartfx-hur.md.
    fn send(b: &mut Board, ram: &[u8], words: &[u16], ns: u64) -> u16 {
        let mut last = None;
        for &w in words {
            last = b.read(0x3f_0000 + u32::from(w) * 2, ram, ns, 1_000_000_000);
        }
        last.unwrap()
    }
    fn one() -> Board {
        let mut b = Board::default();
        assert_eq!(send(&mut b, &[], &KEY, 0), 0xc100);
        send(
            &mut b,
            &[],
            &[0x6400, 0x2001, 0x2001, 0x2000, 0x2000, 0x2000, 0x2000],
            0,
        );
        b
    }
    #[test]
    fn show_waits_for_the_hidden_cell_and_off_releases_the_mapper() {
        let mut b = one();
        assert_eq!(send(&mut b, &[], &[0x2000], 0), 0xc108);
        assert_eq!(send(&mut b, &[], &[0x4401, 0x6c00, 0x6801], 0), 0xc101);
        assert_eq!(send(&mut b, &[], &[0], 29419), 0xc101);
        assert_eq!(send(&mut b, &[], &[0], 29420), 0xc104);
        assert_eq!(send(&mut b, &[], &[4], 29420), 22);
        assert_eq!(b.peek(0x3e_fc00), Some(1));
        assert_eq!(b.peek(0x3e_0000), Some(0));
        assert_eq!(send(&mut b, &[], &[0x7c00], 29420), 0xc100);
        assert_eq!(b.peek(0x3e_0000), None);
    }
    #[test]
    fn packed_scroll_and_mirrored_clipped_sprite() {
        let mut b = one();
        let ram = [0xa3];
        send(
            &mut b,
            &ram,
            &[
                0x4c44, 0x2000, 0x2000, 0x2002, 0x2001, 0x2001, 0x2000, 0x2000, 0x2000, 0x2000,
                0x2000, 0x4401, 0x6c00, 0x6801,
            ],
            0,
        );
        send(&mut b, &ram, &[0], 100_000);
        assert_eq!(b.peek(0x3e_0000), Some(0x0b04));
        send(
            &mut b,
            &ram,
            &[0x5000, 0x2001, 0x2000, 0x6c00, 0x6800],
            100_000,
        );
        send(&mut b, &ram, &[0], 200_000);
        assert_eq!(b.peek(0x3e_0000), Some(0x040b));
        let mut b = one();
        send(
            &mut b,
            &[1, 2, 3],
            &[
                0x4400, 0x4801, 0x3fff, 0x2000, 0x2003, 0x2001, 0x2003, 0x2000, 0x2000, 0x200a,
                0x6c00, 0x6801,
            ],
            0,
        );
        assert_eq!(send(&mut b, &[], &[3], 100_000), 1);
        assert_eq!(b.peek(0x3e_0000), Some(0x0c0b));
    }
    #[test]
    fn upload_fifo_and_reset_preserve_sram() {
        let mut b = one();
        send(
            &mut b,
            &[12, 34],
            &[0x5c00, 0x2000, 0x2000, 0x2000, 0x2000, 0x2001],
            0,
        );
        assert_eq!(send(&mut b, &[], &[0x4400; 1025], 124), 0xc103);
        assert_eq!(send(&mut b, &[], &[7], 125), 1);
        b.reset();
        assert_eq!(send(&mut b, &[], &KEY, 126), 0xc100);
        assert_eq!(b.peek(0x3e_0000), Some(0x0c22));
    }
}
