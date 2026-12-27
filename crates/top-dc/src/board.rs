// SPDX-License-Identifier: MPL-2.0
//! # The board: every chip on the processor's bus
//!
//! ## Overview
//!
//! [`Board`] holds the state of all chips except the processor. The memories
//! stay with the owner, who lends them as [`Memories`]: blocks that keep track
//! of their changes for saved states. The board has no
//! clock of its own; the owner calls:
//!
//! 1. the accesses of the processor (`access.rs`), by physical address;
//! 2. [`Board::raster`], [`Board::render`] and [`Board::sample`] when time
//!    passes for the video output, the renderer and the sound chip;
//! 3. one step at a time of the DMA channels (`dma.rs`);
//! 4. [`Board::with_drive`] when a wait of the disc drive is over.
//!
//! After an access the owner looks at [`Board::take_requests`]: some register
//! writes need more than the board has. The interrupts for the processor are
//! in [`Board::irq`].
//!
//! ## Behaviour and quirks
//!
//! 1. An interrupt can start a DMA channel, and the two edges of vertical
//!    blanking reach the Maple host. That happens each time a source raises
//!    its interrupt, also when the status bit is still set from before.
//!    Official \[1] §2.6.6, §5.1.6 for the triggers; the repeat is a choice.
//! 2. The external interrupts are levels: the drive clears its line when the
//!    program reads the status register, the sound chip when the program
//!    writes the reset register. Official \[1] §8.5.2. As a trigger for DMA
//!    the rising edge counts (choice).
//! 3. Holding the tile accelerator in reset (`SOFTRESET` bit 0) drops its
//!    list and the converter's input. It then needs a new list, as after
//!    power on. Inferred.
//! 4. A system reset puts every chip back and leaves the memories, the
//!    real-time clock and the time alone. Inferred from \[1], which says that
//!    the reset covers the external devices.
//! 5. Only the Maple port that owns the light-gun line can pulse Holly's
//!    raster latch. The grant survives the end of the DMA table. See
//!    `top_holly::spg`, quirk 9 (official \[1] §§5.1.1, 8.4.2, high confidence).
//!
//! References are those of the crate header.

mod access;
mod dma;

use top_aica::Clock;
use top_gdrom::GdRom;
use top_holly::bus_dma::{self, BusDma};
use top_holly::control::Control;
use top_holly::core_regs::CoreRegs;
use top_holly::maple::MapleHost;
use top_holly::render::{Duration, RenderControl};
use top_holly::sb::{Interrupts, external, normal};
use top_holly::spg::Spg;
use top_holly::ta_bin::TileAccelerator;
use top_holly::ta_dma::TaDma;
use top_holly::yuv::YuvConverter;
use top_state::{MemBlock, Pod};

use crate::flash::Flash;
use crate::sound::Sound;
use crate::traffic::Traffic;

/// The memories of the board. Their sizes are in [`crate::map`]. A shorter
/// boot or flash ROM reads `FF` past its end, main and sound memory read 0.
/// The texture memory must have its full size.
pub struct Memories<'a> {
    pub boot: &'a [u8],
    pub flash: &'a mut MemBlock,
    pub main: &'a mut MemBlock,
    pub texture: &'a mut MemBlock,
    pub sound: &'a mut MemBlock,
}

/// What a register write asks of the owner.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requests {
    /// `STARTRENDER` was written: call [`Board::start_render`].
    pub render: bool,
    /// The program resets the console: call [`Board::reset`].
    pub reset: bool,
}

/// The unit that the drive channel puts together, because a sector need not
/// be a multiple of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct DriveUnit {
    #[id(1)]
    pub(crate) bytes: [u8; bus_dma::UNIT as usize],
    #[id(2)]
    #[range(0..32)]
    pub(crate) fill: u32,
}

impl DriveUnit {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            bytes: [0; bus_dma::UNIT as usize],
            fill: 0,
        }
    }
}

impl Default for DriveUnit {
    fn default() -> Self {
        Self::blank()
    }
}

/// The chips. The parts are open for viewers and for saved states. After a
/// direct change that can move an interrupt line, call
/// [`Board::update_lines`].
#[derive(Debug)]
pub struct Board {
    /// Time in nanoseconds since power on. The owner sets it; the flash ROM
    /// needs it.
    pub now: u64,
    pub core: CoreRegs,
    pub irq: Interrupts,
    pub control: Control,
    pub spg: Spg,
    pub render: RenderControl,
    pub ta: TileAccelerator,
    pub yuv: YuvConverter,
    pub ta_dma: TaDma,
    pub bus_dma: BusDma,
    pub maple: MapleHost,
    pub sound: Sound,
    pub clock: Clock,
    pub flash: Flash,
    pub drive: GdRom,
    pub drive_unit: DriveUnit,
    /// Optional debugger output. Guest reset leaves the owner's journal alone.
    pub traffic: Traffic,
    requests: Requests,
}

