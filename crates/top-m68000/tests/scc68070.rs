// SPDX-License-Identifier: MPL-2.0
//! What the SCC68070 profile does otherwise than the MC68000. The expected
//! frames, cycles and clocks are those of `src/scc68070/mod.rs`.
#![allow(clippy::cast_possible_truncation)]

use std::{collections::BTreeMap, num::NonZeroU64};

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received,
    SampleAt, Size,
};
use top_m68000::{Config, Cpu, Inputs, RESET_PIN, Registers, Scalars, Scc68070, Scc68070Scalars};
use top_state::{Form, Scratch, Stateful, Synced, decode, encode, size_bound};
use top_time::{ClockDef, DomainId, Ratio};

const SR: u16 = 0x2015;
const STACK: u32 = 0x8000;
const HANDLER: u32 = 0x4000;

/// Memory by words. Every vector points at `HANDLER`, and all else is `NOP`.
#[derive(Default)]
struct Memory {
    words: BTreeMap<u32, u16>,
    log: Vec<(CycleKind, u32, u32, u64)>,
    /// Address whose cycle answers with a bus error, raised by the MMU or not.
    refuse: Option<u32>,
    mmu: bool,
}

impl Memory {
    fn new(words: &[(u32, u16)]) -> Self {
        Self {
            words: words.iter().copied().collect(),
            ..Self::default()
        }
    }

    fn word(&self, addr: u32) -> u16 {
        self.words.get(&addr).copied().unwrap_or(match addr {
            0..0x400 if addr % 4 == 0 => 0,
            0..0x400 => HANDLER as u16,
            _ => 0x4e71,
        })
    }

    fn cycles(&self) -> Vec<(CycleKind, u32, u32)> {
        self.log.iter().map(|&(k, a, d, _)| (k, a, d)).collect()
    }
}

impl Bus for Memory {
    const OBSERVED: bool = false;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let addr = req.addr & !1;
        let data = match req.kind {
            CycleKind::Pin => req.data,
            CycleKind::Iack => 0x40,
            kind if kind.is_write() => {
                let old = self.word(addr);
                let new = match (req.size, req.addr & 1) {
                    (Size::Byte, 0) => old & 0xff | (req.data as u16) << 8,
                    (Size::Byte, _) => old & 0xff00 | req.data as u16 & 0xff,
                    _ => req.data as u16,
                };
                self.words.insert(addr, new);
                req.data
            }
            _ => match (req.size, req.addr & 1) {
                (Size::Byte, 0) => u32::from(self.word(addr) >> 8),
                (Size::Byte, _) => u32::from(self.word(addr) & 0xff),
                _ => u32::from(self.word(addr)),
            },
        };
        let from = req.request.edge;
        let cycle = if req.kind == CycleKind::Pin { 0 } else { 4 };
        let end = from + cycle + u64::from(req.extra_clocks);
        self.log.push((req.kind, req.addr, data, from));
        let (data, status) = if self.refuse == Some(req.addr) {
            (u32::from(self.mmu), CycleStatus::BusError)
        } else {
            (data, CycleStatus::Ok)
        };
        Access::Done(Cycle {
            grant: from,
            effect: end,
            end,
            data,
            status,
            sample: SampleAt::None,
        })
    }
    fn finish(&mut self, _master: u8, _seq: u32) -> Finish {
        panic!("all cycles completed inline")
    }
    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        at
    }
    fn granted(&self, _master: u8, _seq: u32) -> bool {
        false
    }
    fn dismiss(&mut self, _master: u8, _at: u64) {}
    fn until(&self) -> u64 {
        u64::MAX
    }
    fn charge(&mut self, clocks: u16) -> u32 {
        clocks.into()
    }
}

