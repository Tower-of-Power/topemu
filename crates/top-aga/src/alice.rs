// SPDX-License-Identifier: MPL-2.0
//! Alice as one chip: her registers, and the parts of her in the order in
//! which a colour clock goes through them.
//!
//! The machine calls, in each colour clock:
//!
//! ```text
//! Alice::begin     the beam moves; what a new line or field starts
//! Dma::latch_line  once in a line, the requests of Paula
//! Alice::decide    who has the slot, from the state as it is now
//! Alice::plane, Alice::sprite, Alice::copper,
//! Dma::fetch_audio, Dma::disk_address
//!                  the address of a granted access; the machine moves the data
//! Alice::write     a register write of this slot
//! Blitter::clock   the Blitter's part of the slot
//! Alice::interrupts
//!                  her requests to Paula
//! ```
//!
//! No part calls another chip: words read for Lisa and register writes of the
//! Copper are returned.
//!
//! # Behaviour and quirks
//!
//! 1. The bit-plane sequencer sees `DDFSTRT` and `DDFSTOP` two colour clocks
//!    after the write and `BPLCON0` three. A write to `VPOSW` or `VHPOSW`
//!    reaches the counters after two. (Single source \[9], see
//!    [`crate::planes`] and [`crate::counter`].)
//! 2. The vertical window opens in the line of the start and closes in the line
//!    of the stop, and keeps its state in between. When both are the same line
//!    it closes. The last line of a field closes it too, except with `HARDDIS`
//!    or `VARBEAMEN`. A write to one of the registers compares the line again,
//!    in the next colour clock. (Official \[1] for start and stop; single source
//!    \[9] `custom.cpp:2281-2305, 9881-9900, 10462` for the rest.)
//! 3. `DIWHIGH` gives bits 10 to 8 of both lines. A write to `DIWSTRT` or
//!    `DIWSTOP` ends its effect: bit 8 of the start is then 0, and that of the
//!    stop the inverse of bit 7. (Official \[1]\[2].)
//! 4. A read of `VPOSR` or `VHPOSR` gives the counters one colour clock ahead,
//!    quirk 7 of [`crate::counter`].
//! 5. `BLTCON0L` writes the low byte of `BLTCON0`. (Official \[2].)
//! 6. The pin of the light pen is sampled in every colour clock, after the
//!    counters have moved. (Choice, `U-4982`.)
//! 7. The machine starts on line zero, already in vertical blank. Seed
//!    the strobe history accordingly so the line-one strobe cannot create
//!    a second start of blank. (Model initial condition, \[1] chapter 7
//!    for the line-zero request.)
//!
//! # Known unknowns
//!
//! - `U-4909`: the delays of quirks 1 and 4.
//! - `U-4982`: light-pen sampling at the edges of blank.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use top_state::pod_struct;

use crate::access::ProcessorAccess;
use crate::beam::{BeamRegisters, Slot, Standard, refresh_register};
use crate::blit::{ADDRESS_MASK, Blitter};
use crate::copper::{Compare, CopperState};
use crate::counter::{Counter, Edge, PAL, Totals};
use crate::dma::Dma;
use crate::interrupts::Interrupts;
use crate::late::{with_high, with_low};
use crate::light_pen::LightPen;
use crate::lisa::{LACE, plane_count};
use crate::planes::{self, HARDDIS, PlaneDma, VARBEAMEN};
use crate::regs::{Reg, Revision};
use crate::slot::{self, Allocator, BPLEN, CopperTurn, DMAEN, FetchMode, Owner, Pattern, Requests};
use crate::sprites::{Line, SpriteDma};

/// The highest bits of a set / clear register write.
const SET: u16 = 0x8000;
/// `DMACON`: the bits that can be written.
const DMACON_MASK: u16 = 0x07FF;
/// `FMODE`: the bits that exist. (Official \[2].)
const FMODE_MASK: u16 = 0xC00F;

