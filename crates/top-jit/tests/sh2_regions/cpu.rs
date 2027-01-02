// SPDX-License-Identifier: MPL-2.0
//! Lockstep of a whole SH7604 in Play, with an engine and without one.
//!
//! The CPU starts from its reset vectors, runs the programs of the other tests
//! and takes interrupts and exceptions. After each turn everything that a saved
//! state holds has to be equal, and so has the time.

use core::num::NonZeroU8;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use top_sh7604::isa::Operand;
use top_sh7604::{
    Admission, Config, Direct, FetchLine, PlayPort, PlayState, Ram, Rom, Scalars, Sh7604,
    StretchEngine, StretchMemory, StretchRun,
};
use top_state::{MemBlock, MemClass, MemId, Pod, Put, Stateful};

use super::{
    CODE, CODE_WORDS, DATA, H, Machine, Memory, RAM, Registers, Rng, Sh2Regions, Size, engines,
    generate, random_machine,
};

const TICK: u64 = top_time::SH2_TICKS as u64;
const SDRAM_LEN: usize = 0x4_0000;
const ROM_LEN: usize = 0x1000;
/// The vector table, and the handler of the interrupt, which purges the cache.
const VECTORS: u32 = RAM + 0x7000;
const HANDLER: u32 = RAM + 0x7800;
/// The boot code and its constants in ROM.
const BOOT: u32 = 0x100;
const CONSTANTS: u32 = 0x180;
const CCR: u32 = 0xffff_fe92;
const DMAOR: u32 = 0xffff_ffb0;

const CONFIG: Config = Config {
    master: 0,
    divide_floor: false,
    divide_partial: [0; 2],
    stopped_mac_reads: true,
    io_bus_wait: true,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    isa: H,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    manual_reset: false,
    warm_restart_vectors: false,
    watchdog_pin: true,
    external_break: false,
    serial_link: true,
    resample_vector: false,
    irl_samples: NonZeroU8::MIN,
};

/// Counts what runs in an engine that the CPU owns.
#[derive(Debug)]
struct Counted(Sh2Regions, Arc<AtomicU64>);

impl StretchEngine for Counted {
    fn run(
        &mut self,
        regs: &mut Registers,
        memory: &mut StretchMemory<'_, '_>,
        clocks: u32,
    ) -> StretchRun {
        let run = self.0.run(regs, memory, clocks);
        assert!(run.clocks <= clocks);
        self.1.fetch_add(run.retired.into(), Ordering::Relaxed);
        run
    }
}

/// The SDRAM and the boot ROM of a 32X, and an interrupt of level 8 that is on
/// for one of eight periods.
struct Board<'a> {
    ram: MemBlock,
    rom: [Rom<'a>; 1],
    period: u64,
    sampled: u64,
}

impl Board<'_> {
    /// The period that the level at `at` belongs to. A change is seen after its
    /// edge.
    fn period(&self, at: u64) -> u64 {
        at.saturating_sub(1) / self.period
    }
}

impl PlayPort for Board<'_> {
    const STRETCH: u16 = 200;
    const OBSERVED: bool = false;
    fn instruction(&mut self, _: u32, _: u64) {}
    fn retired(&mut self, _: u64) {}
    fn interrupt(&mut self, at: u64) -> u8 {
        self.sampled = at;
        if self.period(at) % 8 == 7 { 8 } else { 0 }
    }
    fn quiet_until(&self) -> u64 {
        (self.period(self.sampled) + 1) * self.period
    }
    fn direct(&mut self) -> Direct<'_> {
        Direct {
            ram: Some(Ram {
                base: RAM,
                block: &mut self.ram,
                fill: 12,
            }),
            rom: &self.rom,
        }
    }
    fn acknowledge_reset(&mut self) {}
    fn requests(&self) -> [bool; 2] {
        [false; 2]
    }
    fn release_pwm(&mut self) {}
    fn admit(&mut self, op: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        if (op.address as usize) < ROM_LEN && !op.kind.is_write() {
            Admission::Word(1)
        } else {
            Admission::Denied
        }
    }
    fn effect(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        let at = op.address as usize;
        if at + op.size as usize > ROM_LEN {
            return 0;
        }
        Memory::get(self.rom[0].bytes, at, op.size)
    }
    fn sdram(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        let at = op.address as usize & (SDRAM_LEN - 1);
        let len = op.size as usize;
        if op.kind.is_write() {
            assert!(self.ram.write(at, &op.data.to_be_bytes()[4 - len..]));
        }
        Memory::get(self.ram.bytes(), at, op.size)
    }
    fn capture(&self, base: u32) -> [u32; 4] {
        let at = base as usize & (SDRAM_LEN - 1);
        core::array::from_fn(|i| Memory::get(self.ram.bytes(), at + 4 * i, Size::Long))
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

/// What a saved state of this board would hold.
struct Saved {
    scalars: Scalars,
    turn: PlayState,
    cache: Vec<u8>,
    ram: Vec<u8>,
    at: u64,
    sampled: u64,
}

struct Run<'a> {
    cpu: Sh7604,
    turn: PlayState,
    line: FetchLine,
    board: Board<'a>,
    at: u64,
}

