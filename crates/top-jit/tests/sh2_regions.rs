// SPDX-License-Identifier: MPL-2.0
//! Lockstep of [`Sh2Regions`] with the instruction semantics of `top-sh7604`.
//!
//! The same program runs three times from the same state: one instruction at a
//! time through `Registers::execute`, through regions that the interpreter of the
//! IR runs, and through regions in host code. After each stretch the registers,
//! the pending slot, the last instruction, the cache with its LRU bits, the
//! memory and the clocks have to be equal.
//!
//! The board of the test has one RAM behind the cache of an SH7604 and nothing
//! else. An access to another place ends the stretch. The module `cpu` does the
//! same with a whole SH7604 in Play and its own stretches.

#![allow(clippy::cast_possible_truncation)]

use std::panic::{AssertUnwindSafe, catch_unwind, panic_any};

use top_bus::{CycleKind, Size};
use top_jit::{Access, LineFetch, NativeCompiler, Sh2Config, Sh2Host, Sh2Regions};
use top_sh7604::cache::CacheControl;
use top_sh7604::isa::{Action, IsaHypotheses, Registers};

#[path = "sh2_regions/cpu.rs"]
mod cpu;

const H: IsaHypotheses = IsaHypotheses {
    macw_overflow_flag: false,
    reverse_mac_bus: false,
    untaken_slot: false,
};

const RAM: u32 = 0x0600_0000;
const RAM_LEN: usize = 0x8000;
const CODE: u32 = RAM + 0x1000;
const CODE_WORDS: u32 = 512;
const DATA: u32 = RAM + 0x4000;
/// Instructions that a program copies into its own code.
const POOL: u32 = RAM + 0x6000;
const UNCACHED: u32 = 0x2000_0000;
/// Clocks of a line fill.
const FILL: u32 = 12;

/// Clocks of a store and of a load without the cache, 1 to 4.
const fn wait(address: u32) -> u32 {
    1 + (address >> 4) % 4
}

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }

    fn word(&mut self, of: &[u16]) -> u16 {
        self.pick(of)
    }
}

#[derive(Clone)]
struct Memory {
    cache: CacheControl,
    lines: Vec<u8>,
    ram: Vec<u8>,
    /// The current line of the code and its way.
    line: Option<(u32, usize)>,
}

impl Memory {
    fn index(way: usize, address: u32) -> usize {
        way << 10 | (address & 0x3ff) as usize
    }

    fn ram_index(address: u32) -> Option<usize> {
        let index = ((address & 0x1fff_ffff).checked_sub(RAM))? as usize;
        (index < RAM_LEN).then_some(index)
    }

    fn get(bytes: &[u8], at: usize, size: Size) -> u32 {
        bytes[at..at + size as usize]
            .iter()
            .fold(0, |value, &byte| value << 8 | u32::from(byte))
    }

    fn put(bytes: &mut [u8], at: usize, size: Size, value: u32) {
        let size = size as usize;
        bytes[at..at + size].copy_from_slice(&value.to_be_bytes()[4 - size..]);
    }

    /// Finds the way of `address`, with a fill if that fits `clocks`.
    fn way(&mut self, address: u32, clocks: u32) -> Option<(usize, u32)> {
        if let Some(way) = self.cache.lookup(address) {
            self.cache.touch(address, way);
            return Some((way, 0));
        }
        let from = Self::ram_index(address & !15)?;
        if clocks < FILL {
            return None;
        }
        let way = self.cache.allocate(address).expect("a way to replace");
        let to = Self::index(way, address & !15);
        self.lines[to..to + 16].copy_from_slice(&self.ram[from..from + 16]);
        Some((way, FILL))
    }

    /// Whether an access to `address` uses the set of the current line. The line
    /// is then no longer the current one, but after a load from itself.
    fn leaves_line(&mut self, address: u32, store: bool) -> bool {
        let same_set = |line: u32| (line ^ address) & 0x3f0 == 0;
        match self.line {
            Some((line, _)) if same_set(line) && (store || line != address & !15) => {
                self.line = None;
                true
            }
            _ => false,
        }
    }

