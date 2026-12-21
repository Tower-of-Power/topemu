// SPDX-License-Identifier: MPL-2.0
//! Synthetic bus witnesses for the SALLY rules in top-6502 §1.

use std::collections::BTreeMap;

use top_6502::{
    AccessKind::{self, *},
    Cpu, Direction, Lines, Registers, Sally, Timing, Transfer,
};
use top_state::{Pod, Put};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

struct Board {
    cpu: Cpu<Sally>,
    ram: BTreeMap<u16, u8>,
    cycle: u64,
}

impl Board {
    fn new(registers: Registers, program: &[u8]) -> Self {
        let mut ram = BTreeMap::from([
            (0x1234, 0x7f),
            (0xfffa, 0x00),
            (0xfffb, 0x30),
            (0xfffe, 0x00),
            (0xffff, 0x40),
        ]);
        for (offset, &byte) in program.iter().enumerate() {
            ram.insert(
                registers.pc.wrapping_add(u16::try_from(offset).unwrap()),
                byte,
            );
        }
        Self {
            cpu: Cpu::new(registers),
            ram,
            cycle: 1,
        }
    }

    fn reload(&mut self) {
        let saved = self.cpu.snapshot();
        let mut bytes = Bytes::default();
        saved.put(&mut bytes);
        let mut restored = Cpu::<Sally>::new(Registers::ZERO);
        let mut decoded = restored.snapshot();
        let mut input = bytes.0.as_slice();
        decoded.get(&mut input).unwrap();
        assert!(input.is_empty());
        restored.restore(&decoded).unwrap();
        assert_eq!(restored.snapshot(), saved);
        assert_eq!(restored.proposal(), self.cpu.proposal());
        assert_eq!(restored.in_flight(), self.cpu.in_flight());
        self.cpu = restored;
    }

    fn step(&mut self, halt: bool, rdy_low: bool, lines: Lines) -> Option<Transfer> {
        let cycle = self.cycle;
        self.cycle += 1;
        let request = self.cpu.proposal().unwrap();
        assert!(request.hold_eligible);
        let id = request.id;
        if halt || rdy_low && request.would_read_now() {
            let registers = self.cpu.registers();
            self.cpu.hold(id, lines).unwrap();
            assert!(self.cpu.was_held());
            assert!(self.cpu.in_flight().is_none());
            assert_eq!(self.cpu.registers(), registers);
            assert_eq!(self.cpu.proposal(), Some(request));
            self.reload();
            return None;
        }
        let releasing = self.cpu.was_held();
        self.cpu
            .grant(id, cycle, Timing::timed(cycle, cycle, cycle + 1))
            .unwrap();
        if releasing {
            self.reload();
        }
        self.cpu.sample(id, cycle, lines).unwrap();
        let transfer = self
            .cpu
            .effect(id, cycle, |proposal| {
                assert_eq!(proposal, request);
                assert_eq!(proposal.logical_address, proposal.pin_address);
                let address = proposal.pin_address;
                match proposal.direction {
                    Direction::Read => self.ram.get(&address).copied().unwrap_or(0xea),
                    Direction::Write(byte) => {
                        self.ram.insert(address, byte);
                        byte
                    }
                }
            })
            .unwrap();
        if releasing {
            self.reload();
        }
        assert_eq!(self.cpu.complete(id, cycle + 1), Ok(1));
        assert!(!self.cpu.was_held());
        if releasing {
            self.reload();
        }
        Some(transfer)
    }

    fn run(
        &mut self,
        count: u64,
        halted: &[u64],
        rdy_low: &[u64],
        lines: impl Fn(u64) -> Lines,
    ) -> Vec<Option<Transfer>> {
        (0..count)
            .map(|_| {
                let cycle = self.cycle;
                self.step(
                    halted.contains(&cycle),
                    rdy_low.contains(&cycle),
                    lines(cycle),
                )
            })
            .collect()
    }
}

