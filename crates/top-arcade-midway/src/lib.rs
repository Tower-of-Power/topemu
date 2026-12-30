// SPDX-License-Identifier: MPL-2.0
//! Midway Y-Unit, T-Unit and Wolf Unit (TMS34010).
//!
//! ## Used in
//! Mortal Kombat (Y and ADPCM T), Mortal Kombat II (DCS T),
//! Mortal Kombat 3 and Ultimate Mortal Kombat 3 (Wolf with U64).
//!
//! ## Overview
//! The GSP runs at 48 or 50 MHz divided by eight. An 8 MHz raster
//! scans 400 × 254 active pixels out of 506 × 289. The board projects
//! its DAC levels onto 48 kHz stereo intervals on a 1.2 GHz grid.
//! Raster totals are consensus, individual board decodes single-source.
//!
//! ## Register / port map
//! Bit addresses, 16 bits per transfer. Columns give Y, T and Wolf bases.
//! ```text
//! 00000000 00000000 00000000 RW pixel or palette byte pairs
//! 01000000 01000000 01000000 RW work RAM (128/512/512 KiB decoded)
//! 01400000 01400000 01400000 RW CMOS (4 × 8/16/48 KiB)
//! -------- 01480000 01480000  W enable one CMOS store
//! 01c00000 01600000 01800000 RW cabinet ports, Wolf reset and watchdog
//! 01c00060 sparse   01600000 RW PAL or PIC data
//! 01800000 01800000 01880000 RW xRGB555 (8K/32K/32K words)
//! 01a00000 -------- 01a00000 RW DMA, mirrored at 01a80000 on Y/Wolf
//! -------- 01a80000 -------- RW DMA2
//! 01f00000 01b00000 01b00000  W control (T alias 01f00000, Wolf RW)
//! 01e00000 01d01030 01680000 RW sound (T status 01d00000)
//! -------- 01d81060 --------  W watchdog
//! 02000000 02000000 02000000  R graphics (8/12/10 MiB window)
//! ff800000 ff800000 ff800000  R program (T mirror 1f800000)
//!
//! DMA word   0       1       2:3     4:5   6:7   8       9
//! v1         command stride  src bit X,Y   W,H   palette color
//! DMA2       LR skip command src bit X,Y   W,H   palette color
//! DMA2      10:11 X,Y step   12:13 clip pair   14 test   15 config
//! ```
//!
//! ## Behaviour and quirks
//! 1. Pixel writes also clock two palette lanes. Y folds bits 15:14 into
//!    pen bits 7:6 and erases from alternating template rows. \[1] Single-source.
//! 2. Command bit 15 starts DMA and reads busy. Bits 0/1 pass zero/nonzero
//!    pixels, 2/3 substitute color, 4/5 reverse axes. DMA2 adds split skip
//!    (6), compressed row headers (7), skip shifts (8–11) and depth (12–14).
//!    Config bit 5 banks clip registers. Reading word zero polls command.
//!    Done drives INT1 until a command write. \[1]\[2] Single-source.
//! 3. Y uses a falling-edge PAL, ADPCM T a six-bit sequence, DCS T a
//!    sparse latch. Wolf drives RA0–3 and RC7 and samples RB and RC6.
//!    The media resolver must authenticate U64 before construction. \[1]–\[3]
//! 4. DPYADR bits above bit 3 select a 512-pixel row. DPYTAP and the
//!    column portion of DPYADR select a pair. DMA2 X wraps at 1024 on
//!    a 512-word pitch. \[2]\[4] Single-source.
//!
//! ## Known unknowns
//! * U-6450–6452 — GSP waits, pixel continuations and beam phase.
//! * U-6460 — physical sync frequencies.
//! * U-6461 — auto-erase edge.
//! * U-6462 — DMA throughput and bus arbitration.
//! * U-6463 — control pins and bank selection.
//! * U-6464 — high DMA config and test bits.
//! * U-6465 — fractional skip boundaries.
//! * U-6470–6472 — OKI divider, hidden SRAM and host IRQ status.
//! * U-6473–6476 — DCS latch, SPORT, bus and control timing.
//! * U-6477 — relative analog gains.
//! * U-6480 — missing original MK3 U64.
//! * U-6481 — watchdog period and fan-out.
//! * U-6482 — PAL responses and fuse equations.
//! * U-6483 — T CMOS lockout.
//! * U-6484 — PIC reset release.
//! * U-6485 — U64 programmer trailer.
//!
//! ## References
//! Board decodes below are single-source, MAME 7713cf7196a5f412c206117ce2c0d01320e5379f.
//! 1. docs/research/midway-mk/README.md:142–238, src/mame/williams/
//!    `midyunit_m.cpp:56–116,249–290`, `midyunit_v.cpp:69–123,240–560`.
//! 2. docs/research/midway-mk/README.md:242–323, src/mame/williams/
//!    `midtunit_m.cpp:97–185`,456–467, `midtunit_v.h:75–76`,
//!    `midtunit_v.cpp:235–354`,430–810,852–858.
//! 3. docs/research/midway-mk/README.md:327–378, src/mame/williams/
//!    `midwunit_m.cpp:53–140`,310–394, midwunit.cpp:106–125,623–674.
//! 4. TI TMS34010 User's Guide §§6,8–9 (official), src/devices/cpu/
//!    tms34010/tms34010.cpp:1152–1153, docs/research/midway-mk/README.md:133–138.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bus;
mod dma;
mod sound;
mod state;
mod video;

