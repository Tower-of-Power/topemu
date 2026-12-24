// SPDX-License-Identifier: MPL-2.0
//! Our half of the differential run described in
//! `docs/research/channelf/oracle.md`: a project-authored firmware, and the
//! trace and frame buffer this crate gets from it.
//!
//! ```text
//! oracle firmware DIR   write the program as the two firmware chips
//! oracle trace FILE     write one line per instruction
//! oracle cells FILE     write the frame buffer after the program ends
//! ```

use std::{
    env,
    error::Error,
    fmt::Write as _,
    fs::{self, File},
    io::{BufWriter, Write as _},
    path::Path,
};

use top_channelf::{
    Timing,
    board::Board,
    ports::Panel,
    slot::Empty,
    video::{CELLS, cell},
};
use top_f8::ROM_LEN;
use top_state::MemId;

const FIRMWARE_LEN: usize = 2 * ROM_LEN;
/// Where the straight run of pseudo-random instructions ends.
const RANDOM_END: usize = 0x06c0;
const CELL_COUNT: u8 = 64;
/// More than the program needs, in CPU clocks.
const RUN_CLOCKS: u64 = 60_000;

/// A 16-bit Galois shift register; the program is the same on every run.
struct Random(u16);

impl Random {
    fn byte(&mut self) -> u8 {
        for _ in 0..8 {
            let feedback = if self.0 & 1 == 0 { 0 } else { 0xb400 };
            self.0 = (self.0 >> 1) ^ feedback;
        }
        self.0.to_le_bytes()[0]
    }
}

/// Appends one pseudo-random instruction. Left out: calls and jumps, which
/// have a fixed section; the ports; `XDC`, which nothing on the console
/// board carries out; and the opcodes no manual defines. DC0 and PC1 stay
/// inside the firmware pages: elsewhere no chip answers a register
/// read-back, which the reference does not model.
fn instruction(random: &mut Random, code: &mut Vec<u8>) {
    let opcode = loop {
        let opcode = random.byte();
        let undefined = matches!(opcode >> 4, 0x3 | 0x4 | 0x5 | 0xc..=0xf) && opcode & 0xf == 0xf;
        let left_out = matches!(
            opcode,
            0x0c | 0x0d | 0x1c | 0x26..=0x29 | 0x2c..=0x2f | 0xa0..=0xbf
        );
        if !undefined && !left_out {
            break opcode;
        }
    };
    match opcode {
        // LR P,K: LIS 3; LR KU,A before it.
        0x09 => code.extend([0x73, 0x04]),
        // LR DC,Q: LIS 3; LR QU,A before it.
        0x0f => code.extend([0x73, 0x06]),
        // LR DC,H: LIS 3; LR HU,A before it.
        0x10 => code.extend([0x73, 0x5a]),
        // ADC: DCI 02xx; LI xx before it.
        0x8e => code.extend([0x2a, 0x02, random.byte(), 0x20, random.byte()]),
        _ => {}
    }
    code.push(opcode);
    match opcode {
        0x20..=0x25 => code.push(random.byte()),
        0x2a => code.extend([random.byte() & 0x03, random.byte()]),
        // A branch over one byte, which must be an instruction by itself.
        0x80..=0x87 | 0x8f | 0x90..=0x9f => code.extend([0x02, 0x1f]),
        _ => {}
    }
}

