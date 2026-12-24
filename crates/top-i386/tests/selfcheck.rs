// SPDX-License-Identifier: MPL-2.0
//! The self-checking 386 image, `barotto/test386.asm` at revision `cfd052d`.
//! It starts in place of a system ROM and runs through real mode, protected
//! mode, paging, rings, virtual 8086 mode and task switches. It is GPL-3.0:
//! this harness only executes it, and neither the image nor its output enters
//! the repository.
//!
//! To run it, set three options in its configuration file: the diagnostic port
//! is 190h, the port for the text is E9h, and the image has 128 KiB. Assemble
//! it with NASM as its readme says, and give the path of the binary:
//!
//! ```text
//! I386_IMAGE=<binary> cargo test --release -p top-i386 --test selfcheck -- --ignored --nocapture
//! ```
//!
//! `TEST_UNDEF` may be 0 or 1. With `I386_REFERENCE=<file>`, the harness also
//! compares what the image prints with the reference listing that comes with
//! its source.
//!
//! # What passes
//!
//! The image writes the number of each stage to the diagnostic port and stops
//! with a `HLT`, or with a jump to itself where the level forbids `HLT`, when a
//! check fails. So the last number names the stage, and `FFh` means that all of
//! them passed. The harness wants every stage in its order and the final `HLT`.
//! The results of the arithmetic stage, `EEh`, are only printed: without the
//! reference listing nothing checks them.
//!
//! # Two differences
//!
//! The author of the image never ran it on a real processor. This crate follows
//! better sources in two places, and the harness allows for them:
//!
//! - Stage 11h wants the accessed bit of the page directory entry clear after
//!   a page fault. The data sheet of the 386SX sets it before the processor
//!   looks at the table entry (U-4733). The harness clears the bit at each page
//!   fault of that stage, so that the image goes on.
//! - The reference listing has a divide error for every signed quotient out of
//!   range. A real 386EX misses some of them and leaves the signed minimum.
//!   The harness counts such lines apart and wants exactly four.

use std::{env, fs};

use top_i386::paging::{ACCESSED, directory_entry};
use top_i386::regs::gpr;
use top_i386::{Bus, Cpu, Event, LONGEST_STEP, Port, Purpose, Reply, Seg};

/// Port for the number of the stage.
const STAGE: u32 = 0x190;
/// Port for the text.
const TEXT: u32 = 0xe9;

/// Every stage in the order of the image. The last one means success.
const STAGES: [u8; 33] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x08, 0x09, 0x20, 0x21, 0x22, 0x0b, 0x0c, 0x0d, 0x0e,
    0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0xe0, 0xee,
    0xff,
];

/// The stage that looks at the bits of the page tables after a page fault.
const PAGE_FAULTS: u8 = 0x11;

/// Lines of the reference with an overflow that `IDIV` misses.
const MISSED: usize = 4;

/// Size of the image with the task switch stages.
const IMAGE: usize = 128 << 10;

const PAGE_FAULT: u8 = 14;

const MEMORY: usize = 1 << 24;

/// End of the lower copy of the image. The upper one ends with the memory.
const LOW_END: usize = 1 << 20;

/// More steps than the image needs. An image that restarts itself, or a loop
/// without end, stops here.
const STEPS: u64 = 200_000_000;

/// Differences with the reference to list.
const LISTED: usize = 20;

/// Memory of 16 MiB with the image at both places, and the two ports.
struct Board {
    memory: Vec<u8>,
    image: usize,
    stages: Vec<u8>,
    text: Vec<u8>,
    /// Bus calls of the current step, and of the longest one.
    calls: usize,
    longest: usize,
}

impl Board {
    fn new(image: &[u8]) -> Self {
        let mut memory = vec![0; MEMORY];
        for end in [LOW_END, MEMORY] {
            memory[end - image.len()..end].copy_from_slice(image);
        }
        Self {
            memory,
            image: image.len(),
            stages: Vec::new(),
            text: Vec::new(),
            calls: 0,
            longest: 0,
        }
    }

    /// The image is read-only.
    fn put(&mut self, address: usize, value: u8) {
        if ![LOW_END, MEMORY]
            .iter()
            .any(|end| (end - self.image..*end).contains(&address))
        {
            self.memory[address] = value;
        }
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, word: bool, _: Purpose, _: u32) -> Reply {
        self.calls += 1;
        let at = address as usize;
        let high = if word { self.memory[at + 1] } else { 0 };
        Reply {
            value: u16::from_le_bytes([self.memory[at], high]),
            wait: 0,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, _: u32) -> u32 {
        self.calls += 1;
        let [low, high] = value.to_le_bytes();
        self.put(address as usize, low);
        if word {
            self.put(address as usize + 1, high);
        }
        0
    }

    fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
        self.calls += 1;
        Reply {
            value: 0xffff,
            wait: 0,
        }
    }

