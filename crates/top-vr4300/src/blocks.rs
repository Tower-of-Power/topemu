// SPDX-License-Identifier: MPL-2.0
//! Proved decoded blocks (ADR-0059 §9 C, amended by ADR-0076).
//!
//! A block holds the results of `decode`, `Unit::of` and `word_clocks` for
//! the eight words of one instruction line. Only the word determines these
//! results. The model still translates each fetch, checks the tag and reads
//! the word from the instruction cache. Reuse an entry only on a cache hit
//! with that same word. If a `CACHE` fill or state load changes a word,
//! rebuild the block from the current line on demand, without a bus request.
//!
//! Uncached fetches and instructions resuming after a wait use the scalar
//! decoder. Execution, including interrupt checks before each instruction,
//! delay slots, interlocks and exception entry, stays in the shared step loop.

use alloc::{boxed::Box, vec};

use crate::bus::INSTRUCTION_LINE;
use crate::cache::{InstructionCache, LINES, Place};
use crate::decode::Unit;
use crate::{Op, decode, word_clocks};

const WORDS: usize = INSTRUCTION_LINE as usize / 4;

#[derive(Clone, Copy)]
pub(crate) struct Decoded {
    pub word: u32,
    pub op: Op,
    pub unit: Unit,
    pub clocks: u32,
}

impl Decoded {
    pub(crate) const fn new(word: u32) -> Self {
        let op = decode(word);
        Self {
            word,
            op,
            unit: Unit::of(op),
            clocks: word_clocks(op, word),
        }
    }
}

/// Optional host storage for [`crate::Cpu::part_with_blocks`]. No part of
/// this table is saved. It can be reused across a reset or restore.
pub struct DecodedBlocks {
    lines: Box<[[Decoded; WORDS]]>,
}

impl Default for DecodedBlocks {
    fn default() -> Self {
        Self {
            lines: vec![[Decoded::new(0); WORDS]; LINES].into(),
        }
    }
}

impl DecodedBlocks {
    pub(crate) fn fill(&mut self, cache: &InstructionCache, place: Place) {
        let line = InstructionCache::line(place);
        self.lines[line] = core::array::from_fn(|i| Decoded::new(cache.word(line, i)));
    }

    /// Called only after the model found a valid line for this fetch.
    pub(crate) fn at(&mut self, cache: &InstructionCache, place: Place, word: u32) -> Decoded {
        let line = InstructionCache::line(place);
        let offset = InstructionCache::offset(place);
        let entry = self.lines[line][offset];
        if entry.word == word {
            return entry;
        }
        self.fill(cache, place);
        self.lines[line][offset]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bus, Cpu, Part, Step};

    struct Increments;

    impl Bus for Increments {
        fn read(&mut self, _: u32, bytes: u32) -> u64 {
            assert_eq!(bytes, 8);
            0x2421_0001_2421_0001 // ADDIU r1, r1, 1 twice
        }

        fn write(&mut self, _: u32, _: u32, _: u64) {
            panic!("unexpected write");
        }
    }

    #[test]
    fn a_fetch_decodes_the_line_and_hits_reuse_it_until_a_word_differs() {
        let mut cpu = Cpu::default();
        cpu.registers.pc = 0xffff_ffff_8000_0000;
        let mut blocks = DecodedBlocks::default();
        let part = |cpu: &mut Cpu, blocks: &mut DecodedBlocks| {
            cpu.part_with_blocks(&mut Increments, Some(blocks))
        };
        assert_eq!(part(&mut cpu, &mut blocks), Part::Wait(0));
        assert_eq!(blocks.lines[0].map(|d| d.op), [Op::Addiu; WORDS]);
        // A restored line differs only in the last pair of words. Earlier
        // hits reuse their entries without decoding the rest again.
        cpu.instructions.data[3] = 0;
        for _ in 0..6 {
            assert_eq!(part(&mut cpu, &mut blocks), Part::End(Step::Done(1)));
        }
        assert_eq!(cpu.registers.get(1), 6);
        assert_eq!(blocks.lines[0][7].op, Op::Addiu);
        assert_eq!(part(&mut cpu, &mut blocks), Part::End(Step::Done(1)));
        assert_eq!(blocks.lines[0][7].op, Op::Sll);
        assert_eq!(cpu.registers.get(1), 6);
    }
}
