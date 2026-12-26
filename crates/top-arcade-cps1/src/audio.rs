// SPDX-License-Identifier: MPL-2.0
//! YM2151 and MSM6295 on the standard CPS-1 A-board.
//!
//! ## Used in
//! Standard CP System and Changer units.
//!
//! ## Overview
//! OPM and Z80 share 3,579,545 Hz. The ADPCM oscillator receives 1 MHz.
//! The mixer samples the held left, right and ADPCM levels at 48 kHz.
//!
//! ## Register / port map
//! ```text
//! 0000..7fff fixed ROM    8000..bfff banked ROM    d000..d7ff RAM
//! f000/1 OPM ports       f002 ADPCM               f004 bank bit 0
//! f006 SS bit 0          f008 command              f00a fade
//! ```
//!
//! ## Behaviour and quirks
//! 1. Memory reads leave the latches intact. The driver interprets fade,
//!    and OPM timers, not a command, drive INT. Single-source \[1].
//! 2. SS powers up high. Changing the program bank leaves sample addresses
//!    alone. Single-source \[2].
//! 3. The reference routes each FM side at 35% and ADPCM at 30% after
//!    normalising by 32768 and 2048 respectively. Single-source \[1]\[3].
//!    Keep the raw 16-bit FM and 12-bit ADPCM latches \[4]. Scale ADPCM
//!    by 16 in the mixer, then sum with weights 7:7:6 and divide once by
//!    20 towards zero. These weights fit coincident full-scale peaks.
//!
//! ## Known unknowns
//! - U-5620: analogue gains and simultaneous bus strobes.
//!
//! ## References
//! - \[1] docs/research/cps1/README.md:123-142,400-411, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1.cpp:290-312,651-662,3966-3979.
//! - \[2] Same revision, src/devices/sound/okim6295.cpp:115-122,164-170,
//!   docs/research/cps1/README.md:412-423.
//! - \[3] Same revision, src/devices/sound/okim6295.cpp:56-69,338-353,
//!   src/devices/sound/ymopm.h:13-19 and src/devices/sound/ymfm_mame.h:265-275.
//! - \[4] crates/top-msm6295/src/lib.rs:320-330 and
//!   crates/top-ym2151/src/lib.rs:355-361.

use crate::{Regions, state::ram};
use top_msm6295::Msm6295;
use top_state::{MemBlock, Pod};
use top_ym2151::Ym2151;

#[derive(Clone, Copy, Pod)]
pub(crate) struct Latches {
    #[id(1)]
    pub command: u8,
    #[id(2)]
    pub fade: u8,
    #[id(3)]
    pub bank: bool,
    #[id(4)]
    pub fm: [i16; 2],
    #[id(5)]
    pub adpcm: i16,
}

impl Latches {
    const RESET: Self = Self {
        command: 0,
        fade: 0,
        bank: false,
        fm: [0; 2],
        adpcm: 0,
    };

    pub fn mono(self) -> i16 {
        let fm = i32::from(self.fm[0]) + i32::from(self.fm[1]);
        let adpcm = i32::from(self.adpcm) * 16;
        let sample = (7 * fm + 6 * adpcm) / 20;
        i16::try_from(sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
            .expect("clamped mono sample")
    }
}

pub(crate) struct Sound {
    pub ram: MemBlock,
    pub fm: Ym2151,
    pub oki: Msm6295,
    pub levels: Latches,
}

impl Sound {
    pub fn new() -> Self {
        Self {
            ram: ram(2, 0x800),
            fm: Ym2151::default(),
            oki: Msm6295::new(true),
            levels: Latches::RESET,
        }
    }

    pub fn reset(&mut self) {
        self.fm.reset();
        self.oki = Msm6295::new(true);
        self.levels = Latches::RESET;
    }

    pub fn read(&self, rom: &Regions, addr: usize) -> u8 {
        match addr {
            0..=0x7fff => rom.audio[addr],
            0x8000..=0xbfff => rom.audio[addr + usize::from(self.levels.bank) * 0x4000],
            0xd000..=0xd7ff => self.ram.bytes()[addr & 0x7ff],
            0xf001 => self.fm.read(1),
            0xf002 => self.oki.status(),
            0xf008 => self.levels.command,
            0xf00a => self.levels.fade,
            _ => 0xff,
        }
    }

    pub fn write(&mut self, rom: &Regions, addr: usize, data: u8) {
        match addr {
            0xd000..=0xd7ff => assert!(self.ram.set(addr & 0x7ff, data)),
            0xf000..=0xf001 => self.fm.write(addr.to_le_bytes()[0] & 1, data),
            0xf002 => self.oki.write(data, &mut |i: u32| rom.samples[i as usize]),
            0xf004 => self.levels.bank = data & 1 != 0,
            0xf006 => self.oki.set_ss(data & 1 != 0),
            _ => {}
        }
    }

    pub fn clock_oki(&mut self, rom: &Regions) -> Option<i16> {
        let sample = self.oki.clock(&mut |i: u32| rom.samples[i as usize])?;
        self.levels.adpcm = sample;
        Some(sample)
    }

    pub fn clock_fm(&mut self) -> Option<[i16; 2]> {
        let mut frame = None;
        self.fm.advance(1, |sample| {
            self.levels.fm = sample;
            frame = Some(sample);
        });
        frame
    }
}