    fn port_out(&mut self, port: u32, value: u16, _: bool, _: u32) -> u32 {
        self.calls += 1;
        let [low, _] = value.to_le_bytes();
        match port {
            STAGE => self.stages.push(low),
            TEXT => self.text.push(low),
            _ => {}
        }
        0
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {
        self.calls += 1;
    }

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!("the board has no interrupt controller")
    }
}

/// Runs until the processor halts.
///
/// # Errors
///
/// How it stopped otherwise.
fn run(cpu: &mut Cpu, board: &mut Board) -> Result<(), String> {
    for step in 0..STEPS {
        let before = cpu.registers;
        board.calls = 0;
        let event = cpu.step(&mut Port::new(board), false);
        board.longest = board.longest.max(board.calls);
        assert!(cpu.valid(), "step {step}");
        match event {
            Event::Instruction if cpu.registers == before => {
                return Err(format!("jump to itself after {step} steps"));
            }
            Event::Interrupt(PAGE_FAULT) if board.stages.last() == Some(&PAGE_FAULTS) => {
                let entry = directory_entry(cpu.registers.cr3, cpu.registers.cr2);
                let [accessed, ..] = ACCESSED.to_le_bytes();
                board.memory[entry as usize % MEMORY] &= !accessed;
            }
            Event::Instruction | Event::Interrupt(_) => {}
            Event::Halted => return Ok(()),
            stop => return Err(format!("{stop:?} after {step} steps")),
        }
    }
    Err(format!("still running after {STEPS} steps"))
}

/// Whether the lines differ only because `IDIV` missed an overflow: the
/// reference has a divide error, and the result here is the signed minimum with
/// all the fields of a complete line.
fn missed_overflow(found: &str, wanted: &str) -> bool {
    let Some((before, after)) = wanted.split_once("#DE") else {
        return false;
    };
    before.contains(" IDIV ")
        && found.strip_prefix(before).is_some_and(|result| {
            let fields = |line: &str| line.split_whitespace().count();
            fields(result) == fields(after)
                && ["EAX=00008000 ", "EAX=80000000 "]
                    .iter()
                    .any(|minimum| result.starts_with(minimum))
        })
}

/// Compares the printed lines with the reference and lists the first
/// differences. Returns their number, and that of the missed overflows.
fn compare(text: &str, reference: &str) -> (usize, usize) {
    let mut found = text.lines().map(str::trim_end);
    let mut wanted = reference.lines().map(str::trim_end);
    let (mut differences, mut missed) = (0, 0);
    loop {
        let (found, wanted) = (found.next(), wanted.next());
        if found.is_none() && wanted.is_none() {
            return (differences, missed);
        }
        if found
            .zip(wanted)
            .is_some_and(|(found, wanted)| missed_overflow(found, wanted))
        {
            missed += 1;
        } else if found != wanted {
            differences += 1;
            if differences <= LISTED {
                println!("found  {found:?}\nwanted {wanted:?}");
            }
        }
    }
}

#[test]
#[ignore = "needs the image: set I386_IMAGE"]
fn image() {
    let path = env::var_os("I386_IMAGE").expect("I386_IMAGE is the path of the image");
    let image = fs::read(path).unwrap();
    assert_eq!(image.len(), IMAGE, "the image has another configuration");
    let mut board = Board::new(&image);
    let mut cpu = Cpu::reset();
    let stop = run(&mut cpu, &mut board);

    let registers = &cpu.registers;
    println!(
        "stages {:02x?}\n{stop:?} at {:04x}:{:08x}, esp {:08x}",
        board.stages,
        registers.seg[Seg::Cs as usize].selector,
        registers.eip,
        registers.gpr[gpr::ESP],
    );
    assert_eq!(board.stages, STAGES, "the last stage did not pass");
    assert_eq!(stop, Ok(()));
    println!("{} bus calls in the longest step", board.longest);
    assert!(board.longest <= LONGEST_STEP);

    if let Some(path) = env::var_os("I386_REFERENCE") {
        let reference = fs::read(path).unwrap();
        let text = String::from_utf8_lossy(&board.text);
        let (differences, missed) = compare(&text, &String::from_utf8_lossy(&reference));
        println!(
            "{} lines, {differences} differ, {missed} missed overflows",
            text.lines().count()
        );
        assert_eq!(differences, 0, "the results differ from the reference");
        assert_eq!(missed, MISSED, "other overflows are missed");
    } else {
        println!("no reference: the arithmetic results are not checked");
    }
}
