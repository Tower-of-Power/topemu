// SPDX-License-Identifier: MPL-2.0
//! C32 external targets. Internal cycles terminate inside the DSP.
//! Physical subaddresses and lanes are applied once, on acceptance.
use crate::{
    Config, PicWiring, Zeus1,
    input::Cabinet,
    low, merge,
    sound::{self, Sound},
};
use alloc::sync::Arc;
use top_pic16c5x::{Pic16c5x, Variant};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_tms320c3x::{Beat, Tms320c3xBus};

#[derive(Clone, Copy, Pod)]
pub(crate) struct Latches {
    #[id(1)]
    pub cabinet: Cabinet,
    #[id(2)]
    control: [u32; 10],
    #[id(3)]
    pub io: [u16; 16],
    #[id(4)]
    pub enabled: bool,
    #[id(5)]
    pub armed: bool,
    #[id(6)]
    pub elapsed: u64,
    /// Watchdog cause at `0x8d0003`. In Wave 2 this stays set until a
    /// cold board reset or checkpoint restore, even after watchdog service.
    #[id(7)]
    pub watchdog: bool,
}

pub struct Bus {
    pub(crate) config: Config,
    pub(crate) latches: Latches,
    pub(crate) program: Arc<[u8]>,
    pub(crate) loader: Arc<[u32]>,
    pub(crate) ram: MemBlock,
    pub(crate) fast: MemBlock,
    pub(crate) cmos: MemBlock,
    pub(crate) video: Zeus1,
    pub(crate) sound: Sound,
    pub(crate) pic: Pic16c5x,
}

fn read_word(bytes: &[u8], word: usize) -> u32 {
    let pos = word * 4;
    u32::from_le_bytes(core::array::from_fn(|i| {
        bytes.get(pos + i).copied().unwrap_or(0xff)
    }))
}

fn write_word(block: &mut MemBlock, word: usize, value: u32, mask: u32) {
    let data = merge(read_word(block.bytes(), word), value, mask);
    let ok = block.write(word * 4, &data.to_le_bytes());
    debug_assert!(ok);
}

impl Bus {
    pub(crate) fn new(
        config: Config,
        program: Arc<[u8]>,
        loader: Arc<[u32]>,
        audio: Arc<[u8]>,
    ) -> Self {
        let id = |key| MemId {
            path: [1, 0, 0, 0],
            key,
        };
        let mut io = [0; 16];
        io[8] = 1;
        Self {
            config,
            program,
            loader,
            ram: MemBlock::new(id(1), MemClass::Volatile, 1 << 20),
            fast: MemBlock::new(id(2), MemClass::Volatile, 1 << 19),
            cmos: MemBlock::new(id(3), MemClass::Durable, 1 << 15),
            video: Zeus1::default(),
            sound: Sound::new(audio),
            pic: Pic16c5x::for_variant(Variant::Pic16c57),
            latches: Latches {
                cabinet: Cabinet::default(),
                control: [0; 10],
                io,
                enabled: config.io_enabled,
                armed: false,
                elapsed: 0,
                watchdog: false,
            },
        }
    }

    pub fn cabinet(&mut self) -> &mut Cabinet {
        &mut self.latches.cabinet
    }
    #[must_use]
    pub const fn video(&self) -> &Zeus1 {
        &self.video
    }
    #[must_use]
    pub const fn pic(&self) -> &Pic16c5x {
        &self.pic
    }
    #[must_use]
    pub fn cmos(&self) -> &[u8] {
        self.cmos.bytes()
    }

    /// Load an entire retained image. A wrong length leaves all bytes intact.
    #[must_use]
    pub fn load_cmos(&mut self, bytes: &[u8]) -> bool {
        bytes.len() == self.cmos.len() && self.cmos.write(0, bytes)
    }

    #[must_use]
    pub fn io_irq(&self) -> bool {
        let mask = self.latches.io[15];
        mask & 1 != 0 && self.io_read(14) & mask & 0x3ffe != 0
    }

