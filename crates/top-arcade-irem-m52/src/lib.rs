// SPDX-License-Identifier: MPL-2.0
//! # Irem M52 and related arcade boards
//!
//! ## Used in
//!
//! Moon Patrol, Alpha One, 10-Yard Fight, Traverse USA, Shot Rider and Tropical
//! Angel. The research note and the plan are in `docs/research/irem-m52/`.
//!
//! ## Overview
//!
//! A Z80 at 3.072 MHz runs the game and sends commands to the sound board
//! ([`sound`]), which has its own crystal. In Shot Rider the Z80 has 6 MHz. One
//! tick here is one pixel, at 6.144 MHz. A frame is 384 × 282 ticks, or
//! 8000/141 Hz. Single-source \[1].
//!
//! ## Register / port map
//!
//! `map.rs` has the common part. Each video board has its own: see `m52.rs`,
//! `m57.rs`, `m58.rs` and `travrusa.rs`.
//!
//! ## Behaviour and quirks
//!
//! 1. **Interrupt.** Vertical blanking asserts INT, and the acknowledge cycle
//!    releases it. A program that masks interrupts for a whole frame sees one
//!    request, not two. Traverse USA and Shot Rider hold INT for the whole
//!    blanking time instead. Single-source \[1].
//! 2. **Lines.** The model composes a line once, when its last tick ends, from
//!    the registers and memory of that moment. The games of this family split
//!    the screen between lines, never inside one. Model choice.
//! 3. **Sound time.** The cycle count of the sound board is a function of the
//!    tick: ⌊tick × 715 909 / 4 915 200⌋. The board catches up when a command
//!    arrives, at vertical blanking and at the end of a slice. So the result
//!    does not depend on how the caller splits the time. Derived from the two
//!    crystals, 18.432 and 3.579545 MHz.
//! 4. **Ties.** At the same tick the picture comes first, then the CPU.
//!    Model choice.
//! 5. **Shot Rider clock.** The clock count of the Z80 is ⌈tick × 125 / 128⌉,
//!    for the same reason as the sound time.
//!
//! ## Known unknowns
//!
//! - [U-6580](../../../docs/unknowns/U-6580-irem-m52-clock-reset.md) — clock phases and the
//!   reset circuit.
//! - [U-6581](../../../docs/unknowns/U-6581-shot-rider-cpu-clock.md) — the clock of Shot Rider.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/mame/irem/m52.cpp:929-965`, `m57.cpp:533-558`,
//!   `m58.cpp:548-571`, `travrusa.cpp:700-750`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod bus;
mod colour;
mod m52;
mod m57;
mod m58;
mod map;
pub mod sound;
mod state;
mod travrusa;

#[cfg(test)]
mod alpha_tests;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod m57_tests;
#[cfg(test)]
mod m58_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod travrusa_tests;

use alloc::boxed::Box;

pub use state::{Config, Latches, Scalars};
use top_state::MemBlock;
use top_z80::Z80;

use sound::SoundBoard;

pub const PIXEL_HZ: u32 = 6_144_000;
pub const LINE_TICKS: u64 = 384;
pub const FRAME_TICKS: u64 = LINE_TICKS * LINES;
const LINES: u64 = 282;
/// Cycles of the sound CPU for each tick: 3 579 545 / 4 over 6 144 000.
const SOUND_NUM: u128 = 715_909;
const SOUND_DEN: u128 = 4_915_200;

/// Video board fitted. The numbers are part of the saved configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Video {
    /// Moon Patrol.
    M52 = 0,
    /// 10-Yard Fight.
    M58 = 1,
    /// Traverse USA.
    Traverse = 2,
    /// Shot Rider on the boards of its maker.
    ShotRider = 3,
    /// Shot Rider on the hardware of Traverse USA.
    ShotRiderBootleg = 4,
    /// Tropical Angel.
    M57 = 5,
    /// Alpha One, on a changed M52.
    Alpha = 6,
}

/// The visible part of the field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
    /// First visible line. Vertical blanking starts after the last one.
    top: usize,
}

