// SPDX-License-Identifier: MPL-2.0
//! Display controller \[1, sections 7.2 and 7.3]: 32 registers behind ports
//! `0440h`, `0442h` and `0443h`, its counters, and the display windows of the
//! two layers, what each shows on a line, and the lines of the picture (quirks
//! 27-30, 32, 33 and 39).
//!
//! The counters restart with each television field, so their position is a
//! function of the time in the field and of the timing latched at its start.

use core::ops::Range;

use top_state::{Pod, StateError};

use super::field::Beam;
use super::layer::{Format, Row, View};
use crate::clock::{FIELD, GRID_HZ, LINE, Rate};

/// Width of horizontal sync.
const HSW1: usize = 0x00;
/// Clocks in a line, less one.
const HST: usize = 0x04;
/// Half line where vertical sync starts, the first of a field.
const VST1: usize = 0x05;
/// Half lines in a field, less one.
const VST: usize = 0x08;
/// Horizontal window of layer 0: start, end. Layer 1 follows.
const HDS0: usize = 0x09;
/// Vertical window of layer 0: start, end. Layer 1 follows.
const VDS0: usize = 0x0d;
/// Start address of layer 0, in units of the view. Layer 1 is four further, as
/// for the next three.
const FA0: usize = 0x11;
/// Clock where the fetch of layer 0 starts.
const HAJ0: usize = 0x12;
/// Units that the second field of layer 0 adds.
const FO0: usize = 0x13;
/// Units from one line of layer 0 to the next.
const LO0: usize = 0x14;
/// Zoom factors less one: horizontal and vertical of layer 0, then of layer 1,
/// from the lowest four bits.
const ZOOM: usize = 0x1b;
/// Control register 0. Bit 15 starts the controller; bits 4 and 5 let the
/// addresses of a row of layer 0 and 1 carry out of 256 units.
const CR0: usize = 0x1c;
/// Control register 1. Bits 1 and 0 select the dot clock.
const CR1: usize = 0x1d;
/// Status register. Its high byte is live.
const FR: usize = 0x1e;

const START: u16 = 0x8000;

/// Dot clocks. `official` nominal values; the exact ones are U-4705.
const DOT_CLOCKS: [Rate; 4] = [
    Rate::new(315_000_000, 11),
    Rate::new(270_000_000, 11),
    Rate::new(25_175_000, 1),
    Rate::new(21_052_500, 1),
];

/// Line rate that separates the 15 kHz modes from those of 24 and 31 kHz, in
/// Hz. `single-source (Geartowns)`.
const HIGH_LINE_RATE: u64 = 23_600;
/// Time from the start of a field to the first line of a 24 or 31 kHz mode, 22
/// television lines. `single-source (Geartowns)`, U-4704.
const HIGH_RATE_START: u64 = 22 * LINE;

/// Television lines between the counters and the line that shows a palette
/// write, with [`EARLY_CLOCK`] in a high-rate mode. `single-source (Geartowns)`,
/// U-4704.
const PALETTE_LEAD: u32 = 17;
/// The dot clock of the 31 kHz modes.
const EARLY_CLOCK: u8 = 2;

/// Timing that the running field uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Timing {
    /// Clocks in a line, an even number.
    #[id(1)]
    line: u32,
    /// Dot clock, an index of [`DOT_CLOCKS`].
    #[id(2)]
    clock: u8,
    /// The programmed field has an odd number of half lines.
    #[id(3)]
    odd: bool,
}

/// What a state file has where there is no timing.
impl Default for Timing {
    fn default() -> Self {
        Self {
            line: 0,
            clock: 0,
            odd: false,
        }
    }
}

impl Timing {
    const fn rate(self) -> Rate {
        DOT_CLOCKS[(self.clock & 3) as usize]
    }

    /// A 24 or 31 kHz mode: two of its lines take one television line.
    const fn high_rate(self) -> bool {
        self.rate().is_at_least(self.line as u64 * HIGH_LINE_RATE)
    }

    /// Television lines that the picture stands above the counters.
    const fn lead(self) -> u32 {
        if self.high_rate() && self.clock == EARLY_CLOCK {
            PALETTE_LEAD
        } else {
            0
        }
    }

