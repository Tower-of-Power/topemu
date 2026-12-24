// SPDX-License-Identifier: MPL-2.0
//! The public processor and timing test programs on the whole machine.
//!
//! The programs stay outside the repository. They are read from
//! `$TOP_CORPUS_DIR/testroms/wswan` and must match `corpus/testroms/wswan.sha1`;
//! a missing program is skipped with a message.
//!
//! Both programs draw their text with the character code as the tile number,
//! so results are read from the program's own output, not from pictures.
//!
//! ```text
//! TOP_CORPUS_DIR=/path/to/corpus cargo test -p top-machine-wswan --test cpu_programs -- --nocapture
//! ```

use std::{fmt::Write as _, path::PathBuf};

use sha1::{Digest, Sha1};
use top_machine_wswan::{Cartridge, Machine};
use top_v30mz::Seg;
use top_wswan::{
    keys::Button,
    model::Model,
    timing::{CLOCKS_PER_LINE, LINES_PER_FRAME},
};

const CPU_TEST: &str = "wscputest-0.7.1/WSCpuTest.wsc";
const TIMING_TEST: &str = "wstimingtest-0.2.0/timingtest.ws";

/// The image of a pinned program, or `None` with a message when the corpus
/// does not have it.
fn program(name: &str) -> Option<Box<[u8]>> {
    let Some(corpus) = std::env::var_os("TOP_CORPUS_DIR").map(PathBuf::from) else {
        eprintln!("skipping {name}: TOP_CORPUS_DIR is unset");
        return None;
    };
    let Ok(image) = std::fs::read(corpus.join("testroms/wswan").join(name)) else {
        eprintln!("skipping {name}: not in the corpus");
        return None;
    };
    let expected = include_str!("../../../corpus/testroms/wswan.sha1")
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find(|&(_, path)| path == name)
        .expect("a pinned program")
        .0;
    let mut actual = String::new();
    for byte in Sha1::digest(&image) {
        write!(actual, "{byte:02x}").unwrap();
    }
    assert_eq!(actual, expected, "{name}");
    Some(image.into_boxed_slice())
}

/// Runs a frame without drawing. `watch` sees the machine before each step.
fn frame(machine: &mut Machine, mut watch: impl FnMut(&Machine)) {
    for _ in 0..LINES_PER_FRAME {
        while machine.line_clock < CLOCKS_PER_LINE {
            watch(machine);
            machine.step();
        }
        machine.next_line();
    }
}

// --- Processor test ------------------------------------------------------

/// Characters sent to software interrupt `0x10`, the output routine.
fn output(machine: &mut Machine, text: &mut String) {
    let ram = &machine.board.ram;
    let handler = (
        u16::from_le_bytes([ram[0x42], ram[0x43]]),
        u16::from_le_bytes([ram[0x40], ram[0x41]]),
    );
    frame(machine, |machine| {
        let regs = &machine.cpu.regs;
        if (regs.seg(Seg::Cs), regs.ip) == handler {
            // Bit 9 of the saved flags: the vertical blank handler, which
            // refreshes the counters on the screen, runs with it clear.
            let flags = usize::from(regs.gpr[4].wrapping_add(4));
            if machine.board.ram[flags + 1] & 0x02 != 0 && regs.reg8(0) != 0 {
                text.push(char::from(regs.reg8(0)));
            }
        }
    });
}

/// Runs until `tests` results are good. A failed one makes the program wait
/// for a button, so the end of the frames is a failure too.
fn until_good(machine: &mut Machine, text: &mut String, tests: usize) {
    for _ in 0..1_000_000 {
        output(machine, text);
        if text.matches("Ok!").count() == tests {
            return;
        }
        if text.contains("Expected") || text.contains("Failed") {
            break;
        }
    }
    panic!("{text}");
}

fn press(machine: &mut Machine, button: Button, text: &mut String) {
    for down in [true, false] {
        machine.board.held.set(button, down);
        for _ in 0..3 {
            output(machine, text);
        }
    }
}

/// Runs one entry of the program's menu and expects its first `tests`
/// results to be good.
fn cpu_group(model: Model, entry: usize, tests: usize) {
    let Some(rom) = program(CPU_TEST) else {
        return;
    };
    let mut machine = Machine::new(model, Cartridge::from_rom(rom).unwrap(), None);
    let mut text = String::new();
    // The menu is on the screen well before this.
    for _ in 0..30 {
        frame(&mut machine, |_| {});
    }
    for _ in 0..entry {
        press(&mut machine, Button::X3, &mut text);
    }
    text.clear();
    press(&mut machine, Button::A, &mut text);
    until_good(&mut machine, &mut text, tests);
    eprintln!("{model:?} entry {entry}:\n{text}");
}

#[test]
fn cpu_logic() {
    cpu_group(Model::Sphinx, 1, 8);
}