const SEED: Registers = Registers {
    pc: 0x0200,
    s: 0xff,
    ..Registers::ZERO
};
const NMI: Lines = Lines {
    nmi_low: true,
    irq_low: false,
    so_low: false,
};
const IRQ: Lines = Lines {
    irq_low: true,
    nmi_low: false,
    so_low: false,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strobe {
    Held,
    Read(u16, AccessKind),
    Write(u16, AccessKind, u8),
}

use Strobe::{Held, Read, Write};

fn strobes(trace: Vec<Option<Transfer>>) -> Vec<Strobe> {
    trace
        .into_iter()
        .map(|slot| {
            let Some(transfer) = slot else { return Held };
            let proposal = transfer.proposal;
            let address = proposal.pin_address;
            let kind = proposal.kind;
            match proposal.direction {
                Direction::Read => Read(address, kind),
                Direction::Write(byte) => Write(address, kind, byte),
            }
        })
        .collect()
}

fn quiet(_: u64) -> Lines {
    Lines::default()
}

#[test]
fn sally_store_halt_and_rdy() {
    let regs = Registers { a: 0x5a, ..SEED };
    let mut board = Board::new(regs, &[0x8d, 0x34, 0x12]);
    assert_eq!(
        strobes(board.run(7, &[4, 5], &[4, 5, 6, 7], quiet)),
        [
            Read(0x0200, Opcode),
            Read(0x0201, Operand),
            Read(0x0202, Operand),
            Held,
            Held,
            Write(0x1234, DataWrite, 0x5a),
            Held,
        ],
    );
    assert_eq!(board.ram[&0x1234], 0x5a);
}

#[test]
fn sally_defers_both_rmw_writes_only_for_halt() {
    let mut board = Board::new(SEED, &[0xee, 0x34, 0x12]);
    let prefix = [
        Read(0x0200, Opcode),
        Read(0x0201, Operand),
        Read(0x0202, Operand),
        Read(0x1234, DataRead),
    ];
    let old = Write(0x1234, DummyWrite, 0x7f);
    let new = Write(0x1234, DataWrite, 0x80);
    assert_eq!(strobes(board.run(4, &[], &[], quiet)), prefix);
    assert_eq!(
        strobes(board.run(4, &[5, 7], &[], quiet)),
        [Held, old, Held, new]
    );

    let mut board = Board::new(SEED, &[0xee, 0x34, 0x12]);
    assert_eq!(strobes(board.run(4, &[], &[], quiet)), prefix);
    assert_eq!(
        strobes(board.run(3, &[], &[5, 6, 7], quiet)),
        [old, new, Held]
    );
    assert_eq!(board.ram[&0x1234], 0x80);
}

#[test]
fn sally_defers_brk_and_irq_stack_writes() {
    let mut brk = Board::new(SEED, &[0x00]);
    assert_eq!(
        strobes(brk.run(10, &[3, 5, 7], &[], quiet)),
        [
            Read(0x0200, Opcode),
            Read(0x0201, DummyRead),
            Held,
            Write(0x01ff, StackPush, 0x02),
            Held,
            Write(0x01fe, StackPush, 0x02),
            Held,
            Write(0x01fd, StackPush, 0x30),
            Read(0xfffe, Vector),
            Read(0xffff, Vector),
        ],
    );
    let mut irq = Board::new(SEED, &[0xea]);
    assert_eq!(
        strobes(irq.run(14, &[5, 6, 7, 8, 9], &[], |_| IRQ)),
        [
            Read(0x0200, Opcode),
            Read(0x0201, DummyRead),
            Read(0x0201, DiscardedOpcode),
            Read(0x0201, DummyRead),
            Held,
            Held,
            Held,
            Held,
            Held,
            Write(0x01ff, StackPush, 0x02),
            Write(0x01fe, StackPush, 0x01),
            Write(0x01fd, StackPush, 0x20),
            Read(0xfffe, Vector),
            Read(0xffff, Vector),
        ],
    );
    for board in [&brk, &irq] {
        assert_eq!(board.cpu.registers().s, 0xfc);
        assert_eq!(board.cpu.registers().pc, 0x4000);
    }
}

#[test]
fn sally_nmi_pulses_in_halt_follow_the_resumed_poll_cycle() {
    for (first, fetch_slot, pc) in [(3, 6, 0x0203), (4, 8, 0x0204)] {
        for end in [first + 1, 10] {
            let mut board = Board::new(SEED, &[0xad, 0x34, 0x12]);
            let trace = strobes(board.run(9, &[first, first + 1], &[], |cycle| {
                if (first..end).contains(&cycle) {
                    NMI
                } else {
                    quiet(cycle)
                }
            }));
            assert_eq!(trace[5], Read(0x1234, DataRead));
            assert_eq!(
                trace
                    .iter()
                    .position(|slot| matches!(slot, Read(_, DiscardedOpcode))),
                Some(fetch_slot),
            );
            assert_eq!(trace[fetch_slot], Read(pc, DiscardedOpcode));
        }

        let mut board = Board::new(SEED, &[0xad, 0x34, 0x12]);
        let trace = strobes(board.run(9, &[first, first + 1], &[], |cycle| {
            if (first..=first + 1).contains(&cycle) {
                IRQ
            } else {
                quiet(cycle)
            }
        }));
        assert_eq!(trace[6], Read(0x0203, Opcode));
        assert_eq!(trace[8], Read(0x0204, Opcode));
    }
}

fn start_entry(opcode: u8, trigger: Lines) -> Board {
    let mut board = Board::new(SEED, &[opcode]);
    if trigger != Lines::default() {
        assert!(board.step(false, false, trigger).is_some());
        assert!(board.step(false, false, Lines::default()).is_some());
    }
    board
}

#[test]
fn sally_nmi_hijack_loss_and_late_entry() {
    // The IRQ and BRK status-push loss is single-source (Altirra), U-1902.
    for (opcode, trigger, return_pc, status) in [(0, quiet(0), 2, 0x30), (0xea, IRQ, 1, 0x20)] {
        for entry_cycle in 1..=7 {
            let mut board = start_entry(opcode, trigger);
            let start = board.cycle;
            let hold = start + entry_cycle - 1;
            let trace = strobes(board.run(16, &[hold, hold + 1], &[], |cycle| {
                if cycle == hold { NMI } else { quiet(cycle) }
            }));
            let active: Vec<_> = trace.into_iter().filter(|&strobe| strobe != Held).collect();
            let vector = if entry_cycle <= 4 { 0xfffa } else { 0xfffe };
            let handler = if entry_cycle <= 4 { 0x3000 } else { 0x4000 };
            assert_eq!(
                active[2..9],
                [
                    Write(0x01ff, StackPush, 0x02),
                    Write(0x01fe, StackPush, return_pc),
                    Write(0x01fd, StackPush, status),
                    Read(vector, Vector),
                    Read(vector + 1, Vector),
                    Read(handler, Opcode),
                    Read(handler + 1, DummyRead),
                ],
            );
            let next = if entry_cycle >= 6 {
                DiscardedOpcode
            } else {
                Opcode
            };
            assert_eq!(active[9], Read(handler + 1, next));
            if entry_cycle < 6 {
                assert!(
                    active[9..]
                        .iter()
                        .all(|strobe| !matches!(strobe, Read(_, DiscardedOpcode)))
                );
            }
        }
    }
}

#[test]
fn sally_unstable_stores_keep_their_mask_and_dummy_pins() {
    // Stable across holds per U-1903, single-source (Altirra).
    for (program, registers, dummy_cycle) in [
        (
            &[0x9e, 0xff, 0x12][..],
            Registers {
                x: 0x0f,
                y: 1,
                ..SEED
            },
            4,
        ),
        (
            &[0x9c, 0xff, 0x12][..],
            Registers {
                x: 1,
                y: 0x0f,
                ..SEED
            },
            4,
        ),
        (
            &[0x9f, 0xff, 0x12][..],
            Registers {
                a: 0x0f,
                x: 0x0f,
                y: 1,
                ..SEED
            },
            4,
        ),
        (
            &[0x9b, 0xff, 0x12][..],
            Registers {
                a: 0x0f,
                x: 0x0f,
                y: 1,
                ..SEED
            },
            4,
        ),
        (
            &[0x93, 0x40][..],
            Registers {
                a: 0x0f,
                x: 0x0f,
                y: 1,
                ..SEED
            },
            5,
        ),
    ] {
        for (_, stalls) in [
            (0, &[][..]),
            (1, &[dummy_cycle][..]),
            (1, &[dummy_cycle + 1][..]),
        ] {
            let mut board = Board::new(registers, program);
            board.ram.extend([(0x0040, 0xff), (0x0041, 0x12)]);
            let trace =
                strobes(board.run(dummy_cycle + 1 + stalls.len() as u64, stalls, &[], quiet));
            let granted: Vec<_> = trace.into_iter().filter(|&strobe| strobe != Held).collect();
            assert_eq!(
                granted[granted.len() - 2..],
                [Read(0x1200, DummyRead), Write(0x0300, DataWrite, 0x03)]
            );
            assert_eq!(
                board.cpu.registers().s,
                if program[0] == 0x9b { 0x0f } else { 0xff }
            );
        }
    }
}

#[test]
fn sally_long_dense_halts_preserve_jam_prefix() {
    let mut baseline = Board::new(SEED, &[0x02]);
    let expected = baseline.run(7, &[], &[], quiet);
    assert!(baseline.cpu.jammed());
    let mut held = Board::new(SEED, &[0x02]);
    let mut trace = Vec::new();
    for length in [1, 1, 160, 7, 1, 1, 1] {
        for _ in 0..length {
            assert_eq!(held.step(true, false, Lines::default()), None);
        }
        trace.push(held.step(false, false, Lines::default()));
    }
    assert_eq!(trace, expected);
    assert_eq!(held.cycle, baseline.cycle + 172);
    assert_eq!(held.cpu.snapshot(), baseline.cpu.snapshot());
}

fn check_contraction(make_board: impl Fn() -> Board) {
    const RUNNING: u64 = 14;
    for position in 0..RUNNING {
        for pulse in 0..RUNNING + 2 {
            for level in [NMI, IRQ] {
                let mut held = make_board();
                let mut baseline = make_board();
                let start = held.cycle;
                let contracted_pulse = if pulse < position {
                    Some(pulse)
                } else if pulse < position + 2 {
                    level.nmi_low.then_some(position)
                } else {
                    Some(pulse - 2)
                };
                // Include one quiet cycle after the sweep so both NMI
                // detectors have sampled the deassertion before comparing state.
                let expected = baseline.run(RUNNING + 1, &[], &[], |cycle| {
                    if Some(cycle - start) == contracted_pulse {
                        level
                    } else {
                        quiet(cycle)
                    }
                });
                let actual = held.run(
                    RUNNING + 3,
                    &[start + position, start + position + 1],
                    &[],
                    |cycle| {
                        if cycle - start == pulse {
                            level
                        } else {
                            quiet(cycle)
                        }
                    },
                );
                assert_eq!(
                    actual.into_iter().flatten().collect::<Vec<_>>(),
                    expected.into_iter().flatten().collect::<Vec<_>>(),
                    "hold {position}, pulse {pulse}, level {level:?}",
                );
                assert_eq!(held.cpu.snapshot(), baseline.cpu.snapshot());
                assert_eq!(held.ram, baseline.ram);
                assert_eq!(held.cycle, baseline.cycle + 2);
            }
        }
    }
}

#[test]
fn sally_halted_line_scripts_contract_to_running_cycles() {
    for (opcode, trigger) in [(0x00, quiet(0)), (0xea, IRQ), (0xea, NMI)] {
        check_contraction(|| start_entry(opcode, trigger));
    }
    for (pc, program, p) in [
        (0x0200, &[0xad, 0x34, 0x12][..], 0), // LDA absolute
        (0x0200, &[0x58][..], 4),             // CLI
        (0x0200, &[0x78][..], 0),             // SEI
        (0x0200, &[0x40][..], 4),             // RTI
        (0x12fd, &[0xd0, 2][..], 0),          // BNE forward across a page
        (0x1300, &[0xd0, 0xfa][..], 0),       // BNE backward across a page
    ] {
        check_contraction(|| {
            let mut board = Board::new(Registers { pc, p, ..SEED }, program);
            board
                .ram
                .extend([(0x0100, 0x20), (0x0101, 0x00), (0x0102, 0x50)]);
            board
        });
    }
}