impl Board {
    /// The board after power on, with `drive` in the same state.
    #[must_use]
    pub fn power_on(drive: GdRom) -> Self {
        Self {
            now: 0,
            core: CoreRegs::power_on(),
            irq: Interrupts::default(),
            control: Control::default(),
            spg: Spg::default(),
            render: RenderControl::default(),
            ta: TileAccelerator::new(),
            yuv: YuvConverter::default(),
            ta_dma: TaDma::default(),
            bus_dma: BusDma::default(),
            maple: MapleHost::default(),
            sound: Sound::RESET,
            clock: Clock::default(),
            flash: Flash::default(),
            drive,
            drive_unit: DriveUnit::default(),
            traffic: Traffic::default(),
            requests: Requests::default(),
        }
    }

    /// A system reset (quirk 4). `drive` is a drive at power on.
    pub fn reset(&mut self, drive: GdRom) {
        *self = Self {
            now: self.now,
            clock: self.clock,
            traffic: core::mem::take(&mut self.traffic),
            ..Self::power_on(drive)
        };
    }

    /// The requests since the last call.
    pub const fn take_requests(&mut self) -> Requests {
        core::mem::replace(
            &mut self.requests,
            Requests {
                render: false,
                reset: false,
            },
        )
    }

    /// Starts the render that was requested. When it returns true, the owner
    /// takes the [`crate::graphics::snapshot`] now.
    pub fn start_render(&mut self, duration: Duration) -> bool {
        self.with_irq(|board, irq| board.render.start(&board.core, duration, irq))
    }

    /// Lets `clocks` pass for the renderer, in the unit of its [`Duration`].
    pub fn render(&mut self, clocks: u32) {
        self.with_irq(|board, irq| board.render.advance(clocks, irq));
    }

    /// Moves the raster by `clocks` pixel clocks. A Maple transfer that the
    /// end of vertical blanking starts can then wait for its delay: the host
    /// is busy and not active.
    pub fn raster(&mut self, clocks: u32) {
        self.with_irq(|board, irq| board.spg.advance(&board.core, irq, clocks));
    }

    /// Delivers a light sensor pulse on Maple port 0 to 3 (quirk 5).
    /// Advance the raster to the pulse first. A button press alone sends
    /// no pulse.
    pub fn light_gun_pulse(&mut self, port: u8) {
        if self.maple.light_gun() == Some(port) {
            self.spg.latch_trigger(&mut self.core);
        }
    }

    /// Runs the sound chip and its processor for one output sample. `disc` is
    /// the sample of the drive, left and right; so is the result.
    pub fn sample(&mut self, disc: [i16; 2], memory: &mut Memories<'_>) -> [i16; 2] {
        let output = self.sound.sample_with_trace(
            disc,
            memory.sound,
            self.traffic.tick,
            &mut self.traffic.arm,
        );
        self.update_lines();
        output
    }

    /// Does something with the drive and passes its interrupt line on.
    pub fn with_drive<R>(&mut self, action: impl FnOnce(&mut GdRom) -> R) -> R {
        let result = action(&mut self.drive);
        self.update_lines();
        result
    }

    /// Passes the lines of the drive and of the sound chip on (quirk 2).
    pub fn update_lines(&mut self) {
        self.raise(Interrupts::default());
    }

    /// Runs an action that can raise interrupts.
    fn with_irq<R>(&mut self, action: impl FnOnce(&mut Self, &mut Interrupts) -> R) -> R {
        let mut raised = Interrupts::default();
        let result = action(self, &mut raised);
        self.raise(raised);
        result
    }

    /// Notes interrupts and does what they start (quirk 1).
    fn raise(&mut self, mut raised: Interrupts) {
        loop {
            let mut lines = 0;
            for (bit, level) in [
                (external::GD_ROM, self.drive.interrupt()),
                (external::AICA, self.sound.chip().common.main_interrupt()),
            ] {
                if level && !self.irq.external(bit) {
                    lines |= 1 << bit;
                }
                self.irq.set_external(bit, level);
            }
            let sources = self.irq.raise_from(&raised);
            if sources == 0 && lines == 0 {
                return;
            }
            raised = Interrupts::default();
            if sources & (1 << normal::VBLANK_IN) != 0 {
                self.maple.vblank_in(&mut raised);
            }
            if sources & (1 << normal::VBLANK_OUT) != 0 {
                self.maple.vblank_out(&mut raised);
            }
            self.bus_dma.interrupted([sources, lines], &mut raised);
        }
    }
}
