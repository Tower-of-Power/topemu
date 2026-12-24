// SPDX-License-Identifier: MPL-2.0
//! The audio codec with its two DMA channels, and the way of the sound to the
//! host (crate notes 27 to 29).
//!
//! # Wires
//!
//! ```text
//! block 0x14000   a register every 16 bytes, little-endian words
//! DMA channel 8   output, 4 bytes for each sample
//! DMA channel 9   input, 4 bytes for each sample
//! ```
//!
//! These wires are `reference` (MAME `43299ee9`, `apple/heathrow.cpp` 60-87,
//! 170-176 and 1160-1179). What the crate notes say about samples and buffers is a `choice`
//! where they mark it.

use alloc::vec::Vec;

use top_audio::{CdResampler, RATE};
use top_awacs::{Awacs, CLOCK_HZ, REVISION_AWACS, Register};
use top_bus::av::{FrameSink, PcmBatch};
use top_pippin::dma::Channel;
use top_ppc::Bus;
use top_state::Pod;
use top_time::PippinTimebase;

/// Codec clocks between two edges. All eight sample periods are a multiple.
const EDGE_CLOCKS: u32 = 256;
/// Ticks between two edges: half a sample at 44,100 Hz.
const EDGE: u64 = PippinTimebase::SOUND_SAMPLE / 2;
const FRAME: u64 = PippinTimebase::HOST_SAMPLE;
const _: () = assert!(
    EDGE * CLOCK_HZ as u64 == EDGE_CLOCKS as u64 * PippinTimebase::TICKS_PER_SECOND
        && FRAME * RATE as u64 == PippinTimebase::TICKS_PER_SECOND
);
/// Frames that wait before the host gets them.
const BATCH: usize = 256;

/// The bytes of one sample between a channel and the codec.
#[derive(Clone, Copy, Pod)]
pub(crate) struct Buffer {
    #[id(1)]
    bytes: [u8; 4],
    /// Bytes that have come in, or that are still to go out.
    #[id(2)]
    count: u8,
}

impl Buffer {
    const EMPTY: Self = Self {
        bytes: [0; 4],
        count: 0,
    };

    const fn is_valid(self) -> bool {
        self.count <= 4
    }
}

/// The codec and its side of the channels.
#[derive(Clone, Copy, Pod)]
pub(crate) struct CodecScalars {
    #[id(1)]
    codec: Awacs,
    /// Tick of the next edge.
    #[id(2)]
    edge: u64,
    #[id(3)]
    output: Buffer,
    #[id(4)]
    input: Buffer,
    /// What the codec gives out since its last sample.
    #[id(5)]
    level: [i16; 2],
}

impl CodecScalars {
    const fn new() -> Self {
        Self {
            codec: Awacs::new(REVISION_AWACS),
            edge: EDGE,
            output: Buffer::EMPTY,
            input: Buffer::EMPTY,
            level: [0; 2],
        }
    }

    /// Whether the codec can be in this state, whenever that is.
    pub(crate) fn is_valid(&self) -> bool {
        self.codec.is_valid()
            && self.output.is_valid()
            && self.input.is_valid()
            && self.edge != 0
            && self.edge % EDGE == 0
    }

    /// Whether the edges up to the cut have happened, and no other.
    pub(crate) fn has_reached(&self, cut: u64) -> bool {
        self.edge > cut && self.edge - EDGE <= cut
    }
}

/// The way from the codec to the 48 kHz grid of the host.
#[derive(Clone, Copy, Pod)]
pub(crate) struct PathScalars {
    #[id(1)]
    filter: CdResampler,
    /// The level in the first half of the present 44,100 Hz step.
    #[id(2)]
    first: [i16; 2],
    /// Number of the next frame. Frame n belongs to tick n of the grid.
    #[id(3)]
    pub(crate) frame: u64,
}

impl PathScalars {
    const fn new() -> Self {
        Self {
            filter: CdResampler::SILENT,
            first: [0; 2],
            frame: 0,
        }
    }

    pub(crate) const fn is_valid(&self) -> bool {
        self.filter.valid()
    }

    /// Whether the frames before the cut are out, and no other.
    pub(crate) const fn has_reached(&self, cut: u64) -> bool {
        self.frame == cut.div_ceil(FRAME)
    }

    /// Makes the frames before `tick`.
    fn advance(&mut self, tick: u64, frames: &mut Vec<[i16; 2]>) {
        while self.frame * FRAME < tick {
            let frame = self.filter.pull();
            frames.push(frame.map(|side| side.clamp(i16::MIN.into(), i16::MAX.into()) as i16));
            self.frame += 1;
        }
    }
}

/// The codec and everything behind it.
pub struct Sound {
    unit: CodecScalars,
    path: PathScalars,
    /// What the drive gives out at the next edge that ends a step, once the
    /// drive has come there. Not part of the state: a run uses it before it
    /// ends.
    disc: Option<[i16; 2]>,
    /// The last frames made, not handed out yet. Not part of the state: a run
    /// empties it before it ends.
    frames: Vec<[i16; 2]>,
}

impl Sound {
    pub(crate) const fn new() -> Self {
        Self {
            unit: CodecScalars::new(),
            path: PathScalars::new(),
            disc: None,
            frames: Vec::new(),
        }
    }

