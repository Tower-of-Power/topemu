// SPDX-License-Identifier: MPL-2.0
//! The chip behind its command interface: attributes, texture memory and
//! rasteriser together.
//!
//! [`Pipeline::execute`] runs a whole command at once. A machine that stops
//! inside a primitive uses [`Rasterizer::start`] and [`Rasterizer::step`]
//! with the same parts instead.
//!
//! The noise source moves on by the clocks that each of these returns. A
//! machine adds the clocks between commands with [`crate::Noise::pass`], and
//! with [`Rasterizer::start`] also those of the command's words.

use crate::command::Opcode;
use crate::cost;
use crate::framebuffer::Dram;
use crate::raster::Rasterizer;
use crate::state::{Attributes, Tmem};
use top_state::pod_struct;

/// Chunk name of [`Pipeline`] in a saved state, registered in
/// `schemas/n64.lock`.
pub const PIPELINE_CHUNK: [u8; 4] = *b"N6DP";
/// Version of the layout of [`Pipeline`].
pub const PIPELINE_VERSION: u16 = 2;

/// Everything between a command word and main memory.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pipeline {
    pub attributes: Attributes,
    pub tmem: Tmem,
    pub rasterizer: Rasterizer,
}

impl Pipeline {
    /// Runs one command, given with all its words. Returns its cost in RCP
    /// clocks. A chip that has stopped ignores it. `SyncFull` has no effect
    /// here: the machine raises the interrupt.
    pub fn execute(&mut self, words: &[u64], memory: &mut impl Dram) -> u32 {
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
            _ => return clocks + self.rasterizer.draw(attributes, tmem, memory, words),
        };
        self.rasterizer.noise.pass(u64::from(rows));
        clocks + rows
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