fn config() -> Config {
    Config {
        master: 0,
        clock: ClockDef {
            domain: DomainId::Md,
            period: NonZeroU64::MIN,
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    }
}

/// The opcode at `0x1000` is in the queue with the word after it.
fn registers(opcode: u16, next: u16) -> Registers {
    Registers {
        d: [1, 0, 0xffff_ffff, 0, 0, 0, 0, 0],
        a: [0x3000, 0, 0, 0, 0, 0, 0],
        usp: 0x9000,
        ssp: STACK,
        sr: SR,
        au: 0x1004,
        ird: opcode,
        irc: next,
    }
}

fn step(cpu: &mut Cpu<Scc68070>, bus: &mut Memory, inputs: &Inputs) {
    cpu.run(
        bus,
        inputs,
        Limit {
            until: u64::MAX,
            steps: 1,
        },
    );
}

/// Run one instruction, and the exception it raises, one step at a time.
/// `reload` saves and loads the processor between any two steps.
fn run(regs: Registers, bus: &mut Memory, inputs: &Inputs, reload: bool) -> Cpu<Scc68070> {
    let mut cpu = Cpu::<Scc68070>::from_registers(config(), regs, 0);
    let mut saved: Scc68070Scalars = Cpu::<Scc68070>::scalar_seed(regs, 0).into();
    // The handler and the next instruction are NOPs: stop when one is ready.
    for _ in 0..400 {
        step(&mut cpu, bus, inputs);
        if reload {
            cpu.save_scalars(&mut saved);
            assert!(Cpu::<Scc68070>::validate(&saved, &config()).is_ok());
            cpu = through_an_image(cpu, &saved);
        }
        let now = cpu.registers();
        if cpu.debug_validate_registers(&[]).is_ok() && now.au != regs.au {
            return cpu;
        }
    }
    panic!("no instruction end");
}

fn through_an_image(cpu: Cpu<Scc68070>, seed: &Scc68070Scalars) -> Cpu<Scc68070> {
    let identity = top_state::MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let synced = |cpu| Synced::new(cpu, NonZeroU64::MIN, &identity).unwrap();
    let from = synced(cpu);
    let mut scratch = Scratch::new(*seed);
    let mut bytes = vec![0; size_bound(&from)];
    encode(&from, Form::Positional, &mut bytes, &mut scratch).unwrap();
    let mut to = synced(Cpu::from_registers(config(), registers(0, 0), 0));
    decode(&mut to, Form::Positional, &bytes, &mut scratch).unwrap();
    to.sys
}

/// Both runs must agree in every cycle.
fn both(regs: Registers, words: &[(u32, u16)], inputs: &Inputs) -> (Cpu<Scc68070>, Memory) {
    let mut bus = Memory::new(words);
    let cpu = run(regs, &mut bus, inputs, false);
    let mut other = Memory::new(words);
    let reloaded = run(regs, &mut other, inputs, true);
    assert_eq!(bus.log, other.log);
    assert_eq!(cpu.registers(), reloaded.registers());
    assert_eq!(cpu.now(), reloaded.now());
    (cpu, bus)
}

fn frame(bus: &Memory, sp: u32) -> [u16; 4] {
    [0, 2, 4, 6].map(|offset| bus.word(sp + offset))
}

#[test]
fn every_short_exception_stacks_four_words() {
    let user = SR & !0x2000;
    for (name, opcode, next, sr, vector, pc) in [
        ("ILLEGAL", 0x4afc, 0x4e71, SR, 4, 0x1000),
        ("DIVU by zero", 0x80c1, 0x4e71, SR, 5, 0x1002),
        ("DIVS by zero", 0x81c1, 0x4e71, SR, 5, 0x1002),
        ("CHK, negative", 0x4182, 0x4e71, SR, 6, 0x1002),
        ("CHK, above", 0x4181, 0x4e71, SR, 6, 0x1002),
        ("TRAPV", 0x4e76, 0x4e71, SR | 2, 7, 0x1002),
        ("privilege", 0x4e73, 0x4e71, user, 8, 0x1000),
        ("line A", 0xa123, 0x4e71, SR, 10, 0x1000),
        ("line F", 0xf123, 0x4e71, SR, 11, 0x1000),
        ("TRAP #3", 0x4e43, 0x4e71, SR, 35, 0x1002),
    ] {
        let mut regs = registers(opcode, next);
        regs.sr = sr;
        if opcode == 0x4182 {
            regs.d[0] = 0xffff; // CHK D2,D0 with D0 = -1
        }
        let (cpu, bus) = both(regs, &[], &Inputs::default());
        let after = cpu.registers();
        assert_eq!(after.ssp, STACK - 8, "{name}");
        assert_eq!(after.au, HANDLER + 4, "{name}");
        let [status, high, low, format] = frame(&bus, STACK - 8);
        assert_eq!((high, low), (0, pc), "{name}");
        assert_eq!(format, vector << 2, "{name}");
        // The arithmetic traps change the flags first.
        assert_eq!(status & 0xff10, sr & 0xff10, "{name}");
        let writes: Vec<_> = bus.log.iter().filter(|row| row.0.is_write()).collect();
        assert_eq!(writes.len(), 4, "{name}");
        assert_eq!(writes[3].1, STACK - 2, "{name}: the format word is last");
        assert_eq!(cpu.exception_vector(), None, "{name}");
    }
}

#[test]
fn trace_stacks_four_words_after_the_instruction() {
    let mut regs = registers(0x4e71, 0x4e71);
    regs.sr = SR | 0x8000;
    let mut bus = Memory::new(&[]);
    let mut cpu = Cpu::<Scc68070>::from_registers(config(), regs, 0);
    while cpu.registers().au != HANDLER + 4 {
        step(&mut cpu, &mut bus, &Inputs::default());
    }
    assert_eq!(frame(&bus, STACK - 8), [SR | 0x8000, 0, 0x1002, 9 << 2]);
    assert_eq!(
        cpu.now(),
        printed("NOP", "-", "-").0 + printed("exception", "-", "trace").0
    );
}

#[test]
fn an_interrupt_stacks_the_vector_it_was_given() {
    let inputs = Inputs {
        ipl: Received {
            level: 4,
            since: 0,
            edge_id: 1,
        },
        ..Inputs::default()
    };
    for sr in [SR, SR & !0x2000] {
        let mut regs = registers(0x4e71, 0x4e71);
        regs.sr = sr;
        let mut bus = Memory::new(&[]);
        let mut cpu = Cpu::<Scc68070>::from_registers(config(), regs, 0);
        while cpu.registers().au != HANDLER + 4 {
            step(&mut cpu, &mut bus, &inputs);
        }
        assert_eq!(frame(&bus, STACK - 8), [sr, 0, 0x1002, 0x40 << 2]);
        assert_eq!(cpu.now(), 7 + 65);
        assert_eq!(cpu.registers().usp, 0x9000);
        let at = |wanted: (CycleKind, u32)| bus.log.iter().position(|row| (row.0, row.1) == wanted);
        let iack = bus.log.iter().position(|row| row.0 == CycleKind::Iack);
        assert!(iack.is_some() && iack < at((CycleKind::Write, STACK - 2)));
    }
}

#[test]
fn rte_returns_from_what_an_exception_stacked() {
    // The last format word has the bits that should be zero set.
    for (status, format) in [(SR, 0x0010), (SR & !0x2000, 0x0010), (SR, 0x0c13)] {
        let words = [
            (STACK, status),
            (STACK + 2, 0x0001),
            (STACK + 4, 0x2000),
            (STACK + 6, format),
        ];
        let (cpu, bus) = both(registers(0x4e73, 0x4e71), &words, &Inputs::default());
        let after = cpu.registers();
        assert_eq!(
            (after.sr, after.ssp, after.usp),
            (status, STACK + 8, 0x9000)
        );
        assert_eq!(after.au, 0x1_2004);
        assert_eq!(
            bus.cycles()[..4],
            [6, 0, 2, 4].map(|offset| (
                CycleKind::Read,
                STACK + offset,
                u32::from(bus.word(STACK + offset))
            ))
        );
        assert_eq!(bus.log.len(), 6);
    }
}

#[test]
fn rte_raises_vector_14_for_every_other_format() {
    for format in 1..15 {
        let words = [
            (STACK, 0x0000),
            (STACK + 2, 0x0001),
            (STACK + 4, 0x2000),
            (STACK + 6, format << 12 | 0x008),
        ];
        let (cpu, bus) = both(registers(0x4e73, 0x4e71), &words, &Inputs::default());
        assert_eq!(cpu.registers().ssp, STACK - 8);
        assert_eq!(cpu.registers().au, HANDLER + 4);
        assert_eq!(frame(&bus, STACK - 8), [SR, 0, 0x1000, 14 << 2]);
        // The refused frame is untouched, right above the new one.
        assert_eq!(frame(&bus, STACK), words.map(|(_, word)| word));
    }
}

fn long_frame(bus: &Memory, sp: u32) -> [u16; 17] {
    std::array::from_fn(|index| bus.word(sp + 2 * index as u32))
}

/// Run a program at `0x1000` whose cycle at `refuse` fails, and return the
/// frame it leaves.
fn fault(program: &[u16], a0: u32, refuse: Option<u32>, mmu: bool) -> [u16; 17] {
    let mut regs = registers(program[0], program.get(1).copied().unwrap_or(0x4e71));
    regs.a[0] = a0;
    regs.d[0] = 0x1234_5678;
    let code = (0x1000..).step_by(2).zip(program.iter().copied());
    let words: Vec<_> = code.chain([(0x3000, 0xcafe), (0x3002, 0xbabe)]).collect();
    let run = |reload| {
        let mut bus = Memory {
            refuse,
            mmu,
            ..Memory::new(&words)
        };
        (run(regs, &mut bus, &Inputs::default(), reload), bus)
    };
    let ((cpu, bus), (reloaded, other)) = (run(false), run(true));
    assert_eq!(bus.log, other.log);
    assert_eq!(cpu.registers(), reloaded.registers());
    assert_eq!(cpu.registers().ssp, STACK - 34);
    assert_eq!(cpu.registers().au, HANDLER + 4);
    // Every word once, in the order of the header.
    let writes = bus.log.iter().filter(|row| row.0.is_write());
    let stacked: Vec<_> = writes.map(|row| row.1).filter(|&a| a >= 0x7000).collect();
    let order = [4, 0, 2, 6].into_iter().chain((8..34).step_by(2));
    let order: Vec<_> = order.map(|offset| STACK - 34 + offset).collect();
    assert_eq!(stacked, order);
    long_frame(&bus, STACK - 34)
}

/// The words of a long frame that a case expects. The rest are the same in all.
struct Expected {
    vector: u16,
    special: u16,
    mask: u16,
    write: [u16; 2],
    address: u32,
    read: u16,
    queue: u16,
}

#[test]
fn a_refused_cycle_stacks_seventeen_words() {
    const NOP: u16 = 0x4e71;
    let base = |special, address| Expected {
        vector: 2,
        special,
        mask: 0,
        write: [0; 2],
        address,
        read: 0,
        queue: NOP,
    };
    let long_write = |special, address, write| Expected {
        write,
        ..base(special, address)
    };
    let cases: [(&str, &[u16], Expected); 11] = [
        ("MOVE.W (A0),D3", &[0x3610], base(0x1105, 0x3000)),
        ("MOVE.B (A0),D3", &[0x1610], base(0x1705, 0x3000)),
        ("MOVE.L (A0),D3, high", &[0x2610], base(0x11c5, 0x3000)),
        (
            "MOVE.L (A0),D3, low",
            &[0x2610],
            Expected {
                read: 0xcafe,
                ..base(0x1145, 0x3002)
            },
        ),
        (
            "MOVE.W D0,(A0)",
            &[0x3080],
            long_write(0x0005, 0x3000, [0, 0x5678]),
        ),
        (
            "MOVE.B D0,(A0)",
            &[0x1080],
            long_write(0x0605, 0x3000, [0, 0x78]),
        ),
        (
            "MOVE.L D0,(A0), high",
            &[0x2080],
            long_write(0x00c5, 0x3000, [0x1234, 0]),
        ),
        (
            "MOVE.L D0,(A0), low",
            &[0x2080],
            long_write(0x0045, 0x3002, [0, 0x5678]),
        ),
        ("TAS (A0)", &[0x4ad0], base(0x1f05, 0x3000)),
        ("prefetch", &[NOP], base(0x2106, 0x1004)),
        (
            "MOVEM.W (A0),D0-D2",
            &[0x4c90, 0x0007],
            Expected {
                mask: 0x0006,
                ..base(0x1105, 0x3002)
            },
        ),
    ];
    for (name, program, expected) in cases {
        for mmu in [false, true] {
            let words = fault(program, 0x3000, Some(expected.address), mmu);
            check_long_frame(name, program[0], &words, &expected, mmu);
        }
    }
    // An odd address, which no bus cycle reports. All 32 bits are stacked.
    let expected = Expected {
        vector: 3,
        ..base(0x1105, 0xff00_3001)
    };
    let words = fault(&[0x3610], 0xff00_3001, None, false);
    check_long_frame("odd", 0x3610, &words, &expected, false);
}

/// The fetch that a taken `TRAPV` discards has a kind of its own.
#[test]
fn a_refused_fetch_of_trapv_is_an_instruction_fetch() {
    let mut regs = registers(0x4e76, 0x4e71);
    regs.sr = SR | 2;
    let mut bus = Memory {
        refuse: Some(0x1004),
        ..Memory::new(&[])
    };
    run(regs, &mut bus, &Inputs::default(), true);
    let words = long_frame(&bus, STACK - 34);
    assert_eq!(words[3..5], [0xf008, 0x2106]);
    assert_eq!(words[10..12], [0, 0x1004]);
}

fn check_long_frame(name: &str, opcode: u16, words: &[u16; 17], expected: &Expected, mmu: bool) {
    let address = [(expected.address >> 16) as u16, expected.address as u16];
    assert_eq!(words[0] & 0xffe0, SR & 0xffe0, "{name}: SR");
    assert_eq!(words[3], 0xf000 | expected.vector << 2, "{name}: format");
    let special = expected.special | u16::from(mmu) << 5;
    assert_eq!(words[4], special, "{name}: special status word");
    assert_eq!(words[5], expected.mask, "{name}: mask");
    assert_eq!(words[8..10], expected.write, "{name}: write data");
    assert_eq!(words[10..12], address, "{name}: address");
    assert_eq!(words[12..14], [expected.read, 0], "{name}: read data");
    assert_eq!(words[14..16], [opcode, expected.queue], "{name}: queue");
    assert_eq!([words[6], words[7], words[16]], [0; 3], "{name}: internal");
}

/// A long frame at the stack pointer, with a PC of `0x1_2000`.
fn stacked(status: u16, special: u16) -> Vec<(u32, u16)> {
    let words = [status, 0x0001, 0x2000, 0xf008, special];
    let rest = (0x0a..34)
        .step_by(2)
        .map(|offset| (offset, 0x5a00 + offset as u16));
    let head = (0..).step_by(2).zip(words);
    let frame = head
        .chain(rest)
        .map(|(offset, word)| (STACK + offset, word));
    frame.collect()
}

#[test]
fn rte_drops_a_long_frame_that_asks_for_no_rerun() {
    for status in [SR, SR & !0x2000] {
        let words = stacked(status, 0x9105);
        let (cpu, bus) = both(registers(0x4e73, 0x4e71), &words, &Inputs::default());
        let after = cpu.registers();
        assert_eq!(
            (after.sr, after.ssp, after.usp),
            (status, STACK + 34, 0x9000)
        );
        assert_eq!(after.au, 0x1_2004);
        let mut read: Vec<_> = bus.log[..17].iter().map(|row| row.1).collect();
        assert_eq!(read[..2], [STACK + 6, STACK + 8]);
        read.sort_unstable();
        assert_eq!(read, words.iter().map(|word| word.0).collect::<Vec<_>>());
        assert_eq!(bus.log.len(), 19);
        assert_eq!(cpu.now(), printed("RTE", "-", "long,no-rerun").0);
    }
}

/// P4 of the design. The frame stays, so that the special status word can be
/// read back.
#[test]
fn rte_refuses_a_rerun_with_vector_14() {
    let words = stacked(SR, 0x1105);
    let (cpu, bus) = both(registers(0x4e73, 0x4e71), &words, &Inputs::default());
    assert_eq!(cpu.registers().ssp, STACK - 8);
    assert_eq!(cpu.registers().au, HANDLER + 4);
    assert_eq!(frame(&bus, STACK - 8), [SR, 0, 0x1000, 14 << 2]);
    let left = long_frame(&bus, STACK);
    assert!(
        words
            .iter()
            .zip(left)
            .all(|(&(_, word), kept)| word == kept)
    );
    let illegal = printed("exception", "-", "illegal").0;
    assert_eq!(cpu.now(), 8 + illegal);
}

#[test]
fn a_second_fault_in_the_long_frame_halts() {
    let mut regs = registers(0x3610, 0x4e71);
    regs.a[0] = 0x3001;
    for offset in [4, 0, 8, 32] {
        let mut bus = Memory {
            refuse: Some(STACK - 34 + offset),
            ..Memory::new(&[])
        };
        let mut cpu = Cpu::<Scc68070>::from_registers(config(), regs, 0);
        for _ in 0..100 {
            step(&mut cpu, &mut bus, &Inputs::default());
        }
        assert_eq!(
            bus.log.last().map(|row| row.1),
            Some(STACK - 34 + offset),
            "nothing follows the second fault"
        );
        let mut saved: Scc68070Scalars = Cpu::<Scc68070>::scalar_seed(regs, 0).into();
        cpu.save_scalars(&mut saved);
        assert!(!Scalars::from(saved).is_running());
    }
}

#[test]
fn clr_writes_without_reading() {
    // Mode bits, extension words, address, An at the end.
    let modes: [(u16, &[u16], u32, u32); 7] = [
        (0x10, &[], 0x3000, 0x3000),
        (0x18, &[], 0x3000, 0x3000),
        (0x20, &[], 0x3000, 0x3000),
        (0x28, &[0x0010], 0x3010, 0x3000),
        (0x30, &[0x0004], 0x3005, 0x3000),
        (0x38, &[0x5000], 0x5000, 0x3000),
        (0x39, &[0x0001, 0x5000], 0x1_5000, 0x3000),
    ];
    for (size, bytes) in [(0u16, 1u32), (1, 2), (2, 4)] {
        for (mode, extension, addr, an) in modes {
            let (mut addr, mut an) = (addr, an);
            if mode == 0x18 {
                an += bytes;
            }
            if mode == 0x20 {
                an -= bytes;
                addr = an;
            }
            let opcode = 0x4200 | size << 6 | mode;
            let mut regs = registers(opcode, extension.first().copied().unwrap_or(0x4e71));
            if mode == 0x30 && size != 0 {
                regs.d[0] = 2; // an even index
                addr += 1;
            }
            let words: Vec<_> = (0x1002..)
                .step_by(2)
                .zip(extension.iter().copied())
                .chain([(addr & !1, 0xffff), ((addr & !1) + 2, 0xffff)])
                .collect();
            let (cpu, bus) = both(regs, &words, &Inputs::default());
            let name = format!("{opcode:#06x}");
            let other: Vec<_> = bus
                .cycles()
                .into_iter()
                .filter(|row| row.0 != CycleKind::Fetch)
                .collect();
            let expected: &[_] = match bytes {
                // The low word goes first, as on the MC68000.
                4 => &[(CycleKind::Write, addr + 2, 0), (CycleKind::Write, addr, 0)],
                _ => &[(CycleKind::Write, addr, 0)],
            };
            assert_eq!(other, expected, "{name}");
            assert_eq!(
                bus.log.len(),
                expected.len() + extension.len() + 1,
                "{name}"
            );
            let after = cpu.registers();
            assert_eq!(after.a[0], an, "{name}");
            assert_eq!(after.sr, SR & !0xf | 4, "{name}");
            assert_eq!(after.au, 0x1006 + 2 * extension.len() as u32, "{name}");
        }
    }
}

#[test]
fn a_refused_clr_enters_the_handler() {
    // CLR.W (A0)+ and CLR.W -(A0).
    for (opcode, addr) in [(0x4258, 0x3000), (0x4260, 0x2ffe)] {
        let refused = |reload| {
            let mut bus = Memory {
                refuse: Some(addr),
                ..Memory::new(&[])
            };
            let cpu = run(
                registers(opcode, 0x4e71),
                &mut bus,
                &Inputs::default(),
                reload,
            );
            (cpu.registers(), bus.log)
        };
        let (after, log) = refused(false);
        let (reloaded, other) = refused(true);
        assert_eq!(after, reloaded, "{opcode:#06x}");
        assert_eq!(log, other, "{opcode:#06x}");
        assert_eq!(after.au, HANDLER + 4, "{opcode:#06x}");
        if opcode == 0x4258 {
            assert_eq!(after.a[0], 0x3000, "the increment is not done");
        }
    }
}

#[test]
fn reset_takes_154_clocks_with_the_edges_146_apart() {
    let (cpu, bus) = both(registers(0x4e70, 0x4e71), &[], &Inputs::default());
    assert_eq!(cpu.now(), 154);
    let edges: Vec<_> = bus
        .log
        .iter()
        .filter(|row| (row.0, row.1) == (CycleKind::Pin, RESET_PIN))
        .map(|row| (row.2, row.3))
        .collect();
    assert_eq!(edges.len(), 2);
    assert_eq!((edges[0].0, edges[1].0), (1, 0));
    assert_eq!(edges[1].1 - edges[0].1, 146);
}

#[test]
fn addresses_keep_their_high_byte() {
    // MOVE.W (A0),D0 and a program above 16 MiB.
    let mut regs = registers(0x3010, 0x4e71);
    regs.a[0] = 0x8000_1004;
    regs.au = 0x9000_1004;
    let (cpu, bus) = both(regs, &[(0x8000_1004, 0x1234)], &Inputs::default());
    assert_eq!(cpu.registers().d[0], 0x1234);
    assert_eq!(
        bus.cycles(),
        [
            (CycleKind::Read, 0x8000_1004, 0x1234),
            (CycleKind::Fetch, 0x9000_1004, 0x4e71)
        ]
    );
}

/// Clocks, clocks for each register or shift step, and operand column of a row
/// of the transcribed time table.
fn printed(instr: &str, size: &str, form: &str) -> (u64, u64, &'static str) {
    let table = include_str!("../../../docs/specs/cdi/scc68070-clocks.tsv");
    let mut rows = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split('\t').collect::<Vec<_>>())
        .filter(|cols| cols[1..4] == [instr, size, form]);
    let row = rows
        .next()
        .unwrap_or_else(|| panic!("{instr} {size} {form}"));
    assert!(rows.next().is_none(), "{instr} {size} {form}");
    (row[4].parse().unwrap(), row[5].parse().unwrap(), row[8])
}

