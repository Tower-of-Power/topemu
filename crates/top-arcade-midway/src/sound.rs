// SPDX-License-Identifier: MPL-2.0
//! Williams ADPCM and mono DCS. Single-source board routing from
//! docs/research/midway-mk/README.md:209–238,297–323 and MAME
//! 7713cf7196a5f412c206117ce2c0d01320e5379f,
//! src/mame/shared/williamssound.cpp:650–860 and dcs.cpp:476–599.
//!
//! The 2 MHz 6809E samples YM IRQ on FIRQ and the command latch on
//! IRQ. NMI is unconnected. The 1 MHz OKI uses SS high. The analog
//! gains are unmeasured (U-6477). Average the three normalized sources
//! before box reconstruction. DCS uses the serial DAC level on both legs.

use crate::{MASTER_HZ, id, ram};
use alloc::{boxed::Box, sync::Arc};
use top_adsp21xx::{Adsp21xx, Adsp21xxBus, Model};
use top_dcs::{DcsBoard, Variant};
use top_m6809::{M6809, M6809Bus, M6809Config};
use top_msm6295::Msm6295;
use top_state::{MemBlock, Pod};
use top_ym2151::Ym2151;

const YM_HZ: u64 = 3_579_545;

pub(crate) enum Sound {
    Williams(Box<Williams>),
    Dcs(Box<Dcs>),
}

impl Sound {
    pub fn new(rom: Arc<[u8]>, samples: Option<Arc<[u8]>>, wolf: bool) -> Self {
        if let Some(samples) = samples {
            return Self::Williams(Box::new(Williams {
                cpu: M6809::power_on(M6809Config::MC6809E),
                bus: AudioBus {
                    rom,
                    samples,
                    ram: ram(4, 1, 8192),
                    hidden: ram(4, 2, 43),
                    fm: Ym2151::default(),
                    oki: Msm6295::new(true),
                    regs: Glue::default(),
                    now: 0,
                },
            }));
        }
        let variant = if wolf { Variant::Dcs8K } else { Variant::Dcs2K };
        Self::Dcs(Box::new(Dcs {
            cpu: Adsp21xx::new(Model::Adsp2105, id(5, 1)),
            bus: DspBus(DcsBoard::new(variant, id(4, 1), rom)),
            sample: 0,
            wolf,
        }))
    }
    pub fn command(&mut self, word: u16) {
        match self {
            Self::Williams(w) => {
                w.reset(word & 256 == 0);
                let r = &mut w.bus.regs;
                r.command = word.to_le_bytes()[0];
                if word & 512 == 0 && word & 256 != 0 {
                    r.irq = true;
                }
            }
            Self::Dcs(d) => {
                if !d.wolf {
                    d.reset(word & 256 == 0);
                }
                d.bus.0.post_command(word & 255);
            }
        }
    }
    pub fn reset(&mut self, asserted: bool) {
        match self {
            Self::Williams(w) => w.reset(asserted),
            Self::Dcs(d) => d.reset(asserted),
        }
    }
    pub fn reply(&mut self) -> u16 {
        match self {
            Self::Williams(w) => u16::from(w.bus.regs.talk),
            Self::Dcs(d) => d.bus.0.take_reply().unwrap_or(0xffff) & 255,
        }
    }
    pub fn busy(&self, now: u64) -> bool {
        match self {
            Self::Williams(w) => w.bus.regs.irq || now < w.bus.regs.release,
            Self::Dcs(d) => d.bus.0.irq2(),
        }
    }
    pub fn status(&self, now: u64) -> u16 {
        match self {
            Self::Williams(_) => u16::from(!self.busy(now)),
            Self::Dcs(d) => d.bus.0.status() >> if d.wolf { 0 } else { 4 },
        }
    }
    pub fn level(&self) -> [i16; 2] {
        match self {
            Self::Williams(w) => w.bus.regs.mix(),
            Self::Dcs(d) => [d.sample; 2],
        }
    }
    pub fn step(&mut self, at: u64, native: &mut impl FnMut(i16)) -> u64 {
        match self {
            Self::Williams(w) => w.step(at),
            Self::Dcs(d) => {
                d.cpu.set_irq2(d.bus.0.irq2());
                d.cpu.step(&mut d.bus);
                if let Some(sample) = d.bus.0.pop_sample() {
                    d.sample = sample;
                    native(sample);
                }
                120
            }
        }
    }
}

