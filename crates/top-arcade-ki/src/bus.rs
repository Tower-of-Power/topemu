// SPDX-License-Identifier: MPL-2.0
//! Physical decode before host-size conversion. Each selected word has
//! one side effect even on a wide transfer. Undriven lanes read high.
//! Provisional U-6301 rule for doublewords on ATA slots: use one PIO
//! word at the lower alias. A byte access cannot clock half a PIO word.

use crate::{Inputs, Profile, ide::Ide, sound::Sound, video::Video};
use alloc::{boxed::Box, sync::Arc, vec};
use top_r4600::{Pins, R4600Bus, Request};

pub(crate) struct Bus {
    pub profile: Profile,
    pub boot: Arc<[u8]>,
    pub sram: Box<[u8]>,
    pub dram: Box<[u8]>,
    pub video: Video,
    pub sound: Sound,
    pub ide: Ide,
    pub inputs: Inputs,
    pub coin: u32,
    pub tick: u64,
}

#[derive(Clone, Copy)]
enum Port {
    Page,
    Reset,
    Strobe,
    Data,
    Dips,
    Coin,
    Ata(u64),
    Open,
}

fn index(address: u64) -> usize {
    usize::try_from(address & 0x7f_ffff).unwrap()
}

fn merge(old: u32, data: u32, mask: u32) -> u32 {
    (old & !mask) | (data & mask)
}

impl Bus {
    pub fn new(profile: Profile, boot: Arc<[u8]>, audio: Arc<[u8]>, ide: Ide) -> Self {
        Self {
            profile,
            boot,
            sram: vec![0; 0x80000].into_boxed_slice(),
            dram: vec![0; 0x80_0000].into_boxed_slice(),
            video: Video::new(),
            sound: Sound::new(audio),
            ide,
            inputs: Inputs::default(),
            coin: 0,
            tick: 0,
        }
    }

    fn port(&self, address: u64) -> Port {
        let dedicated = self.profile == Profile::Ki2;
        match (address & !0x03, dedicated) {
            (0x1000_0080, false) | (0x1000_0098, true) => Port::Page,
            (0x1000_0088, false) | (0x1000_0090, true) => Port::Reset,
            (0x1000_0090, false) | (0x1000_0080, true) => Port::Strobe,
            (0x1000_0098, false) | (0x1000_00a0, true) => Port::Data,
            (0x1000_00a0, false) | (0x1000_0088, true) => Port::Dips,
            (0x1000_00b0, false) | (0x1000_00b8, true) => Port::Coin,
            (word @ (0x1000_0100..=0x1000_013c | 0x1000_0170), _) => Port::Ata(word - 0x1000_0100),
            _ => Port::Open,
        }
    }

    fn read_port(&mut self, address: u64, width: u8) -> u64 {
        let lane = address & 0x03;
        let value = match self.port(address) {
            Port::Page => self.inputs.player(false),
            Port::Reset => self.inputs.player(true),
            Port::Strobe => self.inputs.volume(self.sound.dcs.input_empty()),
            Port::Dips => u16::from_le_bytes(self.inputs.dips),
            Port::Ata(offset) if lane == 0 && (offset >= 8 || width >= 2) => self.ide.read(offset),
            _ => 0xffff,
        };
        let mut bytes = [0xff; 8];
        bytes[..2].copy_from_slice(&value.to_le_bytes());
        u64::from_le_bytes(bytes) >> (lane * 8)
    }

    pub fn load(&mut self, address: u64, width: u8) -> u64 {
        let (memory, offset): (&[u8], usize) = match address {
            0..=0x0007_ffff => (&self.sram, index(address)),
            0x0800_0000..=0x087f_ffff => (&self.dram, index(address)),
            0x1fc0_0000..=0x1fc7_ffff => (&self.boot, index(address - 0x1fc0_0000)),
            _ => return self.read_port(address, width) & (u64::MAX >> (64 - width * 8)),
        };
        let mut bytes = [0; 8];
        let size = usize::from(width);
        bytes[..size].copy_from_slice(&memory[offset..offset + size]);
        u64::from_le_bytes(bytes)
    }

    pub fn store(&mut self, address: u64, data: u64, enables: u8) {
        let bytes = data.to_le_bytes();
        let memory = match address {
            0..=0x0007_ffff => &mut self.sram,
            0x0800_0000..=0x087f_ffff => &mut self.dram,
            _ => return self.write_port(address, bytes, enables),
        };
        let offset = index(address);
        for (i, byte) in bytes.into_iter().enumerate() {
            if enables & (1 << i) != 0 {
                memory[offset + i] = byte;
            }
        }
    }

    fn write_port(&mut self, address: u64, bytes: [u8; 8], enables: u8) {
        let shift = (address & 0x03) * 8;
        let data = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) << shift;
        let mask = u32::from_le_bytes(
            [0x01, 0x02, 0x04, 0x08].map(|bit| if enables & bit == 0 { 0 } else { 0xff }),
        ) << shift;
        match self.port(address) {
            Port::Page => self.video.page = merge(self.video.page, data, mask),
            Port::Reset if mask & 0x01 != 0 => self.sound.reset(data & 0x01 == 0, self.tick),
            Port::Strobe => self.sound.trigger(merge(self.sound.strobe, data, mask)),
            Port::Data => {
                let [low, high, ..] = merge(u32::from(self.sound.data), data, mask).to_le_bytes();
                self.sound.data = u16::from_le_bytes([low, high]);
            }
            Port::Coin => self.coin = merge(self.coin, data, mask),
            Port::Ata(offset)
                if shift == 0 && enables & 0x01 != 0 && (offset >= 8 || enables & 0x02 != 0) =>
            {
                self.ide
                    .write(offset, u16::from_le_bytes([bytes[0], bytes[1]]));
            }
            _ => {}
        }
    }

    pub fn interrupts(&self) -> u8 {
        u8::from(self.video.blank) | (u8::from(self.ide.irq()) << 1)
    }
}

impl R4600Bus for Bus {
    fn pins(&self) -> Pins {
        Pins {
            interrupts: self.interrupts(),
            reset: None,
        }
    }

    fn read(&mut self, req: Request) -> u64 {
        self.load(req.address, req.width)
    }

    fn write(&mut self, req: Request) {
        self.store(req.address, req.data, req.mask);
    }
}