#[cfg(test)]
mod tests;

use alloc::sync::Arc;
use bus::{Hardware, Pins};
use sound::Sound;
pub use state::{Config, Scalars};
use top_audio::StereoBox;
use top_pic16c5x::{Pic16c5x, Variant};
use top_state::{MemBlock, MemClass, MemId, Pod, xxh64};
use top_tms34010::{Config as GspConfig, IoReg, Tms34010};
use video::Video;
pub use video::YGraphics;

pub const MASTER_HZ: u64 = 1_200_000_000;
pub const LINE_TICKS: u64 = 506 * 150;
pub const FRAME_TICKS: u64 = LINE_TICKS * 289;
pub const WIDTH: usize = 400;
pub const HEIGHT: usize = 254;
const AUDIO_PERIOD: u64 = MASTER_HZ / 48_000;
const Y: u8 = 0;
const T: u8 = 1;
const WOLF: u8 = 2;

pub type YUnitBoard = Board<Y>;
pub type TUnitBoard = Board<T>;
pub type WolfUnitBoard = Board<WOLF>;

/// Assembled regions. Graphics are planar on Y and byte interleaved on
/// T/Wolf. Sound is U3 at 0x10000 or DCS ROM on the even byte lane.
pub struct Regions {
    pub program: Arc<[u8]>,
    pub graphics: Arc<[u8]>,
    pub sound: Arc<[u8]>,
}

/// Raw active-low port levels. Each player byte carries U/D/L/R/HP/BL/HK.
/// On Wolf, IN1 carries LP/LK/Run in bits 0–2 and 4–6, IN2 the coin door.
/// On DCS T, IN2 carries LP/LK/second Block and IN1 the coin door.
#[derive(Clone, Copy, Pod)]
pub struct Inputs {
    #[id(1)]
    pub ports: [u16; 3],
    #[id(2)]
    pub dips: u16,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            ports: [0xffff; 3],
            dips: 0xffff,
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct Clock {
    #[id(1)]
    tick: u64,
    #[id(2)]
    gsp: u64,
    #[id(3)]
    sound: u64,
    #[id(4)]
    pic: u64,
    #[id(5)]
    video: u64,
    #[id(6)]
    watchdog: Option<u64>,
    #[id(7)]
    mix: StereoBox,
}

pub struct Board<const MODEL: u8> {
    cpu: Tms34010,
    hw: Hardware<MODEL>,
}

impl YUnitBoard {
    /// Supply the PAL's 23 sampled output words in falling-edge order.
    #[must_use]
    pub fn new(rom: Regions, samples: Arc<[u8]>, responses: [u16; 23]) -> Self {
        Self::with_graphics(rom, samples, responses, YGraphics::Planar6)
    }

