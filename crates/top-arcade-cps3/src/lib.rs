// SPDX-License-Identifier: MPL-2.0
//! Capcom CP System III — DL-3229 cartridge and motherboard.
//!
//! # Used in
//! Cabinets with supplied flash, and with a CD-ROM drive that installs it
//! (`disc.rs`). The machine supplies validated chips, cabinet contacts and
//! the key of the security cartridge (`cartridge.rs`).
//!
//! # Overview
//! The SH-2 runs at 25 MHz on a 175 MHz Arcade grid. The separate video
//! crystal clocks the beam and PCM divider. The CPU owns the cache, timer,
//! interrupt filter and DMAC. This board arbitrates the physical pins.
//!
//! # Register / port map
//! ```text
//! 00000000 boot R    02000000 work RW     03000000 FRAM RW
//! 04000000 list RW   04080000 colours RW  040C0000 PPU RW
//! 040E0000 PCM RW    04100000 tile RW     04200000 SIMM aperture RW
//! 05000000 inputs R  05000008 meters W    05001000 EEPROM RW
//! 05040000 SS RW     05050000 SS regs W   05100000/05110000 IRQ clear W
//! 05140000 SCSI RW
//! 06000000 program SIMM 1 RW              06800000 program SIMM 2 RW
//! ```
//!
//! # Behaviour and quirks
//! 1. A cut at t leaves starts at t pending. At a shared edge completed
//!    flash operations precede bus strobes, watchdog, DMAC, video DMA and
//!    CPU starts. A crystal transition in [t,t+1) is delivered in that
//!    interval. This is a deterministic tie convention (model, \[2]).
//! 2. Level 12 is raised by vertical blank. Character and palette completion
//!    share level 10. Only the matching acknowledge port clears a latch.
//!    A raster edge alone has no documented programmable IRQ (single-source \[1]).
//! 3. The four maps and SS have separate controls. The 64K base palette
//!    and its upper bank share one 17-bit index space (single-source \[1]).
//! 4. The board supplies widths, waits, flash latencies and DMA service
//!    periods explicitly. No Sega bus timing is inherited.
//!    Between line starts, PCM strobes and output samples the loop visits
//!    only CPU edges. The result is that of a visit to every tick.
//! 5. The diagnostic cabinet pulses SH-2 reset on the next CPU edge.
//!    Flash, contacts, display and sound keep their clocks and contents.
//!    The pending pin is saved before the CPU samples it (model, U-5681).
//!
//! # Fast path
//! `set_balanced` turns on the Proved paths of the SH-2: instructions
//! decoded per cache line, register work drained between two pins, and a
//! cached interrupt horizon. They replace the decode of each fetched word and
//! the stage machine at every clock. The guards are in the core: a line is
//! decoded for its own address and mask, and anything that leaves the
//! processor returns to the stage machine. Events, state and the identity are
//! the same with the switch on or off. It is off after a mount and is no state.
//!
//! # Known unknowns
//! U-5680/5681 cover the SCU variant and bus pins. U-5682/5683/5685
//! cover cartridge and storage. U-5690–5695 cover display and IRQ edges.
//! U-5684 covers the drive, U-5700/5701 cover PCM and U-5710 covers cabinet revisions.
//!
//! # References
//! - \[1] `docs/research/cps3/README.md:39–175,322–520`, including the
//!   survey at MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:141–223,507–552,2130–2177,2473–2512.
//! - \[2] `docs/research/cps3/plan.md:65–148`, grid and state paths.
//! - \[3] `crates/top-sh7604/src/lib.rs:13–102`, SH7604 reference contract.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod bus;
mod cartridge;
mod disc;
mod flash;
mod input;
mod state;
mod video;

pub use bus::{Port, Timing};
pub use cartridge::{AccessClass, Cartridge, Mode};
pub use disc::DiscScalars;
pub use flash::{CHIP_BYTES, Chip, SaveImage};
pub use input::Inputs;
pub use state::{Config, Scalars};
pub use video::{HEIGHT, WIDE_WIDTH, WIDTH};

use alloc::{boxed::Box, vec::Vec};
use top_bus::{CycleKind, Size};
use top_disc::{CdMedia, MediaFault};
use top_sh7604::{FetchMask, Sh7604};
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError, Xxh64};
use top_time::SH2_TICKS;

