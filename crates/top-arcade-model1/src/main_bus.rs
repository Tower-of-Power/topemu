// SPDX-License-Identifier: MPL-2.0
//! # `µPD70615` and 315-5465
//!
//! ## Overview and register map
//! Little-endian, 24 address pins. ROM 00..2f and f8..ff, battery 40,
//! work 50..53, video 60..91, comm b0, I/O c0, serial c4, TGP d0..dd,
//! interrupt clear/mask e00000/02, bank 04, timer mode 06, reload 08/0a,
//! counts 0c/0e. Only the TGP windows also respond to I/O strobes.
//!
//! ## Behaviour and quirks (single-source)
//! 1. Inhibit on assertion, acknowledge the lowest source, clear separately.
//! 2. Periods are multiples of 2,048 V60 clocks. Zero stops a channel.
//! 3. Bank writes require selector one. Erased lanes return ff. Use one
//!    retry on a mailbox read. Byte strobes, waits, same-edge order and
//!    timer mode meanings remain unknown (U-5760..5762).
//!
//! ## References
//! - docs/research/model1/README.md:69-161
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1.cpp:610-620,779-1046,1811-1859.

use crate::{
    Regions,
    audio::{Sound, serial},
    io::Io,
    le16, merge,
    tgp::Ports,
    video::Video,
};
use top_state::{MemBlock, pod_struct};
use top_v60::{Bus, Cycle, Kind, Reply};

#[derive(Clone, Copy)]
pub struct System {
    pub(crate) bank: u8,
    pub(crate) pending: u8,
    mask: u8,
    last: u8,
    mode: u16,
    reload: [u16; 2],
    remaining: [u32; 2],
    pub(crate) mailbox_wait: bool,
}

pod_struct!(System {
    1 => bank: u8,
    2 => pending: u8,
    3 => mask: u8,
    4 => last: u8,
    5 => mode: u16,
    6 => reload: [u16; 2],
    7 => remaining: [u32; 2],
    8 => mailbox_wait: bool,
});

impl System {
    pub fn reset() -> Self {
        Self {
            mask: 0xff,
            bank: 0,
            pending: 0,
            last: 0,
            mode: 0,
            reload: [0; 2],
            remaining: [0; 2],
            mailbox_wait: false,
        }
    }

    pub fn valid(&self) -> bool {
        self.bank < 8
            && self.pending & !0xb == 0
            && matches!(self.last, 0 | 1 | 3)
            && self
                .remaining
                .iter()
                .zip(self.reload)
                .all(|(&left, reload)| {
                    (left == 0) == (reload == 0) && left <= u32::from(reload) * 2048
                })
    }

    pub fn raise(&mut self, source: u8) {
        self.pending |= (1 << source) & !self.mask;
    }

    fn acknowledge(&mut self) -> u32 {
        if self.pending == 0 {
            return 0xff;
        }
        let source = self.pending.trailing_zeros();
        self.last = source.to_le_bytes()[0];
        source
    }

    pub fn clock(&mut self) {
        for i in 0..2 {
            if self.remaining[i] != 0 {
                self.remaining[i] -= 1;
                if self.remaining[i] == 0 {
                    self.remaining[i] = u32::from(self.reload[i]) * 2048;
                    self.raise(0);
                }
            }
        }
    }

    fn register(&mut self, offset: usize, write: Option<(u16, u16)>, ready: u8) -> u16 {
        let channel = (offset >> 1) & 1;
        if let Some((value, mask)) = write {
            let byte = value.to_le_bytes()[0];
            match offset {
                0 if mask & 0xff != 0 => match byte {
                    0x10 => self.pending = 0,
                    0x20 => self.pending &= !(1 << self.last),
                    _ => {}
                },
                2 if mask & 0xff != 0 => {
                    self.mask = byte;
                    if ready != 0 {
                        self.raise(3);
                    }
                }
                4 if mask & 0xff != 0 && byte & 15 == 1 => self.bank = (byte >> 4) & 7,
                6 => merge(&mut self.mode, value, mask),
                8 | 10 => {
                    merge(&mut self.reload[channel], value, mask);
                    self.remaining[channel] = u32::from(self.reload[channel]) * 2048;
                }
                _ => {}
            }
        }
        match offset {
            2 => 0xff00 | u16::from(self.mask),
            12 | 14 => u16::try_from(self.remaining[channel] / 2048).unwrap_or_default(),
            _ => 0xffff,
        }
    }
}

