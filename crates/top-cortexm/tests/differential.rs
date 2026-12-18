// SPDX-License-Identifier: MPL-2.0
//! Differential run against the `ARMv4T` Thumb of `top-arm` (a dev-dependency only): the same
//! 16-bit instruction, registers, flags and memory go through both cores and the results must
//! agree. Only instructions whose semantics coincide on `ARMv4T` and `Armv6-M` are generated:
//! no unaligned word or halfword accesses, no base register in an `LDM`/`STM` list, no
//! multiply carry (undefined on `ARMv4T`), no `BX`, `POP {PC}` or high-register PC forms.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "test code"
)]

use top_arm::{Bus as ArmBus, Cpu as ArmCpu, Cycle, Dir, Lines};
use top_cortexm::{Bus, Cpu, HostContext, Profile, Stop};

const PC: u32 = 0x100;
/// Memory both cores see: a flat 64 KiB at address 0.
const LEN: usize = 0x1_0000;
/// The window that is pre-filled with a pattern and compared after the instruction.
const WINDOW: std::ops::Range<usize> = 0x110..0xB00;

struct Flat {
    mem: Vec<u8>,
}

impl Flat {
    fn new(op: u16, seed: u32) -> Self {
        let mut mem = vec![0; LEN];
        let mut rng = Rng(seed ^ 0x9E37_79B9);
        for byte in &mut mem[WINDOW] {
            *byte = rng.next() as u8;
        }
        mem[PC as usize..PC as usize + 2].copy_from_slice(&op.to_le_bytes());
        Self { mem }
    }
}

impl ArmBus for Flat {
    fn cycle(&mut self, c: Cycle, value: u32) -> u32 {
        if matches!(c.kind, top_arm::Kind::I) {
            return 0;
        }
        let a = (c.address & !(c.size as u32 - 1)) as usize % LEN;
        let n = c.size as usize;
        match c.dir {
            Dir::Read => (0..n)
                .rev()
                .fold(0, |v, i| v << 8 | u32::from(self.mem[a + i])),
            Dir::Write => {
                for i in 0..n {
                    self.mem[a + i] = (value >> (8 * i)) as u8;
                }
                0
            }
        }
    }
}

impl Bus for Flat {
    fn fetch16(&mut self, _: &mut HostContext<'_>, a: u32) -> Result<u16, Stop> {
        Ok(self.read(a, 2) as u16)
    }
    fn read8(&mut self, a: u32) -> Result<u8, Stop> {
        Ok(self.read(a, 1) as u8)
    }
    fn read16(&mut self, a: u32) -> Result<u16, Stop> {
        Ok(self.read(a, 2) as u16)
    }
    fn read32(&mut self, a: u32) -> Result<u32, Stop> {
        Ok(self.read(a, 4))
    }
    fn write8(&mut self, a: u32, v: u8) -> Result<(), Stop> {
        self.write(a, 1, u32::from(v));
        Ok(())
    }
    fn write16(&mut self, a: u32, v: u16) -> Result<(), Stop> {
        self.write(a, 2, u32::from(v));
        Ok(())
    }
    fn write32(&mut self, a: u32, v: u32) -> Result<(), Stop> {
        self.write(a, 4, v);
        Ok(())
    }
}

impl Flat {
    fn read(&self, a: u32, n: usize) -> u32 {
        let a = a as usize % LEN;
        (0..n)
            .rev()
            .fold(0, |v, i| v << 8 | u32::from(self.mem[a + i]))
    }
    fn write(&mut self, a: u32, n: usize, value: u32) {
        for i in 0..n {
            self.mem[a as usize % LEN + i] = (value >> (8 * i)) as u8;
        }
    }
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    /// A 32-bit operand: a corner value half of the time, random otherwise.
    fn operand(&mut self) -> u32 {
        const CORNERS: [u32; 12] = [
            0,
            1,
            2,
            31,
            32,
            33,
            255,
            0x7FFF_FFFF,
            0x8000_0000,
            0xFFFF_FFFF,
            0x1234_5678,
            0x8000_0001,
        ];
        if self.next() & 1 == 0 {
            CORNERS[self.below(12) as usize]
        } else {
            self.next()
        }
    }
}

struct Case {
    op: u16,
    regs: [u32; 15],
    flags: u32,
    /// Flag bits that must agree.
    mask: u32,
}

const ALL_FLAGS: u32 = 0xF000_0000;

/// A word-aligned address in the lower half of the window, so that every offset stays inside.
fn base(rng: &mut Rng) -> u32 {
    0x400 + rng.below(64) * 4
}