/// Printed name, mode bits and extension words. `A0` holds an even address and
/// `D1` is 0.
const MODES: [(&str, u16, &[u16]); 11] = [
    ("Rn", 0o02, &[]),
    ("(An)", 0o20, &[]),
    ("(An)+", 0o30, &[]),
    ("-(An)", 0o40, &[]),
    ("d(An)", 0o50, &[0x0010]),
    ("d(An,Xi)", 0o60, &[0x1010]),
    ("xxx.S", 0o70, &[0x5000]),
    ("xxx.L", 0o71, &[0x0001, 0x5000]),
    ("d(PC)", 0o72, &[0x0010]),
    ("d(PC,Xi)", 0o73, &[0x1010]),
    ("#xxx", 0o74, &[0x0000]),
];

/// Clocks of the program at `0x1000`: one instruction and what it raises.
fn time(program: &[u16]) -> u64 {
    // RTS and RTR find an even address on the stack.
    let stack = [(STACK, 0), (STACK + 2, 0x2000), (STACK + 4, 0x2000)];
    let code = (0x1000..).step_by(2).zip(program.iter().copied());
    let words: Vec<_> = code.chain(stack).collect();
    let mut regs = registers(program[0], program.get(1).copied().unwrap_or(0x4e71));
    regs.a[1] = 0x6000;
    let (cpu, _) = both(regs, &words, &Inputs::default());
    cpu.now()
}

