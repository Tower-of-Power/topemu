// SPDX-License-Identifier: MPL-2.0
//! Our half of the differential run described in
//! `docs/research/channelf/oracle.md`: a project-authored firmware
//! (`testroms/channelf/oracle.rs`), and the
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

use top_channelf::{Timing, board::Board, ports::Panel, slot::Empty};
use top_f8::ROM_LEN;
use top_state::MemId;

#[path = "../../../testroms/channelf/oracle.rs"]
mod program;

/// More than the program needs, in CPU clocks.
const RUN_CLOCKS: u64 = 60_000;

/// Runs the firmware and returns the board and the trace.
fn run() -> (Board, String) {
    let code = program::firmware();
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
            let code = program::firmware();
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