    /// Half lines of the controller in one line of the picture.
    const fn step(self) -> u32 {
        if self.high_rate() { 4 } else { 2 }
    }

    /// Whether the second field of a picture adds the field offset. A 15 kHz
    /// mode always has the 525 half lines of the television field.
    const fn alternates(self) -> bool {
        self.odd || !self.high_rate()
    }
}

/// Where the fetch of a layer starts, from the registers `FA` and `HAJ`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Origin {
    #[id(1)]
    address: u16,
    #[id(2)]
    clock: u16,
}

/// Place of the counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Half lines, from the start of vertical sync at `VST1`.
    pub half_line: u32,
    /// Clocks since the start of the line.
    pub clock: u32,
}

/// Place of the beam in the picture of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scan {
    /// Line of the picture, see [`Crtc::shown`].
    pub line: u32,
    /// Clocks since the start of the line.
    pub clock: u32,
}

/// Most lines of the picture that start in a field.
pub const FIELD_LINES: usize = (HIGH_LINE_RATE * FIELD).div_ceil(GRID_HZ) as usize + 1;
/// Most dots of the lines that start in a field: a field of the fastest dot
/// clock, and the end of the longest line.
pub const FIELD_DOTS: usize = DOT_CLOCKS[0].periods(FIELD) as usize + (1 << 16);

/// Where a line of the picture stands on the television.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raster {
    /// Lines since the start of the field.
    pub line: u16,
    /// Grid ticks since power-on at clock 0 of the line.
    pub start: u64,
    /// Grid ticks of a clock, rounded down.
    pub dot: u64,
}

/// What a line of the picture shows, for [`Crtc::row`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub half_line: u32,
    /// The line adds the field offset of each layer.
    pub second_field: bool,
}

/// The part of the field where a layer shows. Ends are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// Clocks in the line.
    pub left: u32,
    pub right: u32,
    /// Half lines.
    pub top: u32,
    pub bottom: u32,
}

/// The end of a line of the picture, for the sprite engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    /// Grid ticks since power-on.
    pub time: u64,
    /// Bytes that both layers read on the line.
    pub bytes: u32,
    /// The line belongs to a 24 or 31 kHz mode.
    pub high_rate: bool,
}

/// The controller.
///
/// The owner calls [`Self::start_field`] at each start of a field, before any
/// access at that time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Crtc {
    /// Register that the data ports reach.
    #[id(1)]
    index: u8,
    #[id(2)]
    registers: [u16; 32],
    /// Timing of the running field. None until the first start.
    #[id(3)]
    timing: Option<Timing>,
    /// Fetch starts of the layers in the running field.
    #[id(4)]
    origins: [Origin; 2],
}

impl Crtc {
    /// At power-on: every register zero, the counters at rest.
    pub const POWER_ON: Self = Self {
        index: 0,
        registers: [0; 32],
        timing: None,
        origins: [Origin {
            address: 0,
            clock: 0,
        }; 2],
    };

    /// Written words, including the high byte that a port read replaces with
    /// live status. Inspecting them leaves the index alone.
    #[must_use]
    pub const fn registers(&self) -> &[u16; 32] {
        &self.registers
    }

    /// Latched clocks per line, dot clock selector and odd half-line count
    /// of the programmed field. Absent until the first start.
    #[must_use]
    pub fn field_timing(&self) -> Option<(u32, u8, bool)> {
        self.timing.map(|t| (t.line, t.clock, t.odd))
    }

    /// Start address and fetch clock in effect for layer 0 or 1.
    #[must_use]
    pub const fn fetch_origin(&self, layer: usize) -> (u16, u16) {
        let origin = self.origins[layer & 1];
        (origin.address, origin.clock)
    }

    /// Read a port at `uptime` grid ticks after power-on. Reads change nothing.
    #[must_use]
    pub fn read(&self, port: u16, uptime: u64) -> u8 {
        let register = self.registers[self.selected()];
        match port {
            0x0440 => self.index,
            0x0442 => register.to_le_bytes()[0],
            0x0443 if self.selected() == FR => self.status(uptime),
            0x0443 => register.to_le_bytes()[1],
            _ => 0xff,
        }
    }

