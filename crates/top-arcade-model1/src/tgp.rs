// SPDX-License-Identifier: MPL-2.0
//! # 315-5464 and five TGP sockets
//!
//! ## Overview and register map
//! V60 D0/D2 address and data, D8 request/reply, DC status (also I/O).
//! The coprocessor consumes data 0100, writes 0400 and uses I/O address/data
//! pairs at 00,08,10,18. Ports 20..2b select math tables, 2e the data page.
//! Each socket fetches 0000..07ff and owns its local RAM inside the DSP.
//!
//! ## Behaviour and quirks (single-source)
//! 1. High writes commit both halves. Only a low reply read consumes. A
//!    refused strobe leaves even the half latches untouched (U-5771).
//! 2. CPU bit 15 advances after the high half. DSP bit 18 steps tuples by
//!    four. Both sides select only 13 address bits (U-5772).
//! 3. Table indexing uses the operand bits directly. Reflect within the
//!    first quadrant. No correction of suspect ROM entries (U-5773).
//!
//! ## Known unknowns
//! Angle sign routing, empty data sockets and the geometry interconnect are
//! unresolved (U-5773/5774). Hold unevidenced transfers at the pins. In
//! particular, no geometry socket inherits the 315-5464 address map.
//!
//! ## References
//! - docs/research/model1/README.md:33-65,315-365,422-440
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1_m.cpp:13-292, model1.cpp:193-215,1016-1037,1264-1285.
//! - crates/top-mb86233/src/lib.rs:163-218,354-378.

use crate::{Regions, le32, merge};
use top_mb86233::{Bus, Port};
use top_state::{MemBlock, pod_struct};

#[derive(Clone, Copy)]
struct Queue {
    words: [u32; 16],
    first: u8,
    len: u8,
}

pod_struct!(Queue {
    1 => words: [u32; 16],
    2 => first: u8,
    3 => len: u8,
});

impl Queue {
    const EMPTY: Self = Self {
        words: [0; 16],
        first: 0,
        len: 0,
    };

    fn push(&mut self, word: u32) -> bool {
        if self.len == 16 {
            return false;
        }
        self.words[usize::from((self.first + self.len) & 15)] = word;
        self.len += 1;
        true
    }

    fn front(&self) -> Option<u32> {
        (self.len != 0).then(|| self.words[usize::from(self.first)])
    }

    fn pop(&mut self) -> Option<u32> {
        let word = self.front()?;
        self.len -= 1;
        self.first = (self.first + 1) & 15;
        Some(word)
    }
}

#[derive(Clone, Copy)]
pub struct Ports {
    requests: Queue,
    replies: Queue,
    address: u16,
    ram_latch: [u16; 2],
    request_latch: [u16; 2],
    reply_high: u16,
    cursor: [u32; 4],
    table: [u32; 12],
    page: u32,
    led: u32,
}

pod_struct!(Ports {
    1 => requests: Queue,
    2 => replies: Queue,
    3 => address: u16,
    4 => ram_latch: [u16; 2],
    5 => request_latch: [u16; 2],
    6 => reply_high: u16,
    7 => cursor: [u32; 4],
    8 => table: [u32; 12],
    9 => page: u32,
    10 => led: u32,
});

fn join([low, high]: [u16; 2]) -> u32 {
    u32::from(low) | (u32::from(high) << 16)
}

fn split(word: u32) -> [u16; 2] {
    let [a, b, c, d] = word.to_le_bytes();
    [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]
}

impl Ports {
    pub(crate) const RESET: Self = Self {
        requests: Queue::EMPTY,
        replies: Queue::EMPTY,
        address: 0,
        ram_latch: [0; 2],
        request_latch: [0; 2],
        reply_high: 0,
        cursor: [0; 4],
        table: [0; 12],
        page: 0,
        led: 0,
    };

    pub(crate) fn valid(&self) -> bool {
        [self.requests, self.replies]
            .iter()
            .all(|q| q.first < 16 && q.len <= 16)
    }

    #[must_use]
    pub const fn queue_lengths(&self) -> [u8; 2] {
        [self.requests.len, self.replies.len]
    }

    #[must_use]
    pub const fn cursors(&self) -> [u32; 4] {
        self.cursor
    }

    pub(crate) fn host(
        &mut self,
        ram: &mut MemBlock,
        addr: u32,
        write: Option<(u16, u16)>,
    ) -> Option<u16> {
        let high = addr & 2 != 0;
        let lane = usize::from(high);
        match (addr & 0x0e_0000, write) {
            (0, Some((value, mask))) => merge(&mut self.address, value, mask),
            (0, None) => return Some(self.address),
            (0x2_0000, strobe) => {
                let index = usize::from(self.address & 0x1fff);
                let result = split(le32(ram.bytes(), index))[lane];
                if let Some((value, mask)) = strobe {
                    merge(&mut self.ram_latch[lane], value, mask);
                    if high {
                        assert!(ram.write(index * 4, &join(self.ram_latch).to_le_bytes()));
                    }
                }
                if high && self.address & 0x8000 != 0 {
                    self.address = self.address.wrapping_add(1);
                }
                return Some(result);
            }
            (0x8_0000, Some((value, mask))) => {
                let mut next = self.request_latch;
                merge(&mut next[lane], value, mask);
                if high && !self.requests.push(join(next)) {
                    return None;
                }
                self.request_latch = next;
            }
            (0x8_0000, None) if high => return Some(self.reply_high),
            (0x8_0000, None) => {
                let [lo, hi] = split(self.replies.pop()?);
                self.reply_high = hi;
                return Some(lo);
            }
            _ => {}
        }
        Some(0xffff)
    }

