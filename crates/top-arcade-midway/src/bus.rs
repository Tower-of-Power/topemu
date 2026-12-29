// SPDX-License-Identifier: MPL-2.0
//! Bit-address decoder. On-chip registers never reach this bus.
//! Single-source, docs/research/midway-mk/README.md:144–173,201–207,
//! 244–263,291–295,329–378.

use crate::{Clock, Config, Inputs, T, WOLF, Y, dma::Dma, sound::Sound, store, video::Video, word};
use alloc::sync::Arc;
use top_pic16c5x::{Pic16c5x, Pic16c5xBus, Port};
use top_state::{MemBlock, Pod};
use top_tms34010::{AccessKind, Tms34010Bus};

pub(crate) enum Pal {
    Y([u16; 23], crate::YGraphics),
    T([u8; 56]),
    Latch,
    None,
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct Pins {
    #[id(1)]
    pub inputs: Inputs,
    #[id(2)]
    pub control: u16,
    #[id(3)]
    armed: bool,
    #[id(4)]
    fifo: u16,
    #[id(5)]
    index: u8,
    #[id(6)]
    latch: u16,
    #[id(7)]
    io: [u16; 8],
    #[id(8)]
    shuffle: [u8; 16],
    #[id(9)]
    host: u8,
    #[id(10)]
    reply: u8,
    #[id(11)]
    ready: bool,
}
impl Default for Pins {
    fn default() -> Self {
        let mut io = [0; 8];
        io[1] = 32;
        Self {
            inputs: Inputs::default(),
            control: 0,
            armed: false,
            fifo: 0,
            index: 0,
            latch: 0,
            io,
            shuffle: core::array::from_fn(|i| i.to_le_bytes()[0] & 7),
            host: 0,
            reply: 0xff,
            ready: false,
        }
    }
}
impl Pins {
    pub fn valid(&self) -> bool {
        self.shuffle.iter().all(|&x| x < 8) && self.index < 56
    }
    fn slot(&self, a: u32) -> usize {
        usize::from(self.shuffle[(a as usize >> 4) & 15])
    }
    fn y_clock(&mut self, data: u16, sequence: &[u16; 23]) {
        self.armed = data & 512 == 0;
        self.fifo = ((self.fifo << 4) | (data >> 8 & 15)) & 0xfff;
        if self.fifo == 0xdc9 {
            self.index = 0;
        }
        if self.fifo & 0x88 == 0x80 {
            self.latch = sequence[usize::from(self.index) % 23];
            self.index = (self.index + 1) % 23;
        }
    }
}

impl Pic16c5xBus for Pins {
    fn read_port(&mut self, port: Port) -> u8 {
        match port {
            Port::A => self.host & 15,
            Port::B => 0xff,
            Port::C => 0x7f | ((self.host & 16) << 3),
        }
    }
    fn write_port(&mut self, port: Port, value: u8, tris: u8) {
        match port {
            Port::A => {}
            Port::B => self.reply = value | tris,
            Port::C => self.ready = value & !tris & 64 != 0,
        }
    }
}

pub(crate) struct Hardware<const M: u8> {
    pub config: Config,
    pub clock: Clock,
    pub pins: Pins,
    pub pal: Pal,
    pub pic: Option<Pic16c5x>,
    pub program: Arc<[u8]>,
    pub work: MemBlock,
    pub cmos: MemBlock,
    pub video: Video,
    pub sound: Sound,
}

impl<const M: u8> Hardware<M> {
    pub fn kick(&mut self) {
        self.clock.watchdog = self
            .config
            .watchdog
            .map(|period| self.clock.tick.saturating_add(period));
    }
    pub fn reset(&mut self) {
        self.pins = Pins {
            inputs: self.pins.inputs,
            ..Pins::default()
        };
        if let Some(pic) = &mut self.pic {
            pic.power_on_reset(&mut self.pins);
        }
        self.video.dma = Dma::new();
        self.sound.reset(true);
        self.sound.reset(false);
        self.clock.mix.hold([0; 2]);
        self.clock.gsp = self.clock.tick;
        self.kick();
    }