    fn purge(&mut self) {
        self.cache.configure(self.cache.ccr | 0x10);
        self.line = None;
    }
}

impl Sh2Host for Memory {
    fn peek_line(&self, line: u32) -> Option<[u8; 16]> {
        let bytes = if let Some(way) = self.cache.lookup(line) {
            &self.lines[Self::index(way, line)..]
        } else {
            &self.ram[Self::ram_index(line)?..]
        };
        Some(bytes[..16].try_into().unwrap())
    }

    fn fetch_line(&mut self, line: u32, clocks: u32) -> Option<LineFetch> {
        assert!(clocks > 0 && line % 16 == 0 && line >> 29 == 0);
        let (way, clocks) = match self.line {
            Some((current, way)) if current == line => (way, 0),
            _ => self.way(line, clocks - 1)?,
        };
        self.line = Some((line, way));
        let at = Self::index(way, line);
        Some(LineFetch {
            bytes: self.lines[at..at + 16].try_into().unwrap(),
            clocks,
        })
    }

    fn load(&mut self, address: u32, size: Size, clocks: u32) -> Option<Access> {
        assert_eq!(address & (size as u32 - 1), 0);
        match address >> 29 {
            0 => {
                let (way, clocks) = self.way(address, clocks)?;
                Some(Access {
                    value: Self::get(&self.lines, Self::index(way, address), size),
                    clocks,
                    refetch: self.leaves_line(address, false),
                })
            }
            1 if wait(address) <= clocks => Some(Access {
                value: Self::get(&self.ram, Self::ram_index(address)?, size),
                clocks: wait(address),
                refetch: false,
            }),
            _ => None,
        }
    }

    fn store(&mut self, address: u32, size: Size, value: u32, clocks: u32) -> Option<Access> {
        assert_eq!(address & (size as u32 - 1), 0);
        if address >> 29 > 1 || wait(address) > clocks {
            return None;
        }
        let at = Self::ram_index(address)?;
        Self::put(&mut self.ram, at, size, value);
        let mut refetch = false;
        if address >> 29 == 0
            && let Some(way) = self.cache.lookup(address)
        {
            self.cache.touch(address, way);
            Self::put(&mut self.lines, Self::index(way, address), size, value);
            refetch = self.leaves_line(address, true);
        }
        Some(Access {
            value: 0,
            clocks: wait(address),
            refetch,
        })
    }
}

#[derive(Clone)]
struct Machine {
    regs: Registers,
    slot: Option<u32>,
    word: Option<u16>,
    memory: Memory,
    retired: u32,
}

impl Machine {
    fn new() -> Self {
        Self {
            regs: Registers {
                r: [0; 16],
                pc: CODE,
                sr: 0,
                pr: 0,
                gbr: 0,
                vbr: 0,
                mach: 0,
                macl: 0,
            },
            slot: None,
            word: None,
            memory: Memory {
                cache: CacheControl::POWER,
                lines: vec![0; 0x1000],
                ram: vec![0; RAM_LEN],
                line: None,
            },
            retired: 0,
        }
    }