pub(crate) struct Dcs {
    pub cpu: Adsp21xx,
    pub bus: DspBus,
    pub sample: i16,
    wolf: bool,
}
impl Dcs {
    fn reset(&mut self, asserted: bool) {
        self.bus.0.reset_line(asserted);
        self.cpu.reset_line(asserted);
        if asserted {
            self.sample = 0;
        }
    }
}

pub(crate) struct DspBus(pub DcsBoard);
impl Adsp21xxBus for DspBus {
    fn read_pm(&mut self, a: u16) -> u32 {
        self.0.read_pm(a)
    }
    fn write_pm(&mut self, a: u16, v: u32) {
        self.0.write_pm(a, v);
    }
    fn read_dm(&mut self, a: u16) -> u16 {
        self.0.read_dm(a)
    }
    fn write_dm(&mut self, a: u16, v: u16) {
        self.0.write_dm(a, v);
    }
    fn boot_rom_read(&mut self, a: u16) -> u8 {
        self.0.boot_rom_read(a)
    }
    fn sport_tx_bit(&mut self, port: u8, bit: bool, last: bool) {
        if port == 1 {
            self.0.clock_dac_bit(bit, last);
        }
    }
    fn external_period(&self, port: u8) -> u32 {
        if port == 1 {
            top_dcs::CLOCK_HZ / top_dcs::SAMPLE_HZ
        } else {
            0
        }
    }
}