pub const GRID_HZ: u32 = 175_000_000;
pub const CRYSTAL_HZ: u32 = 42_954_545;
pub const BOOT_BYTES: usize = 512 * 1024;
const CLOCK: u64 = SH2_TICKS as u64;
pub const HORIZON: u64 = u64::MAX / audio::SCALE - 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnsupportedCartridge,
    BootSize,
    InvalidChip,
    DuplicateChip,
    InvalidTiming,
    WrongBase,
    InvalidSave,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Strobe {
        master: u8,
        kind: CycleKind,
        address: u32,
        size: Size,
        data: u32,
    },
    Raster(u16),
    VBlank,
    Irq(u8),
    DmaComplete(video::Transfer),
    /// Unknown character operation. The list stopped before writing a pen.
    UnsupportedCharacterCommand(u8),
    /// Signed products before gain normalization and saturation.
    Pcm([i32; 2]),
    Audio([i16; 2]),
}
pub use video::Transfer;

pub struct Board {
    config: Config,
    regs: state::Registers,
    cartridge: Cartridge,
    boot: Box<[u8]>,
    cpu: Sh7604,
    /// Host choice, never saved.
    balanced: bool,
    work: MemBlock,
    video: video::Video,
    audio: audio::Audio,
    flash: flash::Storage,
    disc: Option<disc::Disc>,
}

fn block(path: u8, key: u8, class: MemClass, len: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [path, 0, 0, 0],
            key,
        },
        class,
        len,
    )
}

impl Board {
    /// Mount immutable boot flash and packed physical SIMMs. The device
    /// profile binds its externally supplied key and read function.
    ///
    /// # Errors
    /// Rejects missing cartridge support, malformed chip images or invalid timings.
    pub fn new(
        boot: Box<[u8]>,
        chips: Vec<Chip>,
        cartridge: Option<Cartridge>,
        timing: Timing,
        fram: bool,
    ) -> Result<Self, Error> {
        let cartridge = cartridge.ok_or(Error::UnsupportedCartridge)?;
        if boot.len() != BOOT_BYTES {
            return Err(Error::BootSize);
        }
        if !timing.valid() {
            return Err(Error::InvalidTiming);
        }
        let flash = flash::Storage::new(chips, fram)?;
        let mut digest = Xxh64::new(0);
        digest.put(&boot);
        digest.put(&cartridge.profile);
        cartridge.key.put(&mut digest);
        timing.put(&mut digest);
        fram.put(&mut digest);
        flash.population.put(&mut digest);
        digest.put(flash.cells.bytes());
        let config = Config {
            identity: digest.finish(),
            population: flash.population,
            timing,
        };
        let mut cpu = Sh7604::new(state::CPU, [2, 0, 0, 0], state::POWER);
        cpu.set_fast_paths(false);
        cpu.set_fetch_mask(cartridge.fetch.map(|word| FetchMask {
            key: cartridge.key,
            word,
        }));
        Ok(Self {
            regs: state::Registers::power(config.identity),
            config,
            cartridge,
            boot,
            cpu,
            balanced: false,
            work: block(1, 1, MemClass::Volatile, BOOT_BYTES),
            video: video::Video::new(),
            audio: audio::Audio::new(),
            flash,
            disc: None,
        })
    }

    /// Connects the CD-ROM drive, with its disc in it. The identity of the
    /// board stays the same: the machine identifies the disc.
    #[must_use]
    pub fn with_disc(mut self, media: CdMedia) -> Self {
        self.disc = Some(disc::Disc::new(media, self.tick()));
        self
    }

    /// State of the SCSI controller and the drive, which is no part of
    /// [`Scalars`]. `None` without a drive.
    #[must_use]
    pub fn disc_scalars(&self) -> Option<DiscScalars> {
        self.disc.as_ref().map(disc::Disc::scalars)
    }

    /// Takes the state of the controller and the drive back. Call it after
    /// the scalars of the board have been loaded.
    ///
    /// # Errors
    /// Refuses values out of reach, and any on a board without a drive.
    pub fn load_disc(&mut self, state: &DiscScalars) -> Result<(), StateError> {
        let at = self.tick();
        let disc = self.disc.as_mut().ok_or(StateError::Identity)?;
        disc.load(state, at)
    }

    /// Why the host could not read the disc. The drive stands still until a
    /// state is loaded.
    #[must_use]
    pub fn media_fault(&self) -> Option<&MediaFault> {
        self.disc.as_ref()?.fault.as_ref()
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.regs.inputs
    }

    pub fn reset(&mut self) {
        self.regs.reset_edge = self.tick() + 1;
    }

    #[must_use]
    pub fn cpu(&self) -> &Sh7604 {
        &self.cpu
    }