    fn pixel(&self) -> bool {
        self.pins.control & if M == WOLF { 0x800 } else { 32 } != 0
    }
    fn cmos_offset(&self, a: u32) -> Option<usize> {
        let offset = ((a - 0x0140_0000) >> 3) as usize;
        if M == Y {
            (offset < 8192).then_some(offset + usize::from(self.pins.control >> 6 & 3) * 8192)
        } else {
            (offset < self.cmos.len()).then_some(offset)
        }
    }
    fn dma_reg(a: u32) -> Option<usize> {
        let reg = (a as usize >> 4) & 15;
        match a & !255 {
            0x01a0_0000 if M == T => None,
            0x01a0_0000 | 0x01a8_0000 if M != Y || reg < 10 => Some(reg),
            _ => None,
        }
    }
    fn cabinet(&self, slot: usize) -> u16 {
        let inp = self.pins.inputs;
        match slot {
            0 => inp.ports[0],
            1 if M == Y => {
                (inp.ports[1] & !0x4000)
                    | if self.sound.busy(self.clock.tick) {
                        0
                    } else {
                        0x4000
                    }
            }
            1 => inp.ports[1],
            2 if M == WOLF => inp.dips,
            2 => inp.ports[2],
            3 if M == WOLF => inp.ports[2],
            3 => inp.dips,
            4 if M == WOLF => u16::from(self.pins.ready) << 12 | self.sound.status(self.clock.tick),
            _ => 0xffff,
        }
    }
    fn graphics(&self, a: u32) -> u16 {
        let off = ((a - 0x0200_0000) >> 3) as usize;
        let bank = match M {
            T if off < 0x80_0000 && !self.config.adpcm && self.pins.control & 128 != 0 => 0x80_0000,
            WOLF => usize::from(self.pins.control >> 8 & 3) * 0x80_0000,
            _ => 0,
        };
        let limit = match M {
            Y => 0x80_0000,
            T => 0xc0_0000,
            _ => 0xa0_0000,
        };
        if off >= limit {
            return 0xffff;
        }
        let data = word(&self.video.gfx, bank + off);
        if matches!(self.pal, Pal::Y(_, crate::YGraphics::Planar4)) {
            data | (data << 4)
        } else {
            data
        }
    }
    const PALETTE: u32 = if M == WOLF { 0x0188_0000 } else { 0x0180_0000 };
    const WORK_END: u32 = if M == Y { 0x0110_0000 } else { 0x0140_0000 };

    pub fn read(&mut self, a: u32) -> u16 {
        let byte = (a >> 3) as usize;
        let p = &mut self.pins;
        if let Some(reg) = Self::dma_reg(a) {
            return self.video.dma.read(reg, M == Y);
        }
        match a {
            _ if byte < self.video.vram.len() / 2 => self.video.read(byte, self.pixel()),
            0x0100_0000..=0x013f_ffff if a < Self::WORK_END => {
                word(self.work.bytes(), byte & 0x7_ffff)
            }
            0x0140_0000..=0x0145_ffff => self
                .cmos_offset(a)
                .map_or(0xffff, |i| word(self.cmos.bytes(), i)),
            0x0160_0000..=0x0160_003f if M == T => self.cabinet((a >> 4 & 3) as usize),
            0x0160_0000..=0x0160_001f if M == WOLF => u16::from(p.reply),
            0x0168_0000..=0x0168_001f if M == WOLF => self.sound.reply(),
            0x0180_0000..=0x0187_ffff if M == WOLF => self.cabinet(self.pins.slot(a)),
            _ if a >= Self::PALETTE
                && (((a - Self::PALETTE) >> 3) as usize) < self.video.palette.len() =>
            {
                word(self.video.palette.bytes(), byte & 0xffff)
            }
            0x01b0_0000..=0x01b0_001f if M == WOLF => p.control,
            0x01c0_0000..=0x01c0_005f if M == Y => self.cabinet((a >> 4 & 7) as usize),
            0x01c0_0060..=0x01c0_007f if M == Y => p.latch,
            0x01d0_0000..=0x01d0_001f if M == T => self.sound.status(self.clock.tick),
            0x01d0_1020..=0x01d0_103f if M == T => self.sound.reply(),
            0x0200_0000..=0x07ff_ffff => self.graphics(a),
            0x1f80_0000..=0x1fff_ffff if M == T => word(&self.program, byte & 0xf_ffff),
            0xff80_0000.. => word(&self.program, byte & 0xf_ffff),
            _ => self.pal_read(a),
        }
    }