    /// Choose how the socket groups drive the eight DMA source pins.
    #[must_use]
    pub fn with_graphics(
        rom: Regions,
        samples: Arc<[u8]>,
        responses: [u16; 23],
        format: YGraphics,
    ) -> Self {
        let hash = top_state::scalar_hash([format as u8, 0, 0, 0], *b"PALY", &responses);
        Self::build(
            rom,
            Some(samples),
            bus::Pal::Y(responses, format),
            None,
            hash,
        )
    }
}

impl TUnitBoard {
    #[must_use]
    pub fn new(rom: Regions) -> Self {
        Self::build(rom, None, bus::Pal::Latch, None, 0)
    }

    /// Early T hardware fits Williams ADPCM and a six-bit sequence PAL.
    #[must_use]
    pub fn adpcm(rom: Regions, samples: Arc<[u8]>, responses: [u8; 56]) -> Self {
        Self::build(
            rom,
            Some(samples),
            bus::Pal::T(responses),
            None,
            xxh64(0, &responses),
        )
    }
}

impl WolfUnitBoard {
    /// # Errors
    /// Missing or incorrectly sized U64 firmware prevents boot (U-6480).
    /// The caller checks the region digest before mounting commercial media.
    pub fn new(rom: Regions, u64_image: &[u8]) -> Result<Self, top_pic16c5x::RomLoadError> {
        let mut pic = Pic16c5x::for_variant(Variant::Pic16c57);
        pic.load_rom_le_bytes(u64_image)?;
        Ok(Self::build(
            rom,
            None,
            bus::Pal::None,
            Some(pic),
            xxh64(0, u64_image),
        ))
    }
}

fn id(unit: u8, key: u8) -> MemId {
    MemId {
        path: [unit, 0, 0, 0],
        key,
    }
}
fn ram(unit: u8, key: u8, len: usize) -> MemBlock {
    MemBlock::new(id(unit, key), MemClass::Volatile, len)
}
fn word(bytes: &[u8], offset: usize) -> u16 {
    bytes
        .get(offset..offset + 2)
        .map_or(0xffff, |b| u16::from_le_bytes([b[0], b[1]]))
}
fn store(block: &mut MemBlock, offset: usize, value: u16) {
    assert!(block.write(offset, &value.to_le_bytes()));
}

impl<const M: u8> Board<M> {
    fn build(
        rom: Regions,
        samples: Option<Arc<[u8]>>,
        pal: bus::Pal,
        pic: Option<Pic16c5x>,
        security: u64,
    ) -> Self {
        let format = if let bus::Pal::Y(_, format) = &pal {
            Some(*format)
        } else {
            None
        };
        let config = Config {
            model: M,
            adpcm: samples.is_some(),
            hashes: [
                xxh64(0, &rom.program),
                xxh64(0, &rom.graphics),
                xxh64(0, &rom.sound),
                samples.as_ref().map_or(0, |s| xxh64(0, s)),
                security,
            ],
            watchdog: None,
        };
        let clock = Clock {
            tick: 0,
            gsp: 0,
            sound: if config.adpcm {
                MASTER_HZ.div_ceil(3_579_545)
            } else {
                120
            },
            pic: 1200,
            video: Self::VCLK,
            watchdog: None,
            mix: StereoBox::default(),
        };
        Self {
            cpu: Tms34010::power_on(GspConfig::STANDALONE),
            hw: Hardware {
                config,
                clock,
                pins: Pins::default(),
                pal,
                pic,
                program: rom.program,
                work: ram(1, 1, 512 * 1024),
                cmos: MemBlock::new(
                    id(1, 2),
                    MemClass::Durable,
                    match M {
                        Y => 32768,
                        T => 16384,
                        _ => 49152,
                    },
                ),
                video: Video::new(rom.graphics, format),
                sound: Sound::new(rom.sound, samples, M == WOLF),
            },
        }
    }

    const VCLK: u64 = if M == WOLF { 150 } else { 300 };

