// SPDX-License-Identifier: MPL-2.0
//! Capcom CP System (CPS-A, CPS-B, MC68000 and Z80).
//!
//! ## Used in
//! Original standard-sound cabinets and CPS Changer game units.
//!
//! ## Overview
//! The 16 MHz crystal clocks a 512 × 262 raster at two ticks per dot.
//! The CPU buses run in local cycles. Fractional accumulators convert only
//! at the board boundary. Visible dots are 64..448 on lines 16..240.
//!
//! ## Register / port map
//! ```text
//! 000000-3fffff R   program          800000-07 R players
//! 800018-1f R       system, DIP A-C  800030-37 W meters and lockouts
//! 800100-3f W       CPS-A            800140-7f RW CPS-B (or 8001c0-ff)
//! 800180-87 W       sound command    800188-8f W fade
//! 900000-92ffff RW  graphics RAM     ff0000-ffffff RW work RAM
//! ```
//!
//! ## Behaviour and quirks
//! 1. Line 240 latches OBJ and raises IPL2 until CPU-space acknowledge.
//!    A fetch from graphics RAM uses normal data decoding. Single-source \[1].
//! 2. At a shared tick, scanout and sound clocks precede main bus effects,
//!    then sound bus effects. No contention delays are inferred. Model \[2].
//! 3. The board supplies numbered actions. The home adapter replaces coin
//!    pins with pad inputs and has no meters. Single-source \[1].
//! 4. Unassigned reads, including CPS-A, return all ones. Writes to
//!    unassigned ports and read-only inputs are ignored (U-5600).
//!
//! ## Known unknowns
//! - U-5600: unpopulated sockets and reset levels (erased reads, zero RAM here).
//! - U-5601: oscillator assignments, transfer delays and simultaneous edges.
//! - U-5602: Changer contact permutation and sampling.
//! - U-5603: provisional home graphics PAL.
//! - U-5604: cabinet switch labels and factory settings.
//!
//! ## References
//! - \[1] `TopEmu`, docs/research/cps1/README.md:62-175, §§2–4, citing
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps1.cpp:290-420,597-662,3694-3756,3941-3997.
//! - \[2] `TopEmu`, docs/research/cps1/plan.md:16-28,83-105,121-154.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod bus;
mod input;
mod profile;
mod state;
mod video;

pub use input::{Inputs, Outputs, Pad};
pub use profile::{Cps1Variant, Layout, Pal, Profile, RegionError, Regions, Source};
pub use state::{Config, Registers, Scalars};
pub use video::{HEIGHT, WIDTH};

use audio::Sound;
use top_bus::{CycleKind, Size};
use top_m68000::M68000;
use top_state::MemBlock;
use top_z80::Z80;
use video::Video;

pub const MASTER_HZ: u32 = 16_000_000;
pub const LINE_TICKS: u64 = 1024;
pub const FRAME_TICKS: u64 = LINE_TICKS * 262;
pub const AUDIO_HZ: u32 = 48_000;
const SOUND_HZ: u32 = 3_579_545;
const OKI_PERIOD: u64 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Bus {
        sound: bool,
        kind: CycleKind,
        address: u32,
        size: Size,
        data: u32,
    },
    VBlank,
    Fm([i16; 2]),
    Adpcm(i16),
    Mono(i16),
}

pub struct Board {
    config: Config,
    regions: Regions,
    regs: Registers,
    main: M68000,
    z80: Z80,
    work: MemBlock,
    video: Video,
    sound: Sound,
}