fn generate(which: u32, rng: &mut Rng) -> Case {
    let mut regs = [0; 15];
    for r in &mut regs {
        *r = rng.operand();
    }
    let flags = rng.next() & ALL_FLAGS;
    let (lo, rn, rm, rd) = (rng.below(8), rng.below(8), rng.below(8), rng.below(8));
    let mut mask = ALL_FLAGS;
    let op: u32 = match which {
        // LSLS, LSRS, ASRS (immediate)
        0 => rng.below(3) << 11 | rng.below(32) << 6 | rm << 3 | rd,
        // ADDS, SUBS with a register or a 3-bit immediate
        1 => 0x1800 | rng.below(2) << 10 | rng.below(2) << 9 | rm << 6 | rn << 3 | rd,
        // MOVS, CMP, ADDS, SUBS with an 8-bit immediate
        2 => 0x2000 | rng.below(4) << 11 | lo << 8 | rng.below(256),
        // the register-register data-processing group
        3 => {
            let sub = rng.below(16);
            if sub == 13 {
                mask = 0xC000_0000; // MUL leaves C meaningless on ARMv4T
            }
            0x4000 | sub << 6 | rm << 3 | rd
        }
        // high-register ADD, CMP, MOV: at least one operand is a high register (R8-R12)
        4 => {
            let kind = rng.below(3);
            let mut d = rng.below(13);
            let m = rng.below(13);
            if d < 8 && m < 8 {
                d = 8 + rng.below(5);
            }
            0x4400 | kind << 8 | (d >> 3) << 7 | (m >> 3) << 6 | (m & 7) << 3 | (d & 7)
        }
        // LDR (literal)
        5 => 0x4800 | lo << 8 | rng.below(256),
        // loads and stores with a register offset
        6 => {
            let kind = rng.below(8);
            regs[rn as usize] = base(rng);
            let align = match kind {
                0 | 4 => 4,
                1 | 5 | 7 => 2,
                _ => 1,
            };
            if rm != rn {
                regs[rm as usize] = rng.below(64) * align;
            }
            0x5000 | kind << 9 | rm << 6 | rn << 3 | rd
        }
        // word and byte loads and stores with a 5-bit immediate
        7 => {
            let kind = rng.below(4);
            regs[rn as usize] = base(rng);
            0x6000 | kind << 11 | rng.below(32) << 6 | rn << 3 | rd
        }
        // halfword loads and stores
        8 => {
            regs[rn as usize] = base(rng);
            0x8000 | rng.below(2) << 11 | rng.below(32) << 6 | rn << 3 | rd
        }
        // SP-relative loads and stores
        9 => {
            regs[13] = base(rng);
            0x9000 | rng.below(2) << 11 | lo << 8 | rng.below(256)
        }
        // ADD Rd, PC / ADD Rd, SP
        10 => 0xA000 | rng.below(2) << 11 | lo << 8 | rng.below(256),
        // ADD SP, #imm and SUB SP, #imm
        11 => {
            regs[13] = base(rng);
            0xB000 | rng.below(2) << 7 | rng.below(128)
        }
        // PUSH and POP without PC
        12 => {
            regs[13] = 0x800 + rng.below(32) * 4;
            let list = rng.below(256);
            if rng.below(2) == 0 {
                0xB400 | rng.below(2) << 8 | if list == 0 { 1 } else { list }
            } else {
                0xBC00 | if list == 0 { 1 } else { list }
            }
        }
        // STMIA and LDMIA with the base outside the list
        13 => {
            regs[lo as usize] = base(rng);
            let mut list = rng.below(256) & !(1 << lo);
            if list == 0 {
                list = 1 << ((lo + 1) % 8);
            }
            0xC000 | rng.below(2) << 11 | lo << 8 | list
        }
        // conditional branches
        14 => 0xD000 | rng.below(14) << 8 | rng.below(256),
        // unconditional branches
        _ => 0xE000 | rng.below(0x800),
    };
    Case {
        op: op as u16,
        regs,
        flags,
        mask,
    }
}

const WHICH: u32 = 16;

fn run_case(case: &Case, seed: u32) {
    let mut arm_mem = Flat::new(case.op, seed);
    let mut arm = ArmCpu::new();
    arm.state.cpsr = 0x13 | 0x20 | case.flags;
    arm.state.r[..15].copy_from_slice(&case.regs);
    arm.jump_to(&mut arm_mem, PC);
    arm.step(&mut arm_mem, Lines::default());

    let mut mem = Flat::new(case.op, seed);
    let mut cpu = Cpu::new(Profile::Unit);
    for (i, value) in case.regs.iter().enumerate() {
        cpu.set_register(i, *value);
    }
    cpu.set_register(15, PC);
    cpu.set_xpsr(case.flags | 1 << 24).unwrap();
    let step = cpu.step(&mut mem);
    let label = format!(
        "op {:#06x} regs {:x?} flags {:#x}",
        case.op, case.regs, case.flags
    );
    assert!(step.is_ok(), "{label}: {step:?}");

    assert_eq!(
        &cpu.registers()[..15],
        &arm.state.r[..15],
        "registers: {label}"
    );
    assert_eq!(
        (cpu.xpsr() ^ arm.state.cpsr) & case.mask,
        0,
        "flags {:#x} vs {:#x}: {label}",
        cpu.xpsr() & ALL_FLAGS,
        arm.state.cpsr & ALL_FLAGS
    );
    // `top-arm` keeps the address of the next fetch, four bytes ahead of the next instruction.
    assert_eq!(
        cpu.registers()[15],
        arm.state.r[15].wrapping_sub(4),
        "next pc: {label}"
    );
    assert!(mem.mem[WINDOW] == arm_mem.mem[WINDOW], "memory: {label}");
}

#[test]
fn the_shared_thumb_instructions_agree_with_armv4t() {
    let mut rng = Rng(0x2468_ACE1);
    for which in 0..WHICH {
        for n in 0..400 {
            let case = generate(which, &mut rng);
            run_case(&case, which * 1000 + n);
        }
    }
}