    /// Write a port at `uptime`.
    pub fn write(&mut self, port: u16, value: u8, uptime: u64) {
        let index = self.selected();
        let mut bytes = self.registers[index].to_le_bytes();
        match port {
            0x0440 => {
                self.index = value & 0x1f;
                return;
            }
            0x0442 => bytes[0] = value,
            0x0443 => bytes[1] = value,
            _ => return,
        }
        self.registers[index] = u16::from_le_bytes(bytes);
        // A layer takes its fetch start until its window opens, and then again
        // at the next field.
        for layer in 0..2 {
            if (index == FA0 + 4 * layer || index == HAJ0 + 4 * layer)
                && !self.opened(layer, uptime)
            {
                self.latch_origin(layer);
            }
        }
        // The first start joins the running field. The counters never stop
        // again.
        if index == CR0 && self.started() && self.timing.is_none() {
            self.latch();
        }
    }

    const fn selected(&self) -> usize {
        (self.index & 0x1f) as usize
    }

    /// A television field starts.
    pub fn start_field(&mut self) {
        if self.timing.is_some() {
            self.latch();
        }
    }

    fn latch(&mut self) {
        self.timing = Some(Timing {
            // Bit 0 of the register counts as one.
            line: u32::from(self.registers[HST] | 1) + 1,
            clock: (self.registers[CR1] & 3) as u8,
            odd: self.registers[VST] & 1 == 0,
        });
        self.latch_origin(0);
        self.latch_origin(1);
    }

    fn latch_origin(&mut self, layer: usize) {
        self.origins[layer] = Origin {
            address: self.registers[FA0 + 4 * layer],
            clock: self.registers[HAJ0 + 4 * layer],
        };
    }

    /// Whether the counters have reached the first line of a layer.
    fn opened(&self, layer: usize, uptime: u64) -> bool {
        self.position(uptime)
            .is_some_and(|place| place.half_line >= self.programmed_window(layer).top)
    }

    /// Whether the start bit is set. Without it the picture is blank.
    #[must_use]
    pub const fn started(&self) -> bool {
        self.registers[CR0] & START != 0
    }

    /// The counters at `uptime`. None before the first start, and in the part of
    /// a field before a 24 or 31 kHz mode starts.
    #[must_use]
    pub fn position(&self, uptime: u64) -> Option<Position> {
        let timing = self.timing?;
        let line = u64::from(timing.line);
        let mut time = uptime % FIELD;
        let first = u64::from(self.registers[VST1]);
        // Clocks at the start of the field, counted from half line 0.
        let origin = first * line / 2;
        let (half_lines, clock) = if timing.high_rate() {
            time = time.checked_sub(HIGH_RATE_START)?;
            // Two lines pass in one television line, and the line that shows
            // takes all of it.
            let clocks = origin + time * 2 * line / LINE;
            (time * 4 / LINE, clocks % (2 * line) / 2)
        } else {
            let clocks = timing.rate().periods(time);
            (clocks * 2 / line, (origin + clocks) % line)
        };
        Some(Position {
            half_line: (first + half_lines) as u32,
            clock: clock as u32,
        })
    }

    /// The beam in the picture at `uptime`. The lines above it are complete.
    #[must_use]
    pub fn scan(&self, uptime: u64) -> Option<Scan> {
        let Position { half_line, clock } = self.position(uptime)?;
        let line = half_line / self.timing?.step();
        Some(Scan { line, clock })
    }

    /// The first place of the picture that shows a palette write at `uptime`.
    /// It is ahead of the beam in some modes.
    #[must_use]
    pub fn palette_scan(&self, uptime: u64) -> Option<Scan> {
        let timing = self.timing?;
        let mut scan = self.scan(uptime)?;
        scan.line += timing.lead();
        Some(scan)
    }

