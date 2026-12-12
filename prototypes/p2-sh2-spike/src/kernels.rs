// SPDX-License-Identifier: MPL-2.0

use crate::pair::{Pair, BANK_BYTES, FLAG, FRAME};
use crate::sh2::BYPASS;

pub const NAMES: [&str; 6] = [
    "cached-alu",
    "uncached-sdram",
    "cache-thrash",
    "comm-poll",
    "dma-burst",
    "fmv-write",
];

const NOP: u16 = 0x0009;

struct Program(Vec<u16>);

impl Program {
    fn op(&mut self, op: u16) {
        self.0.push(op);
    }

    fn regs(&mut self, op: u16, n: u16, m: u16) {
        self.op(op | (n << 8) | (m << 4));
    }

    fn add_imm(&mut self, n: u16, imm: i8) {
        self.op(0x7000 | (n << 8) | u16::from(imm as u8));
    }

    fn loop_to_start(&mut self, delay_slot: u16) {
        let disp = -(self.0.len() as i16 + 2);
        self.op(0xa000 | (disp as u16 & 0x0fff));
        self.op(delay_slot);
    }

    fn bf_to_start(&mut self) {
        let disp = -(self.0.len() as i16 + 2);
        self.op(0x8b00 | u16::from(i8::try_from(disp).unwrap() as u8));
    }
}

pub fn build(kernel: usize) -> Pair {
    let mut program = Program(Vec::new());
    let mut r = [[0; 16]; 2];
    match kernel {
        0 => {
            r[0][1] = 0x1234;
            r[1][1] = 0x4321;
            for _ in 0..15 {
                program.regs(0x300c, 0, 1); // ADD R1,R0
                program.regs(0x200a, 1, 0); // XOR R0,R1
            }
            program.loop_to_start(0x7001); // ADD #1,R0
        }
        1 => {
            for (id, regs) in r.iter_mut().enumerate() {
                regs[1] = BYPASS | (0x4000 + id as u32 * 4);
            }
            for _ in 0..8 {
                program.regs(0x6002, 0, 1); // MOV.L @R1,R0
                program.regs(0x300c, 2, 0);
            }
            program.loop_to_start(NOP);
        }
        2 => {
            for (id, regs) in r.iter_mut().enumerate() {
                for (i, reg) in regs[1..=5].iter_mut().enumerate() {
                    // Five tags compete for one set, away from code.
                    *reg = 0x4000 + (id * 0x4000 + i * 1024) as u32;
                }
            }
            for reg in 1..=5 {
                program.regs(0x6002, 0, reg);
                program.regs(0x200a, 6, 0);
            }
            program.loop_to_start(NOP);
        }
        3 => {
            for regs in &mut r {
                regs[1] = BYPASS | FLAG;
            }
            program.regs(0x6002, 0, 1); // Poll until different from last read.
            program.regs(0x3000, 0, 2); // CMP/EQ R2,R0
            program.op(0x89fc); // BT start
            program.regs(0x6003, 2, 0); // MOV R0,R2
            program.add_imm(3, 1);
            program.loop_to_start(NOP);
        }
        4 => {
            for (id, regs) in r.iter_mut().enumerate() {
                regs[3] = BYPASS | (0x10000 + id as u32 * 0x8000);
                regs[4] = BYPASS | (0x20000 + id as u32 * 0x8000);
            }
            program.regs(0x6003, 1, 3);
            program.regs(0x6003, 2, 4);
            for _ in 0..8 {
                program.regs(0x6006, 0, 1); // MOV.L @R1+,R0
                program.regs(0x2002, 2, 0); // MOV.L R0,@R2
                program.add_imm(2, 4);
            }
            program.loop_to_start(NOP);
        }
        5 => {
            for (id, regs) in r.iter_mut().enumerate() {
                regs[1] = FRAME + id as u32 * BANK_BYTES;
                regs[2] = regs[1] + BANK_BYTES;
                regs[3] = regs[1];
            }
            // One bank per CPU. Run a sequential packed-pixel write
            // stream, wrapping at the bank boundary.
            program.regs(0x2001, 1, 0); // MOV.W R0,@R1
            program.add_imm(1, 2);
            program.add_imm(0, 1);
            program.regs(0x3000, 1, 2);
            program.bf_to_start();
            program.regs(0x6003, 1, 3);
            program.loop_to_start(NOP);
        }
        _ => unreachable!("unknown benchmark kernel"),
    }
    Pair::new(&program.0, r, kernel == 3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::{EXACT, FAST};

    #[test]
    fn tables_and_cuts_agree() {
        for (kernel, name) in NAMES.iter().enumerate() {
            let mut exact = build(kernel);
            let mut fast = build(kernel);
            let mut split = build(kernel);
            exact.run::<true>(&EXACT, 4011);
            fast.run::<true>(&FAST, 4011);
            for cut in (1..4011).step_by(13).chain([4011]) {
                split.run::<true>(&FAST, cut);
            }
            assert!(exact == fast, "{name}: exact and fast diverged");
            assert!(fast == split, "{name}: cuts changed state or trace");
            let counts = fast.counts();
            assert!(counts.insns > 50);
            assert!(counts.sh2_bus > 0);
            assert_eq!(counts.stub_bus > 0, kernel == 3);
        }
    }
}