fn firmware() -> Vec<u8> {
    let mut random = Random(0xace1);
    // Clear the scratchpad: LI 3F; LR IS,A; CLR; LR S,A; LR A,IS; AI FF;
    // LR IS,A; BC to the CLR; LR S,A as the last instruction.
    let mut code = vec![
        0x20, 0x3f, 0x0b, 0x70, 0x5c, 0x0a, 0x24, 0xff, 0x0b, 0x82, 0xf9,
    ];
    // Known registers: LI 0; LR J,W; LR P,K; DCI 0000.
    code.extend([0x20, 0x00, 0x1e, 0x09, 0x2a, 0x00, 0x00]);
    while code.len() < RANDOM_END {
        instruction(&mut random, &mut code);
    }
    // PI to a subroutine that saves the return in K, calls POP through a
    // second level and comes back with PK.
    let here = u16::try_from(code.len()).expect("a short program");
    // here: PI sub; JMP video; sub: LR K,P; PI leaf; PK; leaf: INC; POP.
    let (sub, leaf, video) = (here + 6, here + 11, here + 13);
    let far = |opcode: u8, target: u16| {
        let [high, low] = target.to_be_bytes();
        [opcode, high, low]
    };
    code.extend(far(0x28, sub));
    code.extend(far(0x29, video));
    code.push(0x08);
    code.extend(far(0x28, leaf));
    code.push(0x0c);
    code.extend([0x1f, 0x1c]);
    // LI count; LR 0,A; DCI table; then per cell LM, OUTS for ports 1, 4
    // and 5, a strobe on port 0 and a wait of more than one scanline; at
    // the end a branch to itself.
    let draw = [
        0x16, 0xb1, 0x16, 0xb4, 0x16, 0xb5, 0x20, 0x20, 0xb0, 0x70, 0xb0, 0x20, 0x08, 0x51, 0x31,
        0x94, 0xfe, 0x30, 0x94, 0xed, 0x90, 0xff,
    ];
    code.extend([0x20, CELL_COUNT, 0x50]);
    let table = u16::try_from(code.len() + 3 + draw.len()).expect("a short program");
    code.extend(far(0x2a, table));
    code.extend(draw);
    for _ in 0..CELL_COUNT {
        // Colour, then column and row as the complement the ports want.
        code.extend([
            random.byte() & 0xc0,
            random.byte() & 0x7f,
            random.byte() & 0x3f,
        ]);
    }
    assert!(code.len() <= FIRMWARE_LEN, "the program is too long");
    code.resize(FIRMWARE_LEN, 0x2b);
    code
}

/// Runs the firmware and returns the board and the trace.
fn run() -> (Board, String) {
    let code = firmware();
    let page = |index: usize| {
        let mut rom = Box::new([0; ROM_LEN]);
        rom.copy_from_slice(&code[index * ROM_LEN..][..ROM_LEN]);
        rom
    };
    let cells = MemId {
        path: *b"CELL",
        key: 0,
    };
    let mut board = Board::new(Timing::FIRST_NTSC, [page(0), page(1)], cells);
    // The reference starts with every cell on the background.
    for index in 0..CELLS {
        let stored = board.video_mut().cells_mut().set(index, cell::BACKGROUND);
        assert!(stored, "the index is in range");
    }
    let mut trace = String::new();
    let mut clocks = 0;
    while clocks < RUN_CLOCKS {
        let (cycle, closed) = board.step_cycle(&mut Empty, Panel::default());
        clocks += u64::from(cycle.length.phi());
        if closed {
            // The next opcode is already in the CPU, so PC0 is one ahead.
            let address = &board.firmware()[0].state().address;
            let registers = board.cpu().registers();
            write!(
                trace,
                "{:04X} {:02X} {:02X} {:02X} {:04X} {:04X} {clocks}",
                address.pc0.wrapping_sub(1),
                registers.a,
                registers.w,
                registers.isar,
                address.pc1,
                address.dc0,
            )
            .expect("writing to a string");
            for byte in &registers.scratchpad[..16] {
                write!(trace, " {byte:02X}").expect("writing to a string");
            }
            trace.push('\n');
        }
    }
    (board, trace)
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [command, path] = arguments.as_slice() else {
        return Err("usage: oracle firmware DIR | trace FILE | cells FILE".into());
    };
    match command.as_str() {
        "firmware" => {
            let code = firmware();
            let (first, second) = code.split_at(ROM_LEN);
            fs::write(Path::new(path).join("sl31253.rom"), first)?;
            fs::write(Path::new(path).join("sl31254.rom"), second)?;
        }
        "trace" => fs::write(path, run().1)?,
        "cells" => {
            let (board, _) = run();
            let mut file = BufWriter::new(File::create(path)?);
            for row in 0..64 {
                for column in 0..128 {
                    let cell = board.video().cell(column, row).unwrap_or(0);
                    // The reference keeps the pin levels, the complement.
                    file.write_all(&[!cell & 3])?;
                }
            }
            file.flush()?;
        }
        other => return Err(format!("unknown command {other}").into()),
    }
    Ok(())
}