    /// Where a line of the picture stands in the field that runs at `uptime`.
    /// None if it does not start in that field.
    ///
    /// A 15 kHz line starts when the counters reach it. A line of a 24 or 31 kHz
    /// mode takes a television line, and stands where a palette write shows
    /// at the beam, see [`Self::palette_scan`]. `inferred`, U-4704.
    #[must_use]
    pub fn raster(&self, line: u32, uptime: u64) -> Option<Raster> {
        let timing = self.timing?;
        let first = u32::from(self.registers[VST1]);
        let half_lines = u64::from(line.checked_mul(timing.step())?.checked_sub(first)?);
        let length = u64::from(timing.line);
        let (number, since, dot) = if timing.high_rate() {
            let top = HIGH_RATE_START - u64::from(timing.lead()) * LINE;
            let since = top + half_lines * (LINE / 4);
            (since / LINE, since, LINE / length)
        } else {
            let since = timing.rate().ticks(half_lines * length / 2)?;
            (half_lines / 2, since, timing.rate().period())
        };
        if since >= FIELD {
            return None;
        }
        Some(Raster {
            line: number as u16,
            start: (uptime - uptime % FIELD).checked_add(since)?,
            dot,
        })
    }

    /// Whether a line of the running field has this clock. Without timing there
    /// is clock 0 only.
    #[must_use]
    pub fn has_clock(&self, clock: u32) -> bool {
        clock == 0 || self.timing.is_some_and(|timing| clock < timing.line)
    }

    /// Whether the two fields of a picture show different lines of it: always in
    /// a 24 or 31 kHz mode, and with a field offset in a 15 kHz mode.
    #[must_use]
    pub fn interlaced(&self) -> bool {
        self.timing.is_some_and(Timing::high_rate)
            || [0, 1]
                .into_iter()
                .any(|layer| self.window(layer).is_some() && self.registers[FO0 + 4 * layer] != 0)
    }

    /// What a line of the picture shows. Lines count from half line 0. In a 24
    /// or 31 kHz mode a line takes two of the controller: the first field shows
    /// one, and the field that starts in the middle of a television line shows
    /// the other.
    #[must_use]
    pub fn shown(&self, line: u32, mid_line_field: bool) -> Option<Shown> {
        let timing = self.timing?;
        let mut half_line = line.checked_mul(timing.step())?;
        if timing.high_rate() && mid_line_field {
            half_line += 2;
        }
        Some(Shown {
            half_line,
            second_field: mid_line_field && timing.alternates(),
        })
    }

    /// The next end of a line of the picture after `uptime` in the same field,
    /// with what layers of these formats read on it. None before the first start
    /// and in the last line of a field, which the next field cuts off.
    ///
    /// The bytes are those of the programmed windows up to the end of the line,
    /// also in horizontal sync and after a stop, `single-source (Geartowns)`,
    /// U-4749.
    #[must_use]
    pub fn next_fetch(&self, uptime: u64, formats: [Option<Format>; 2]) -> Option<Fetch> {
        let timing = self.timing?;
        let step = timing.step();
        let first = u32::from(self.registers[VST1]);
        let line = self.scan(uptime).map_or(first / step, |scan| scan.line);
        // Half lines from the start of the counters to the end of the line.
        let half_lines = u64::from((line + 1) * step - first);
        let since = if timing.high_rate() {
            HIGH_RATE_START + (half_lines * LINE).div_ceil(4)
        } else {
            let clocks = (half_lines * u64::from(timing.line)).div_ceil(2);
            timing.rate().ticks(clocks)?
        };
        if since >= FIELD {
            return None;
        }
        let shown = self.shown(line, Beam::at(uptime).starts_in_mid_line())?;
        let bytes = |(layer, format): (usize, Option<Format>)| {
            let window = self.programmed_window(layer);
            let across = window.right.min(timing.line).saturating_sub(window.left);
            let zoom = u32::from(self.registers[ZOOM].to_le_bytes()[layer] & 0x0f) + 1;
            match format {
                Some(format) if (window.top..window.bottom).contains(&shown.half_line) => {
                    format.bytes(across / zoom)
                }
                _ => 0,
            }
        };
        Some(Fetch {
            time: (uptime - uptime % FIELD).checked_add(since)?,
            bytes: formats.into_iter().enumerate().map(bytes).sum(),
            high_rate: timing.high_rate(),
        })
    }