impl<'a> Run<'a> {
    fn new(rom: &'a [u8], ram: &[u8], period: u64) -> Self {
        let id = MemId {
            path: [0; 4],
            key: 2,
        };
        let mut block = MemBlock::new(id, MemClass::Volatile, SDRAM_LEN);
        assert!(block.write(0, ram));
        let power = Registers {
            r: [0; 16],
            pc: 0,
            sr: 0xf0,
            pr: 0,
            gbr: 0,
            vbr: 0,
            mach: 0,
            macl: 0,
        };
        let cpu = Sh7604::new(CONFIG, [0; 4], power);
        Self {
            line: cpu.play_line(),
            cpu,
            turn: PlayState::default(),
            board: Board {
                ram: block,
                rom: [Rom {
                    base: 0,
                    bytes: rom,
                    word: 1,
                    fill: 20,
                }],
                period,
                sampled: 0,
            },
            at: 0,
        }
    }

    fn run(&mut self, clocks: u32) {
        let until = self.at + u64::from(clocks) * TICK;
        while self.at < until {
            self.at = self.cpu.play_turn(
                &mut self.turn,
                &mut self.board,
                &mut self.line,
                self.at,
                until,
                true,
            );
        }
    }

    fn save(&self) -> Saved {
        let mut scalars = *self.cpu.state();
        self.cpu.save_scalars(&mut scalars);
        Saved {
            scalars,
            turn: self.turn,
            cache: self.cpu.cache_data().to_vec(),
            ram: self.board.ram.bytes().to_vec(),
            at: self.at,
            sampled: self.board.sampled,
        }
    }

    fn load(&mut self, saved: &Saved) {
        self.cpu.load_scalars(&saved.scalars);
        self.cpu
            .blocks_mut(|block| assert!(block.write(0, &saved.cache)));
        self.turn = saved.turn;
        self.line = self.cpu.play_line();
        assert!(self.board.ram.write(0, &saved.ram));
        self.at = saved.at;
        self.board.sampled = saved.sampled;
    }
}

impl Saved {
    #[track_caller]
    fn assert_same(&self, other: &Self, what: &str) {
        assert_eq!(self.at, other.at, "{what}: time");
        assert_eq!(self.sampled, other.sampled, "{what}: last sample");
        for (part, own, its) in [
            ("registers", bytes(&self.scalars), bytes(&other.scalars)),
            ("turn", bytes(&self.turn), bytes(&other.turn)),
        ] {
            let differs = own.iter().zip(&its).position(|(own, its)| own != its);
            assert_eq!(differs, None, "{what}: byte of the {part}");
        }
        assert!(self.cache == other.cache, "{what}: cache");
        assert!(self.ram == other.ram, "{what}: RAM");
    }
}

fn bytes(value: &impl Pod) -> Vec<u8> {
    let mut bytes = Bytes::default();
    value.put(&mut bytes);
    bytes.0
}

