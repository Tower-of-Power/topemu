// SPDX-License-Identifier: MPL-2.0
//! Lockstep of [`Sh4NativeBlocks`] against the cached interpreter of
//! `top-sh7750`, which has its own lockstep against the exact model.
//!
//! Two machines run the same program, one with host code. After each step the
//! whole chip, the RAM and the outcome of the step must be equal:
//!
//! 1. every register instruction, with mixed operands and FPU modes,
//! 2. every branch with every kind of delay slot, under small budgets,
//! 3. mixed programs with loads, stores, faults and changes of mode,
//! 4. translated code, code that patches itself, and a flush during a run,
//! 5. a full code buffer, a backend that fails, and the off switch.
//!
//! The counters of the backend show that host code really ran.

#![cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use top_block::{BlockBudget, BlockDriver, ScheduledStep};
use top_jit::sh4::{Sh4NativeBlocks, Sh4NativeConfig, Sh4NativeStats};
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::decode::{self, Op, flag};
use top_sh7750::peripherals::ccn::{CCR, CCR_ICI, MMUCR, MMUCR_AT, PTEL_D, PTEL_V};
use top_sh7750::play::{
    CodeMemoryPolicy, CompiledBlock, NativeBlocks, NativeCompile, NativeContext, NativeFailure,
    NativeHandle, NativeStatus, Sh4PlayConfig, Sh4PlayEngine,
};
use top_sh7750::regs::{fpscr, sr};
use top_time::{DcTimebase, Time};

const VERSION: u32 = 0x0402_05C1;
const RAM: u32 = 0x0C00_0000;
const RAM_SIZE: usize = 0x8000;
/// Cached P1 view of the RAM.
const P1: u32 = 0x8C00_0000;

const CODE: u32 = 0x1000;
const VECTORS: u32 = 0x3000;
const DATA: u32 = 0x5000;

const NOP: u16 = 0x0009;

/// `ADD #value, Rn`
const fn add(register: u16, value: u8) -> u16 {
    0x7000 | (register << 8) | value as u16
}

/// `BRA` to `words` instructions before itself.
const fn bra_back(words: u16) -> u16 {
    0xA000 | (0x1000 - words - 2)
}

/// Mirrored over the whole address space, so that no access can miss it.
#[derive(Clone, Debug)]
struct Ram(Vec<u8>);

impl Ram {
    fn new() -> Self {
        Self(NOP.to_le_bytes().repeat(RAM_SIZE / 2))
    }

    const fn at(address: u32) -> usize {
        address as usize % RAM_SIZE
    }

    fn bytes<const N: usize>(&self, address: u32) -> [u8; N] {
        let at = Self::at(address);
        self.0[at..at + N].try_into().expect("N bytes")
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let at = Self::at(address);
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn program(&mut self, offset: u32, words: &[u16]) {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.put(offset, &bytes);
    }
}

impl External for Ram {
    fn read8(&mut self, address: u32) -> u8 {
        self.bytes::<1>(address)[0]
    }
    fn read16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bytes(address))
    }
    fn read32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.bytes(address))
    }
    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.bytes(address)
    }
    fn write8(&mut self, address: u32, value: u8) {
        self.put(address, &[value]);
    }
    fn write16(&mut self, address: u32, value: u16) {
        self.put(address, &value.to_le_bytes());
    }
    fn write32(&mut self, address: u32, value: u32) {
        self.put(address, &value.to_le_bytes());
    }
    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.put(address, data);
    }
}

/// RAM only.
#[derive(Clone, Copy, Debug)]
struct Board;

impl CodeMemoryPolicy for Board {
    fn is_executable(&self, _phys_addr: u32) -> bool {
        true
    }
    fn is_mmio(&self, _phys_addr: u32) -> bool {
        false
    }
    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        phys_addr
    }
}

const LOST: NativeFailure = NativeFailure("the test takes the backend away");

/// The backend, with a second owner so that a test can read its counters.
#[derive(Debug)]
struct Shared {
    backend: Rc<RefCell<Sh4NativeBlocks>>,
    /// Fails in the middle of a block after this many runs.
    fail_after: Option<u64>,
    runs: u64,
}

impl NativeBlocks for Shared {
    fn compile(&mut self, block: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
        self.backend.borrow_mut().compile(block)
    }