/// Bytes of program and of each RAM.
struct Memory {
    program: usize,
    work: usize,
    text: usize,
    sprites: usize,
}

impl Video {
    #[must_use]
    pub const fn screen(self) -> Screen {
        match self {
            Self::M52 => m52::SCREEN,
            Self::Alpha => m52::ALPHA_SCREEN,
            Self::M58 => m58::SCREEN,
            Self::M57 => m57::SCREEN,
            _ => travrusa::SCREEN,
        }
    }

    const fn memory(self) -> Memory {
        match self {
            Self::M52 => m52::MEMORY,
            Self::Alpha => m52::ALPHA_MEMORY,
            Self::M58 => m58::MEMORY,
            Self::M57 => m57::MEMORY,
            _ => travrusa::MEMORY,
        }
    }

    /// The sound board that comes with this video board.
    const fn sound(self) -> sound::Layout {
        match self {
            Self::M58 => sound::Layout::Large,
            _ => sound::Layout::Small,
        }
    }

    /// Whether INT stays low until the end of vertical blanking.
    const fn holds_interrupt(self) -> bool {
        !matches!(self, Self::M52 | Self::Alpha | Self::M57 | Self::M58)
    }

    /// Clocks of the Z80 for a number of pixels, as a fraction.
    const fn ratio(self) -> (u128, u128) {
        match self {
            Self::ShotRider => (125, 128),
            _ => (1, 2),
        }
    }

    /// Z80 clocks that start before a tick.
    fn clock(self, tick: u64) -> u64 {
        let (clocks, pixels) = self.ratio();
        u64::try_from((u128::from(tick) * clocks).div_ceil(pixels)).unwrap_or(u64::MAX)
    }

    /// The tick in which a Z80 clock starts.
    fn tick(self, clock: u64) -> u64 {
        let (clocks, pixels) = self.ratio();
        u64::try_from(u128::from(clock) * pixels / clocks).unwrap_or(u64::MAX)
    }
}

/// Contents of the sockets of a board.
pub struct Regions {
    /// M52: 16 KiB. Alpha One: 28 KiB. M58: 24 KiB. Others: 32 KiB.
    pub main: Box<[u8]>,
    /// The upper 32 KiB of the sound CPU.
    pub sound: Box<[u8]>,
    /// M52 and Alpha One: two planes of 4 KiB. Others: three planes of 8 KiB.
    pub text: Box<[u8]>,
    /// M52: two planes of 4 KiB. Alpha One: three planes of 4 KiB. M57 and
    /// M58: three planes of 16 KiB.
    /// Traverse USA: three planes of 8 KiB.
    pub sprites: Box<[u8]>,
    /// M52: mountains, hills and city, 4 KiB each. Alpha One: two images of
    /// 8 KiB. Others: empty.
    pub backgrounds: Box<[u8]>,
    /// M52: text colours (512), background colours (32), sprite colours (32)
    /// and sprite lookup table (256). Alpha One: the same.
    /// M58: field colours (low and high nibbles, 256 each), sprite colours
    /// (32), sprite lookup table (256) and panel colours (as the field).
    /// M57: sea colours (low and high nibbles, 256 each), sprite colours (32)
    /// and sprite lookup table (256).
    /// Traverse USA: road colours (512), sprite colours (32) and sprite lookup
    /// table (256).
    pub proms: Box<[u8]>,
}

/// The region with a wrong length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Main,
    Sound,
    Text,
    Sprites,
    Backgrounds,
    Proms,
}

/// Closed contacts of the three input ports, in the bit order of each port.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pub ports: [u8; 3],
}

/// What the Z80 can reach.
struct Hardware {
    video: Video,
    main: Box<[u8]>,
    dips: [u8; 2],
    /// Bits of the input ports that always read 0.
    tied: [u8; 3],
    regs: state::Registers,
    work: MemBlock,
    /// Cells of the text or of the field, and other memory of the same board.
    text: MemBlock,
    sprites: MemBlock,
}