/// A ROM whose boot code gives the CPU the state of `start`. The way there is
/// an RTE, whose frame goes to the RAM.
fn boot(rng: &mut Rng, start: &mut Machine) -> Vec<u8> {
    let mut words = Vec::new();
    while words.len() < ROM_LEN / 2 {
        generate(rng, &mut words);
    }
    let mut rom: Vec<u8> = words[..ROM_LEN / 2]
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect();
    let regs = start.regs;
    let stack = regs.r[15] - 8;
    let frame = Memory::ram_index(stack).unwrap();
    Memory::put(&mut start.memory.ram, frame, Size::Long, regs.pc);
    Memory::put(&mut start.memory.ram, frame + 4, Size::Long, regs.sr);

    Memory::put(&mut rom, 0, Size::Long, BOOT);
    Memory::put(&mut rom, 4, Size::Long, RAM + 0x8000);
    let mut code = Vec::new();
    let mut constants = Vec::new();
    // MOV.L constant,Rn
    let mut load = |code: &mut Vec<u16>, n: u16, value: u32| {
        let pc = BOOT + 2 * code.len() as u32 + 4;
        let at = CONSTANTS + 4 * constants.len() as u32;
        code.push(0xd000 | n << 8 | ((at - (pc & !3)) / 4) as u16);
        constants.push(value);
    };
    load(&mut code, 1, CCR);
    // MOV #ccr,R0 and MOV.B R0,@R1.
    code.extend([0xe000 | u16::from(start.memory.cache.ccr), 0x2100]);
    // MOV #1,R0 and MOV.L R0,@R1: a DMAC that is on and has nothing to do.
    if rng.below(2) == 0 {
        load(&mut code, 1, DMAOR);
        code.extend([0xe001, 0x2102]);
    }
    // LDC R0,GBR; LDC R0,VBR; LDS R0,PR; LDS R0,MACH; LDS R0,MACL.
    for (word, value) in [
        (0x401e, regs.gbr),
        (0x402e, VECTORS),
        (0x402a, regs.pr),
        (0x400a, regs.mach),
        (0x401a, regs.macl),
    ] {
        load(&mut code, 0, value);
        code.push(word);
    }
    for (n, value) in (0..).zip(regs.r) {
        load(&mut code, n, if n == 15 { stack } else { value });
    }
    // RTE and its slot.
    code.extend([0x002b, 0x0009]);
    assert!(BOOT + 2 * code.len() as u32 <= CONSTANTS);
    for (at, word) in (BOOT as usize..).step_by(2).zip(code) {
        Memory::put(&mut rom, at, Size::Word, word.into());
    }
    for (at, value) in (CONSTANTS as usize..).step_by(4).zip(constants) {
        Memory::put(&mut rom, at, Size::Long, value);
    }
    rom
}

/// Sends every exception somewhere into the code, and the interrupt to a handler
/// that purges the cache.
fn vectors(rng: &mut Rng, start: &mut Machine) {
    for vector in 0..256 {
        let at = Memory::ram_index(VECTORS + 4 * vector).unwrap();
        let to = CODE + 2 * rng.below(CODE_WORDS / 2);
        Memory::put(&mut start.memory.ram, at, Size::Long, to);
    }
    let level_8 = Memory::ram_index(VECTORS + 4 * 68).unwrap();
    Memory::put(&mut start.memory.ram, level_8, Size::Long, HANDLER);
    let purge = 0xe010 | u16::from(start.memory.cache.ccr);
    let handler = [
        0x2f06, // MOV.L R0,@-R15
        0x2f16, // MOV.L R1,@-R15
        0xd103, // MOV.L constant,R1
        purge,  // MOV #ccr,R0
        0x2100, // MOV.B R0,@R1
        0x61f6, // MOV.L @R15+,R1
        0x60f6, // MOV.L @R15+,R0
        0x002b, // RTE
        0x0009, // NOP (slot)
        0x0009, // NOP
        0xffff, // constant: the address of CCR
        0xfe92,
    ];
    start.write_code(HANDLER, &handler);
}