#[test]
fn every_move_takes_its_printed_time() {
    for (group, size) in [("BW", 0x3000u16), ("L", 0x2000)] {
        for (from, source, first) in MODES {
            for (to, destination, second) in &MODES[..8] {
                let mut program = vec![size | source];
                program.extend(first);
                if from == "#xxx" && group == "L" {
                    program.push(0);
                }
                program.extend(*second);
                // The destination has its register first, and uses A1 or D2.
                let register = match destination >> 3 {
                    0 => 2,
                    7 => destination & 7,
                    _ => 1,
                };
                program[0] |= register << 9 | (destination >> 3) << 6;
                let form = format!("{from},{to}");
                let (clocks, _, _) = printed("MOVE", group, &form);
                assert_eq!(time(&program), clocks, "MOVE {group} {form}");
            }
        }
    }
}

#[test]
fn operand_times_are_added() {
    for (opcode, instr, size, form) in [
        (0xd040u16, "ADD", "BW", "<ea>,Dn"),
        (0xd080, "ADD", "L", "<ea>,Dn"),
        (0xd2c0, "ADD", "BW", "<ea>,An"),
        (0x0240, "ANDI", "BW", "#,M"),
        (0x0280, "ANDI", "L", "#,M"),
        (0x0600, "ADDI", "BW", "#,M"),
        (0x0c80, "CMPI", "L", "#,M"),
        (0x0840, "BCHG", "B", "#,M"),
        (0x0140, "BCHG", "B", "Dn,M"),
        (0x5280, "ADDQ", "L", "#,M"),
        (0x4240, "CLR", "BW", "M"),
        (0x4280, "CLR", "L", "M"),
        (0x4480, "NEG", "L", "M"),
        (0x4800, "NBCD", "B", "M"),
        (0x4ac0, "TAS", "BW", "M"),
        (0x57c0, "Scc", "BW", "M"),
        (0xe0c0, "ASR,ASL", "BW", "M"),
        (0x40c0, "MOVE", "W", "SR,M"),
        (0xc4c0, "MULU", "W", "<ea>,Dn"),
        (0x84c0, "DIVU", "W", "<ea>,Dn"),
        (0x85c0, "DIVS", "W", "<ea>,Dn"),
        (0x4180, "CHK", "W", "no-trap"),
    ] {
        for (mode, bits, extension) in &MODES[1..8] {
            let mut program = vec![opcode | bits];
            if form == "#,M" && instr != "ADDQ" {
                program.push(0);
                if size == "L" {
                    program.push(0);
                }
            }
            program.extend(*extension);
            let (clocks, _, operand) = printed(instr, size, form);
            let group = if size == "L" { "L" } else { "BW" };
            let (address, _, _) = printed("<ea>", group, mode);
            let less = match operand {
                "ea-4" => 4,
                "ea-8" => 8,
                // The unmarked NBCD entry counts as `ea` (U-4603).
                "ea" | "-4" => 0,
                other => panic!("{other}"),
            };
            assert_eq!(
                time(&program),
                clocks + address - less,
                "{instr} {size} {mode}"
            );
        }
    }
}

