// SPDX-License-Identifier: MPL-2.0
//! Picture and sound output (crate notes 12 to 15).

use alloc::vec::Vec;

use top_audio::{CdResampler, RATE};
use top_bus::av::{
    Aperture, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode,
    SourceId, Span, VideoStandard,
};
use top_core::System;
use top_dc::{Broadcast, graphics};
use top_holly::core_regs::{CoreRegs, FB_R_CTRL, SPG_CONTROL, SpgControl};
use top_holly::spg::{Spg, line_clocks};
use top_holly::vo::{Dot, Picture, border_colour, pieces};
use top_pvr2::readout::Output;
use top_pvr2::renderer::{FrameRenderer, ShownLine};
use top_state::Pod;
use top_time::{DcTimebase, Time};

use crate::console::Console;
use crate::machine::Machine;
use crate::run::Dc;

const SOURCE: SourceId = SourceId::DcHolly;
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);
const FRAME: u64 = DcTimebase::HOST_SAMPLE;

/// The most lines of a field: the counter has ten bits.
const LINES: u16 = 1024;

/// A field that has ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct FieldFacts {
    #[id(1)]
    start: u64,
    #[id(2)]
    #[range(0..(LINES + 1))]
    lines: u16,
    #[id(3)]
    interlaced: bool,
    #[id(4)]
    field2: bool,
    #[id(5)]
    pal: bool,
}

impl FieldFacts {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            start: 0,
            lines: 0,
            interlaced: false,
            field2: false,
            pal: false,
        }
    }
}

impl Default for FieldFacts {
    fn default() -> Self {
        Self::blank()
    }
}

/// Where the lines and fields of the picture started.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Beam {
    /// Fields that have ended since power on.
    #[id(1)]
    fields: u64,
    /// Tick of the start of the present field.
    #[id(2)]
    field: u64,
    /// Tick of the start of the present line.
    #[id(3)]
    line: u64,
    #[id(4)]
    last: FieldFacts,
}

impl Beam {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            fields: 0,
            field: 0,
            line: 0,
            last: FieldFacts::blank(),
        }
    }
}

impl Default for Beam {
    fn default() -> Self {
        Self::blank()
    }
}

impl Beam {
    /// The line at `ended` ends at `tick`, and the field with it when
    /// `field` is true.
    fn end_line(&mut self, regs: &CoreRegs, ended: Spg, tick: u64, field: bool) {
        self.line = tick;
        if field {
            let control = SpgControl(regs.read(SPG_CONTROL));
            self.last = FieldFacts {
                start: self.field,
                lines: u16::try_from(ended.line() + 1).unwrap_or(LINES),
                interlaced: control.interlace(),
                field2: ended.field2(),
                pal: control.pal(),
            };
            self.field = tick;
            self.fields += 1;
        }
    }

    /// Whether the picture can have this past at the tick `raster` of its last
    /// pixel clock.
    pub const fn is_valid(&self, raster: u64) -> bool {
        self.last.start <= self.field && self.field <= self.line && self.line <= raster
    }
}

/// The sound on the 48 kHz grid (crate note 14).
#[derive(Clone, Copy, Pod)]
pub struct Sound {
    #[id(1)]
    filter: CdResampler,
    /// Index of the next frame.
    #[id(2)]
    next: u64,
}

impl Sound {
    pub const SILENT: Self = Self {
        filter: CdResampler::SILENT,
        next: 0,
    };

    /// Whether every frame before `tick` is out, and no other.
    pub const fn is_valid(&self, tick: u64) -> bool {
        self.filter.valid() && self.next == tick.div_ceil(FRAME)
    }
}

/// What the units made and the host has not taken yet. A run empties it, so it
/// is not in a saved state.
#[derive(Default)]
pub struct Pending {
    /// Somebody wants the pixels.
    pub wanted: bool,
    spans: Vec<Run>,
    codes: Vec<PixelCode>,
    frames: Vec<[i16; 2]>,
    /// Where the pixels of the picture came from.
    shown: Vec<ShownLine>,
    /// Work space for the pixels of a line.
    line: Vec<Output>,
}

/// Pixels of one line.
struct Run {
    /// Tick of the start of the line.
    origin: u64,
    span: Span,
    count: usize,
}

impl Pending {
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty() && self.frames.is_empty()
    }

    pub fn clear(&mut self) {
        self.spans.clear();
        self.codes.clear();
        self.frames.clear();
        self.shown.clear();
    }
}