    fn run(
        &mut self,
        handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure> {
        if self.fail_after == Some(self.runs) {
            context.step();
            return Err(LOST);
        }
        self.runs += 1;
        self.backend.borrow_mut().run(handle, context)
    }

    fn release(&mut self, handle: NativeHandle) {
        self.backend.borrow_mut().release(handle);
    }

    fn clear(&mut self) {
        self.backend.borrow_mut().clear();
    }
}

struct Rig {
    chip: Sh7750,
    ram: Ram,
    engine: Sh4PlayEngine,
    driver: BlockDriver,
}

impl Rig {
    fn new() -> Self {
        let mut chip = Sh7750::power_on(0, VERSION);
        chip.cpu.regs.set_sr(sr::MD);
        chip.cpu.regs.vbr = P1 + VECTORS;
        chip.cpu.regs.pc = P1 + CODE;
        Self {
            chip,
            ram: Ram::new(),
            engine: Sh4PlayEngine::new(Sh4PlayConfig::new()),
            driver: BlockDriver::new(),
        }
    }

    fn step(&mut self, cycles: u64, instructions: u32) -> ScheduledStep {
        let budget = BlockBudget::new(
            Time::dc(0),
            NonZeroU64::new(DcTimebase::CORE_CLOCK).expect("nonzero"),
            cycles,
            instructions,
        );
        let mut executor = self
            .engine
            .bind_with_policy(&mut self.chip, &mut self.ram, Board);
        self.driver
            .step(&mut executor, budget)
            .expect("the engine keeps the block contract")
    }
}

/// The same machine twice, with and without host code.
struct Pair {
    native: Rig,
    reference: Rig,
    backend: Rc<RefCell<Sh4NativeBlocks>>,
}

impl Pair {
    /// Each segment becomes host code, however short.
    fn new() -> Self {
        Self::with(
            Sh4NativeConfig {
                min_instructions: 1,
                ..Sh4NativeConfig::new()
            },
            None,
        )
    }

    fn with(config: Sh4NativeConfig, fail_after: Option<u64>) -> Self {
        let backend = Sh4NativeBlocks::new(config).expect("this host runs host code");
        let backend = Rc::new(RefCell::new(backend));
        let mut native = Rig::new();
        native.engine.set_native_enabled(true);
        native.engine.set_native_blocks(Some(Box::new(Shared {
            backend: Rc::clone(&backend),
            fail_after,
            runs: 0,
        })));
        Self {
            native,
            reference: Rig::new(),
            backend,
        }
    }

    fn both(&mut self, change: impl Fn(&mut Rig)) {
        change(&mut self.native);
        change(&mut self.reference);
    }

    fn program(&mut self, words: &[u16]) {
        self.both(|rig| rig.ram.program(CODE, words));
    }

    /// Another program from the start, with nothing left in the caches.
    fn restart(&mut self, words: &[u16]) {
        self.program(words);
        self.both(|rig| {
            let _ = rig.engine.invalidate_all();
            rig.chip.cpu.regs.pc = P1 + CODE;
        });
    }

    /// Steps both and compares them. Returns how many instructions ran as host
    /// code.
    fn step(&mut self, cycles: u64, instructions: u32, what: &dyn Fn() -> String) -> u64 {
        let before = self.stats().host_instructions;
        let ours = self.native.step(cycles, instructions);
        let theirs = self.reference.step(cycles, instructions);
        let (native, reference) = (&self.native, &self.reference);
        // The registers first: a whole chip is hard to read.
        assert_eq!(native.chip.cpu.regs, reference.chip.cpu.regs, "{}", what());
        assert_eq!(ours, theirs, "{}", what());
        assert!(native.chip == reference.chip, "chip: {}", what());
        assert!(native.ram.0 == reference.ram.0, "RAM: {}", what());
        assert_eq!(
            native.engine.native_stats().instructions,
            self.stats().host_instructions,
            "engine and backend count the same: {}",
            what()
        );
        self.stats().host_instructions - before
    }

    fn stats(&self) -> Sh4NativeStats {
        self.backend.borrow().stats()
    }
}

/// A fixed sequence of numbers.
struct Numbers(u64);

impl Numbers {
    fn draw(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 >> 32).expect("32 bits")
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.draw() % limit
    }

    /// Often a value at the edge of a carry, a sign or a shift.
    fn value(&mut self) -> u32 {
        const EDGES: [u32; 8] = [
            0,
            1,
            0xFFFF_FFFF,
            0x7FFF_FFFF,
            0x8000_0000,
            0xFFFF_FFE0,
            0x0000_8000,
            0x0000_0080,
        ];
        match self.below(16) {
            index @ 0..=7 => EDGES[index as usize],
            8..=10 => self.below(64),
            _ => self.draw(),
        }
    }