pub(crate) struct Fabric {
    pub rom: Regions,
    pub system: System,
    pub battery: MemBlock,
    pub work: MemBlock,
    pub shared: MemBlock,
    pub ports: Ports,
    pub io: Io,
    pub sound: Sound,
    pub video: Video,
}

pub(crate) fn memory(block: &mut MemBlock, offset: usize, write: Option<(u16, u16)>) -> u16 {
    let mut word = le16(block.bytes(), offset);
    if let Some((value, mask)) = write {
        merge(&mut word, value, mask);
        assert!(block.write(offset, &word.to_le_bytes()));
    }
    word
}

impl Fabric {
    pub fn ready(&self) -> u8 {
        let port = &self.sound.uart[0];
        u8::from(port.tx_ready()) | (u8::from(port.rx_ready()) << 1)
    }

    fn access(&mut self, req: Cycle) -> Option<u16> {
        let addr = req.address;
        let offset = addr as usize;
        let low = req.enables & 1 != 0;
        let mask = if req.enables == 3 {
            0xffff
        } else if low {
            0xff
        } else {
            0xff00
        };
        let [a, b, _, _] = req.data.to_le_bytes();
        let write = matches!(req.kind, Kind::Write | Kind::IoWrite)
            .then_some((u16::from_le_bytes([a, b]), mask));
        if matches!(addr, 0xd0_0000..=0xd3_ffff | 0xd8_0000..=0xd9_ffff | 0xdc_0000..=0xdd_ffff) {
            return self.ports.host(&mut self.shared, addr, write);
        }
        if matches!(req.kind, Kind::IoRead | Kind::IoWrite) {
            return Some(0xffff);
        }
        Some(match addr {
            0..=0xf_ffff | 0x20_0000..=0x2f_ffff | 0xf8_0000..=0xff_ffff => {
                le16(&self.rom.main, offset)
            }
            0x10_0000..=0x1f_ffff => {
                let base = 0x100_0000 + usize::from(self.system.bank) * 0x10_0000;
                le16(&self.rom.main, base + (offset & 0xf_ffff))
            }
            0x40_0000..=0x40_ffff => memory(&mut self.battery, offset & 0xffff, write),
            0x50_0000..=0x53_ffff => memory(&mut self.work, offset & 0x3_ffff, write),
            0x60_0000..=0x91_bfff => self.video.access(offset, write),
            0xb0_0000..=0xb0_0fff => self
                .io
                .link
                .as_mut()
                .map_or(0xffff, |link| memory(link, offset & 0xfff, write)),
            0xb0_1000 | 0xb0_1002 if low && self.io.link.is_some() => {
                let i = (offset >> 1) & 1;
                if write.is_some() {
                    self.io.pins.comm[i] = a & 1;
                }
                0xff00 | u16::from(self.io.pins.comm[i]) | if i == 1 { 0x80 } else { 0 }
            }
            0xc0_0000..=0xc0_0fff if low => {
                let index = (offset >> 1) & 0x7ff;
                if write.is_some() {
                    assert!(self.io.mailbox.set(index, a));
                } else if !self.system.mailbox_wait {
                    self.system.mailbox_wait = true;
                    return None;
                }
                self.system.mailbox_wait = false;
                0xff00 | u16::from(self.io.mailbox.bytes()[index])
            }
            0xc4_0000 | 0xc4_0002 if low => {
                let before = self.ready();
                let byte = serial(&mut self.sound.uart[0], addr & 2 != 0, write.map(|_| a));
                if self.ready() & !before != 0 {
                    self.system.raise(3);
                }
                0xff00 | u16::from(byte)
            }
            0xe0_0000..=0xe0_000f => self.system.register(offset & 15, write, self.ready()),
            _ => 0xffff,
        })
    }
}

impl Bus for Fabric {
    fn cycle(&mut self, req: Cycle) -> Reply {
        if req.kind == Kind::Acknowledge {
            return Reply::Ready(self.system.acknowledge());
        }
        self.access(req)
            .map_or(Reply::Wait, |v| Reply::Ready(u32::from(v)))
    }
}