fn pulse(phase: &mut u32, hz: u32) -> bool {
    *phase += hz;
    if *phase < MASTER_HZ {
        return false;
    }
    *phase -= MASTER_HZ;
    true
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }

    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.config.profile
    }

    #[must_use]
    pub const fn outputs(&self) -> Outputs {
        self.regs.outputs
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.video.frame.bytes()
    }

    #[must_use]
    pub fn palette_word(&self, index: u16) -> u16 {
        video::word(self.video.palette.bytes(), usize::from(index) * 2)
    }

    pub fn set_inputs(&mut self, mut inputs: Inputs) {
        if self.profile().variant() == Cps1Variant::Changer {
            inputs.coins = [false; 2];
            inputs.service = false;
            inputs.test = false;
        }
        for pad in &mut inputs.pads {
            pad.directions &= 15;
            pad.actions &= 63;
        }
        self.regs.inputs = inputs;
    }

    fn main_edge(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let edge = self.regs.clocks[0];
        if let Some(event) = self.effect(0, edge) {
            emit(self.tick(), event);
        }
        let mut pins = top_m68000::Inputs::default();
        pins.ipl.level = if self.regs.irq { 2 } else { 0 };
        bus::run(&mut self.main, &pins, &mut self.regs.cycles[0], edge);
        self.regs.clocks[0] += 1;
    }

    fn sound_edge(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let edge = self.regs.clocks[1];
        if let Some(event) = self.effect(1, edge) {
            emit(self.tick(), event);
        }
        let mut pins = top_z80::Z80Inputs::default();
        pins.int.level = u8::from(self.sound.fm.irq_asserted());
        bus::run(&mut self.z80, &pins, &mut self.regs.cycles[1], edge);
        self.regs.clocks[1] += 1;
    }

    /// Advance exactly the requested number of crystal ticks, saturating at
    /// the terminal cut. Events carry absolute crystal ticks, including ties.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event)) {
        let target = self.tick().saturating_add(ticks);
        let hz = self.profile().main_hz();
        while self.regs.tick < target {
            self.regs.tick += 1;
            let tick = self.regs.tick;
            let raster = tick % FRAME_TICKS;
            if raster == 240 * LINE_TICKS {
                self.video.latch();
                self.regs.irq = true;
                emit(tick, Event::VBlank);
            }
            if tick & 1 == 0 {
                let position = usize::try_from(raster).unwrap_or_default();
                let x = (position / 2) & 511;
                let y = position / 1024;
                if (64..448).contains(&x) && (16..240).contains(&y) {
                    self.video.dot(&self.regions.graphics, x, y);
                }
            }
            let sound = pulse(&mut self.regs.phases[1], SOUND_HZ);
            if sound {
                if let Some(frame) = self.sound.clock_fm() {
                    emit(tick, Event::Fm(frame));
                }
            }
            if tick % OKI_PERIOD == 0 {
                if let Some(sample) = self.sound.clock_oki(&self.regions) {
                    emit(tick, Event::Adpcm(sample));
                }
            }
            if pulse(&mut self.regs.phases[2], AUDIO_HZ) {
                emit(tick, Event::Mono(self.sound.levels.mono()));
            }
            if pulse(&mut self.regs.phases[0], hz) {
                self.main_edge(&mut emit);
            }
            if sound {
                self.sound_edge(&mut emit);
            }
        }
    }
}

#[cfg(test)]
mod tests;

/// Whole frames and mono samples on the kernel's zero-based crystal grid.
pub enum Output<'a> {
    Frame(&'a [u32]),
    Sample(i16),
}

impl Board {
    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.regs.inputs
    }

    /// Stop at each frame boundary before pixels of the next frame can
    /// overwrite the scanout. A tick completed at cut n has timestamp n-1.
    pub fn present(
        &mut self,
        target: u64,
        pixels: &mut [u32],
        mut emit: impl FnMut(u64, Output<'_>),
    ) {
        while self.tick() < target {
            let span = (target - self.tick()).min(FRAME_TICKS - self.tick() % FRAME_TICKS);
            self.advance(span, |tick, event| {
                if let Event::Mono(sample) = event {
                    emit(tick - 1, Output::Sample(sample));
                }
            });
            if self.tick() % FRAME_TICKS == 0 {
                for (pixel, rgb) in pixels.iter_mut().zip(self.frame_rgb().chunks_exact(3)) {
                    *pixel = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
                }
                emit(self.tick() - 1, Output::Frame(pixels));
            }
        }
    }
}