    fn word(&mut self) -> u16 {
        u16::try_from(self.draw() >> 16).expect("16 bits")
    }
}

/// Fills every register that a program can see, but PC, VBR and the mode.
fn fill_registers(pair: &mut Pair, numbers: &mut Numbers, mode: u32) {
    let mut regs = pair.native.chip.cpu.regs;
    regs.set_sr(sr::MD | (numbers.draw() & (sr::T | sr::S | sr::Q | sr::M)));
    regs.set_fpscr(fpscr::RESET | mode);
    for register in regs
        .r
        .iter_mut()
        .chain(&mut regs.r_bank)
        .chain(&mut regs.fr)
        .chain(&mut regs.xf)
        .chain([
            &mut regs.pr,
            &mut regs.gbr,
            &mut regs.mach,
            &mut regs.macl,
            &mut regs.fpul,
        ])
    {
        *register = numbers.value();
    }
    pair.both(|rig| rig.chip.cpu.regs = regs);
}

/// Instructions without memory access or delay slot that stay with the
/// interpreter.
const fn is_interpreted(op: Op) -> bool {
    matches!(
        op,
        // Control registers that few programs touch often.
        Op::LdcVbr
            | Op::LdcSsr
            | Op::LdcSpc
            | Op::LdcDbr
            | Op::LdcBank
            | Op::StcVbr
            | Op::StcSsr
            | Op::StcSpc
            | Op::StcSgr
            | Op::StcDbr
            | Op::StcBank
            // Change of mode, exceptions and sleep.
            | Op::LdcSr
            | Op::LdsFpscr
            | Op::Frchg
            | Op::Fschg
            | Op::Ldtlb
            | Op::Trapa
            | Op::Sleep
            // FPU arithmetic.
            | Op::Fadd
            | Op::Fsub
            | Op::Fmul
            | Op::Fdiv
            | Op::Fsqrt
            | Op::Fmac
            | Op::FcmpEq
            | Op::FcmpGt
            | Op::Ftrc
            | Op::Float
            | Op::Fcnvsd
            | Op::Fcnvds
            | Op::Fipr
            | Op::Ftrv
            | Op::Fsca
            | Op::Fsrra
            // They end a block and have tests of their own.
            | Op::Bt
            | Op::Bf
    )
}

/// `count` encodings of each instruction that must run as host code.
fn register_instructions(count: usize) -> Vec<Vec<u16>> {
    let mut by_op: BTreeMap<u8, Vec<u16>> = BTreeMap::new();
    for index in 0..=u16::MAX {
        // An odd factor visits every word once, with mixed operands early.
        let word = index.wrapping_mul(0x9E37);
        let Some(entry) = decode::lookup(word) else {
            continue;
        };
        if entry.flags & (flag::MEMORY | flag::DELAYED) == 0 && !is_interpreted(entry.op) {
            let words = by_op.entry(entry.op as u8).or_default();
            if words.len() < count {
                words.push(word);
            }
        }
    }
    by_op
        .into_values()
        .map(|words| words.iter().copied().cycle().take(count).collect())
        .collect()
}

#[test]
fn every_register_instruction_runs_as_host_code() {
    const CHUNK: usize = 8;
    let mut numbers = Numbers(0x5196);
    let mut pair = Pair::new();
    let instructions = register_instructions(4 * CHUNK);
    assert_eq!(instructions.len(), 88);
    for words in instructions {
        for chunk in words.chunks(CHUNK) {
            let mut program = chunk.to_vec();
            program.extend([bra_back(8), NOP]);
            for mode in [0, fpscr::SZ, fpscr::SZ | fpscr::FR, fpscr::PR] {
                pair.restart(&program);
                for _ in 0..2 {
                    fill_registers(&mut pair, &mut numbers, mode);
                    let host = pair.step(200, 64, &|| format!("{program:04X?}, mode {mode:X}"));
                    assert_eq!(host, 10, "{program:04X?}");
                }
            }
        }
    }
    assert_eq!(pair.native.engine.native_stats().refused, 0);
}