#[test]
fn other_instructions_take_their_printed_time() {
    let cases: [(&[u16], &str, &str, &str); 44] = [
        (&[0x4e71], "NOP", "-", "-"),
        (&[0xd081], "ADD", "L", "<ea>,Dn"),
        (&[0xd2c0], "ADD", "BW", "<ea>,An"),
        (&[0x7401], "MOVEQ", "L", "#,Dn"),
        (&[0x0680, 0, 1], "ADDI", "L", "#,Dn"),
        (&[0x5249], "ADDQ", "BW", "#,An"),
        (&[0x4280], "CLR", "L", "Rn"),
        (&[0x4800], "NBCD", "B", "Rn"),
        (&[0x57c0], "Scc", "BW", "Rn"),
        (&[0x56c0], "Scc", "BW", "Rn"),
        (&[0x4ac0], "TAS", "BW", "Rn"),
        (&[0x0141], "BCHG", "L", "Dn,Dn"),
        (&[0x0880, 20], "BCLR", "L", "#,Dn"),
        (&[0x0880, 2], "BCLR", "L", "#,Dn"),
        (&[0x6010], "BRA", "B", "taken"),
        (&[0x6000, 0x0010], "BRA", "W", "taken"),
        (&[0x6110], "BSR", "B", "taken"),
        (&[0x6100, 0x0010], "BSR", "W", "taken"),
        (&[0x6710], "Bcc", "B", "taken"),
        (&[0x6610], "Bcc", "B", "not-taken"),
        (&[0x6700, 0x0010], "Bcc", "W", "taken"),
        (&[0x6600, 0x0010], "Bcc", "W", "not-taken"),
        (&[0x50c8, 0x0010], "DBcc", "W", "cc-true"),
        (&[0x51c8, 0x0010], "DBcc", "W", "cc-false,taken"),
        (&[0x51c9, 0x0010], "DBcc", "W", "cc-false,not-taken"),
        (&[0x4ed0 | 0o50, 0x0010], "JMP", "-", "d(An)"),
        (&[0x4eb0, 0x1010], "JSR", "-", "d(An,Xi)"),
        (&[0x43f9, 1, 0x5000], "LEA", "-", "xxx.L"),
        (&[0x4850], "PEA", "-", "(An)"),
        (&[0xd308], "ADDX", "BW", "M,M"),
        (&[0xc308], "ABCD", "B", "M,M"),
        (&[0xb388], "CMPM", "L", "M,M"),
        (&[0x003c, 0], "ORI", "-", "#,CCR"),
        (&[0xc141], "EXG", "-", "-"),
        (&[0x4e50, 0], "LINK", "-", "-"),
        (&[0x4e58], "UNLK", "-", "-"),
        (&[0x46c1], "MOVE", "W", "Rn,SR"),
        (&[0x4e60], "MOVE", "L", "USP,An"),
        (&[0x01c8, 0], "MOVEP", "L", "Dn,M"),
        (&[0x4e77], "RTR", "-", "-"),
        (&[0x4e76], "TRAPV", "-", "no-trap"),
        (&[0x4e43], "exception", "-", "trap"),
        (&[0x4afc], "exception", "-", "illegal"),
        (&[0x81c1], "exception", "-", "divide-by-zero"),
    ];
    for (program, instr, size, form) in cases {
        let (clocks, _, _) = printed(instr, size, form);
        assert_eq!(time(program), clocks, "{instr} {size} {form}");
    }
}

