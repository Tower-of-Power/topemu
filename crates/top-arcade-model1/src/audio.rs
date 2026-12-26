// SPDX-License-Identifier: MPL-2.0
//! # 837-8679 with the 837-8680 option
//!
//! ## Overview and register map
//! 10 MHz 68000, two 10 MHz `MultiPCM` devices and 8 MHz YM3438. ROM at
//! 000000..03ffff and 080000..09ffff, RAM f00000..f0ffff. Odd byte ports
//! at c20001 (serial), c40001/c60001 (PCM), d00001 (FM). The low bits of
//! words at c50000 and c70000 select independent 1 MiB sample pages.
//!
//! ## Behaviour and quirks (single-source)
//! 1. `RxRDY` drives IPL2 through acknowledge until a serial data read.
//!    Both transmitters change before receivers sample on the 500 kHz edge.
//! 2. A YM slot costs six FM clocks. Integrate the held stereo levels in
//!    thirds of a board tick, exactly 5,000 units per 48 kHz output.
//! 3. Use the documented program alias and RAM aperture. Equal source
//!    weights are a digital monitor mix. Analog gains, RAM mirrors, serial
//!    phase and derivative timings remain unknown (U-5790..5792).
//!
//! ## References
//! - docs/research/model1/README.md:155-178,587-647
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/shared/segam1audio.cpp:17-85,114-147, model1.cpp:1849-1859.
//! - crates/top-opn2/src/lib.rs:498-539,638-665 and
//!   crates/top-i8251/src/lib.rs:574-694,710-800.

use crate::{Event, Regions, ram};
use top_bus::{CycleKind, CycleReq, Size};
use top_i8251::I8251;
use top_multipcm::MultiPcm;
use top_opn2::{Config, Opn2};
use top_state::{MemBlock, pod_struct};

pub(crate) const PCM_HZ: u32 = 10_000_000;

#[derive(Clone, Copy)]
pub struct Mixer {
    pub(crate) banks: [u8; 2],
    levels: [[i16; 2]; 3],
    integral: [i32; 2],
}

pod_struct!(Mixer {
    1 => banks: [u8; 2],
    2 => levels: [[i16; 2]; 3],
    3 => integral: [i32; 2],
});

impl Mixer {
    const RESET: Self = Self {
        banks: [0; 2],
        levels: [[0; 2]; 3],
        integral: [0; 2],
    };

    pub(crate) fn valid(&self, tick: u64) -> bool {
        let phase = i32::try_from(tick % 5000 * 3 % 5000).expect("bounded phase");
        self.banks.iter().all(|&b| b < 4)
            && self
                .integral
                .iter()
                .all(|&v| (-98_304 * phase..=98_301 * phase).contains(&v))
    }

    /// The caller stops at the first whole tick containing a sample edge.
    pub(crate) fn integrate(&mut self, from: u64, ticks: u64) -> Option<[i16; 2]> {
        let phase = from % 5000 * 3 % 5000;
        let units = ticks * 3;
        let part = units.min(5000 - phase);
        let done = phase + part == 5000;
        let mut sample = [0; 2];
        for (i, total) in self.integral.iter_mut().enumerate() {
            let level: i32 = self.levels.iter().map(|s| i32::from(s[i])).sum();
            *total += level * i32::try_from(part).expect("bounded interval");
            if done {
                sample[i] = i16::try_from(*total / 15_000).expect("mean of signed samples");
                *total = level * i32::try_from(units - part).expect("bounded interval");
            }
        }
        done.then_some(sample)
    }
}

pub(crate) struct Sound {
    pub uart: [I8251; 2],
    pub pcm: [MultiPcm; 2],
    pub fm: Opn2,
    pub mixer: Mixer,
    pub ram: MemBlock,
}

fn sample_bus(rom: &[u8], bank: u8) -> impl FnMut(u32) -> u8 + '_ {
    move |address| {
        let offset = address as usize & 0xf_ffff;
        match address {
            0..=0xf_ffff => rom[offset],
            0x10_0000..=0x1f_ffff => rom[usize::from(bank) * 0x10_0000 + offset],
            _ => 0xff,
        }
    }
}