#[test]
fn cpu_arithmetic() {
    cpu_group(Model::Sphinx, 2, 6);
}

#[test]
fn cpu_rotate_and_shift() {
    cpu_group(Model::Sphinx, 3, 7);
}

#[test]
fn cpu_miscellaneous() {
    cpu_group(Model::Sphinx, 4, 9);
}

/// The one difference between the chips the program knows is in this group.
/// The seventh test, `AAD`, takes many times as long as the others together.
#[test]
fn cpu_multiply() {
    cpu_group(Model::Sphinx, 5, 6);
}

#[test]
fn cpu_multiply_mono() {
    cpu_group(Model::Aswan, 5, 6);
}

/// The last two tests, the byte divisions, take many times as long as the
/// others together.
#[test]
fn cpu_divide() {
    cpu_group(Model::Sphinx, 6, 3);
}

#[test]
#[ignore = "takes tens of minutes"]
fn cpu_multiply_whole() {
    cpu_group(Model::Sphinx, 5, 7);
}

#[test]
#[ignore = "takes tens of minutes"]
fn cpu_divide_whole() {
    cpu_group(Model::Sphinx, 6, 5);
}

// --- Timing test ---------------------------------------------------------

/// Text map of the timing program: 32 rows of 32 cells of two bytes.
const TIMING_MAP: usize = 0x1800;

fn timing_rows(machine: &Machine) -> Vec<String> {
    machine.board.ram[TIMING_MAP..TIMING_MAP + 0x800]
        .chunks_exact(64)
        .map(|row| {
            row.chunks_exact(2)
                .map(|cell| char::from(cell[0].max(b' ')))
                .collect()
        })
        .collect()
}

/// Lines the program counts for 1000 rounds of a test loop: as measured on
/// a colour console by its author, and here.
#[derive(Clone, Debug)]
struct Count {
    name: String,
    console: i32,
    here: i32,
}

fn timing_counts(machine: &Machine) -> Vec<Count> {
    timing_rows(machine)
        .iter()
        .skip(1)
        .filter_map(|row| {
            Some(Count {
                name: row[..10].trim().into(),
                console: row[10..16].trim().parse().ok()?,
                here: row[16..22].trim().parse().ok()?,
            })
        })
        .collect()
}

/// Every page of the program. The loop around the tested instruction takes
/// one clock more on the console, which its author cannot explain either
/// (U-4360): `LOOP_LINES` over the rounds of a row. The count of the first
/// row, the empty loop, is not used for this, because it is rounded and moves
/// by one with the place of the timer event in the line. Rows below the empty
/// loop do not use it and are compared as they are. One line of tolerance is
/// the program's own.
///
/// `timing_differences.txt` has the rows that still differ: page, name and
/// lines too many or too few. `IRQ` takes 57 clocks here for an external
/// interrupt and its handler, and 61 on the console. `Adr EA04` changes an address
/// register just before it uses it, which costs a clock not modelled here
/// (U-4360). `LDS [r+r]` loads the segment it reads from next, so its count
/// may depend on the cartridge the program ran from; the cause is not known.
#[test]
fn instruction_timing() {
    /// One clock in each of 1000 rounds, in lines of 256 clocks: 3.9.
    const LOOP_LINES: i32 = 4;
    const PAGES: usize = 29;
    let Some(rom) = program(TIMING_TEST) else {
        return;
    };
    let mut machine = Machine::new(Model::Sphinx, Cartridge::from_rom(rom).unwrap(), None);
    let mut pages = Vec::new();
    for page in 0..PAGES {
        if page != 0 {
            // The program reads the pad every eighth frame, and a page takes
            // longer than that to run, so this is one press.
            machine.board.held.set(Button::X2, true);
            for _ in 0..9 {
                frame(&mut machine, |_| {});
            }
            machine.board.held.set(Button::X2, false);
        }
        let mut seen = timing_rows(&machine);
        let mut quiet = 0;
        while quiet < 30 {
            frame(&mut machine, |_| {});
            let now = timing_rows(&machine);
            quiet = if now == seen { quiet + 1 } else { 0 };
            seen = now;
        }
        pages.push(timing_counts(&machine));
    }
    let base = pages[0]
        .first()
        .expect("the first row of the first page")
        .clone();
    eprintln!("empty loop: console {} here {}", base.console, base.here);
    let mut different = String::new();
    for (page, rows) in pages.iter().enumerate() {
        eprintln!("page {page}: {} rows", rows.len());
        for row in rows {
            let mut off = row.here - row.console;
            if row.console >= base.console {
                off += LOOP_LINES;
            }
            if off.abs() > 1 {
                writeln!(different, "{page:2} {:<10} {off:+}", row.name).unwrap();
            }
        }
    }
    assert_eq!(different, include_str!("timing_differences.txt"));
}