#[test]
fn a_shift_step_and_a_moved_register_add_their_time() {
    for count in 1..=8u16 {
        let (clocks, step, _) = printed("LSR,LSL", "L", "Dn");
        assert_eq!(
            time(&[0xe188 | (count & 7) << 9]),
            clocks + step * u64::from(count)
        );
    }
    for registers in [0u16, 0x0004, 0x00fc, 0x3cff] {
        let n = u64::from(registers.count_ones());
        for (opcode, size, form) in [
            (0x4c90, "W", "(An),regs"),
            (0x4cd0, "L", "(An),regs"),
            (0x4890, "W", "regs,(An)"),
            (0x48e0, "L", "regs,-(An)"),
        ] {
            let (clocks, register, _) = printed("MOVEM", size, form);
            assert_eq!(time(&[opcode, registers]), clocks + register * n, "{form}");
        }
    }
}

/// Four bus cycles are 16 clocks and two are 8 (`scc68070.long.txt`).
#[test]
fn rts_and_a_plain_jump_run_one_clock_long() {
    assert_eq!(printed("RTS", "-", "-").0, 15);
    assert_eq!(time(&[0x4e75]), 16);
    assert_eq!(printed("JMP", "-", "(An)").0, 7);
    assert_eq!(time(&[0x4ed0]), 8);
}

