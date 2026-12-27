// SPDX-License-Identifier: MPL-2.0
//! The video devices with their memory, and the picture that they make.
//!
//! # Rules
//!
//! 1. **Line.** A line of the picture is made when the beam has passed it, from
//!    video memory at that time, `single-source (Geartowns)`.
//! 2. **Change.** A write that changes the picture first makes it up to the
//!    beam, or up to [`Crtc::palette_scan`] for a colour. The reference does so
//!    for colours only; for the other registers it is a `choice`. Where a
//!    colour shows below the beam (U-4704), the lines between are made at the
//!    write, from the memory and the registers of that time, `single-source
//!    (Geartowns)`. A later write in the field does not change them.
//! 3. **Rest.** The lines that the beam does not reach are made at the last tick
//!    of the field, so a run to the end of a field has all of its picture. No
//!    cycle is at that tick. A picture starts where the beam is when the display
//!    controller starts, a `choice`.
//! 4. **Target.** The target of a run makes no part of the picture, so it does
//!    not change how the picture is cut into strips.
//! 5. **Place.** A line that does not start inside the field is not shown
//!    ([`Crtc::raster`]). A write that moves the counters moves the first line
//!    that is not made by as much, so the lines keep their order.
//! 6. **Order.** The television gets each of its lines once, from the top. A part
//!    of the picture is not shown if a write moved it to a line that has been
//!    given, or moved the start of a line that has been given in part. `choice`.

use alloc::vec::Vec;

use top_marty::video::access::WriteMask;
use top_marty::video::crtc::{Crtc, FIELD_LINES, Raster, Scan};
use top_marty::video::field::Beam;
use top_marty::video::layer::{Row, VRAM_SIZE};
use top_marty::video::output::{Colour, Output};
use top_marty::video::planes::Planes;
use top_marty::{clock::FIELD, memory::power_on_fill, sprite::Sprites};
use top_state::{MemBlock, MemClass, MemId, Pod, file::PowerOn};

use crate::board::Sink;

const VRAM: MemId = MemId {
    path: [5, 0, 0, 0],
    key: 1,
};

/// Lines of a picture that count, whatever the registers say. No mode of the
/// console has as many. `choice`.
pub const LINES: u32 = 1024;

const TOP: Scan = Scan { line: 0, clock: 0 };
const BOTTOM: Scan = Scan {
    line: LINES,
    clock: 0,
};

/// The last television line that a field gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Given {
    /// Lines from the top of the field to this one, with it.
    #[id(1)]
    rows: u16,
    /// Tick at which it starts.
    #[id(2)]
    start: u64,
    /// A line of this field is of a picture whose two fields differ.
    #[id(3)]
    interlaced: bool,
}

impl Given {
    const NONE: Self = Self {
        rows: 0,
        start: 0,
        interlaced: false,
    };

    /// Whether the field that runs at `now` can have given this.
    pub(crate) fn valid(&self, now: u64) -> bool {
        if self.rows == 0 {
            *self == Self::NONE
        } else {
            usize::from(self.rows) <= FIELD_LINES && self.start / FIELD == now / FIELD
        }
    }

    /// Whether the two fields of the picture show different lines.
    pub(crate) const fn interlaced(&self) -> bool {
        self.interlaced
    }

    /// Go on with the same line, or go down to another one. Otherwise there is
    /// no place for the line, and nothing changes.
    fn advance(&mut self, raster: &Raster, interlaced: bool) -> bool {
        let rows = raster.line.saturating_add(1);
        let shown = (rows, raster.start) == (self.rows, self.start) || rows > self.rows;
        if shown {
            *self = Self {
                rows,
                start: raster.start,
                interlaced: self.interlaced || interlaced,
            };
        }
        shown
    }
}

/// Video memory, the devices around it, and how far the picture is made.
pub struct Video {
    pub vram: MemBlock,
    pub crtc: Crtc,
    pub output: Output,
    pub planes: Planes,
    pub mask: WriteMask,
    pub sprites: Sprites,
    /// Opt-in enhancement lifting sprite-RAM-time limits and contention.
    pub sprite_limit_off: bool,
    /// The first place of the running field that is not made.
    pub drawn: Scan,
    /// The last television line that the running field gave.
    pub given: Given,
    /// The next end of a line. It follows from the display controller.
    line_end: Option<u64>,
    /// Space for a strip.
    colours: Vec<Colour>,
}