/// Decoded graphics of the video board.
enum Art {
    M52(m52::Art),
    M57(m57::Art),
    M58(m58::Art),
    Travrusa(travrusa::Art),
}

pub struct Board {
    config: Config,
    hw: Hardware,
    cpu: Z80,
    sound: SoundBoard,
    sound_rom: Box<[u8]>,
    art: Art,
    frame: MemBlock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event<'a> {
    /// Packed RGB triples at the start of vertical blanking.
    Frame(&'a [u8]),
    Mono(i16),
}

/// Complete cycles of the sound CPU at a tick.
fn sound_cycles(tick: u64) -> u64 {
    u64::try_from(u128::from(tick) * SOUND_NUM / SOUND_DEN).unwrap_or(u64::MAX)
}

/// The tick that completes a cycle of the sound CPU.
fn sound_tick(cycle: u64) -> u64 {
    u64::try_from((u128::from(cycle) * SOUND_DEN).div_ceil(SOUND_NUM)).unwrap_or(u64::MAX)
}

/// Samples that a board has sent when it stands at a tick.
#[must_use]
pub fn samples(tick: u64) -> u64 {
    // 48 000 a second, and each waits for the end of its sound CPU cycle.
    let count = u128::from(sound_cycles(tick)) * 38_400 / SOUND_NUM;
    u64::try_from(count).unwrap_or(u64::MAX)
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.hw.regs.tick
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.frame.bytes()
    }

    #[must_use]
    pub const fn sound(&self) -> &SoundBoard {
        &self.sound
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.hw.regs.contacts = inputs.ports;
    }

    /// Wire bits of an input port to ground. This is part of the cabinet and
    /// not of the saved state.
    pub fn tie_low(&mut self, port: usize, bits: u8) {
        self.hw.tied[port] |= bits;
    }

    /// Advance by pixels. Events come in the order of their ticks.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event<'_>)) {
        let end = self.tick().saturating_add(ticks);
        while self.tick() < end {
            let next = ((self.tick() / LINE_TICKS + 1) * LINE_TICKS).min(end);
            self.run_cpu(next, &mut emit);
            self.hw.regs.tick = next;
            if next % LINE_TICKS == 0 {
                self.end_line(next, &mut emit);
            }
        }
        self.sync_sound(end, &mut emit);
    }

    fn end_line(&mut self, tick: u64, emit: &mut impl FnMut(u64, Event<'_>)) {
        // The number of the line that starts now, from 0.
        let line = usize::try_from(tick / LINE_TICKS % LINES).unwrap_or_default();
        let Screen { width, height, top } = self.hw.video.screen();
        if (top + 1..=top + height).contains(&line) {
            let at = (line - 1 - top) * width * 3;
            let fits = match &self.art {
                Art::M52(art) => {
                    let pixels = m52::compose(&self.hw, art, line - 1);
                    self.frame.write(at, pixels.as_flattened())
                }
                Art::M57(art) => {
                    let pixels = m57::compose(&self.hw, art, line - 1);
                    self.frame.write(at, pixels.as_flattened())
                }
                Art::M58(art) => {
                    let pixels = m58::compose(&self.hw, art, line - 1);
                    self.frame.write(at, pixels.as_flattened())
                }
                Art::Travrusa(art) => {
                    let pixels = travrusa::compose(&self.hw, art, line - 1);
                    self.frame.write(at, pixels.as_flattened())
                }
            };
            assert!(fits);
        }
        if line == top && self.hw.video.holds_interrupt() {
            self.hw.regs.irq = false;
        }
        if line == top + height {
            self.hw.regs.irq = true;
            self.sync_sound(tick, emit);
            emit(tick, Event::Frame(self.frame.bytes()));
        }
    }

    fn sync_sound(&mut self, tick: u64, emit: &mut impl FnMut(u64, Event<'_>)) {
        let cycles = sound_cycles(tick) - self.sound.cycles();
        let cycles = u32::try_from(cycles).expect("at most one frame");
        self.sound.run(&self.sound_rom, cycles, |cycle, sample| {
            emit(sound_tick(cycle), Event::Mono(sample));
        });
    }
}