    fn pal_read(&mut self, a: u32) -> u16 {
        let p = &mut self.pins;
        match (&self.pal, a) {
            (Pal::T(seq), 0x01b0_0000..=0x01b6_ffff) => {
                let value = seq[usize::from(p.index)] & 63;
                p.index = (p.index + 1) % 56;
                u16::from(value) << 9
            }
            (Pal::Latch, 0x01a1_90e0..=0x01a1_90ff | 0x01a3_d0c0..=0x01a3_d0ff) => p.latch,
            (Pal::Latch, 0x01a1_91c0..=0x01a1_91df) => p.latch >> 1,
            (Pal::Latch, 0x01d9_d1e0..=0x01d9_d1ff | 0x01de_f920..=0x01de_f93f) => 2,
            _ => 0xffff,
        }
    }
    pub fn write(&mut self, a: u32, value: u16) {
        self.write_masked(a, value, 0xffff);
    }
    pub fn write_masked(&mut self, a: u32, value: u16, mask: u16) {
        let byte = (a >> 3) as usize;
        if let Some(reg) = Self::dma_reg(a) {
            self.video.dma.write(
                reg,
                value,
                mask,
                self.clock.tick,
                M == Y,
                !self.config.adpcm,
            );
            return;
        }
        let merge = |old: u16| (old & !mask) | (value & mask);
        let write = |ram: &mut MemBlock, i: usize| store(ram, i, merge(word(ram.bytes(), i)));
        match a {
            _ if byte < self.video.vram.len() / 2 => {
                self.video.write(byte, self.pixel(), value, mask);
            }
            0x0100_0000..=0x013f_ffff if a < Self::WORK_END => {
                write(&mut self.work, byte & 0x7_ffff);
            }
            0x0140_0000..=0x0145_ffff if self.pins.armed => {
                if let Some(i) = self.cmos_offset(a) {
                    write(&mut self.cmos, i);
                    self.pins.armed = M == Y;
                }
            }
            0x0148_0000..=0x014f_ffff if M != Y => self.pins.armed = true,
            0x0160_0000 if M == WOLF && mask & 255 != 0 => self.pins.host = value.to_le_bytes()[0],
            0x0168_0000 if M == WOLF && mask & 255 != 0 => self.sound.command(value & 255),
            0x0180_0000..=0x0187_ffff if M == WOLF => {
                let slot = self.pins.slot(a);
                let data = merge(self.pins.io[slot]);
                self.pins.io[slot] = data;
                if slot == 1 {
                    self.sound.reset(data & 16 != 0);
                    if let Some(pic) = &mut self.pic {
                        pic.set_mclr(data & 32 != 0, &mut self.pins);
                    }
                } else if slot == 3 {
                    self.kick();
                }
            }
            _ if a >= Self::PALETTE
                && (((a - Self::PALETTE) >> 3) as usize) < self.video.palette.len() =>
            {
                write(&mut self.video.palette, byte & 0xffff);
            }
            0x01b0_0000..=0x01b0_001f if M != Y => {
                self.pins.control = merge(self.pins.control);
                if mask & 0xff00 != 0 {
                    self.align_pal(value);
                }
            }
            0x01b0_0020..=0x01b6_ffff if mask & 0xff00 != 0 => self.align_pal(value),
            0x01c0_0060..=0x01c0_007f if mask & 0xff00 != 0 => {
                if let Pal::Y(seq, _) = &self.pal {
                    self.pins.y_clock(value, seq);
                }
            }
            0x01d0_1030 if M == T => self.sound.command(value),
            0x01d8_1060..=0x01d8_107f if M == T => self.kick(),
            0x01e0_0000 if M == Y && mask == 0xffff => self.sound.command(value),
            0x01f0_0000..=0x01f0_001f if M == Y => {
                let data = merge(self.pins.control) & 255;
                if (data ^ self.pins.control) & 1 != 0 {
                    self.kick();
                }
                self.pins.control = data;
            }
            0x01f0_0000..=0x01f0_001f if M == T => self.pins.control = merge(self.pins.control),
            0x00f2_0c60..=0x00f2_0c7f | 0x00f4_2820..=0x00f4_283f
                if matches!(self.pal, Pal::Latch) =>
            {
                self.pins.latch = merge(self.pins.latch);
            }
            _ => {}
        }
    }
    fn align_pal(&mut self, data: u16) {
        if let Pal::T(seq) = &self.pal {
            if let Some(i) = seq
                .iter()
                .position(|&v| u16::from(v & 63) == data >> 9 & 63)
            {
                self.pins.index = i.to_le_bytes()[0];
            }
        }
    }
}

impl<const M: u8> Tms34010Bus for Hardware<M> {
    fn read_word(&mut self, a: u32, _: AccessKind) -> u16 {
        self.read(a)
    }
    fn write_word(&mut self, a: u32, data: u16, _: AccessKind) {
        self.write(a, data);
    }
    fn to_shiftreg(&mut self, a: u32) -> u16 {
        let start = ((a >> 3) as usize / 512) * 1024;
        if let Some(row) = self.video.vram.bytes().get(start..start + 1024) {
            assert!(self.video.shift.write(0, row));
        }
        0
    }
    fn from_shiftreg(&mut self, a: u32, _: u16) {
        let start = ((a >> 3) as usize / 512) * 1024;
        if start < self.video.vram.len() {
            assert!(self.video.vram.write(start, self.video.shift.bytes()));
        }
    }
}
