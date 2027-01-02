// SPDX-License-Identifier: MPL-2.0
//! Sega System 32 (837-7428, NEC `µPD70616` and Sega 315-5296).
//!
//! ## Used in
//! Single-screen JAMMA, four-player and serial driving cabinets.
//!
//! ## Overview
//! The 32,215,900 Hz oscillator drives V60 at /2 and Z80 and two
//! YM3438s at /4. A separate 50 MHz source supplies the PCM divider
//! and second interrupt timer. Output is a 416 × 224 maximum RGB
//! surface and 48 kHz stereo. Single-source \[1].
//!
//! ## Register / port map
//! ```text
//! 000000-1fffff program      200000-20ffff work
//! 300000-31ffff layers       400000-41ffff objects
//! 500000-50000f list ports   600000-60ffff colour
//! 610000-61007f mixer        700000-701fff dual port
//! c00000-c0001f I/O          c00050/60     expansion
//! d00000-d0000f IRQ          f00000-ffffff low ROM alias
//! ```
//!
//! ## Behaviour and quirks
//! 1. Reset fetches the last 16 bytes of the first MiB. Byte enables
//!    apply to each physical lane, including even-only ports \[1].
//! 2. D00000..04 hold five vectors, 05 is storage, 06 inhibits sources,
//!    07 preserves pending ones, 08..0B reload two 12-bit timers and
//!    0C..0F signal the sound board. Lowest eligible source wins until
//!    explicitly cleared. Zero reload leaves a running timer alone.
//!    Single-source \[2], preferred over the older selector model.
//! 3. A V60 edge offers one chip strobe. The rational beam has 416
//!    positions on each of 262 lines, with blank starting at line 224.
//!    Coincident device edges precede V60 then Z80. These are model
//!    boundaries under \[3]. No measured bus latency is implied.
//!
//! ## Known unknowns
//! - U-5720 covers floating reads, D80000 and retention. Unassigned
//!   reads stay high and are observable on the bus.
//! - U-5721 covers CPU timing, timer readback and horizontal blanking.
//! - U-5751 covers link boards, absent from these profiles.
//!
//! ## References
//! - \[1] docs/research/system32/README.md:35-153, MAME contributors
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/sega/segas32.cpp:19-88,1144-1189,2233-2294.
//! - \[2] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/segas32.cpp:632-639,663-812,1162-1208.
//! - \[3] docs/research/system32/plan.md:108-146,
//!   crates/top-v60/src/lib.rs:10-15,37-43.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod bus;
mod clock;
mod io;
pub mod multi;
mod play;
mod state;
mod video;
mod watch;

use alloc::boxed::Box;
use audio::Sound;
use clock::{Clock, Lag};
use io::Io;
use top_bus::CycleKind;
use top_state::MemBlock;
use top_v60::{Cycle, V60, Variant};
use top_z80::Z80;
use video::Video;

pub use io::{Inputs, Outputs};
pub use state::{Config, Registers, Scalars};
pub use top_eeprom_93c46::Timing as EepromTiming;
pub use video::{HEIGHT, WIDTH};

pub const MASTER_HZ: u32 = 32_215_900;
pub const AUDIO_HZ: u32 = 48_000;
pub const DOT_HZ: u32 = 416 * 262 * 60;
const CPU: Variant = Variant::Upd70616;

/// The daughterboard selects physical pins independently of program bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cabinet {
    Standard,
    Driving,
    FourPlayer,
    FourCoin,
}

/// Fully assembled buses in ascending byte address order. Sprite fetches
/// take the high nibble of the first byte first.
pub struct Regions {
    pub program: Box<[u8]>,
    pub audio: Box<[u8]>,
    pub tiles: Box<[u8]>,
    pub sprites: Box<[u8]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Program,
    Audio,
    Tiles,
    Sprites,
}