/// The vertical part of the display window (quirks 2 and 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerticalWindow {
    /// `DIWSTRT`.
    pub start: u16,
    /// `DIWSTOP`.
    pub stop: u16,
    /// `DIWHIGH`.
    pub high: u16,
    /// `DIWHIGH` counts.
    pub extended: bool,
    /// The line is inside the window.
    pub open: bool,
    /// The registers have changed since the last comparison.
    pub changed: bool,
}

pod_struct!(VerticalWindow {
    1 => start: u16,
    2 => stop: u16,
    3 => high: u16,
    4 => extended: bool,
    5 => open: bool,
    6 => changed: bool,
});

impl VerticalWindow {
    /// The state after reset.
    pub const RESET: Self = Self {
        start: 0,
        stop: 0,
        high: 0,
        extended: false,
        open: false,
        changed: false,
    };
}

impl Default for VerticalWindow {
    fn default() -> Self {
        Self::RESET
    }
}

impl VerticalWindow {
    /// The first line of the window and the line after the last.
    #[must_use]
    pub const fn lines(&self) -> (u16, u16) {
        let (start, stop) = (self.start >> 8, self.stop >> 8);
        if self.extended {
            (start | ((self.high & 7) << 8), stop | (self.high & 0x0700))
        } else {
            (start, stop | ((!stop & 0x80) << 1))
        }
    }

    fn compare(&mut self, line: u16, closes: bool) {
        self.changed = false;
        let (start, stop) = self.lines();
        if line == stop || closes {
            self.open = false;
        } else if line == start {
            self.open = true;
        }
    }
}

/// A write to a beam counter that has not arrived (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BeamWrite {
    /// Colour clocks left, 0 for none.
    pub left: u8,
    /// `VPOSW`, not `VHPOSW`.
    pub vertical: bool,
    /// The value.
    pub value: u16,
}

pod_struct!(BeamWrite {
    1 => left: u8 => 0..3,
    2 => vertical: bool,
    3 => value: u16,
});

impl BeamWrite {
    /// The state after reset.
    pub const RESET: Self = Self {
        left: 0,
        vertical: false,
        value: 0,
    };

    /// Apply a pending write after the counters move (quirk 1).
    fn advance(&mut self, counter: &mut Counter) -> bool {
        if self.left == 0 {
            return false;
        }
        self.left -= 1;
        if self.left != 0 {
            return false;
        }
        if self.vertical {
            counter.write_vposw(self.value);
        } else {
            counter.write_vhposw(self.value);
        }
        true
    }
}

impl Default for BeamWrite {
    fn default() -> Self {
        Self::RESET
    }
}

/// The state of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Alice {
    /// The chipset revision, 2 for this chip. Other revisions are not modelled.
    pub revision: u8,
    /// The identification strap: an NTSC board.
    pub ntsc: bool,
    /// `DMACON`.
    pub dmacon: u16,
    /// `BEAMCON0` and the programmed positions.
    pub beam: BeamRegisters,
    /// `FMODE`.
    pub fmode: u16,
    /// `BPLCON0`, the newest first and the one the sequencer sees last.
    pub bplcon0: [u16; 4],
    /// `DDFSTRT`, in the same way.
    pub fetch_start: [u16; 3],
    /// `DDFSTOP`, in the same way.
    pub fetch_stop: [u16; 3],
    /// The vertical window.
    pub window: VerticalWindow,
    /// The beam counters.
    pub counter: Counter,
    /// The last write to them.
    pub beam_write: BeamWrite,
    /// The arbiter.
    pub allocator: Allocator,
    /// The transfer of the processor.
    pub access: ProcessorAccess,
    /// The Copper.
    pub copper: CopperState,
    /// Bit-plane DMA.
    pub planes: PlaneDma,
    /// Sprite DMA.
    pub sprites: SpriteDma,
    /// The Blitter.
    pub blitter: Blitter,
    /// Pointers and requests of sound and disk.
    pub dma: Dma,
    /// Interrupt sources.
    pub interrupts: Interrupts,
    /// The light pen.
    pub pen: LightPen,
}