    fn write_code(&mut self, at: u32, words: &[u16]) {
        for (address, word) in (at..).step_by(2).zip(words) {
            let at = Memory::ram_index(address).unwrap();
            self.memory.ram[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
    }

    /// Runs one instruction. Returns the clocks used and whether it retired.
    fn step(&mut self, clocks: u32) -> (u32, bool) {
        let pc = self.regs.pc;
        if pc >> 29 != 0 || pc & 1 != 0 {
            return (0, false);
        }
        let Some(fetch) = self.memory.fetch_line(pc & !15, clocks) else {
            return (0, false);
        };
        let at = (pc & 0xe) as usize;
        let word = u16::from_be_bytes([fetch.bytes[at], fetch.bytes[at + 1]]);
        let before = self.regs;
        let left = clocks - fetch.clocks - 1;
        let mut used = fetch.clocks + 1;
        let mut action = self.regs.execute(word, self.slot, 0, [0; 2], H);
        if let Action::Access(operand) = action {
            let (address, size) = (operand.address, operand.size);
            let access = match operand.kind {
                _ if address & (size as u32 - 1) != 0 => None,
                CycleKind::Read => self.memory.load(address, size, left),
                CycleKind::Write => self.memory.store(address, size, operand.data, left),
                _ => None,
            };
            let Some(access) = access else {
                self.regs = before;
                return (fetch.clocks, false);
            };
            used += access.clocks;
            action = self.regs.execute(word, self.slot, 1, [access.value, 0], H);
        }
        let Action::Retire { slot_target, .. } = action else {
            // An exception, `SLEEP`, or an instruction with two accesses.
            self.regs = before;
            return (fetch.clocks, false);
        };
        self.slot = slot_target;
        self.word = Some(word);
        self.retired += 1;
        (used, true)
    }

    /// Runs until `clocks` are used or an instruction does not run.
    fn stretch(&mut self, mut regions: Option<&mut Sh2Regions>, clocks: u32) -> u32 {
        let mut used = 0;
        while used < clocks {
            if let Some(regions) = regions.as_deref_mut()
                && self.slot.is_none()
            {
                let run = regions.run(&mut self.regs, &mut self.memory, clocks - used);
                used += run.clocks;
                assert!(used <= clocks);
                self.slot = run.slot;
                self.word = run.word.or(self.word);
                self.retired += run.retired;
                if used == clocks {
                    break;
                }
            }
            let (step, ran) = self.step(clocks - used);
            used += step;
            if !ran {
                break;
            }
        }
        used
    }

    #[track_caller]
    fn assert_same(&self, other: &Self, what: &str) {
        assert_eq!(self.regs, other.regs, "{what}: registers");
        assert_eq!(self.slot, other.slot, "{what}: slot");
        assert_eq!(self.word, other.word, "{what}: last word");
        assert_eq!(self.retired, other.retired, "{what}: retired");
        let (own, its) = (&self.memory, &other.memory);
        assert_eq!(own.line, its.line, "{what}: current line");
        assert_eq!(own.cache.lru, its.cache.lru, "{what}: LRU");
        assert_eq!(own.cache.tags, its.cache.tags, "{what}: tags");
        assert!(own.lines == its.lines, "{what}: cache");
        assert!(own.ram == its.ram, "{what}: RAM");
    }
}

/// The ways to run regions on this host, with their names.
fn engines(heat: u32) -> Vec<(&'static str, Sh2Regions)> {
    let config = Sh2Config {
        heat,
        arena_bytes: 256 * 1024,
    };
    let mut engines = vec![("IR", Sh2Regions::interpreted(config))];
    if NativeCompiler::host().is_some() {
        let native = Sh2Regions::new(config).expect("memory for host code");
        engines.push(("host code", native));
    }
    engines
}

// A word that is there twice is meant to be more frequent.
/// Instructions on two registers.
const TWO: &[u16] = &[
    0x6003, 0x6007, 0x6008, 0x6009, 0x600a, 0x600b, 0x600c, 0x600d, 0x600e, 0x600f, 0x2007, 0x2008,
    0x2009, 0x200a, 0x200b, 0x200c, 0x200d, 0x200e, 0x200f, 0x3000, 0x3002, 0x3003, 0x3004, 0x3005,
    0x3006, 0x3007, 0x3008, 0x300a, 0x300b, 0x300c, 0x300d, 0x300e, 0x300f, 0x0007, 0x3004,
];
/// Instructions on one register.
const ONE: &[u16] = &[
    0x0029, 0x4000, 0x4001, 0x4004, 0x4005, 0x4008, 0x4009, 0x4010, 0x4011, 0x4015, 0x4018, 0x4019,
    0x4020, 0x4021, 0x4024, 0x4025, 0x4028, 0x4029, 0x0002, 0x0012, 0x0022, 0x000a, 0x001a, 0x002a,
    0x402e, 0x400a, 0x401a, 0x4011, 0x4015, 0x4010, 0x4024, 0x4025, 0x400e,
];
/// Instructions without a register in the word.
const NONE: &[u16] = &[0x0008, 0x0009, 0x0018, 0x0019, 0x0028, 0x0009];

// Registers with a use: 8, 9, 10 and 14 point to data, 11 to `POOL`, 12 and 13
// to code, 15 to a stack. 0 to 7 hold anything.
/// The size of an access as its two bits in a word, and a pointer that is
/// aligned for it. Only accesses of this size move that pointer by their size.
fn pointer(rng: &mut Rng) -> (u16, u16) {
    rng.pick(&[(0, 10), (1, 14), (2, 8), (2, 9)])
}

/// Adds one instruction, or a few that belong together, to `code`.
fn generate(rng: &mut Rng, code: &mut Vec<u16>) {
    let n = (rng.below(8) as u16) << 8;
    let m = (rng.below(16) as u16) << 4;
    let (size, p) = pointer(rng);
    let disp = rng.below(16) as u16;
    let imm = rng.below(256) as u16;
    match rng.below(40) {
        0..=9 => code.push(rng.pick(TWO) | n | m),
        10..=14 => code.push(rng.pick(ONE) | n),
        15 => code.push(rng.pick(NONE)),
        16..=18 => code.push(rng.word(&[0x7000, 0xe000]) | n | imm),
        19 => code.push(rng.word(&[0x8800, 0xc800, 0xc900, 0xca00, 0xcb00]) | imm),
        // Moves a pointer by up to 128 bytes.
        20 => code.push(0x7000 | p << 8 | (imm & 0xfc)),
        21..=23 => code.push(rng.word(&[0x6000, 0x6004]) | n | p << 4 | size),
        24 => code.push(0x5080 | n | (m & 0x10) | disp),
        25 => code.push(rng.word(&[0x8000, 0x8400]) | (size & 1) << 8 | p << 4 | disp),
        26 => code.push(rng.word(&[0xc000, 0xc400]) | size << 8 | imm),
        27 => code.push(rng.word(&[0x9000, 0xd000]) | n | (imm & 0x3f)),
        28 => code.push(0xc700 | (imm & 0x3f)),
        29..=30 => code.push(rng.word(&[0x2000, 0x2004]) | p << 8 | n >> 4 | size),
        31 => code.push(0x1800 | (m & 0x10) << 4 | n >> 4 | disp),
        // An index has to be small: AND #60,R0.
        32 => code.extend([
            0xc93c,
            0x000c | n | p << 4 | size,
            0xc93c,
            0x0004 | p << 8 | n >> 4 | size,
        ]),
        // System registers on the stack, balanced. SR comes back as R4.
        33 => {
            let (push, pop) = rng.pick(&[
                (0x4f02, 0x4f06),
                (0x4f12, 0x4f16),
                (0x4f22, 0x4f26),
                (0x4f13, 0x4f17),
                (0x4f23, 0x4f27),
                (0x4f03, 0x64f6),
            ]);
            code.extend([push, pop]);
        }
        // BT, BF, BT/S, BF/S to somewhere near.
        34..=36 => {
            let near = rng.below(40).wrapping_sub(24) & 0xff;
            code.push(rng.word(&[0x8900, 0x8b00, 0x8d00, 0x8f00]) | near as u16);
        }
        37 => {
            let near = rng.below(80).wrapping_sub(40) & 0xfff;
            code.push(rng.word(&[0xa000, 0xb000]) | near as u16);
        }
        // JMP, JSR, RTS, and BRAF and BSRF with an even distance.
        38 => match rng.below(4) {
            0 => code.push(0x4d2b),
            1 => code.push(0x4d0b),
            2 => code.push(0x000b),
            _ => code.extend([0xe100 | (imm & 0x3e), rng.word(&[0x0123, 0x0103])]),
        },
        // Copies an instruction into the code, and moves the place.
        _ => code.extend([0x61b5, 0x2c11, 0x7c02 | (imm & 0x1c)]),
    }
}

fn randomize(rng: &mut Rng, machine: &mut Machine) {
    let regs = &mut machine.regs;
    for r in &mut regs.r {
        *r = match rng.below(4) {
            0 => rng.below(16),
            1 => rng.pick(&[0, 1, 0x7fff_ffff, 0x8000_0000, u32::MAX, 0xffff_8000]),
            _ => rng.next(),
        };
    }
    for p in [8, 9, 10, 14, 15] {
        regs.r[p] = DATA + 0x200 + rng.below(0x200) * 4;
        if p != 15 && rng.below(4) == 0 {
            regs.r[p] |= UNCACHED;
        }
    }
    regs.r[11] = POOL + 2 * rng.below(256);
    regs.r[12] = CODE + 2 * rng.below(CODE_WORDS / 2);
    regs.r[13] = CODE + 2 * rng.below(CODE_WORDS / 2);
    regs.pr = CODE + 2 * rng.below(CODE_WORDS / 2);
    regs.gbr = DATA + 4 * rng.below(0x100);
    regs.vbr = rng.next();
    regs.sr = rng.next() & 0x3f3;
    regs.mach = rng.next();
    regs.macl = rng.next();
    regs.pc = CODE + 2 * rng.below(CODE_WORDS / 2);
    machine.slot = None;
}

fn random_machine(rng: &mut Rng) -> Machine {
    let mut machine = Machine::new();
    for byte in &mut machine.memory.ram {
        *byte = (rng.next() >> 24) as u8;
    }
    let mut code = Vec::new();
    while code.len() < CODE_WORDS as usize {
        generate(rng, &mut code);
    }
    machine.write_code(CODE, &code);
    let mut pool = Vec::new();
    while pool.len() < 1024 {
        generate(rng, &mut pool);
    }
    machine.write_code(POOL, &pool);
    // Two ways only, in half of the programs.
    machine.memory.cache.ccr = rng.pick(&[1, 9]);
    randomize(rng, &mut machine);
    machine
}

#[test]
fn differential_random_programs_stretch_by_stretch() {
    let mut rng = Rng(0x5350_7604_0000_0001);
    let mut engines = engines(2);
    let mut retired = 0;
    for program in 0..120 {
        // Some programs meet the regions of the one before.
        if program % 4 != 0 {
            for (_, engine) in &mut engines {
                engine.clear();
            }
        }
        let mut reference = random_machine(&mut rng);
        let mut runs: Vec<Machine> = engines.iter().map(|_| reference.clone()).collect();
        for stretch in 0..60 {
            let clocks = match rng.below(3) {
                0 => 1 + rng.below(8),
                1 => 1 + rng.below(40),
                _ => 200,
            };
            let before = reference.retired;
            let used = reference.stretch(None, clocks);
            for ((name, engine), run) in engines.iter_mut().zip(&mut runs) {
                let what = format!("{name}, program {program}, stretch {stretch} of {clocks}");
                let its = run.stretch(Some(engine), clocks);
                reference.assert_same(run, &what);
                assert_eq!(used, its, "{what}: clocks");
            }
            // What happens between two stretches happens to all of them.
            let stuck = clocks > 20 && reference.retired - before < 8;
            let seed = rng.next();
            let rewrite = rng.below(8) == 0;
            for machine in core::iter::once(&mut reference).chain(&mut runs) {
                let mut rng = Rng(u64::from(seed) | 1 << 40);
                if stuck {
                    randomize(&mut rng, machine);
                }
                if rewrite {
                    let mut code = Vec::new();
                    generate(&mut rng, &mut code);
                    machine.write_code(CODE + 2 * rng.below(CODE_WORDS / 2), &code);
                    machine.memory.purge();
                }
            }
        }
        retired += u64::from(reference.retired);
    }
    println!("{retired} instructions");
    assert!(retired > 120_000, "{retired}");
    for (name, engine) in &engines {
        let stats = engine.stats();
        println!("{name}: {stats:?}");
        assert!(stats.instructions > retired / 2, "{name}: {stats:?}");
        assert!(stats.changed > 100, "{name}: {stats:?}");
    }
}

#[test]
fn differential_every_form_alone_and_in_a_slot() {
    let mut rng = Rng(0x5350_7604_0000_0002);
    let mut engines = engines(1);
    let mut reference = random_machine(&mut rng);
    let mut in_region = vec![0; engines.len()];
    let singles = [
        0x0008, 0x0018, 0x0028, 0x0009, 0x0019, 0x000b, 0x001b, 0x002b,
    ];
    // The step is odd, so every field takes every value.
    for word in (0..=u16::MAX).step_by(13).chain(singles) {
        // With addresses in every register, with anything in them, in a slot.
        for case in 0..3 {
            reference.memory.purge();
            randomize(&mut rng, &mut reference);
            reference.regs.pc = CODE;
            if case != 1 {
                for r in &mut reference.regs.r[1..] {
                    *r = DATA + 0x200 + rng.below(0x200) * 4;
                }
                reference.regs.r[0] = 4 * rng.below(16);
            }
            // BRA to the instruction after the NOP.
            let code = match case {
                2 => [0xa001, word, 0x0009, 0x0009],
                _ => [word, 0x0009, 0x0009, 0x0009],
            };
            reference.write_code(CODE, &code);
            // Enough for all four, or ending somewhere in them.
            let clocks = match rng.below(4) {
                0 => FILL + 1 + rng.below(FILL),
                _ => 2 * FILL + 8,
            };
            let start = reference.clone();
            let used = reference.stretch(None, clocks);
            for (i, (name, engine)) in engines.iter_mut().enumerate() {
                let what = format!("{name}, {word:04x}, case {case}, {clocks} clocks");
                // The heat of an address grows with every change of its code.
                engine.clear();
                let before = engine.stats().instructions;
                let mut run = start.clone();
                let its = run.stretch(Some(engine), clocks);
                reference.assert_same(&run, &what);
                assert_eq!(used, its, "{what}: clocks");
                in_region[i] += u32::from(engine.stats().instructions > before);
            }
        }
    }
    println!("{in_region:?} of {} ran in a region", 3 * (5042 + 8));
    assert!(in_region.iter().all(|&count| count > 9_000));
}

#[test]
fn spec_derived_a_store_into_the_running_line_is_seen_at_once() {
    // MOV.W R1,@R2 writes the instruction after the next one, in the same line.
    let code = [0x2211, 0x0009, 0x7301, 0xaffb, 0x0009];
    for (name, mut engine) in engines(1) {
        let mut machine = Machine::new();
        machine.write_code(CODE, &code);
        machine.regs.r[1] = 0x7310;
        machine.regs.r[2] = CODE + 4;
        // The fill, then the store, NOP and ADD #16,R3, which was ADD #1,R3.
        let store = 1 + wait(CODE + 4);
        let first = FILL + store + 2;
        assert_eq!(machine.stretch(Some(&mut engine), first), first);
        assert_eq!(machine.regs.r[3], 16, "{name}");
        // The regions that are made now have the new code.
        machine.stretch(Some(&mut engine), 2 + 30 * (store + 4));
        assert_eq!(machine.regs.r[3], 16 * 31, "{name}");
        // The one that starts at the store still has the old code.
        assert_eq!(engine.stats().changed, 0, "{name}");
        machine.regs.pc = CODE;
        machine.stretch(Some(&mut engine), store + 2);
        assert_eq!(machine.regs.r[3], 16 * 32, "{name}");
        assert_eq!(engine.stats().changed, 1, "{name}");
    }
}

#[test]
fn spec_derived_a_loop_stays_in_its_region() {
    // ADD #1,R1; DT R2; BF back; BRA to itself.
    let code = [0x7101, 0x4210, 0x8bfc, 0xaffe, 0x0009];
    for (name, mut engine) in engines(1) {
        let mut machine = Machine::new();
        machine.write_code(CODE, &code);
        machine.regs.r[2] = 1000;
        assert_eq!(machine.stretch(Some(&mut engine), 3012), 3012);
        assert_eq!(machine.regs.r[1], 1000, "{name}");
        assert_eq!(machine.regs.pc, CODE + 6, "{name}");
        let stats = engine.stats();
        assert_eq!(stats.instructions, 3000, "{name}");
        assert!(stats.entries <= 2, "{name}: {stats:?}");
    }
}

#[test]
fn spec_derived_an_access_in_a_slot_waits_for_its_clocks() {
    // BRA, BT/S and JMP @R2, all to CODE + 8.
    for branch in [0xa002, 0x8d02, 0x422b] {
        // MOV.L R1,@R8 and MOV.L @R9,R3.
        for (access, address) in [(0x2812, DATA + 0x30), (0x6392, UNCACHED | (DATA + 0x20))] {
            let mut start = Machine::new();
            start.write_code(CODE, &[branch, access, 0x0009, 0x0009, 0x0009]);
            start.regs.sr = 1;
            start.regs.r[1] = 0x1234_5678;
            start.regs.r[2] = CODE + 8;
            start.regs.r[8] = address;
            start.regs.r[9] = address;
            for (name, mut engine) in engines(1) {
                let what = format!("{name}, {branch:04x}, {access:04x}");
                let mut run = start.clone();
                // One clock less than the slot needs: it stays pending, unpaid.
                let clocks = FILL + 1 + wait(address);
                let used = run.stretch(Some(&mut engine), clocks);
                assert_eq!(used, FILL + 1, "{what}");
                assert_eq!(run.regs.pc, CODE + 2, "{what}");
                assert_eq!(run.slot, Some(CODE + 8), "{what}");
                assert_eq!(run.word, Some(branch), "{what}");
                assert_eq!(engine.stats().instructions, 1, "{what}");
                let mut reference = start.clone();
                assert_eq!(reference.stretch(None, clocks), used, "{what}");
                reference.assert_same(&run, &what);
                // One more clock is enough for both.
                let mut run = start.clone();
                let used = run.stretch(Some(&mut engine), clocks + 1);
                assert_eq!(used, clocks + 1, "{what}");
                assert_eq!(run.regs.pc, CODE + 8, "{what}");
                assert_eq!(engine.stats().instructions, 3, "{what}");
            }
        }
    }
}

/// A host that panics in one of its methods.
struct Trap<'a> {
    memory: &'a mut Memory,
    method: &'static str,
    sprung: bool,
    calls_after: u32,
}

impl Trap<'_> {
    fn enter(&mut self, method: &'static str) {
        self.calls_after += u32::from(self.sprung);
        if method == self.method {
            self.sprung = true;
            panic_any(method);
        }
    }
}