    /// The Proved paths of the processor are on.
    #[must_use]
    pub const fn balanced(&self) -> bool {
        self.balanced
    }

    /// Turn the Proved paths on or off at any cut. The guest cannot tell.
    pub fn set_balanced(&mut self, on: bool) {
        self.balanced = on;
        self.cpu.set_fast_paths(on);
    }

    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.work.bytes()
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        &self.video.frame.bytes()[..self.width() * HEIGHT * 3]
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        if self.video.regs.wide {
            WIDE_WIDTH
        } else {
            WIDTH
        }
    }

    fn set_irq(&mut self, mask: u8, emit: &mut impl FnMut(u64, Event)) {
        let before = self.regs.level();
        self.regs.irqs = mask;
        let level = self.regs.level();
        if before != level {
            self.regs.irl_since = self.tick();
            self.regs.irl_id = self.regs.irl_id.wrapping_add(1);
            emit(self.tick(), Event::Irq(level));
        }
    }

    /// Process ticks in [current, target), up to the representable audio horizon.
    pub fn advance(&mut self, ticks: u64, emit: impl FnMut(u64, Event)) {
        self.run(ticks, false, emit);
        self.settle_disc();
    }

    /// End the interval early just after a vertical blank edge so the
    /// caller can publish the complete raster before the next field.
    #[must_use]
    pub fn advance_to_blank(&mut self, ticks: u64, emit: impl FnMut(u64, Event)) -> bool {
        let blank = self.run(ticks, true, emit);
        self.settle_disc();
        blank
    }

    fn settle_disc(&mut self) {
        let at = self.tick();
        if let Some(disc) = &mut self.disc {
            disc.run_to(at);
        }
    }

    fn run(&mut self, ticks: u64, stop_at_blank: bool, mut emit: impl FnMut(u64, Event)) -> bool {
        let target = self.tick().saturating_add(ticks).min(HORIZON);
        let mut blank = false;
        self.video.begin();
        while self.regs.tick < target && !blank {
            let event = self.next_event();
            self.coast(event.min(target), &mut emit);
            if event < target {
                blank = self.step(&mut emit) && stop_at_blank;
            }
        }
        self.video.draw();
        self.audio.settle(self.regs.tick);
        blank
    }

    /// First tick from now on with a line start, a PCM strobe or the end
    /// of an output sample. Bus activity cannot move any of them.
    fn next_event(&self) -> u64 {
        let periods = self.video.line_left().min(self.audio.strobe_left());
        let grid = u64::from(periods) * u64::from(GRID_HZ) - u64::from(self.regs.phase);
        (self.regs.tick + grid / u64::from(CRYSTAL_HZ)).min(self.audio.next_output())
    }

    /// Process the CPU edges before `until`. Between events a crystal
    /// period only moves the beam and the PCM divider. The last edge is
    /// always visited, so a cut finds every clock up to date.
    fn coast(&mut self, until: u64, emit: &mut impl FnMut(u64, Event)) {
        let last = until.saturating_sub(1) / CLOCK * CLOCK;
        while self.regs.tick < until {
            let at = self.regs.tick;
            let next = if at % CLOCK == 0 {
                self.bus_edge(last, emit)
            } else {
                at.next_multiple_of(CLOCK)
            }
            .min(until);
            let phase = u64::from(self.regs.phase) + (next - at) * u64::from(CRYSTAL_HZ);
            let periods = (phase - 1) / u64::from(GRID_HZ);
            // The rest is in 1..=GRID_HZ. No line ends before the event.
            self.regs.phase = u32::try_from(phase - periods * u64::from(GRID_HZ)).unwrap_or(1);
            self.video.coast(u32::try_from(periods).unwrap_or(0));
            self.audio.coast(periods);
            self.regs.tick = next;
        }
    }

    /// Process one tick in full.
    fn step(&mut self, emit: &mut impl FnMut(u64, Event)) -> bool {
        let at = self.tick();
        let mut blank = false;
        if at % CLOCK == 0 {
            self.bus_edge(at, emit);
        }
        self.regs.phase += CRYSTAL_HZ;
        if self.regs.phase > GRID_HZ {
            self.regs.phase -= GRID_HZ;
            blank = self.video.crystal(at, emit);
            if blank {
                self.set_irq(self.regs.irqs | 2, emit);
            }
            self.audio.clock(at, &self.flash, emit);
        }
        self.audio.project(at, emit);
        self.regs.tick += 1;
        blank
    }
}

#[cfg(test)]
mod tests;