#[test]
fn remaining_exception_times_match_the_printed_table() {
    // Privilege violation (RTE in user mode).
    let mut user = registers(0x4e73, 0x4e71);
    user.sr = SR & !0x2000;
    let (cpu, _) = both(user, &[], &Inputs::default());
    assert_eq!(cpu.now(), printed("exception", "-", "privilege").0);

    // Address error on an odd MOVE.W (A0),D3: the 4-clock aborted read plus the exception.
    let mut odd = registers(0x3610, 0x4e71);
    odd.a[0] = 0xff00_3001;
    let (cpu, _) = both(odd, &[], &Inputs::default());
    assert_eq!(cpu.now(), 4 + printed("exception", "-", "address-error").0);

    // Zero divide with memory operands: 64 + EA.
    let (base, _, _) = printed("exception", "-", "divide-by-zero");
    for (program, mode, words) in [
        (&[0x80d0][..], "(An)", &[(0x3000, 0)][..]),
        (&[0x81e8, 0x0010][..], "d(An)", &[(0x3010, 0)][..]),
    ] {
        let regs = registers(program[0], program.get(1).copied().unwrap_or(0x4e71));
        let mut memory: Vec<_> = (0x1000..).step_by(2).zip(program.iter().copied()).collect();
        memory.extend_from_slice(words);
        let (cpu, _) = both(regs, &memory, &Inputs::default());
        let (ea, _, _) = printed("<ea>", "BW", mode);
        assert_eq!(cpu.now(), base + ea, "divide-by-zero {mode}");
    }
}