impl Video {
    pub fn new(power: PowerOn, sprite_limit_off: bool) -> Self {
        let mut vram = MemBlock::new(VRAM, MemClass::Volatile, VRAM_SIZE);
        power_on_fill(&mut vram, power);
        Self {
            vram,
            crtc: Crtc::POWER_ON,
            output: Output::default(),
            planes: Planes::default(),
            mask: WriteMask::default(),
            sprites: Sprites::POWER_ON,
            sprite_limit_off,
            drawn: TOP,
            given: Given::NONE,
            line_end: None,
            colours: Vec::new(),
        }
    }

    /// Let time pass until `now`, in the running field. `ram` is sprite memory.
    pub fn run(&mut self, now: u64, ram: &[u8], sink: &mut impl Sink) {
        while let Some(end) = self.line_end.filter(|end| *end <= now) {
            self.run_sprites(end, ram);
            if let Some(Scan { line, .. }) = self.crtc.scan(end) {
                self.draw(end, Scan { line, clock: 0 }, sink);
            }
            self.find_line_end(end);
        }
        self.run_sprites(now, ram);
        if (now + 1) % FIELD == 0 && self.drawn != BOTTOM {
            self.draw(now, BOTTOM, sink);
            self.drawn = BOTTOM;
            sink.field(now + 1);
        }
    }

    /// The last tick of the field, if `now` is before it.
    pub const fn next_end(now: u64) -> Option<u64> {
        let left = FIELD - 1 - now % FIELD;
        if left == 0 {
            None
        } else {
            now.checked_add(left)
        }
    }

    /// A field starts at `now`. The one before is complete.
    pub fn start_field(&mut self, now: u64, ram: &[u8], sink: &mut impl Sink) {
        debug_assert_eq!(now % FIELD, 0);
        self.run(now - 1, ram, sink);
        self.run_sprites(now, ram);
        self.crtc.start_field();
        self.drawn = TOP;
        self.given = Given::NONE;
        self.find_line_end(now);
    }

    fn run_sprites(&mut self, now: u64, ram: &[u8]) {
        let (crtc, formats) = (&self.crtc, self.output.formats());
        self.sprites
            .advance_with_limit(now, ram, &mut self.vram, self.sprite_limit_off, |time| {
                crtc.next_fetch(time, formats)
            });
    }

    /// Find the next end of a line after `now`.
    pub fn find_line_end(&mut self, now: u64) {
        let next = self.crtc.next_fetch(now, self.output.formats());
        self.line_end = next.map(|line| line.time);
        debug_assert!(self.line_end.is_none_or(|end| end > now));
    }

    /// Read a port at `now` without side effects. Does not clear the digital
    /// palette write latch on port `044Ch`.
    #[must_use]
    pub fn peek_port(&self, port: u16, now: u64) -> u8 {
        match port {
            0x0440..=0x0443 => self.crtc.read(port, now),
            0x044c => u8::from(self.output.digital_written()) << 7 | self.sprites.status(),
            0x0450..=0x0452 => self.sprites.read(port),
            0x0458..=0x045b => self.mask.read_port(port),
            0xfda0 => Beam::at(now).sync_status(),
            _ => self.output.read(port),
        }
    }

    /// Read a port at `now`. The caller has called [`Self::run`].
    pub fn read_port(&mut self, port: u16, now: u64) -> u8 {
        match port {
            0x0440..=0x0443 => self.crtc.read(port, now),
            0x044c => {
                let written = self.output.take_digital_written();
                u8::from(written) << 7 | self.sprites.status()
            }
            0x0450..=0x0452 => self.sprites.read(port),
            0x0458..=0x045b => self.mask.read_port(port),
            0xfda0 => Beam::at(now).sync_status(),
            _ => self.output.read(port),
        }
    }

