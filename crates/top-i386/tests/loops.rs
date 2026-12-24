// SPDX-License-Identifier: MPL-2.0
//! The measured loops on a board without wait states.
//!
//! Main RAM and the devices of the console add wait states that belong to the
//! board, so the ranges themselves are for the test of the machine. Without
//! them no loop may be slower than the console, and the two that use the bus
//! for code alone must come close to it.

use top_i386::regs::{CR0_PE, gpr};
use top_i386::{Bus, Cpu, Event, Port, Purpose, Reply, Seg};

#[path = "loops/table.rs"]
mod table;

use table::{CLOCK_HZ, LOOPS, Loop, Place, Shape, TICK_HZ, WAIT_PORT};

const CODE: u32 = 0x1000;
const SOURCE: u32 = 0x4000;
const TARGET: u32 = 0x6000;
const SIZE: usize = 0x8000;

/// Memory without wait states.
struct Board {
    memory: Vec<u8>,
}

impl Bus for Board {
    fn read(&mut self, address: u32, _: bool, _: Purpose, _: u32) -> Reply {
        let at = address as usize;
        // A byte at an odd address comes alone.
        let high = self.memory.get(at + 1).copied().unwrap_or(0xff);
        Reply {
            value: u16::from_le_bytes([self.memory[at], high]),
            wait: 0,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, _: u32) -> u32 {
        let at = address as usize;
        let bytes = value.to_le_bytes();
        let count = 1 + usize::from(word);
        self.memory[at..at + count].copy_from_slice(&bytes[..count]);
        0
    }

    fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
        Reply {
            value: 0xffff,
            wait: 0,
        }
    }

    fn port_out(&mut self, _: u32, _: u16, _: bool, _: u32) -> u32 {
        0
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {}

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!("interrupts are off")
    }
}

/// The code of a loop and the number of passes.
fn code(shape: Shape) -> (Vec<u8>, u32) {
    let (mut code, passes) = match shape {
        Shape::Copies(one) => (one.repeat(16), 1024),
        Shape::Move(last, count) => {
            let mut code = Vec::new();
            for (opcode, value) in [(0xbe, SOURCE), (0xbf, TARGET), (0xb9, count)] {
                code.push(opcode);
                code.extend(value.to_le_bytes());
            }
            code.extend(last);
            (code, 32)
        }
    };
    let length = u8::try_from(code.len() + 3).unwrap();
    code.extend([0x4d, 0x75, length.wrapping_neg()]);
    (code, passes)
}

/// Ticks of a loop. A few passes stand for all of them.
fn ticks(l: &Loop) -> u64 {
    let (code, passes) = code(l.shape);
    let run = passes.min(32);
    let mut board = Board {
        memory: vec![0; SIZE],
    };
    board.memory[CODE as usize..][..code.len()].copy_from_slice(&code);
    let mut cpu = Cpu::reset();
    let r = &mut cpu.registers;
    r.cr0 |= CR0_PE;
    for segment in &mut r.seg {
        segment.base = 0;
        segment.limit = u32::MAX;
        segment.access = 0x93;
    }
    r.seg[Seg::Cs as usize].access = 0x9b;
    r.seg[Seg::Cs as usize].big = true;
    r.eip = CODE;
    r.gpr[gpr::EBP] = run;
    // Every place is the same memory here.
    if l.place != Place::Nothing {
        r.gpr[gpr::EDI] = TARGET;
    }
    r.gpr[gpr::EDX] = l.port.into();
    let end = CODE + u32::try_from(code.len()).unwrap();
    let mut clocks = 0;
    while cpu.registers.eip != end {
        let mut port = Port::new(&mut board);
        assert_eq!(cpu.step(&mut port, false), Event::Instruction, "{}", l.name);
        assert!(cpu.valid(), "{}", l.name);
        clocks += u64::from(port.clock());
    }
    let clocks = clocks * u64::from(passes / run);
    clocks * TICK_HZ / CLOCK_HZ
}

#[test]
fn no_loop_is_slower_than_the_console() {
    for l in &LOOPS {
        let ticks = ticks(l);
        let (shortest, longest) = l.ticks;
        println!("{:20} {ticks:7} {shortest}..{longest}", l.name);
        assert!(ticks <= u64::from(longest), "{}: {ticks}", l.name);
        // Refresh and the pages of the RAM explain the rest.
        if matches!(l.shape, Shape::Copies([0x90] | [0x89, 0xd8])) {
            assert!(10 * ticks > 9 * u64::from(shortest), "{}: {ticks}", l.name);
        }
    }
}

#[test]
fn the_wait_port_takes_no_time_of_the_processor() {
    // The whole difference between the ports is the board's.
    for (name, code, (_, longest)) in WAIT_PORT {
        let [wait, free] = [0x6c, 0x0b70].map(|port| {
            ticks(&Loop {
                name,
                shape: Shape::Copies(code),
                place: Place::Nothing,
                port,
                ticks: (0, 0),
            })
        });
        assert!(wait == free && longest > 0, "{name}");
    }
}