/// One line on its way to the host.
struct Row<'a> {
    pending: &'a mut Pending,
    raster: u16,
    /// Ticks of the start of the line, of the next pixel and of the end.
    origin: u64,
    at: u64,
    end: u64,
    /// Ticks of a pixel clock.
    pixel: u64,
}

impl Row<'_> {
    /// Adds `count` pixels of `clocks` pixel clocks. When the line has no room
    /// for one of them, the rest of the line is blank.
    fn put(&mut self, clocks: u32, count: u32, code: impl FnMut(u32) -> PixelCode) {
        let period = u64::from(clocks) * self.pixel;
        let room = (self.end - self.at) / period;
        let fits = u32::try_from(room).unwrap_or(u32::MAX).min(count);
        if fits > 0 {
            self.pending.codes.extend((0..fits).map(code));
            self.span(period, fits);
        }
        if fits < count {
            self.fill();
        }
    }

    fn fill(&mut self) {
        let left = self.end - self.at;
        if left > 0 {
            self.pending.codes.push(BLANK);
            self.span(left, 1);
        }
    }

    fn span(&mut self, period: u64, count: u32) {
        self.pending.spans.push(Run {
            origin: self.origin,
            span: Span {
                raster: self.raster,
                start: self.at,
                period,
            },
            count: count as usize,
        });
        self.at += period * u64::from(count);
    }

    /// Adds `clocks` pixel clocks as pixels of `dot` clocks, the last one
    /// shorter when the clocks end inside it.
    fn dots(&mut self, clocks: u32, dot: u32, mut code: impl FnMut(u32) -> PixelCode) {
        let (whole, rest) = (clocks / dot, clocks % dot);
        self.put(dot, whole, &mut code);
        if rest > 0 {
            self.put(rest, 1, |_| code(whole));
        }
    }
}

fn colour(border: u32) -> PixelCode {
    let [_, red, green, blue] = border.to_be_bytes();
    PixelCode::rgb888(SOURCE, Some([red, green, blue]))
}

impl Console {
    /// The line at `ended` ended with the tick of the last pixel clock. `pixel`
    /// is the length of a pixel clock.
    pub fn line_ended(&mut self, ended: Spg, pixel: u64, field: bool) {
        let end = self.schedule.raster;
        if self.pending.wanted {
            self.read_line(ended, pixel, end);
        }
        self.beam.end_line(&self.board.core, ended, end, field);
    }

    /// The console was reset, so the picture starts again. What there was of
    /// the present field is a short field.
    pub fn picture_restarts(&mut self) {
        let position = self.board.spg;
        if position != Spg::default() {
            self.line_ended(position, self.pixel(), true);
        }
    }

    fn read_line(&mut self, position: Spg, pixel: u64, end: u64) {
        let origin = self.beam.line.min(end);
        let regs = &self.board.core;
        let (field2, line) = (position.field2(), position.line());
        let picture = Picture::new(regs, field2);
        let dot = picture.pixel_clocks;
        let mut pixels = core::mem::take(&mut self.pending.line);
        let mut row = Row {
            pending: &mut self.pending,
            raster: u16::try_from(line).unwrap_or(LINES),
            origin,
            at: origin,
            end,
            pixel,
        };
        for piece in pieces(regs, field2, line) {
            let clocks = piece.clocks.end - piece.clocks.start;
            match piece.first {
                Dot::Black => row.dots(clocks, clocks, |_| BLANK),
                Dot::Border => {
                    let code = colour(border_colour(regs));
                    row.dots(clocks, dot, |_| code);
                }
                Dot::Pixel(_) => {
                    // The picture is one piece, so it starts with its first
                    // pixel.
                    pixels.clear();
                    pixels.resize(clocks.div_ceil(dot) as usize, Output::default());
                    let memory = self.memory.texture.bytes();
                    graphics::read_line(regs, memory, &picture, line, &mut pixels);
                    if let Some(address) = picture.line_start(line) {
                        row.pending.shown.push(ShownLine {
                            raster: row.raster,
                            turn: (line - picture.first_line) % picture.line_repeat,
                            repeat: picture.line_repeat,
                            start: row.at - origin,
                            period: u64::from(dot) * pixel,
                            pixels: u32::try_from(pixels.len()).unwrap_or(0),
                            address,
                            control: regs.read(FB_R_CTRL),
                        });
                    }
                    row.dots(clocks, dot, |n| {
                        PixelCode::rgb888(SOURCE, Some(pixels[n as usize].colour))
                    });
                }
            }
        }
        // The program made the line longer than its registers say now.
        row.fill();
        self.pending.line = pixels;
    }

