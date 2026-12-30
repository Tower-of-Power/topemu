// SPDX-License-Identifier: MPL-2.0
//! KI audio path (single-source \[2]\[3] in the crate references).
//! `ADSP-2105` PM 0800–1fff and DM 0000–1fff share 2K words. DM 2000–2fff
//! reads a selected socket page, 3000–33ff selects it and 3400–37ff
//! exchanges host words. `SPORT1` shifts MSB first into the `AD1851`. Both
//! speaker feeds integrate the same signed DAC hold on the 48 kHz grid.
//! See `docs/research/killer-instinct/README.md:239–313` for U-6330/6331.

use alloc::sync::Arc;
use top_adsp21xx::{Adsp21xx, Adsp21xxBus, Cycle, Model};
use top_audio::StereoBox;
use top_dcs::{DcsBoard, Variant};
use top_state::MemId;

pub(crate) const PERIOD: u64 = crate::MASTER_HZ / top_audio::RATE as u64;

struct Pins<'a>(&'a mut DcsBoard);

impl Adsp21xxBus for Pins<'_> {
    fn boot_rom_read(&mut self, offset: u16) -> u8 {
        self.0.boot_rom_read(offset)
    }
    fn read_pm(&mut self, address: u16) -> u32 {
        self.0.read_pm(address)
    }
    fn read_dm(&mut self, address: u16) -> u16 {
        self.0.read_dm(address)
    }
    fn write_pm(&mut self, address: u16, value: u32) {
        self.0.write_pm(address, value);
    }
    fn write_dm(&mut self, address: u16, value: u16) {
        self.0.write_dm(address, value);
    }
    fn external_period(&self, port: u8) -> u32 {
        if port == 1 {
            top_dcs::CLOCK_HZ / top_dcs::SAMPLE_HZ
        } else {
            0
        }
    }
    fn sport_tx_bit(&mut self, port: u8, data: bool, last: bool) {
        if port == 1 {
            self.0.clock_dac_bit(data, last);
        }
    }
}

pub(crate) struct Sound {
    pub dsp: Adsp21xx,
    pub dcs: DcsBoard,
    pub rom: Arc<[u8]>,
    pub mixer: StereoBox,
    pub data: u16,
    pub strobe: u32,
}

impl Sound {
    pub fn new(rom: Arc<[u8]>) -> Self {
        let mut sound = Self {
            dsp: Adsp21xx::new(
                Model::Adsp2105,
                MemId {
                    path: [5, 0, 0, 0],
                    key: 1,
                },
            ),
            dcs: DcsBoard::new(
                Variant::Dcs2K,
                MemId {
                    path: [6, 0, 0, 0],
                    key: 1,
                },
                rom.clone(),
            ),
            rom,
            mixer: StereoBox::default(),
            data: 0,
            strobe: 0,
        };
        sound.reset(true, 0);
        sound
    }

    pub fn reset(&mut self, asserted: bool, tick: u64) {
        self.dsp.reset_line(asserted);
        self.dcs.reset_line(asserted);
        if asserted {
            self.mixer.advance(tick);
            self.mixer.hold([0; 2]);
        }
    }

    pub fn trigger(&mut self, next: u32) {
        if next & !self.strobe & 0x02 != 0 {
            self.dcs.post_command(self.data);
        }
        self.strobe = next;
    }

    pub fn clock(&mut self, tick: u64) -> (Cycle, Option<i16>) {
        self.dsp.set_irq2(self.dcs.irq2());
        let cycle = self.dsp.step(&mut Pins(&mut self.dcs));
        let sample = self.dcs.pop_sample();
        if let Some(level) = sample {
            self.mixer.advance(tick);
            self.mixer.hold([level; 2]);
        }
        (cycle, sample)
    }
}