    fn io_read(&self, index: usize) -> u16 {
        let pins = self.latches.cabinet.pins();
        match index {
            0 if !self.latches.enabled => 0x2001,
            0..=3 => pins[index],
            10 => self.sound.status(),
            11 => self.sound.dcs.peek_reply().unwrap_or(0xffff),
            13 => match self.config.pic {
                PicWiring::Disconnected => 0,
                PicWiring::Diagnostic { .. } => sound::response(&self.pic),
            },
            14 => 0x2001 | (self.sound.status() & 0xc8) | (self.latches.io[6] & 0x3f00),
            _ => self.latches.io[index],
        }
    }

    fn io_write(&mut self, index: usize, value: u32, mask: u32) {
        if low(mask) == 0 {
            return;
        }
        let latch = &mut self.latches.io[index];
        *latch = low(merge(u32::from(*latch), value, mask));
        let word = *latch;
        match index {
            0 if word == 0xe2 => self.latches.enabled = true,
            8 => self.sound.reset(word & 1 == 0),
            9 => self.sound.dcs.post_command(word),
            11 => {
                let _ = self.sound.dcs.take_reply();
            }
            _ => {}
        }
    }

    /// Side-effect-free external word probe.
    #[must_use]
    pub fn peek(&self, address: u32) -> u32 {
        match address {
            0..=0x03_ffff => read_word(self.ram.bytes(), address as usize),
            0x40_0000..=0x41_ffff => read_word(self.fast.bytes(), (address & 0x1_ffff) as usize),
            0x88_0000..=0x88_03ff => self.video.read(low(address)),
            0x8d_0003 => u32::from(self.latches.watchdog),
            0x8d_0006 => 0xa0,
            0x8d_0000..=0x8d_0009 => self.latches.control[address as usize & 0xf],
            0x99_0000..=0x99_000f => u32::from(self.io_read(address as usize & 0xf)),
            0x9f_0000..=0x9f_7fff => {
                0xffff_ff00 | u32::from(self.cmos.bytes()[address as usize & 0x7fff])
            }
            0xa0_0000..=0xff_ffff => read_word(&self.program, (address - 0xa0_0000) as usize),
            _ => u32::MAX,
        }
    }

    /// Mask is in data bits. A full queue refuses an unaccepted write.
    #[must_use]
    pub fn write(&mut self, address: u32, value: u32, mask: u32) -> bool {
        if mask == 0 {
            return true;
        }
        match address {
            0..=0x03_ffff => write_word(&mut self.ram, address as usize, value, mask),
            0x40_0000..=0x41_ffff => {
                write_word(&mut self.fast, (address & 0x1_ffff) as usize, value, mask);
            }
            0x88_0000..=0x88_03ff => return self.video.write(low(address), value, mask),
            0x8d_0000..=0x8d_0009 => {
                let latch = &mut self.latches.control[address as usize & 0xf];
                *latch = merge(*latch, value, mask);
            }
            0x99_0000..=0x99_000f => self.io_write(address as usize & 0xf, value, mask),
            0x9e_0000 => self.latches.elapsed = 0,
            0x9f_0000..=0x9f_7fff => {
                if core::mem::take(&mut self.latches.armed)
                    && self.latches.control[2] != 0
                    && mask.to_le_bytes()[0] != 0
                {
                    let byte = merge(self.peek(address), value, mask).to_le_bytes()[0];
                    let ok = self.cmos.set(address as usize & 0x7fff, byte);
                    debug_assert!(ok);
                }
            }
            0x9f_8000 => self.latches.armed = true,
            _ => {}
        }
        true
    }
}

impl Tms320c3xBus for Bus {
    fn boot_word(&self, offset: u16) -> Option<u32> {
        self.loader.get(usize::from(offset)).copied()
    }
    fn ready(&mut self, beat: Beat) -> bool {
        beat.write.is_none()
            || !(0x88_0000..=0x88_03ff).contains(&beat.physical_word)
            || self.video.ready(low(beat.physical_word))
    }
    fn transfer(&mut self, beat: Beat) -> u32 {
        let shift = beat.subaddress * beat.width * 8;
        if let Some(data) = beat.write {
            let mask = u32::from_le_bytes(core::array::from_fn(|i| {
                if beat.lanes & (1 << i) != 0 { 0xff } else { 0 }
            }));
            if !self.write(beat.physical_word, data << shift, mask << shift) {
                // A programmed internal-only wait mode can bypass external RDY.
                self.video.s.overrun();
            }
            0
        } else {
            self.peek(beat.physical_word) >> shift
        }
    }
}
