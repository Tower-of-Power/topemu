// SPDX-License-Identifier: MPL-2.0
//! What the SCC68070 profile does otherwise than the MC68000. The expected
//! frames, cycles and clocks are those of `src/scc68070/mod.rs`.
#![allow(clippy::cast_possible_truncation)]

use std::{collections::BTreeMap, num::NonZeroU64};

use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received,
    SampleAt, Size,
};
use top_m68000::{Config, Cpu, Inputs, RESET_PIN, Registers, Scc68070, Scc68070Scalars};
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
    /// Address whose read answers with a bus error.
    refuse: Option<u32>,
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
        let end = from + if req.kind == CycleKind::Pin { 2 } else { 4 };
        self.log.push((req.kind, req.addr, data, from));
        let status = if self.refuse == Some(req.addr) {
            CycleStatus::BusError
        } else {
            CycleStatus::Ok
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
    for format in 1..16 {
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