#[test]
fn conditional_branches_run_as_host_code() {
    let mut pair = Pair::new();
    for opcode in [0x8900, 0x8B00] {
        // 0 is the target `pc + 4`, which costs no extra cycle.
        for displacement in [0_u16, 1, 0x7F, 0x80, 0xFB] {
            let program = [add(0, 1), opcode | displacement];
            for t in [0, sr::T] {
                for cycles in 1..=4 {
                    for instructions in 1..=3 {
                        pair.restart(&program);
                        pair.both(|rig| rig.chip.cpu.regs.set_sr(sr::MD | t));
                        let host = pair.step(cycles, instructions, &|| {
                            format!("{program:04X?}, T {t}, {cycles} cycles, {instructions}")
                        });
                        if cycles >= 3 && instructions >= 2 {
                            assert_eq!(host, 2, "{program:04X?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn delayed_branches_run_as_host_code() {
    /// A branch, and R3 for the ones that use it.
    const BRANCHES: [(&str, u16, u32); 9] = [
        ("BRA", 0xA040, 0),
        ("BSR", 0xB040, 0),
        ("BRAF R3", 0x0323, 0x100),
        ("BSRF R3", 0x0303, 0x100),
        ("JMP @R3", 0x432B, P1 + 0x1800),
        ("JSR @R3", 0x430B, P1 + 0x1800),
        ("RTS", 0x000B, 0),
        ("BT/S", 0x8D20, 0),
        ("BF/S", 0x8F20, 0),
    ];
    /// Slots that change what the branch reads. The last one stays with the
    /// interpreter, and the branch with it.
    const SLOTS: [(&str, u16, bool); 8] = [
        ("NOP", NOP, true),
        ("ADD #4, R3", add(3, 4), true),
        ("LDS R5, PR", 0x452A, true),
        ("STS PR, R3", 0x032A, true),
        ("SETT", 0x0018, true),
        ("CLRT", 0x0008, true),
        ("DMULS.L R3, R5", 0x353D, true),
        ("MOV.L R5, @R4", 0x2452, false),
    ];
    let mut pair = Pair::new();
    for (branch, word, r3) in BRANCHES {
        for (slot, slot_word, translated) in SLOTS {
            for t in [0, sr::T] {
                for (cycles, instructions) in [(1, 9), (2, 9), (3, 9), (9, 1), (9, 2), (50, 50)] {
                    pair.restart(&[add(0, 1), word, slot_word]);
                    pair.both(|rig| {
                        let regs = &mut rig.chip.cpu.regs;
                        regs.set_sr(sr::MD | t);
                        regs.r[3] = r3;
                        regs.r[4] = P1 + DATA;
                        regs.r[5] = P1 + 0x1C00;
                        regs.pr = P1 + 0x1400;
                    });
                    let what = || format!("{branch}, {slot}, T {t}, {cycles}, {instructions}");
                    let host = pair.step(cycles, instructions, &what);
                    if instructions == 50 {
                        let taken = match branch {
                            "BT/S" => t != 0,
                            "BF/S" => t == 0,
                            _ => true,
                        };
                        let tail = u64::from(translated) * (1 + u64::from(taken));
                        assert_eq!(host, 1 + tail, "{}", what());
                    }
                    for _ in 0..3 {
                        pair.step(cycles, instructions, &what);
                    }
                }
            }
        }
    }
}

/// One word of a mixed program. R8 to R10 hold data addresses and R11 is not
/// used, so only the odd one of them faults.
fn mixed_word(numbers: &mut Numbers) -> u16 {
    let base = 8 + u16::try_from(numbers.below(3)).expect("small");
    let register = u16::try_from(numbers.below(8)).expect("small");
    let size = u16::try_from(numbers.below(3)).expect("small");
    match numbers.below(16) {
        0 | 1 => 0x6000 | (register << 8) | (base << 4) | size,
        2 | 3 => 0x2000 | (base << 8) | (register << 4) | size,
        // FADD, FMUL
        4 => 0xF000 | (register << 9) | (2 * register) << 4,
        5 => 0xF002 | (register << 9) | (base & 6) << 4,
        // FSCHG, FRCHG
        6 => [0xF3FD, 0xFBFD][usize::from(register & 1)],
        // BT, BF over up to three instructions
        7 => 0x8900 | (register & 1) << 9 | (register >> 1),
        _ => loop {
            let word = numbers.word();
            let Some(entry) = decode::lookup(word) else {
                continue;
            };
            if entry.flags & (flag::MEMORY | flag::DELAYED) == 0
                && !is_interpreted(entry.op)
                && !(8..=11).contains(&decode::n(word))
            {
                break word;
            }
        },
    }
}

#[test]
fn mixed_programs_equal_the_interpreter_under_any_budget() {
    // Skips the instruction that faulted.
    const HANDLER: [u16; 5] = [
        0x0B42, // STC SPC, R11
        0x7B02, // ADD #2, R11
        0x4B4E, // LDC R11, SPC
        0x002B, // RTE
        NOP,
    ];
    const LENGTH: usize = 40;
    let mut numbers = Numbers(0x2829);
    let mut pair = Pair::new();
    pair.both(|rig| rig.ram.program(VECTORS + 0x100, &HANDLER));
    let mut host = 0;
    for seed in 0..60 {
        let mut program: Vec<u16> = (0..LENGTH).map(|_| mixed_word(&mut numbers)).collect();
        // Room for the last forward branch.
        program.extend([NOP; 4]);
        program.extend([bra_back(44), NOP]);
        pair.restart(&program);
        fill_registers(&mut pair, &mut numbers, 0);
        pair.both(|rig| {
            rig.chip.cpu.regs.r[8] = P1 + DATA;
            rig.chip.cpu.regs.r[9] = P1 + DATA + 0x40;
            rig.chip.cpu.regs.r[10] = P1 + DATA + 0x81;
        });
        for step in 0..40 {
            let (cycles, instructions) = if step % 2 == 0 {
                (200, 64)
            } else {
                (1 + u64::from(numbers.below(24)), 1 + numbers.below(12))
            };
            host += pair.step(cycles, instructions, &|| {
                format!("program {seed}, step {step}: {program:04X?}")
            });
        }
    }
    assert!(host > 3_000, "only {host} instructions ran as host code");
    assert_eq!(pair.native.engine.native_status(), NativeStatus::Active);
}

/// Straight-line code, a store in the middle, a branch with a slot.
const LOOP: [u16; 6] = [
    add(0, 1),
    add(1, 2),
    0x2402, // MOV.L R0, @R4
    add(2, 3),
    bra_back(4),
    add(3, 1),
];

fn looping(pair: &mut Pair) {
    pair.program(&LOOP);
    pair.both(|rig| rig.chip.cpu.regs.r[4] = P1 + DATA);
}

fn step_all(pair: &mut Pair, steps: usize) -> u64 {
    (0..steps)
        .map(|step| pair.step(100, 64, &|| format!("step {step}")))
        .sum()
}

#[test]
fn every_budget_ends_where_the_interpreter_ends() {
    for cycles in 1..=12 {
        for instructions in 1..=7 {
            let mut pair = Pair::new();
            looping(&mut pair);
            for _ in 0..6 {
                pair.step(cycles, instructions, &|| {
                    format!("{cycles}, {instructions}")
                });
            }
        }
    }
}

#[test]
fn translated_code_runs_as_host_code() {
    const PAGE_4K: u32 = 1 << 4;
    const USER_READ_WRITE: u32 = 3 << 5;
    const VALID: u32 = 1 << 8;
    const DIRTY: u32 = 1 << 9;
    let mut pair = Pair::new();
    looping(&mut pair);
    pair.both(|rig| {
        let mmu = &mut rig.chip.on_chip.mmu;
        let _ = mmu.write(0xF600_0000, 0x0040_0000 | VALID | DIRTY);
        let flags = PTEL_V | PTEL_D | PAGE_4K | USER_READ_WRITE;
        let _ = mmu.write(0xF700_0000, (RAM + CODE) | flags);
        let _ = mmu.write(MMUCR, MMUCR_AT);
        rig.chip.cpu.regs.pc = 0x0040_0000;
    });
    assert_eq!(step_all(&mut pair, 8), 8 * 5);
    assert_eq!(pair.native.chip.cpu.regs.pc, 0x0040_0000);
}

#[test]
fn code_that_patches_itself_runs_the_new_code() {
    let mut pair = Pair::new();
    // The store changes the instruction after it.
    pair.program(&[add(1, 1), 0x2451, add(0, 1), bra_back(3), NOP]);
    pair.both(|rig| {
        rig.chip.cpu.regs.r[4] = P1 + CODE + 4;
        rig.chip.cpu.regs.r[5] = u32::from(add(0, 9));
    });
    assert!(step_all(&mut pair, 8) > 0);
    assert_eq!(pair.native.chip.cpu.regs.r[0] % 9, 0, "the new word ran");
    assert_eq!(pair.stats().blocks, pair.native.engine.cache().len());
}

#[test]
fn a_flush_during_a_run_frees_the_code_after_it() {
    let mut pair = Pair::new();
    looping(&mut pair);
    pair.both(|rig| {
        // The store of the loop writes `CCR.ICI`.
        rig.chip.cpu.regs.r[0] = CCR_ICI - 1;
        rig.chip.cpu.regs.r[4] = CCR;
    });
    assert_eq!(step_all(&mut pair, 1), 2, "up to the store");
    assert_eq!(pair.stats().blocks, 0);
    assert_eq!(pair.stats().code_bytes, 0);
    assert!(step_all(&mut pair, 4) > 0);
    assert_eq!(pair.native.engine.native_status(), NativeStatus::Active);
}

/// `blocks` blocks of 30 instructions, each jumping to the next.
fn chain(pair: &mut Pair, blocks: u32) {
    let mut words = Vec::new();
    for block in 0..blocks {
        words.extend((0..30).map(|index| add(index % 8, 3)));
        let last = block + 1 == blocks;
        let back = u16::try_from(32 * (blocks - 1) + 30).expect("in range");
        words.extend([if last { bra_back(back) } else { 0xA000 }, NOP]);
    }
    pair.program(&words);
}

#[test]
fn a_full_code_buffer_starts_over() {
    const BLOCKS: u32 = 60;
    let config = Sh4NativeConfig {
        arena_bytes: 1,
        min_instructions: 1,
    };
    let mut pair = Pair::with(config, None);
    chain(&mut pair, BLOCKS);
    assert_eq!(step_all(&mut pair, 150), 150 * 32);
    let stats = pair.native.engine.native_stats();
    assert!(stats.clears > 1, "{stats:?}");
    assert_eq!(stats.refused, 0);
    assert!(pair.stats().blocks < 60);
}

#[test]
fn the_backend_holds_code_for_cached_blocks_only() {
    let mut pair = Pair::new();
    chain(&mut pair, 20);
    step_all(&mut pair, 20);
    assert_eq!(pair.stats().blocks, 20);
    assert!(pair.stats().code_bytes > 0);
    let removed = pair.native.engine.invalidate_write(RAM + CODE, 2);
    // The page epoch is part of the result of a step, so both have to move it.
    assert_eq!(
        pair.reference.engine.invalidate_write(RAM + CODE, 2),
        removed
    );
    assert!(removed > 0);
    assert_eq!(pair.stats().blocks, 20 - removed);
    // The others still run.
    assert_eq!(step_all(&mut pair, 20), 20 * 32);
    assert_eq!(pair.stats().blocks, 20);
    let _ = pair.native.engine.invalidate_all();
    assert_eq!(
        pair.stats(),
        Sh4NativeStats {
            blocks: 0,
            code_bytes: 0,
            ..pair.stats()
        }
    );
}

#[test]
fn a_failure_in_the_middle_of_a_session_changes_no_result() {
    for runs in 0..5 {
        let mut pair = Pair::with(Sh4NativeConfig::new(), Some(runs));
        looping(&mut pair);
        step_all(&mut pair, 10);
        let status = pair.native.engine.native_status();
        assert_eq!(status, NativeStatus::Failed(LOST));
        assert_eq!(pair.stats().blocks, 0, "everything is freed");
    }
}

#[test]
fn host_code_can_be_switched_off_and_on() {
    let mut pair = Pair::new();
    looping(&mut pair);
    assert_eq!(step_all(&mut pair, 3), 3 * 5);
    pair.native.engine.set_native_enabled(false);
    assert_eq!(step_all(&mut pair, 3), 0);
    pair.native.engine.set_native_enabled(true);
    assert_eq!(step_all(&mut pair, 3), 3 * 5);
}

#[test]
fn a_block_with_short_segments_only_stays_with_the_interpreter() {
    let mut pair = Pair::with(Sh4NativeConfig::new(), None);
    // Two instructions around the store, then a branch with its slot.
    pair.program(&[add(0, 1), 0x2402, bra_back(2), NOP]);
    pair.both(|rig| rig.chip.cpu.regs.r[4] = P1 + DATA);
    assert_eq!(step_all(&mut pair, 3), 0);
    assert_eq!(pair.native.engine.native_stats().refused, 1);
    assert_eq!(pair.stats().code_bytes, 0);
}
