// SPDX-License-Identifier: MPL-2.0
//! The speed row `arm-v4t` (ADR-0072 §7): what `Cpu` costs in host instructions.
//!
//! Runs `arm_v4t.s`, a fixed ARM and Thumb program, on a flat memory. The number that is
//! compared before and after a change is host instructions per guest instruction: user-space
//! instructions of this thread, on Linux only, the smallest of five runs. It hardly depends
//! on the load of the host. Clock time does and is not printed.
//!
//! It is here and not in `top-arm` because a chip crate may not depend on a counter.
//!
//! In a build with debug assertions it makes one short run, as a test of the program itself.

use std::hint::black_box;

use top_arm::{Bus, Cpu, Cycle, Dir, Kind, Lines, Mode, Size};

/// `arm_v4t.s`, assembled.
#[rustfmt::skip]
const PROGRAM: [u32; 49] = [
    0xe081_1000, 0xe023_3181, 0xe091_4003, 0xe0b3_53e4, 0xe200_600f, 0xe1a0_7635, 0xe157_0001,
    0x8281_1001, 0x93c3_3eff, 0xe582_7004, 0xe592_4004, 0xe7c2_4006, 0xe7d2_5006, 0xe1c2_11b0,
    0xe1d2_61f0, 0xe083_3006, 0xe021_1594, 0xe085_4391, 0xe021_1005, 0xe92d_00fa, 0xe8bd_00fa,
    0xe10f_4000, 0xe314_0101, 0xeb00_0005, 0xe59f_401c, 0xe1a0_e00f, 0xe12f_ff14, 0xe250_0001,
    0x1aff_ffe2, 0xeaff_fffe, 0xe083_32c1, 0xe102_4093, 0xe1a0_f00e, 0x0000_0089, 0x2406_b50f,
    0x1949_00cd, 0x404b_3b07, 0x6095_40e5, 0x70d6_6896, 0x434f_8857, 0xd800_429f, 0x468c_1d49,
    0xf000_4461, 0x3c01_f807, 0x9101_d1ec, 0xbc0f_9303, 0x4720_bc10, 0x416b_426d, 0x46c0_46f7,
];
/// Address of the endless loop behind the last round.
const END: u32 = 0x74;
const BUFFER: u32 = 0x1000;
const STACK: u32 = 0x2000;
const MEMORY: usize = 0x2000;
const RUNS: usize = 5;
const ROUNDS: u32 = if cfg!(debug_assertions) { 100 } else { 100_000 };

struct Ram([u8; MEMORY]);

impl Bus for Ram {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        if cycle.kind == Kind::I {
            return 0;
        }
        let size = cycle.size as usize;
        let at = cycle.address as usize & (MEMORY - 1) & !(size - 1);
        let bytes = &mut self.0[at..at + size];
        if cycle.dir == Dir::Write {
            bytes.copy_from_slice(&value.to_le_bytes()[..size]);
            return 0;
        }
        match cycle.size {
            Size::Byte => u32::from(bytes[0]),
            Size::Half => u32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
            Size::Word => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        }
    }
}

fn boot() -> (Cpu, Ram) {
    let mut ram = Ram([0; MEMORY]);
    for (bytes, word) in ram.0.chunks_exact_mut(4).zip(PROGRAM) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    let mut cpu = Cpu::new();
    cpu.state.cpsr = Mode::System as u32;
    cpu.state.slot = 0;
    cpu.state.r[0] = ROUNDS;
    cpu.state.r[2] = BUFFER;
    cpu.state.r[13] = STACK;
    cpu.jump_to(&mut ram, 0);
    (cpu, ram)
}

/// Runs to the end of the program and returns the number of guest instructions.
#[inline(never)]
fn run(cpu: &mut Cpu, ram: &mut Ram) -> u64 {
    let mut steps = 0;
    while cpu.thumb() || cpu.state.r[15] != END + 8 {
        cpu.step(ram, Lines::default());
        steps += 1;
    }
    steps
}

/// Host instructions of `work`, or `None` where they cannot be counted.
#[cfg(target_os = "linux")]
fn count(work: impl FnOnce()) -> Option<u64> {
    let mut builder = perf_event::Builder::new().observe_self();
    builder.pinned(true);
    let mut counter = builder.build().ok()?;
    counter.enable().ok()?;
    work();
    counter.disable().ok()?;
    counter.read().ok()
}

#[cfg(not(target_os = "linux"))]
fn count(work: impl FnOnce()) -> Option<u64> {
    work();
    None
}

fn main() {
    let mut best = None;
    let mut steps = 0;
    for _ in 0..if cfg!(debug_assertions) { 1 } else { RUNS } {
        let (mut cpu, mut ram) = boot();
        let host = count(|| steps = run(black_box(&mut cpu), black_box(&mut ram)));
        let r = cpu.state.r;
        assert_eq!(
            (r[0], r[2], r[13]),
            (0, BUFFER, STACK),
            "the program went astray"
        );
        if cfg!(debug_assertions) {
            // What this core gave when the row was written: the program stays the same.
            assert_eq!((steps, r[1], r[3]), (16_802, 0xabbd_006e, 0xd56a_df13));
        }
        println!("steps {steps}, r1 {:#010x}, r3 {:#010x}", r[1], r[3]);
        best = match (best, host) {
            (Some(a), Some(b)) => Some(u64::min(a, b)),
            (a, b) => a.or(b),
        };
    }
    let Some(host) = best else {
        println!("arm-v4t: host instructions cannot be counted here");
        return;
    };
    // Thousandths, in whole numbers.
    let each = host * 1000 / steps;
    println!(
        "arm-v4t: {host} host instructions, {}.{:03} for each of {steps} guest instructions",
        each / 1000,
        each % 1000
    );
}