    /// Lines of the picture that the windows of both layers cover. A field
    /// shows them all, also those that the counters do not reach. At an odd edge
    /// of a window, a field may show the first or last of them empty.
    #[must_use]
    pub fn lines(&self) -> Range<u32> {
        let Some(timing) = self.timing else {
            return 0..0;
        };
        let windows = [0, 1].into_iter().filter_map(|layer| self.window(layer));
        let (mut top, mut bottom) = (u32::MAX, 0);
        for window in windows {
            top = top.min(window.top / timing.step());
            bottom = bottom.max(window.bottom.div_ceil(timing.step()));
        }
        top.min(bottom)..bottom
    }

    /// Where layer 0 or 1 shows: its programmed window without the parts in
    /// horizontal sync and after the end of the line,
    /// `single-source (Geartowns)`. None if nothing is left.
    #[must_use]
    pub fn window(&self, layer: usize) -> Option<Window> {
        let timing = self.timing?;
        let programmed = self.programmed_window(layer);
        let window = Window {
            left: programmed.left.max(u32::from(self.registers[HSW1])),
            right: programmed.right.min(timing.line),
            ..programmed
        };
        (window.left < window.right && window.top < window.bottom).then_some(window)
    }

    fn programmed_window(&self, layer: usize) -> Window {
        let register = |first: usize| u32::from(self.registers[first + 2 * (layer & 1)]);
        Window {
            left: register(HDS0),
            right: register(HDS0 + 1),
            top: register(VDS0),
            bottom: register(VDS0 + 1),
        }
    }

    /// What a layer shows on the line that starts at `half_line`, in the second
    /// field of a picture or not. None outside its window and after a stop. The
    /// owner gives the format, which output control selects.
    #[must_use]
    pub fn row(
        &self,
        layer: usize,
        (view, format): (View, Format),
        half_line: u32,
        second_field: bool,
    ) -> Option<Row> {
        let layer = layer & 1;
        let window = self.window(layer)?;
        if !self.started() || !(window.top..window.bottom).contains(&half_line) {
            return None;
        }
        let register = |first: usize| u32::from(self.registers[first + 4 * layer]);
        let zoom = self.registers[ZOOM].to_le_bytes()[layer];
        let [across, down] = [zoom & 0x0f, zoom >> 4].map(|factor| u32::from(factor) + 1);
        let line = (half_line - window.top) / 2 / down;
        let mut address = u32::from(self.origins[layer].address);
        address = address.wrapping_add(line.wrapping_mul(register(LO0)));
        if second_field {
            address = address.wrapping_add(register(FO0));
        }
        Row::new(
            (view, format),
            (window.left, window.right),
            u32::from(self.origins[layer].clock),
            across,
            address,
            self.registers[CR0] & 0x10 << layer != 0,
        )
    }

    /// High byte of the status register: vertical windows of layers 1 and 0,
    /// horizontal windows of layers 1 and 0, field, vertical sync, horizontal
    /// sync, video input.
    #[must_use]
    pub fn status(&self, uptime: u64) -> u8 {
        let beam = Beam::at(uptime);
        let mut status = u8::from(beam.horizontal_sync()) << 1;
        status |= u8::from(beam.vertical_sync()) << 2;
        let (Some(timing), Some(position)) = (self.timing, self.position(uptime)) else {
            return status;
        };
        status |= u8::from(timing.alternates() && beam.starts_in_mid_line()) << 3;
        for layer in 0..2 {
            let window = self.programmed_window(layer);
            let across = (window.left..window.right).contains(&position.clock);
            let down = (window.top..window.bottom).contains(&position.half_line);
            status |= (u8::from(across) << 4 | u8::from(down) << 6) << layer;
        }
        status
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self) -> Result<(), StateError> {
        let timing = self.timing.is_none_or(|timing| {
            timing.line % 2 == 0 && (2..=0x1_0000).contains(&timing.line) && timing.clock < 4
        });
        let running = self.timing.is_some() || !self.started();
        if self.index < 32 && timing && running {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