    /// Makes the frames of sound before `tick`. Frame n belongs to tick n of
    /// the grid.
    pub fn sound_to(&mut self, tick: u64) {
        while self.sound.next * FRAME < tick {
            let limits = (i32::from(i16::MIN), i32::from(i16::MAX));
            let frame = self
                .sound
                .filter
                .pull()
                .map(|side| i16::try_from(side.clamp(limits.0, limits.1)).unwrap_or_default());
            self.pending.frames.push(frame);
            self.sound.next += 1;
        }
    }

    /// A sample leaves the sound chip at `tick`.
    pub fn sample(&mut self, tick: u64, sample: [i16; 2]) {
        self.sound_to(tick);
        self.sound.filter.push(sample);
    }

    /// Hands out everything there is. `renderer` hears where the pixels came
    /// from.
    pub fn deliver(&mut self, sink: &mut impl FrameSink, renderer: Option<&dyn FrameRenderer>) {
        let pending = &mut self.pending;
        if let Some(renderer) = renderer
            && !pending.shown.is_empty()
        {
            renderer.shown(&pending.shown);
        }
        let mut codes = &pending.codes[..];
        for run in &pending.spans {
            let (now, rest) = codes.split_at(run.count);
            codes = rest;
            sink.raster_span(run.origin, run.span, now);
        }
        if !pending.frames.is_empty() {
            sink.pcm(PcmBatch {
                first: self.sound.next - pending.frames.len() as u64,
                rate: RATE,
                frames: &pending.frames,
            });
        }
        pending.clear();
    }
}

/// Fields that have ended since power on.
pub const fn fields_completed(system: &System<Dc>) -> u64 {
    system.machine().console.beam.fields
}

/// Index of the next frame of sound.
pub const fn audio_position(system: &System<Dc>) -> u64 {
    system.machine().console.sound.next
}

/// The first cut after the end of the present field, if the program leaves the
/// video registers alone.
pub fn field_candidate(system: &System<Dc>) -> Option<Time> {
    let console = &system.machine().console;
    let clocks = console.board.spg.clocks_to_field(&console.board.core);
    let end = console.schedule.raster + u64::from(clocks) * console.pixel();
    let target = Time::dc(Machine::normalize(end + 1));
    DcTimebase.is_live(target).then_some(target)
}

/// The last field that ended, with the lines that `writer` has captured.
pub fn finish_field<'a>(system: &System<Dc>, writer: FieldWriter<'a>) -> Option<Field<'a>> {
    let machine = system.machine();
    let beam = &machine.console.beam;
    let index = beam.fields.checked_sub(1)?;
    let FieldFacts {
        start,
        lines,
        interlaced,
        field2,
        pal,
    } = beam.last;
    let mut field = writer.finish(FieldInfo {
        index,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: match machine.console.profile.broadcast {
            _ if pal => VideoStandard::Pal,
            Broadcast::PalM => VideoStandard::PalM,
            Broadcast::Ntsc | Broadcast::Pal | Broadcast::PalN => VideoStandard::Ntsc,
        },
        start,
        end: beam.field,
        parity: match (interlaced, field2) {
            (false, _) => Parity::Progressive,
            (true, false) => Parity::Even,
            (true, true) => Parity::Odd,
        },
        aligned: true,
        start_cut: None,
    });
    field.source = SOURCE;
    let first = field.lines.first();
    field.info.aligned = first.is_some_and(|line| line.raster == 0 && line.origin == start);
    if !field.info.aligned {
        // The capture began inside the field, at the start of a line.
        let console = &machine.console;
        field.info.start_cut = first.map(|line| FieldCut {
            raster: line.raster,
            offset: 0,
            line_ticks: u64::from(line_clocks(&console.board.core)) * console.pixel(),
        });
    }
    field.info.complete &= field.info.aligned
        && field.lines.len() == usize::from(lines)
        && (0..lines)
            .zip(field.lines)
            .all(|(raster, line)| line.raster == raster);
    Some(field)
}