pub(crate) struct Williams {
    pub cpu: M6809,
    pub bus: AudioBus,
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct Glue {
    #[id(1)]
    bank: u8,
    #[id(2)]
    samples: u8,
    #[id(3)]
    dac: u8,
    #[id(4)]
    command: u8,
    #[id(5)]
    talk: u8,
    #[id(6)]
    irq: bool,
    #[id(7)]
    release: u64,
    #[id(8)]
    fm: [i16; 2],
    #[id(9)]
    oki: i16,
    #[id(10)]
    phase: u64,
    #[id(11)]
    cycles: u32,
    #[id(12)]
    last: u64,
    #[id(13)]
    e_clock: u64,
}
impl Default for Glue {
    fn default() -> Self {
        Self {
            bank: 0,
            samples: 0,
            dac: 128,
            command: 0,
            talk: 0,
            irq: false,
            release: 0,
            fm: [0; 2],
            oki: 0,
            phase: 0,
            cycles: 0,
            last: 0,
            e_clock: 600,
        }
    }
}
impl Glue {
    fn mix(self) -> [i16; 2] {
        let pcm = (i32::from(self.dac) - 128) * 256 + i32::from(self.oki);
        self.fm
            .map(|v| i16::try_from((i32::from(v) + pcm) / 3).unwrap_or_default())
    }
    pub fn valid(self, tick: u64, next: u64) -> bool {
        self.bank < 8
            && self.samples < 8
            && self.phase < MASTER_HZ
            && self.last <= tick
            && tick - self.last <= 600
            && self.e_clock >= tick
            && self.e_clock - tick <= 600
            && next
                == self.e_clock.min(
                    self.last
                        .saturating_add((MASTER_HZ - self.phase).div_ceil(YM_HZ)),
                )
    }
}
impl Williams {
    fn reset(&mut self, asserted: bool) {
        self.cpu.set_reset(asserted);
        if asserted {
            self.bus.fm.reset();
            self.bus.oki.reset();
            let r = &mut self.bus.regs;
            *r = Glue {
                last: r.last,
                phase: r.phase,
                e_clock: r.e_clock,
                ..Glue::default()
            };
        }
    }
    fn step(&mut self, at: u64) -> u64 {
        let b = &mut self.bus;
        b.now = at;
        let r = &mut b.regs;
        r.phase += (at - r.last) * YM_HZ;
        r.last = at;
        if r.phase >= MASTER_HZ {
            r.phase -= MASTER_HZ;
            b.fm.advance(1, |sample| r.fm = sample);
        }
        if r.e_clock == at {
            r.e_clock = at.saturating_add(600);
            if at % 1200 == 0 {
                let mut rom = oki_rom(&b.samples, r.samples);
                if let Some(level) = b.oki.clock(&mut rom) {
                    r.oki = level;
                }
            }
            if r.cycles == 0 {
                self.cpu.set_irq(r.irq);
                self.cpu.set_firq(b.fm.irq_asserted());
                b.regs.cycles = self.cpu.step(b);
            }
            b.regs.cycles = b.regs.cycles.saturating_sub(1);
        }
        let r = &b.regs;
        (r.e_clock - at).min((MASTER_HZ - r.phase).div_ceil(YM_HZ))
    }
}

pub(crate) struct AudioBus {
    rom: Arc<[u8]>,
    samples: Arc<[u8]>,
    pub ram: MemBlock,
    pub hidden: MemBlock,
    pub fm: Ym2151,
    pub oki: Msm6295,
    pub regs: Glue,
    // Set on entry to every sound edge, never used between CPU steps.
    now: u64,
}

fn oki_rom(data: &[u8], bank: u8) -> impl FnMut(u32) -> u8 + '_ {
    let page = match bank {
        0 | 1 => 2,
        2 => 1,
        3 => 0,
        _ => 11 - usize::from(bank),
    };
    move |address| {
        let offset =
            if address < 0x2_0000 { page } else { 3 } * 0x2_0000 + (address as usize & 0x1_ffff);
        data.get(offset).copied().unwrap_or(0xff)
    }
}
impl M6809Bus for AudioBus {
    fn read(&mut self, address: u16) -> u8 {
        let i = usize::from(address);
        let r = &mut self.regs;
        let offset = match address {
            0..=0x1fff => return self.ram.bytes()[i],
            0x2400..=0x27ff => return self.fm.read(address.to_le_bytes()[0] & 1),
            0x2c00..=0x2fff => return self.oki.status(),
            0x3000..=0x33ff => {
                if r.irq {
                    r.release = self.now.saturating_add(12_000);
                }
                r.irq = false;
                return r.command;
            }
            0x4000..=0xbfff => usize::from(r.bank) * 0x8000 + i - 0x4000,
            0xfb9c..=0xfbc6 => return self.hidden.bytes()[i - 0xfb9c],
            0xc000..=0xffff => 0x3_0000 + i,
            _ => return 0xff,
        };
        let base = if self.rom.len() == 0x4_0000 {
            0
        } else {
            0x1_0000
        };
        self.rom.get(base + offset).copied().unwrap_or(0xff)
    }
    fn write(&mut self, address: u16, v: u8) {
        let i = usize::from(address);
        let r = &mut self.regs;
        match address {
            0..=0x1fff => assert!(self.ram.set(i, v)),
            0x2000..=0x23ff => r.bank = v & 7,
            0x2400..=0x27ff => self.fm.write(address.to_le_bytes()[0] & 1, v),
            0x2800..=0x2bff => r.dac = v,
            0x2c00..=0x2fff => self.oki.write(v, &mut oki_rom(&self.samples, r.samples)),
            0x3400..=0x37ff => r.samples = v & 7,
            0x3c00..=0x3fff => r.talk = v,
            0xfb9c..=0xfbc6 => assert!(self.hidden.set(i - 0xfb9c, v)),
            _ => {}
        }
    }
}