impl Regions {
    fn hashes(&self) -> Result<[u64; 4], RegionError> {
        if self.program.len() != 0x20_0000 {
            return Err(RegionError::Program);
        }
        if self.audio.len() != 0x40_0000 {
            return Err(RegionError::Audio);
        }
        if !(0x100..=0x40_0000).contains(&self.tiles.len()) || self.tiles.len() % 128 != 0 {
            return Err(RegionError::Tiles);
        }
        if !(0x40_0000..=0x100_0000).contains(&self.sprites.len())
            || self.sprites.len() % 0x40_0000 != 0
        {
            return Err(RegionError::Sprites);
        }
        Ok([&self.program, &self.audio, &self.tiles, &self.sprites]
            .map(|data| top_state::xxh64(0, data)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Main(Cycle, u32),
    Sound(CycleKind, u16, u8),
    VBlank { width: u16 },
    FrameStart,
    Timer(u8),
    Objects { exhausted: bool },
    Fm(u8, [i16; 2]),
    Pcm([i16; 2]),
    Stereo([i16; 2]),
    Unsupported { opcode: u8, format: u8 },
}

pub struct Board {
    main: V60,
    z80: Z80,
    hw: Hardware,
}

struct Hardware {
    config: Config,
    cabinet: Cabinet,
    rom: Regions,
    clock: Clock,
    irq: [u8; 12],
    work: MemBlock,
    shared: MemBlock,
    io: Io,
    video: Video,
    sound: Sound,
    /// The lag of `play.rs`, none at a public cut and never saved.
    lag: Lag,
    /// Look for the waiting loops of the sound CPU. Never saved.
    waits: bool,
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.hw.clock.tick
    }

    #[must_use]
    pub fn registers(&self) -> &top_v60::Registers {
        self.main.registers()
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.hw.video.frame.bytes()
    }

    #[must_use]
    pub fn visible_width(&self) -> u16 {
        self.hw.video.width()
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.hw.io.pins.inputs = inputs;
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.hw.io.pins.inputs
    }

    #[must_use]
    pub fn outputs(&self) -> Outputs {
        self.hw.io.outputs()
    }

    /// Big-endian 93C46 array. The serial shift state is separate.
    #[must_use]
    pub fn eeprom(&self) -> &[u8] {
        self.hw.io.memory.bytes()
    }

    /// Supply the cabinet's persisted array or initial factory image.
    pub fn seed_eeprom(&mut self, bytes: &[u8; 128]) {
        self.hw.io.seed(bytes);
    }

    /// Advance crystal ticks. Observers see each event at the first public
    /// cut at or after its edge, in sub-tick order.
    ///
    /// This is the model: every device at every tick, every dot as the beam
    /// passes it and every strobe in order. [`Self::play`] leaves the same
    /// state, picture and sound.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event)) {
        let end = self.tick().saturating_add(ticks);
        self.hw.catch_up();
        while self.tick() < end {
            self.hw.clock.tick += 1;
            let tick = self.tick();
            let mut output = |event| emit(tick, event);
            self.hw.io.memory.advance(tick);
            self.hw.devices::<true, true>(tick, &mut output);
            if tick % 2 == 0 {
                self.hw.main_edge(&mut self.main, &mut (), &mut output);
            }
            if tick % 4 == 0 {
                self.hw.sound_edge(&mut self.z80, tick / 4 - 1, &mut output);
            }
        }
    }

    /// The cuts of the waiting loops are on.
    #[must_use]
    pub const fn balanced(&self) -> bool {
        self.hw.waits
    }

    /// Turn the cuts of the waiting loops in [`Self::play`] on or off at any
    /// cut. They are off at first. The guest cannot tell, and the choice is
    /// never saved.
    pub fn set_balanced(&mut self, on: bool) {
        self.main.find_turns(on);
        self.hw.waits = on;
    }

    /// Advance crystal ticks and give only the output samples. See `play.rs`.
    pub fn play(&mut self, ticks: u64, emit: impl FnMut(u64, [i16; 2])) {
        play::run(self, ticks, emit);
    }
}

#[cfg(test)]
mod tests;