pub(crate) fn serial(uart: &mut I8251, control: bool, write: Option<u8>) -> u8 {
    match (control, write) {
        (true, Some(v)) => uart.write_control(v),
        (false, Some(v)) => uart.write_data(v),
        (true, None) => return uart.read_status(),
        (false, None) => return uart.read_data(),
    }
    0xff
}

impl Sound {
    pub fn new() -> Self {
        let mut uart = I8251::new();
        uart.set_cts(true);
        Self {
            uart: [uart; 2],
            pcm: core::array::from_fn(|_| MultiPcm::new(PCM_HZ)),
            fm: Opn2::new(Config::YM3438),
            mixer: Mixer::RESET,
            ram: ram(3, 1, 0x1_0000),
        }
    }

    pub fn reset(&mut self) {
        for uart in &mut self.uart {
            uart.reset();
        }
        for chip in &mut self.pcm {
            chip.reset();
        }
        self.fm.reset();
        self.mixer = Mixer::RESET;
    }

    pub fn serial_clock(&mut self) {
        let [main, audio] = &mut self.uart;
        main.clock_tx(1);
        audio.clock_tx(1);
        main.set_rxd(audio.txd());
        audio.set_rxd(main.txd());
        main.clock_rx(1);
        audio.clock_rx(1);
    }

    pub fn pcm_clock(&mut self, rom: &Regions, tick: u64, emit: &mut impl FnMut(u64, Event)) {
        for (i, chip) in self.pcm.iter_mut().enumerate() {
            let mut bus = sample_bus(&rom.samples[i], self.mixer.banks[i]);
            if let Some(level) = chip.clock(&mut bus) {
                self.mixer.levels[i] = level;
                emit(tick, Event::Pcm(i, level));
            }
        }
    }

    pub fn fm_slot(&mut self) -> [i16; 2] {
        self.fm.advance(u64::from(top_opn2::SLOT_TICKS), |pins| {
            self.mixer.levels[2] = pins;
        });
        self.mixer.levels[2]
    }

    fn port(&mut self, rom: &Regions, addr: u32, write: Option<u8>) -> u8 {
        let port = ((addr >> 1) & 3).to_le_bytes()[0];
        match addr {
            0xc2_0000..=0xc2_0003 => serial(&mut self.uart[1], port != 0, write),
            0xc4_0000..=0xc4_0007 | 0xc6_0000..=0xc6_0007 => {
                let i = usize::from(addr >= 0xc6_0000);
                if let Some(data) = write {
                    let mut bus = sample_bus(&rom.samples[i], self.mixer.banks[i]);
                    self.pcm[i].write(port, data, &mut bus);
                }
                self.pcm[i].read()
            }
            0xd0_0000..=0xd0_0007 => {
                if let Some(data) = write {
                    self.fm.write(port, data);
                    0xff
                } else {
                    self.fm.read(port)
                }
            }
            _ => 0xff,
        }
    }

    pub fn access(&mut self, rom: &Regions, req: &CycleReq) -> u32 {
        if req.kind == CycleKind::Iack {
            return 26;
        }
        let addr = req.addr & 0xff_ffff;
        let wide = req.size == Size::Word;
        let write = req.kind.is_write();
        let [_, _, hi, lo] = req.data.to_be_bytes();
        let base = addr as usize & !1;
        let bytes = match addr {
            0..=0x3_ffff | 0x8_0000..=0x9_ffff => {
                let index = if base >= 0x8_0000 {
                    base - 0x6_0000
                } else {
                    base
                };
                [rom.sound[index], rom.sound[index + 1]]
            }
            0xf0_0000..=0xf0_ffff => {
                let offset = base & 0xffff;
                if write {
                    if wide {
                        assert!(self.ram.write(offset, &[hi, lo]));
                    } else {
                        assert!(self.ram.set(addr as usize & 0xffff, lo));
                    }
                }
                [self.ram.bytes()[offset], self.ram.bytes()[offset + 1]]
            }
            0xc5_0000 | 0xc7_0000 if wide && write => {
                self.mixer.banks[usize::from(addr == 0xc7_0000)] = lo & 3;
                [hi, lo]
            }
            _ if wide || addr & 1 != 0 => [0xff, self.port(rom, addr, write.then_some(lo))],
            _ => [0xff; 2],
        };
        if write {
            req.data
        } else if wide {
            u32::from(u16::from_be_bytes(bytes))
        } else {
            u32::from(bytes[addr as usize & 1])
        }
    }
}
