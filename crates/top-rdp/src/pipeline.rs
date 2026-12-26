// SPDX-License-Identifier: MPL-2.0
//! The chip behind its command interface: attributes, texture memory and
//! rasteriser together.
//!
//! [`Pipeline::execute`] runs a whole command at once. A machine that stops
//! inside a primitive uses [`Pipeline::begin`] and [`Pipeline::line`].
//!
//! The noise source moves on by the clocks that each of these returns. A
//! machine adds the clocks between commands with [`crate::Noise::pass`].

use crate::batch::{BandMemory, BatchQueue};
use crate::command::Opcode;
use crate::cost;
use crate::framebuffer::Dram;
use crate::raster::{Prepared, Rasterizer};
use crate::state::{Attributes, Tmem};
use top_bus::work::Workers;
use top_state::pod_struct;

/// Chunk name of [`Pipeline`] in a saved state, registered in
/// `schemas/n64.lock`.
pub const PIPELINE_CHUNK: [u8; 4] = *b"N6DP";
/// Version of the layout of [`Pipeline`].
pub const PIPELINE_VERSION: u16 = 2;

/// Everything between a command word and main memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pipeline {
    pub attributes: Attributes,
    pub tmem: Tmem,
    pub rasterizer: Rasterizer,
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::blank()
    }
}

impl Pipeline {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            attributes: Attributes::blank(),
            tmem: Tmem::default(),
            rasterizer: Rasterizer::default(),
        }
    }
}

impl Pipeline {
    /// Runs one command, given with all its words. Returns its cost in RCP
    /// clocks. A chip that has stopped ignores it. `SyncFull` has no effect
    /// here: the machine raises the interrupt.
    pub fn execute(&mut self, words: &[u64], memory: &mut impl Dram) -> u32 {
        let clocks = self.begin(words, memory);
        if !self.rasterizer.is_active() {
            return clocks;
        }
        clocks + self.rasterizer.finish(&self.attributes, &self.tmem, memory)
    }

    /// Runs one command as [`Pipeline::execute`] does, but of a primitive only
    /// the start. [`Pipeline::line`] draws it, before the next command.
    pub fn begin(&mut self, words: &[u64], memory: &mut impl Dram) -> u32 {
        let Some(&word) = words.first() else {
            return 0;
        };
        if self.rasterizer.hung {
            return 0;
        }
        let opcode = Opcode::decode(word);
        let clocks = cost::command(opcode);
        self.rasterizer.noise.pass(u64::from(clocks));
        if self.attributes.apply(opcode, word) {
            return clocks;
        }
        if self.attributes.load_stops(opcode, word) {
            self.rasterizer.hung = true;
            return clocks;
        }
        let Self {
            attributes, tmem, ..
        } = self;
        let rows = match opcode {
            Opcode::LoadTlut => attributes.load_tlut(tmem, memory, word),
            Opcode::LoadBlock => attributes.load_block(tmem, memory, word),
            Opcode::LoadTile => attributes.load_tile(tmem, memory, word),
            _ => {
                self.rasterizer.start(attributes, words);
                return clocks;
            }
        };
        self.rasterizer.noise.pass(u64::from(rows));
        clocks + rows
    }

    /// Runs one command while respecting a queued render batch: settles before
    /// a texture load that reads queued pixels, before `SyncFull`, or when a
    /// load stops the chip, and marks TMEM or a new primitive on `batch`.
    pub fn begin_queued(
        &mut self,
        words: &[u64],
        memory: &mut impl BandMemory,
        batch: &mut BatchQueue,
        workers: &dyn Workers,
    ) -> u32 {
        let Some(&word) = words.first() else {
            return 0;
        };
        if self.rasterizer.hung {
            return 0;
        }
        let opcode = Opcode::decode(word);
        if opcode == Opcode::SyncFull
            || self.attributes.load_stops(opcode, word)
            || (!batch.is_empty() && self.attributes.color_image().size == 1)
        {
            batch.flush(&mut self.rasterizer, memory, workers);
        } else if matches!(
            opcode,
            Opcode::LoadTlut | Opcode::LoadBlock | Opcode::LoadTile
        ) {
            if !batch.is_empty() {
                let overlaps = self
                    .attributes
                    .load_range(opcode, word)
                    .is_none_or(|(start, len)| batch.touches(start, len));
                if overlaps {
                    batch.flush(&mut self.rasterizer, memory, workers);
                }
            }
            batch.mark_tmem_changed();
        }
        let clocks = self.begin(words, memory);
        if self.rasterizer.is_active() {
            batch.mark_new_primitive();
        }
        clocks
    }

    /// Draws the next line of the primitive in work, queuing it in `batch` when
    /// eligible. Callers with a single worker slot can call [`Self::line`]
    /// directly after flushing `batch`.
    pub fn line_queued(
        &mut self,
        memory: &mut impl BandMemory,
        prepared: &mut Prepared,
        batch: &mut BatchQueue,
        workers: &dyn Workers,
    ) -> Option<u32> {
        self.rasterizer.step_queued(
            &self.attributes,
            &self.tmem,
            memory,
            prepared,
            batch,
            workers,
        )
    }

    /// Draws the next line of the primitive in work and returns its cost, or
    /// `None` when there is none.
    pub fn line(&mut self, memory: &mut impl Dram, prepared: &mut Prepared) -> Option<u32> {
        self.rasterizer
            .step(&self.attributes, &self.tmem, memory, prepared)
    }

    /// Runs a command list. An incomplete last command is ignored.
    pub fn run(&mut self, mut list: &[u64], memory: &mut impl Dram) -> u32 {
        let mut clocks = 0;
        while let Some(&word) = list.first() {
            let Some((words, rest)) = list.split_at_checked(Opcode::decode(word).words()) else {
                break;
            };
            clocks += self.execute(words, memory);
            list = rest;
        }
        clocks
    }
}

pod_struct!(Pipeline { 1 => attributes: Attributes, 2 => tmem: Tmem, 3 => rasterizer: Rasterizer });