pod_struct!(Alice {
    1 => revision: u8 => 2..3,
    2 => ntsc: bool,
    3 => dmacon: u16 => 0..0x0800,
    4 => beam: BeamRegisters,
    5 => fmode: u16,
    6 => bplcon0: [u16; 4],
    7 => fetch_start: [u16; 3],
    8 => fetch_stop: [u16; 3],
    9 => window: VerticalWindow,
    10 => counter: Counter,
    11 => beam_write: BeamWrite,
    12 => allocator: Allocator,
    13 => access: ProcessorAccess,
    14 => copper: CopperState,
    15 => planes: PlaneDma,
    16 => sprites: SpriteDma,
    17 => blitter: Blitter,
    18 => dma: Dma,
    19 => interrupts: Interrupts,
    20 => pen: LightPen,
});

/// The result of [`Alice::decide`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Decision {
    /// The slot.
    pub slot: Slot,
    /// Who has it.
    pub owner: Owner,
    /// The Blitter can advance, for [`Blitter::clock`].
    pub blitter: bool,
    /// What the slot is to the Copper, for [`Alice::copper`].
    pub copper: CopperTurn,
    /// The bit-plane access adds the modulo, for [`Alice::plane`].
    pub modulo: bool,
}

impl Alice {
    /// The chip after reset, at the start of a short field.
    #[must_use]
    pub fn new(standard: Standard) -> Self {
        let ntsc = standard == Standard::Ntsc;
        Self {
            revision: 2,
            ntsc,
            dmacon: 0,
            beam: BeamRegisters {
                beamcon0: if ntsc { 0 } else { PAL },
                ..BeamRegisters::RESET
            },
            fmode: 0,
            bplcon0: [0; 4],
            fetch_start: [0; 3],
            fetch_stop: [0; 3],
            window: VerticalWindow::default(),
            counter: Counter::default(),
            beam_write: BeamWrite::default(),
            allocator: Allocator::default(),
            access: ProcessorAccess::default(),
            copper: CopperState::cold(),
            planes: PlaneDma::default(),
            sprites: SpriteDma::default(),
            blitter: Blitter::default(),
            dma: Dma::RESET,
            interrupts: Interrupts::RESET,
            pen: LightPen::RESET,
        }
    }

    const fn standard(&self) -> Standard {
        if self.ntsc {
            Standard::Ntsc
        } else {
            Standard::Pal
        }
    }

    /// The totals the beam runs with.
    #[must_use]
    pub const fn totals(&self) -> Totals {
        self.beam.totals()
    }

    const fn line(&self) -> Line {
        Line {
            number: self.counter.line,
            blank: self.beam.blank(&self.counter),
        }
    }

    /// Beam positions at successive calls to [`Self::begin`] if there are no
    /// further writes. A write already in flight still takes effect.
    pub fn projected_beam(&self) -> impl Iterator<Item = (Counter, Edge)> {
        let totals = self.totals();
        let lace = self.bplcon0[0] & LACE != 0;
        let mut counter = self.counter;
        let mut write = self.beam_write;
        core::iter::from_fn(move || {
            let edge = counter.step(totals, lace);
            write.advance(&mut counter);
            Some((counter, edge))
        })
    }

    /// Moves the beam to the next colour clock. `pen_pin` is the level of the
    /// light-pen pin.
    pub fn begin(&mut self, pen_pin: bool) -> Edge {
        for stages in [&mut self.fetch_start, &mut self.fetch_stop] {
            stages.copy_within(..2, 1);
        }
        self.bplcon0.copy_within(..3, 1);

        let totals = self.totals();
        let edge = self.counter.step(totals, self.bplcon0[0] & LACE != 0);
        self.window.changed |= self.beam_write.advance(&mut self.counter);
        if edge.vertical || self.window.changed {
            let last = totals.last_line(self.counter.long_field);
            let closes =
                self.counter.line == last && self.beam.beamcon0 & (HARDDIS | VARBEAMEN) == 0;
            self.window.compare(self.counter.line, closes);
        }
        if edge.field {
            self.copper.start_field();
        }
        self.copper.tick();
        let blank = self.beam.blank(&self.counter);
        self.pen
            .step(&self.counter, self.bplcon0[0], pen_pin, blank);
        edge
    }