impl Sh2Host for Trap<'_> {
    fn peek_line(&self, line: u32) -> Option<[u8; 16]> {
        self.memory.peek_line(line)
    }

    fn fetch_line(&mut self, line: u32, clocks: u32) -> Option<LineFetch> {
        self.enter("fetch_line");
        self.memory.fetch_line(line, clocks)
    }

    fn load(&mut self, address: u32, size: Size, clocks: u32) -> Option<Access> {
        self.enter("load");
        self.memory.load(address, size, clocks)
    }

    fn store(&mut self, address: u32, size: Size, value: u32, clocks: u32) -> Option<Access> {
        self.enter("store");
        self.memory.store(address, size, value, clocks)
    }
}

#[test]
fn spec_derived_a_panic_of_the_host_reaches_the_caller() {
    // MOV.L @R8,R1; ADD #1,R2; MOV.L R1,@R9; ADD #1,R3; BRA back; NOP.
    let code = [0x6182, 0x7201, 0x2912, 0x7301, 0xaffa, 0x0009];
    let mut start = Machine::new();
    start.write_code(CODE, &code);
    start.regs.r[8] = DATA;
    start.regs.r[9] = DATA + 0x10;
    let mut reference = start.clone();
    let used = reference.stretch(None, 200);
    for (name, mut engine) in engines(1) {
        for method in ["fetch_line", "load", "store"] {
            let what = format!("{name}, {method}");
            let mut broken = start.clone();
            let mut trap = Trap {
                memory: &mut broken.memory,
                method,
                sprung: false,
                calls_after: 0,
            };
            let result = catch_unwind(AssertUnwindSafe(|| {
                engine.run(&mut broken.regs, &mut trap, 200)
            }));
            let payload = result.expect_err(&what);
            assert_eq!(payload.downcast_ref(), Some(&method), "{what}");
            assert_eq!(trap.calls_after, 0, "{what}");
            // The same regions go on with a host that works.
            let before = engine.stats().instructions;
            let mut run = start.clone();
            assert_eq!(run.stretch(Some(&mut engine), 200), used, "{what}");
            reference.assert_same(&run, &what);
            assert!(engine.stats().instructions > before + 50, "{what}");
        }
    }
}
