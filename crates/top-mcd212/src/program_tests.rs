// SPDX-License-Identifier: MPL-2.0
//! Whole fields drawn from programs of our own: field and line control lists,
//! coded pictures and processor registers.
//!
//! The programs and the hashes come from `tools/mcd212_programs.py`, which
//! draws them with a second model written from the documents. A difference is
//! a disagreement between the two, not a changed golden value.

extern crate std;

use std::{vec, vec::Vec};

use crate::Mcd212;
use crate::beam::Line;
use crate::programs::PROGRAMS;
use crate::regs::{self, Channel};
use crate::render::LINE_PIXELS;

/// Longwords in memory, repeated `times` times every `stride` bytes.
pub struct List {
    pub address: u32,
    pub stride: u32,
    pub times: u32,
    pub words: &'static [u32],
}

/// Coded picture: the high bytes of a linear congruential sequence, each
/// masked with `keep` and joined with `add`.
pub struct Noise {
    pub address: u32,
    pub count: usize,
    pub seed: u16,
    pub keep: u8,
    pub add: u8,
}

pub struct Program {
    pub name: &'static str,
    pub dcr: u16,
    pub csr: u16,
    /// Per channel.
    pub ddr: [u16; 2],
    pub fields: usize,
    pub lists: &'static [List],
    pub noise: &'static [Noise],
    pub hash: u64,
}

/// Bytes of one DRAM bank, and the distance of the banks.
const BANK: usize = 0x8_0000;
const BANK_BASE: u32 = 0x20_0000;

struct Dram(Vec<u8>);

impl Dram {
    fn new(program: &Program) -> Self {
        let mut dram = Self(vec![0; 2 * BANK]);
        for list in program.lists {
            for time in 0..list.times {
                let start = Self::index(list.address + time * list.stride);
                let target = dram.0[start..].chunks_exact_mut(4);
                for (bytes, word) in target.zip(list.words) {
                    bytes.copy_from_slice(&word.to_be_bytes());
                }
            }
        }
        for noise in program.noise {
            let start = Self::index(noise.address);
            let mut x = noise.seed;
            for byte in &mut dram.0[start..start + noise.count] {
                x = x.wrapping_mul(25173).wrapping_add(13849);
                *byte = x.to_be_bytes()[0] & noise.keep | noise.add;
            }
        }
        dram
    }

    fn index(address: u32) -> usize {
        let (bank, offset) = (address / BANK_BASE, address % BANK_BASE);
        assert!(bank < 2 && (offset as usize) < BANK, "{address:x}");
        bank as usize * BANK + offset as usize
    }

    fn word(&self, address: u32) -> u32 {
        let at = Self::index(address);
        u32::from_be_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }
}

fn next_line(chip: &mut Mcd212, dram: &Dram) -> Line {
    let left = chip.clk_to_line();
    chip.advance(left, |_, address| dram.word(address))
        .expect("a line starts")
}

/// The chip on the last line before an odd field, with the program's
/// registers written.
fn start(program: &Program, dram: &Dram) -> Mcd212 {
    let mut chip = Mcd212::new();
    let one = Channel::One.register_base();
    let two = Channel::Two.register_base();
    let format = program.dcr & (regs::DCR_CF | regs::DCR_FD | regs::DCR_SM);
    chip.write_word(one + regs::DCR, format);
    chip.write_word(one + regs::CSR, program.csr);
    let last = chip.raster().active_lines() - 1;
    while next_line(&mut chip, dram) != Line::Active(last) {}
    chip.write_word(one + regs::DDR, program.ddr[0]);
    chip.write_word(two + regs::DDR, program.ddr[1]);
    chip.write_word(two + regs::DCR, program.dcr);
    chip.write_word(one + regs::DCR, program.dcr);
    chip
}

fn picture_hash(program: &Program) -> u64 {
    let dram = Dram::new(program);
    let mut chip = start(program, &dram);
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut out = [0; LINE_PIXELS];
    for field in 0..program.fields {
        let first = next_line(&mut chip, &dram);
        assert_eq!(first, Line::Retrace { field_start: true });
        let mut rows = chip.raster().active_lines();
        while rows > 0 {
            if matches!(next_line(&mut chip, &dram), Line::Retrace { .. }) {
                continue;
            }
            rows -= 1;
            let width = chip
                .draw_line(|_, address| dram.0[Dram::index(address)], &mut out)
                .expect("an active line");
            if field + 2 >= program.fields {
                for byte in out[..width].iter().flat_map(|pixel| pixel.to_be_bytes()) {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
    }
    hash
}

#[test]
fn programs_draw_what_the_second_model_draws() {
    let wrong: Vec<_> = PROGRAMS
        .iter()
        .filter(|program| picture_hash(program) != program.hash)
        .map(|program| program.name)
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