    /// Decides who has the slot. Call it once after [`Self::begin`].
    pub fn decide(&mut self) -> Decision {
        let slot = Slot::decided(&self.counter, self.totals());
        let bplcon0 = self.bplcon0[3];
        let step = self.planes.advance(
            slot,
            planes::Control {
                pattern: Pattern::new(bplcon0, self.fmode),
                planes: plane_count(bplcon0),
                start: self.fetch_start[2],
                stop: self.fetch_stop[2],
                dma: self.dmacon & (DMAEN | BPLEN) == DMAEN | BPLEN,
                window: self.window.open,
                unlimited: planes::unlimited(self.beam.beamcon0, bplcon0),
            },
        );
        let line = self.line();
        let requests = self.dma.requests(Requests {
            fetch: step.fetch,
            sprites: self.sprites.request(slot, line, self.fmode),
            copper: self.copper.wants_bus(),
            blitter: self.blitter.request(),
            processor: self.access.asks(),
            ..Requests::default()
        });
        let copper = slot::copper_turn(slot, self.dmacon, requests);
        let (owner, blitter) = self
            .allocator
            .grant_with_blitter(slot, self.dmacon, requests);
        Decision {
            slot,
            owner,
            blitter,
            copper,
            modulo: step.modulo,
        }
    }

    /// The access of a slot that `plane` (0 to 7) has: its address and the
    /// active bit-plane fetch mode.
    pub fn plane(&mut self, plane: u8, modulo: bool) -> (u32, FetchMode) {
        let mode = FetchMode::bitplanes(self.fmode);
        let register = modulo.then(|| {
            planes::modulo_register(plane, self.fmode, self.window.start, self.counter.line)
        });
        (self.planes.fetch(plane, mode, register), mode)
    }

    /// The access of a slot that a sprite has: its address, the register that
    /// gets the data, and the active sprite fetch mode.
    pub fn sprite(&mut self, sprite: u8, second: bool) -> (u32, Reg, FetchMode) {
        let mode = FetchMode::sprites(self.fmode);
        let (address, reg) = self.sprites.fetch(sprite, second, mode);
        (address, reg, mode)
    }

    /// The Copper's step in this slot, on the bus or not. `read` gives the word
    /// at an address of Chip RAM. Returns the register write of a `MOVE`.
    pub fn copper(
        &mut self,
        turn: CopperTurn,
        read: impl FnOnce(u32) -> u16,
    ) -> Option<(Reg, u16)> {
        let [_, line] = self.counter.line.to_be_bytes();
        let beam = Compare::beam(line, self.counter.clock);
        let address = self.copper.advance(turn, beam, self.blitter.busy())?;
        self.copper.load(read(address), Revision::Aga)
    }

    /// The requests to Paula of the slot last decided, in the positions of
    /// `INTREQ`. `finished` is the pulse of [`Blitter::clock`]. The Copper's
    /// own writes to `INTREQ` go to Paula as every register write does.
    pub fn interrupts(&mut self, decision: Decision, finished: bool) -> u16 {
        let strobe = if decision.owner == Owner::Refresh {
            refresh_register(decision.slot, &self.counter, self.totals())
        } else {
            None
        };
        self.interrupts.clock(strobe, None, finished).hardware
    }

    /// A register read, or `None` when Alice does not drive the bus.
    #[must_use]
    pub fn read(&self, reg: Reg) -> Option<u16> {
        let ahead = || {
            let mut counter = self.counter;
            counter.step(self.totals(), self.bplcon0[0] & LACE != 0);
            counter
        };
        Some(match reg {
            Reg::DMACONR => self.blitter.dmaconr(self.dmacon),
            Reg::VPOSR => self.pen.vposr(
                &ahead(),
                self.standard(),
                self.bplcon0[0],
                self.beam.beamcon0,
            ),
            Reg::VHPOSR => self
                .pen
                .vhposr(&ahead(), self.bplcon0[0], self.beam.beamcon0),
            _ => return None,
        })
    }