    fn step(&mut self, port: u16) {
        let addr = &mut self.cursor[usize::from(port >> 3)];
        *addr = addr.wrapping_add(if *addr & 0x4_0000 == 0 { 1 } else { 4 });
    }

    fn lookup(&self, rom: &[u8], port: u16) -> Option<u32> {
        let read = |index: u32| le32(rom, index as usize);
        match port {
            0x20..=0x23 => {
                let phase = self.table[0].wrapping_add(u32::from(port & 3) << 14);
                let index = if phase & 0x4000 == 0 { phase } else { !phase };
                Some(read(index & 0x3fff) ^ ((phase & 0x8000) << 16))
            }
            0x24..=0x27 if self.table[4..7].iter().all(|v| v >> 31 == 0) => {
                Some(read(0x4000 | (self.table[7] & 0xffff).min(0x3fff)))
            }
            0x28..=0x2b => {
                let root = port >= 0x2a;
                let input = self.table[if root { 10 } else { 8 }];
                let exp = (input >> 23) & 255;
                let (base, index, adjust) = if root {
                    (0xc000, (input >> 11) ^ 0x1000, 63_u32.wrapping_sub(exp / 2))
                } else {
                    (0x8000, input >> 10, 127_u32.wrapping_sub(exp))
                };
                let coeff = read(base | ((index & 0x1fff) << 1) | u32::from(port & 1));
                let bits = coeff.wrapping_add(adjust << 23);
                Some(if !root {
                    bits ^ (input & 0x8000_0000)
                } else if port == 0x2a {
                    bits & 0x7fff_ffff
                } else {
                    bits
                })
            }
            _ => None,
        }
    }
}

pub(crate) struct Copro<'a> {
    pub rom: &'a Regions,
    pub ports: &'a mut Ports,
    pub ram: &'a mut MemBlock,
}

impl Bus for Copro<'_> {
    fn peek(&self, port: Port) -> Option<u32> {
        let p = &self.ports;
        match port {
            Port::Program(i @ 0..=0x7ff) => Some(le32(&self.rom.copro_program, usize::from(i))),
            Port::Data(0x100) => p.requests.front(),
            Port::Io(i @ 0..=0x19) if i & 7 <= 1 => {
                let a = p.cursor[usize::from(i >> 3)];
                Some(if i & 1 == 0 {
                    a
                } else {
                    le32(self.ram.bytes(), (a & 0x1fff) as usize)
                })
            }
            Port::Io(i @ 0x20..=0x2b) => p.lookup(&self.rom.copro_table, i),
            Port::Io(i @ 0x8000..) => {
                let data = self.rom.copro_data.as_deref()?;
                let word = (p.page & !0x7fff) | u32::from(i & 0x7fff);
                Some(le32(data, word as usize % (data.len() / 4)))
            }
            _ => None,
        }
    }

    fn read(&mut self, port: Port) -> Option<u32> {
        if port == Port::Data(0x100) {
            return self.ports.requests.pop();
        }
        let value = self.peek(port)?;
        if let Port::Io(i @ (1 | 9 | 17 | 25)) = port {
            self.ports.step(i);
        }
        Some(value)
    }

    fn write(&mut self, port: Port, value: u32) -> bool {
        let p = &mut *self.ports;
        match port {
            Port::Data(0x400) => return p.replies.push(value),
            Port::Io(i @ 0..=0x19) if i & 7 <= 1 => {
                let a = &mut p.cursor[usize::from(i >> 3)];
                if i & 1 == 0 {
                    *a = value;
                } else {
                    assert!(
                        self.ram
                            .write((*a as usize & 0x1fff) * 4, &value.to_le_bytes())
                    );
                    p.step(i);
                }
            }
            Port::Io(i @ 0x20..=0x2b) => p.table[usize::from(i - 0x20)] = value,
            Port::Io(0x2e) => p.page = value,
            Port::Register(0) => p.led = value,
            _ => return false,
        }
        true
    }
}

pub(crate) struct Geometry<'a>(pub &'a [u8]);

impl Bus for Geometry<'_> {
    fn peek(&self, port: Port) -> Option<u32> {
        match port {
            Port::Program(i @ 0..=0x7ff) => Some(le32(self.0, usize::from(i))),
            _ => None,
        }
    }

    fn read(&mut self, port: Port) -> Option<u32> {
        self.peek(port)
    }

    fn write(&mut self, _: Port, _: u32) -> bool {
        false
    }
}