    #[must_use]
    pub const fn codec(&self) -> &Awacs {
        &self.unit.codec
    }

    pub(crate) const fn scalars(&self) -> (CodecScalars, PathScalars) {
        (self.unit, self.path)
    }

    /// Takes a state that the checks above have passed.
    pub(crate) fn load(&mut self, unit: &CodecScalars, path: &PathScalars) {
        (self.unit, self.path) = (*unit, *path);
        self.disc = None;
        self.frames.clear();
    }

    /// The tick by `now` at which the sound of the disc is due.
    pub(crate) fn disc_due(&self, now: u64) -> Option<u64> {
        let edge = self.unit.edge;
        let step = if edge % (2 * EDGE) == 0 {
            edge
        } else {
            edge + EDGE
        };
        (step <= now && self.disc.is_none()).then_some(step)
    }

    /// Takes the sound of the disc at the tick of [`Self::disc_due`].
    pub(crate) const fn hear_disc(&mut self, sample: [i16; 2]) {
        self.disc = Some(sample);
    }

    /// Runs the codec to tick `now` and the edges on it.
    pub(crate) fn run(&mut self, now: u64) {
        while self.unit.edge <= now {
            self.path.advance(self.unit.edge, &mut self.frames);
            self.edge();
        }
    }

    /// As [`Self::run`], with the frames before `now`: the end of a run.
    pub(crate) fn finish(&mut self, now: u64) {
        self.run(now);
        self.path.advance(now, &mut self.frames);
    }

    /// One edge (crate notes 27 and 28).
    fn edge(&mut self) {
        let Self {
            unit, path, disc, ..
        } = self;
        let number = unit.edge / EDGE;
        unit.edge += EDGE;
        let step = number % 2 == 0;
        if step {
            let [left, right] = path.first;
            let mean = |a: i16, b: i16| ((i32::from(a) + i32::from(b)) >> 1) as i16;
            let codec = [mean(left, unit.level[0]), mean(right, unit.level[1])];
            let disc = disc.take().unwrap_or_default();
            path.filter.push([
                codec[0].saturating_add(disc[0]),
                codec[1].saturating_add(disc[1]),
            ]);
        }
        if number % u64::from(unit.codec.sample_clocks() / EDGE_CLOCKS) == 0 {
            let sample = (unit.output.count == 4).then_some(unit.output.bytes);
            if sample.is_some() {
                unit.output.count = 0;
            }
            unit.level = unit.codec.play(sample).a;
            if unit.input.count == 0 {
                unit.input = Buffer {
                    bytes: unit.codec.record(),
                    count: 4,
                };
            }
        }
        if step {
            path.first = unit.level;
        }
    }

    /// The register at an offset in the block of the codec.
    const fn register(offset: u32) -> Option<Register> {
        if offset % 0x10 == 0 {
            Register::from_number(offset / 0x10)
        } else {
            None
        }
    }

    /// Reads the register at the word `offset`. `None` when there is none.
    pub(crate) fn read(&self, offset: u32) -> Option<u32> {
        Self::register(offset).map(|register| self.unit.codec.read(register))
    }

    /// Writes a register. Returns `false` when there is none.
    pub(crate) fn write(&mut self, offset: u32, value: u32) -> bool {
        let register = Self::register(offset);
        if let Some(register) = register {
            self.unit.codec.write(register, value);
        }
        register.is_some()
    }

    /// Takes bytes from the output channel until a sample waits.
    pub(crate) fn fill<B: Bus>(&mut self, channel: &mut Channel, bus: &mut B) {
        let buffer = &mut self.unit.output;
        while let Some(place) = buffer.bytes.get_mut(usize::from(buffer.count)) {
            let Some(byte) = channel.take(bus) else {
                break;
            };
            *place = byte;
            buffer.count += 1;
        }
    }

    /// Gives the input channel what is left of the last sample.
    pub(crate) fn drain<B: Bus>(&mut self, channel: &mut Channel, bus: &mut B) {
        let buffer = &mut self.unit.input;
        while buffer.count > 0 {
            let byte = buffer.bytes[usize::from(4 - buffer.count)];
            if !channel.put(bus, byte) {
                break;
            }
            buffer.count -= 1;
        }
    }

    /// The reset line of the board. The way to the host goes on.
    pub(crate) fn reset(&mut self) {
        self.disc = None;
        self.unit = CodecScalars {
            edge: self.unit.edge,
            ..CodecScalars::new()
        };
    }

    /// Hands out the frames, if there are many or a run ends.
    pub(crate) fn deliver(&mut self, sink: &mut impl FrameSink, all: bool) {
        if self.frames.len() < if all { 1 } else { BATCH } {
            return;
        }
        sink.pcm(PcmBatch {
            first: self.path.frame - self.frames.len() as u64,
            rate: RATE,
            frames: &self.frames,
        });
        self.frames.clear();
    }

    /// Puts the clocks at a tick, for a test far from tick zero.
    #[cfg(test)]
    pub(crate) fn skip_to(&mut self, tick: u64) {
        self.unit.edge = (tick / EDGE + 1) * EDGE;
        self.path.frame = tick.div_ceil(FRAME);
    }
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