    /// Set the measured watchdog interval in master ticks. Until configured
    /// the watchdog has no deadline (U-6481).
    #[must_use]
    pub fn with_watchdog(mut self, period: core::num::NonZeroU64) -> Self {
        self.hw.config.watchdog = Some(period.get());
        self.hw.kick();
        self
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.hw.pins.inputs = inputs;
    }
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.hw.clock.tick
    }
    #[must_use]
    pub const fn cpu(&self) -> &Tms34010 {
        &self.cpu
    }
    /// Row-major 400 × 254 little-endian RGB555.
    #[must_use]
    pub fn framebuffer(&self) -> &[u8] {
        self.hw.video.frame.bytes()
    }
    #[must_use]
    pub fn cmos(&self) -> &[u8] {
        self.hw.cmos.bytes()
    }
    pub fn load_cmos(&mut self, data: &[u8]) -> bool {
        data.len() == self.hw.cmos.len() && self.hw.cmos.write(0, data)
    }
    /// External bus access, including read side effects.
    pub fn read(&mut self, bit_addr: u32) -> u16 {
        self.hw.read(bit_addr & !15)
    }
    pub fn write_byte(&mut self, bit_addr: u32, value: u8) {
        let shift = bit_addr & 8;
        self.hw
            .write_masked(bit_addr & !15, u16::from(value) << shift, 255 << shift);
        self.cpu.set_int1(self.hw.video.dma.irq);
        self.hw.clock.mix.hold(self.hw.sound.level());
    }
    pub fn write(&mut self, bit_addr: u32, value: u16) {
        self.hw.write(bit_addr & !15, value);
        self.cpu.set_int1(self.hw.video.dma.irq);
        self.hw.clock.mix.hold(self.hw.sound.level());
    }

    /// Reset the logic while retaining memory, cabinet pins and clock phase.
    pub fn reset(&mut self) {
        self.cpu.reset();
        self.hw.reset();
    }

    /// Advance to an exclusive cut. Changes on that edge belong to the next call.
    pub fn run_until(&mut self, end: u64, output: impl FnMut([i16; 2])) {
        self.run_with_pcm(end, output, |_| {});
    }
    /// Also deliver each native mono DCS DAC word before resampling.
    pub fn run_with_pcm(
        &mut self,
        end: u64,
        mut output: impl FnMut([i16; 2]),
        mut native: impl FnMut(i16),
    ) {
        let h = &mut self.hw;
        if end <= h.clock.tick {
            return;
        }
        loop {
            let at = h
                .clock
                .gsp
                .min(h.clock.video)
                .min(h.clock.sound)
                .min(if M == WOLF { h.clock.pic } else { u64::MAX })
                .min(h.clock.mix.deadline(AUDIO_PERIOD))
                .min(h.video.dma.deadline())
                .min(h.clock.watchdog.unwrap_or(u64::MAX));
            if at >= end {
                break;
            }
            h.clock.tick = at;
            h.clock.mix.advance(at);
            if h.clock.watchdog == Some(at) {
                self.cpu.reset();
                h.reset();
            }
            if h.clock.mix.deadline(AUDIO_PERIOD) == at {
                output(h.clock.mix.close(AUDIO_PERIOD).1);
            }
            if h.video.dma.deadline() == at {
                h.video.blit(M == Y);
            }
            if h.clock.video == at {
                self.cpu.advance_hcount(1);
                if self.cpu.io_reg(IoReg::Hcount) == 0 {
                    h.video.scan(&self.cpu, M == Y, h.pins.control);
                }
                h.clock.video = at.saturating_add(Self::VCLK);
            }
            if h.clock.sound == at {
                h.clock.sound = at.saturating_add(h.sound.step(at, &mut native));
            }
            if let Some(pic) = &mut h.pic {
                if h.clock.pic == at {
                    h.clock.pic = at.saturating_add(u64::from(pic.step(&mut h.pins)) * 1200);
                }
            }
            self.cpu.set_int1(h.video.dma.irq);
            if h.clock.gsp == at {
                let start = self.cpu.cycles();
                self.cpu.step(h);
                let cycles = self.cpu.cycles().wrapping_sub(start).max(1);
                h.clock.gsp = at.saturating_add(cycles * if M == Y { 200 } else { 192 });
                self.cpu.set_int1(h.video.dma.irq);
            }
            h.clock.mix.hold(h.sound.level());
        }
        h.clock.mix.advance(end);
        h.clock.tick = end;
    }
}