    /// Write a port at `now`. The caller has called [`Self::run`].
    pub fn write_port(&mut self, port: u16, value: u8, now: u64, sink: &mut impl Sink) {
        match port {
            0x0440 => self.crtc.write(port, value, now),
            0x0442 | 0x0443 => {
                let before = self.crtc.scan(now);
                self.draw_to_beam(now, sink);
                self.crtc.write(port, value, now);
                self.move_beam(before, self.crtc.scan(now));
                self.find_line_end(now);
            }
            0x044a | 0xfda0 => {
                self.draw_to_beam(now, sink);
                self.output.write(port, value);
            }
            0xfd92 | 0xfd94 | 0xfd96 => {
                if let Some(place) = self.crtc.palette_scan(now) {
                    self.draw(now, place, sink);
                }
                self.output.write(port, value);
            }
            0x0450 => self.sprites.write(port, value),
            0x0452 => {
                self.draw_to_beam(now, sink);
                self.sprites.write(port, value);
            }
            0x0458..=0x045b => self.mask.write_port(port, value),
            _ => self.output.write(port, value),
        }
    }

    /// Write the register of the FM-R view at an offset from `CFF80h`.
    pub fn write_register(&mut self, offset: u16, value: u8, now: u64, sink: &mut impl Sink) {
        self.draw_to_beam(now, sink);
        self.planes.write_register(offset, value);
    }

    /// The counters jumped, or started, between two places.
    fn move_beam(&mut self, from: Option<Scan>, to: Option<Scan>) {
        let Some(to) = to.filter(|_| from != to) else {
            return;
        };
        self.drawn = match from {
            Some(from) if self.drawn.line > from.line => Scan {
                line: (self.drawn.line - from.line + to.line).min(LINES),
                ..self.drawn
            },
            _ => to,
        };
    }

    fn draw_to_beam(&mut self, now: u64, sink: &mut impl Sink) {
        if let Some(beam) = self.crtc.scan(now) {
            self.draw(now, beam, sink);
        }
    }

    /// Make the picture up to `end`, in the field that runs at `now`.
    fn draw(&mut self, now: u64, end: Scan, sink: &mut impl Sink) {
        let start = self.drawn;
        if (end.line, end.clock) <= (start.line, start.clock) {
            return;
        }
        self.drawn = end;
        let wanted = sink.wants_picture();
        let mid_line_field = Beam::at(now).starts_in_mid_line();
        let lines = self.crtc.lines();
        let interlaced = self.crtc.interlaced();
        for line in lines.start.max(start.line)..lines.end.min(end.line + 1).min(LINES) {
            let from = if line == start.line { start.clock } else { 0 };
            let to = if line == end.line {
                end.clock
            } else {
                u32::MAX
            };
            let raster = self.crtc.raster(line, now);
            let Some(raster) = raster.filter(|raster| self.given.advance(raster, interlaced))
            else {
                continue;
            };
            if wanted {
                self.draw_line((line, raster), (from, to), mid_line_field, sink);
            }
        }
    }

    /// Make a line between two clocks.
    fn draw_line(
        &mut self,
        (line, raster): (u32, Raster),
        (from, to): (u32, u32),
        mid_line_field: bool,
        sink: &mut impl Sink,
    ) {
        let Some(shown) = self.crtc.shown(line, mid_line_field) else {
            return;
        };
        let row = |layer| -> Option<Row> {
            let source = self.output.layer(layer)?;
            self.crtc
                .row(layer, source, shown.half_line, shown.second_field)?
                .cut(from, to)
        };
        let rows = [
            row(0).map(|row| self.planes.show(row)),
            row(1).map(|row| row.in_half(self.sprites.shown_half())),
        ];
        let visible = || rows.iter().flatten();
        let left = visible().map(|row| row.left).min();
        let right = visible().map(|row| row.right).max();
        let (Some(left), Some(right)) = (left, right) else {
            return;
        };
        let Ok(vram) = self.vram.bytes().try_into() else {
            return;
        };
        self.colours.resize((right - left) as usize, 0);
        self.output.compose(vram, &rows, left, &mut self.colours);
        sink.strip(raster, left, &self.colours);
    }
}