#[test]
fn differential_a_cpu_with_an_engine_equals_one_without() {
    let mut rng = Rng(0x5350_7604_0000_0003);
    let mut retired = 0;
    let counts: Vec<_> = engines(2)
        .iter()
        .map(|&(name, _)| (name, Arc::new(AtomicU64::new(0))))
        .collect();
    for program in 0..100 {
        let mut start = random_machine(&mut rng);
        // Words that no region has: MAC, TAS, SLEEP, RTE, illegal ones.
        for _ in 0..8 {
            let word = rng.next() as u16;
            start.write_code(CODE + 2 * rng.below(CODE_WORDS), &[word]);
        }
        vectors(&mut rng, &mut start);
        let rom = boot(&mut rng, &mut start);
        let period = u64::from(20 + rng.below(200)) * TICK + u64::from(rng.below(7));
        let mut reference = Run::new(&rom, &start.memory.ram, period);
        let mut runs: Vec<_> = engines(2)
            .into_iter()
            .zip(&counts)
            .map(|((name, engine), (_, count))| {
                let mut run = Run::new(&rom, &start.memory.ram, period);
                let engine = Counted(engine, count.clone());
                run.cpu.set_stretch_engine(Some(Box::new(engine)));
                (name, run)
            })
            .collect();
        let mut old = reference.save();
        for turn in 0..60 {
            let clocks = match rng.below(3) {
                0 => 1 + rng.below(8),
                1 => 1 + rng.below(40),
                _ => 300,
            };
            // Another CPU writes code, or an older state comes back.
            let write = (rng.below(8) == 0).then(|| {
                let mut code = Vec::new();
                generate(&mut rng, &mut code);
                let at = CODE + 2 * rng.below(CODE_WORDS / 2);
                let bytes: Vec<_> = code.iter().flat_map(|word| word.to_be_bytes()).collect();
                (Memory::ram_index(at).unwrap(), bytes)
            });
            let rewind = rng.below(16) == 0;
            let all = core::iter::once(&mut reference).chain(runs.iter_mut().map(|(_, run)| run));
            for run in all {
                if rewind {
                    run.load(&old);
                }
                if let Some((at, bytes)) = &write {
                    assert!(run.board.ram.write(*at, bytes));
                }
                run.run(clocks);
            }
            let saved = reference.save();
            for (name, run) in &runs {
                let what = format!("{name}, program {program}, turn {turn} of {clocks}");
                saved.assert_same(&run.save(), &what);
                assert_eq!(
                    reference.cpu.retired(),
                    run.cpu.retired(),
                    "{what}: retired"
                );
            }
            if rng.below(8) == 0 {
                old = saved;
            }
        }
        retired += reference.cpu.retired();
    }
    println!("{retired} instructions");
    assert!(retired > 100_000, "{retired}");
    for (name, count) in counts {
        let count = count.load(Ordering::Relaxed);
        println!("{name}: {count}");
        assert!(count > retired / 4, "{name}: {count} of {retired}");
    }
}

#[test]
fn spec_derived_a_loop_of_the_cpu_runs_in_the_engine() {
    // ADD #1,R0; DT R2; BF back; BRA to the first; MOV.L R0,@R8 (slot).
    let code = [0x7001, 0x4210, 0x8bfc, 0xaffb, 0x2802];
    let mut rng = Rng(0x5350_7604_0000_0004);
    let mut start = random_machine(&mut rng);
    start.write_code(CODE, &code);
    start.regs.pc = CODE;
    start.regs.sr = 0xf0;
    start.regs.r[0] = 0;
    start.regs.r[8] = DATA;
    let rom = boot(&mut rng, &mut start);
    let mut reference = Run::new(&rom, &start.memory.ram, 1_000_000);
    reference.run(20_000);
    let saved = reference.save();
    for (name, engine) in engines(2) {
        let count = Arc::new(AtomicU64::new(0));
        let mut run = Run::new(&rom, &start.memory.ram, 1_000_000);
        run.cpu
            .set_stretch_engine(Some(Box::new(Counted(engine, count.clone()))));
        run.run(20_000);
        saved.assert_same(&run.save(), name);
        let (count, retired) = (count.load(Ordering::Relaxed), run.cpu.retired());
        assert!(retired > 19_000, "{name}: {retired}");
        assert!(count > retired / 100 * 98, "{name}: {count} of {retired}");
    }
}