    /// A register write in the slot last decided, by the processor, the Copper
    /// or DMA. Registers of the other chips are ignored.
    pub fn write(&mut self, reg: Reg, value: u16) {
        if self.copper.write(reg, value)
            || self.blitter.write_size_register(reg, value)
            || self.beam.write(reg, value)
            || self.dma.write(reg, value)
        {
            return;
        }
        match reg {
            Reg::VPOSW | Reg::VHPOSW => {
                self.beam_write = BeamWrite {
                    left: 2,
                    vertical: reg == Reg::VPOSW,
                    value,
                };
            }
            Reg::DMACON => {
                self.dmacon = if value & SET == 0 {
                    self.dmacon & !value
                } else {
                    self.dmacon | (value & DMACON_MASK)
                };
            }
            Reg::FMODE => self.fmode = value & FMODE_MASK,
            Reg::BPLCON0 => self.bplcon0[0] = value,
            Reg::DDFSTRT => self.fetch_start[0] = value,
            Reg::DDFSTOP => self.fetch_stop[0] = value,
            Reg::DIWSTRT | Reg::DIWSTOP | Reg::DIWHIGH => {
                let window = &mut self.window;
                match reg {
                    Reg::DIWSTRT => window.start = value,
                    Reg::DIWSTOP => window.stop = value,
                    _ => window.high = value,
                }
                window.extended = reg == Reg::DIWHIGH;
                window.changed = true;
            }
            Reg::BPL1MOD => self.planes.write_modulo(0, value),
            Reg::BPL2MOD => self.planes.write_modulo(1, value),
            _ => self.write_group(reg, value),
        }
    }

    /// The registers that come in rows of the same kind.
    fn write_group(&mut self, reg: Reg, value: u16) {
        let offset = reg.offset();
        let [_, low] = (offset >> 2).to_be_bytes();
        let high_half = offset & 2 == 0;
        match offset {
            0x040..=0x074 => self.write_blitter(reg, value),
            0x0E0..=0x0FE if high_half => self.planes.write_pointer_high(low & 7, value),
            0x0E0..=0x0FE => self.planes.write_pointer_low(low & 7, value),
            0x120..=0x13E if high_half => self.sprites.write_pointer_high(low & 7, value),
            0x120..=0x13E => self.sprites.write_pointer_low(low & 7, value),
            0x140..=0x17E if offset & 4 == 0 => {
                let sprite = (low >> 1) & 7;
                let line = self.line();
                if high_half {
                    self.sprites.write_position(sprite, value, line);
                } else {
                    self.sprites.write_control(sprite, value, line);
                }
            }
            _ => {}
        }
    }

    fn write_blitter(&mut self, reg: Reg, value: u16) {
        let blitter = &mut self.blitter;
        match reg {
            Reg::BLTCON0 => blitter.control0 = value,
            Reg::BLTCON0L => {
                blitter.control0 = (blitter.control0 & 0xFF00) | (value & 0x00FF);
            }
            Reg::BLTCON1 => blitter.control1 = value,
            Reg::BLTAFWM => blitter.first_mask = value,
            Reg::BLTALWM => blitter.last_mask = value,
            Reg::BLTADAT => blitter.data_a = value,
            Reg::BLTBDAT => blitter.write_data_b(value),
            Reg::BLTCDAT => blitter.data_c = value,
            // The pointers and the modulos are in the order C, B, A, D.
            _ => {
                let offset = usize::from(reg.offset());
                match offset {
                    0x048..=0x056 => {
                        let pointer = &mut blitter.pointer[CHANNELS[(offset - 0x048) / 4]];
                        let new = if offset & 2 == 0 {
                            with_high(*pointer, value)
                        } else {
                            with_low(*pointer, value)
                        };
                        *pointer = new & ADDRESS_MASK;
                    }
                    0x060..=0x066 => blitter.modulo[CHANNELS[(offset - 0x060) / 2]] = value,
                    _ => {}
                }
            }
        }
    }
}

/// The channels in the order of their registers.
const CHANNELS: [usize; 4] = [2, 1, 0, 3];
