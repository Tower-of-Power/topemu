// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::vec::Vec;

use top_state::{Pod, Put, StateError, Stateful, file, scalar_hash};

use crate::{
    AccessKind::{self, *},
    alu::{C, D, I, V, Z},
    *,
};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn reload<P: Profile>(cpu: &Cpu<P>) -> Cpu<P> {
    let saved = cpu.snapshot();
    let mut bytes = Bytes::default();
    saved.put(&mut bytes);
    let mut decoded = Cpu::<P>::new(Registers::ZERO).snapshot();
    let mut input = bytes.0.as_slice();
    decoded.get(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(saved, decoded);
    assert_eq!(
        scalar_hash([0; 4], Cpu::<P>::CHUNK, &saved),
        scalar_hash([0; 4], Cpu::<P>::CHUNK, &decoded)
    );
    let mut restored = Cpu::<P>::new(Registers::ZERO);
    restored.restore(&decoded).unwrap();
    assert_eq!(restored.proposal(), cpu.proposal());
    assert_eq!(restored.in_flight(), cpu.in_flight());
    restored
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    address: u16,
    kind: AccessKind,
    data: u8,
}

const fn step(address: u16, kind: AccessKind, data: u8) -> Step {
    Step {
        address,
        kind,
        data,
    }
}

fn is_write(kind: AccessKind) -> bool {
    matches!(kind, DataWrite | DummyWrite | StackPush)
}

fn check<P: Profile>(proposal: Proposal, expected: Step) {
    assert_eq!(proposal.logical_address, expected.address);
    assert_eq!(proposal.pin_address, expected.address & P::ADDRESS_MASK);
    assert_eq!(proposal.kind, expected.kind);
    let sync = matches!(expected.kind, Opcode | DiscardedOpcode);
    assert_eq!(proposal.logical_sync, sync);
    assert_eq!(proposal.pin_sync, P::SYNC.then_some(sync));
    assert_eq!(
        proposal.direction,
        if is_write(expected.kind) {
            Direction::Write(expected.data)
        } else {
            Direction::Read
        }
    );
}

fn cycle<P: Profile>(cpu: &mut Cpu<P>, tick: u64, data: u8, lines: Lines) {
    let id = cpu.proposal().unwrap().id;
    cpu.grant(id, tick, Timing::timed(tick + 1, tick, tick + 3))
        .unwrap();
    *cpu = reload(cpu);
    cpu.sample(id, tick, lines).unwrap();
    *cpu = reload(cpu);
    let transfer = cpu.effect(id, tick + 1, |_| data).unwrap();
    assert_eq!(transfer.data, data);
    *cpu = reload(cpu);
    assert_eq!(cpu.complete(id, tick + 3), Ok(3));
    assert_eq!(cpu.complete(id, tick + 3), Err(BusError::WrongRequest));
}

fn trace<P: Profile>(
    mut cpu: Cpu<P>,
    script: &[Step],
    mut low: impl FnMut(usize) -> u64,
) -> (Snapshot, u64) {
    let mut now = 0;
    for (index, &expected) in script.iter().enumerate() {
        let request = cpu.proposal().unwrap();
        check::<P>(request, expected);
        let before = cpu.registers();
        let attempts = low(index);
        if request.would_read_now() {
            for attempt in 0..attempts {
                // A plain bus can drive changing wait data. Only the release
                // strobe is delivered to the core.
                let wait_byte = expected
                    .data
                    .wrapping_add(u8::try_from(attempt).unwrap() + 1);
                assert_ne!(wait_byte, expected.data);
                cpu.hold(request.id, Lines::default()).unwrap();
                now += 3;
                assert_eq!(cpu.proposal(), Some(request));
                assert_eq!(cpu.registers(), before);
                assert!(cpu.was_held());
                assert!(cpu.in_flight().is_none());
                cpu = reload(&cpu);
            }
        }
        cycle(&mut cpu, now, expected.data, Lines::default());
        assert!(!cpu.was_held());
        cpu = reload(&cpu);
        now += 3;
    }
    (cpu.snapshot(), now)
}

fn matrix<P: Profile>(r: Registers, script: &[Step], reset: bool) {
    let fresh = || {
        let mut cpu = Cpu::<P>::new(r);
        if reset {
            cpu.reset(true);
            assert!(cpu.proposal().is_none());
            cpu.reset(false);
        }
        cpu
    };
    let (baseline, ticks) = trace(fresh(), script, |_| 0);
    for (index, expected) in script.iter().enumerate() {
        for clocks in [1, 2, 7] {
            let (after, elapsed) = trace(
                fresh(),
                script,
                |cycle| if cycle == index { clocks } else { 0 },
            );
            assert_eq!(after, baseline, "cycle {} {expected:?}", index + 1);
            let held = if is_write(expected.kind) {
                0
            } else {
                clocks * 3
            };
            assert_eq!(elapsed, ticks + held);
        }
    }
    // Hold RDY low across each complete write train and two attempts at
    // the first following read. Write pulses have no deferred effect.
    for (index, expected) in script.iter().enumerate() {
        if index == 0 || !is_write(script[index - 1].kind) || is_write(expected.kind) {
            continue;
        }
        let start = script[..index]
            .iter()
            .rposition(|cycle| !is_write(cycle.kind))
            .map_or(0, |i| i + 1);
        let (after, elapsed) = trace(fresh(), script, |cycle| {
            if (start..=index).contains(&cycle) {
                2
            } else {
                0
            }
        });
        assert_eq!((after, elapsed), (baseline, ticks + 6));
    }
}

const AT: Registers = Registers {
    pc: 0x0200,
    a: 0x55,
    x: 1,
    y: 1,
    s: 0,
    p: 0,
};

fn addressing_matrix<P: Profile>() {
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0xa9),
            step(0x0201, Operand, 0x42),
            step(0x0202, Opcode, 0xea),
            step(0x0203, DummyRead, 0xff),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0xbd),
            step(0x0201, Operand, 0xff),
            step(0x0202, Operand, 0x12),
            step(0x1200, DummyRead, 0x93),
            step(0x1300, DataRead, 0xf0),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x9d),
            step(0x0201, Operand, 0xff),
            step(0x0202, Operand, 0x12),
            step(0x1200, DummyRead, 0x93),
            step(0x1300, DataWrite, 0x55),
            step(0x0203, Opcode, 0xea),
        ],
        false,
    );
    // First INC write asserts WSYNC in the board's RDY script.
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0xe6),
            step(0x0201, Operand, 0x02),
            step(0x0002, DataRead, 0x7f),
            step(0x0002, DummyWrite, 0x7f),
            step(0x0002, DataWrite, 0x80),
            step(0x0202, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        Registers { x: 0, ..AT },
        &[
            step(0x0200, Opcode, 0x1e),
            step(0x0201, Operand, 0x00),
            step(0x0202, Operand, 0x12),
            step(0x1200, DummyRead, 0x01),
            step(0x1200, DataRead, 0x80),
            step(0x1200, DummyWrite, 0x80),
            step(0x1200, DataWrite, 0x00),
            step(0x0203, Opcode, 0xea),
        ],
        false,
    );
}

fn stack_matrix<P: Profile>() {
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x48),
            step(0x0201, DummyRead, 0x68),
            step(0x0100, StackPush, 0x55),
            step(0x0201, Opcode, 0x68),
            step(0x0202, DummyRead, 0x20),
            step(0x01ff, DummyRead, 0x12),
            step(0x0100, StackPull, 0x55),
        ],
        false,
    );
    matrix::<P>(
        Registers {
            pc: 0x01fe,
            s: 0xff,
            ..AT
        },
        &[
            step(0x01fe, Opcode, 0x20),
            step(0x01ff, Operand, 0x34),
            step(0x01ff, DummyRead, 0x34),
            step(0x01ff, StackPush, 0x02),
            step(0x01fe, StackPush, 0x00),
            step(0x0200, Operand, 0x12),
            step(0x1234, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x00),
            step(0x0201, DummyRead, 0xff),
            step(0x0100, StackPush, 0x02),
            step(0x01ff, StackPush, 0x02),
            step(0x01fe, StackPush, 0x30),
            step(0xfffe, Vector, 0x00),
            step(0xffff, Vector, 0x12),
            step(0x1200, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x40),
            step(0x0201, DummyRead, 0x92),
            step(0x0100, DummyRead, 0),
            step(0x0101, StackPull, 0x38),
            step(0x0102, StackPull, 0x00),
            step(0x0103, StackPull, 0x12),
            step(0x1200, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x60),
            step(0x0201, DummyRead, 0x92),
            step(0x0100, DummyRead, 0),
            step(0x0101, StackPull, 0xff),
            step(0x0102, StackPull, 0xff),
            step(0xffff, DummyRead, 0),
            step(0x0000, Opcode, 0xea),
        ],
        false,
    );
}

fn control_matrix<P: Profile>() {
    matrix::<P>(
        Registers { p: Z, ..AT },
        &[
            step(0x0200, Opcode, 0xd0),
            step(0x0201, Operand, 0x02),
            step(0x0202, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0xd0),
            step(0x0201, Operand, 0x02),
            step(0x0202, DummyRead, 0x12),
            step(0x0204, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        Registers { pc: 0x12fd, ..AT },
        &[
            step(0x12fd, Opcode, 0xd0),
            step(0x12fe, Operand, 0x02),
            step(0x12ff, DummyRead, 0x12),
            step(0x1201, DummyRead, 0x99),
            step(0x1301, Opcode, 0xea),
        ],
        false,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, DiscardedOpcode, 0xff),
            step(0x0200, DummyRead, 0x12),
            step(0x0100, DummyRead, 0x12),
            step(0x01ff, DummyRead, 0x12),
            step(0x01fe, DummyRead, 0x12),
            step(0xfffc, Vector, 0x00),
            step(0xfffd, Vector, 0x80),
            step(0x8000, Opcode, 0xea),
        ],
        true,
    );
    matrix::<P>(
        AT,
        &[
            step(0x0200, Opcode, 0x02),
            step(0x0201, DummyRead, 0x93),
            step(0xffff, DummyRead, 0xff),
            step(0xfffe, DummyRead, 0x55),
            step(0xfffe, DummyRead, 0x55),
            step(0xffff, DummyRead, 0xff),
            step(0xffff, DummyRead, 0xff),
            step(0xffff, DummyRead, 0xff),
        ],
        false,
    );
}

#[test]
fn rdy_matrix_m6502() {
    addressing_matrix::<M6502>();
    stack_matrix::<M6502>();
    control_matrix::<M6502>();
}

#[test]
fn rdy_matrix_m6507() {
    addressing_matrix::<M6507>();
    stack_matrix::<M6507>();
    control_matrix::<M6507>();
}

#[test]
fn rdy_matrix_ricoh() {
    addressing_matrix::<Rp2a03>();
    stack_matrix::<Rp2a03>();
    control_matrix::<Rp2a03>();
    addressing_matrix::<Rp2a07>();
    stack_matrix::<Rp2a07>();
    control_matrix::<Rp2a07>();
}

fn unstable_stores<P: Profile>() {
    // All five decode paths use the same held-dummy rule. The two forms
    // distinguish carry-dependent destination corruption from write masking.
    for op in [0x93, 0x9b, 0x9c, 0x9e, 0x9f] {
        let registers = match op {
            0x9c => Registers {
                x: 1,
                y: 0x0f,
                ..AT
            },
            _ => Registers {
                a: 0x0f,
                x: 0x0f,
                y: 1,
                ..AT
            },
        };
        for low in [0xfe, 0xff] {
            for waits in [0, 1, 2, 7] {
                for hold_dummy in [false, true] {
                    let mut cpu = Cpu::<P>::new(registers);
                    let prefix: &[u8] = if op == 0x93 {
                        &[op, 0x80, low, 0x12]
                    } else {
                        &[op, low, 0x12]
                    };
                    let mut tick = 0;
                    for (i, &data) in prefix.iter().enumerate() {
                        if !hold_dummy && i == prefix.len() - 1 {
                            let pending = cpu.proposal().unwrap();
                            for _ in 0..waits {
                                cpu.hold(pending.id, Lines::default()).unwrap();
                                cpu = reload(&cpu);
                                assert_eq!(cpu.proposal(), Some(pending));
                                tick += 3;
                            }
                        }
                        cycle(&mut cpu, tick, data, Lines::default());
                        tick += 3;
                    }
                    let logical = if low == 0xff { 0x1200 } else { 0x12ff };
                    let destination = if low == 0xff { 0x0300 } else { 0x12ff };
                    let pending = cpu.proposal().unwrap();
                    check::<P>(pending, step(logical, DummyRead, 0xff));
                    if hold_dummy {
                        for _ in 0..waits {
                            cpu.hold(pending.id, Lines::default()).unwrap();
                            cpu = reload(&cpu);
                            assert_eq!(
                                cpu.proposal(),
                                Some(Proposal {
                                    pin_address: destination & P::ADDRESS_MASK,
                                    ..pending
                                })
                            );
                            tick += 3;
                        }
                    }
                    cycle(&mut cpu, tick, 0x99, Lines::default());
                    let value = if hold_dummy && waits > 0 { 0x0f } else { 0x03 };
                    check::<P>(cpu.proposal().unwrap(), step(destination, DataWrite, value));
                    cycle(&mut cpu, tick + 3, value, Lines::default());
                    assert!(cpu.at_instruction_boundary());
                    assert_eq!(cpu.registers().s, if op == 0x9b { 0x0f } else { 0 });
                }
            }
        }
    }
}

#[test]
fn unstable_store_hold_pins_and_data() {
    unstable_stores::<M6502>();
    unstable_stores::<M6507>();
    unstable_stores::<Rp2a03>();
    unstable_stores::<Rp2a07>();
}

fn held_interrupt<P: Profile>(lines: Lines, vectors: bool) {
    let mut cpu = Cpu::<P>::new(AT);
    let request = cpu.proposal().unwrap();
    cpu.hold(request.id, lines).unwrap();
    cpu = reload(&cpu);
    cpu.hold(request.id, Lines::default()).unwrap();
    cycle(&mut cpu, 6, 0xea, Lines::default());
    cycle(&mut cpu, 9, 0xea, Lines::default());
    assert_eq!(
        cpu.proposal().unwrap().kind,
        if vectors { DiscardedOpcode } else { Opcode }
    );
}

#[test]
fn held_nmi_latches_and_held_irq_uses_release_level() {
    let nmi = Lines {
        nmi_low: true,
        ..Lines::default()
    };
    let irq = Lines {
        irq_low: true,
        ..Lines::default()
    };
    held_interrupt::<M6502>(nmi, true);
    held_interrupt::<M6502>(irq, false);
    held_interrupt::<M6507>(nmi, false);
    held_interrupt::<M6507>(irq, false);
    held_interrupt::<Rp2a03>(nmi, true);
    held_interrupt::<Rp2a03>(irq, false);
    held_interrupt::<Rp2a07>(nmi, true);
    held_interrupt::<Rp2a07>(irq, false);
}

#[test]
fn branches_poll_on_fetch_and_crossing_dummy_only() {
    for case in 0..3 {
        for pulse in 0..4 {
            let pc = if case == 2 { 0x12fd } else { 0x0200 };
            let mut cpu = Cpu::<M6502>::new(Registers {
                pc,
                p: if case == 0 { Z } else { 0 },
                ..AT
            });
            for (index, data) in [0xd0, 2, 0, 0].into_iter().take(2 + case).enumerate() {
                cycle(
                    &mut cpu,
                    index as u64 * 3,
                    data,
                    Lines {
                        irq_low: index == pulse,
                        ..Lines::default()
                    },
                );
            }
            let accepted = pulse == 0 || case == 2 && pulse == 2;
            assert_eq!(
                cpu.proposal().unwrap().kind,
                if accepted { DiscardedOpcode } else { Opcode }
            );
        }
    }
}

#[test]
fn mask_changes_poll_the_specified_i() {
    for (bytes, initial, vectors) in [
        (&[0x58, 0][..], I, false),
        (&[0x78, 0][..], 0, true),
        (&[0x28, 0, 0, 0][..], I, false),
        (&[0x28, 0, 0, I][..], 0, true),
        (&[0x40, 0, 0, 0, 0, 2][..], I, true),
        (&[0x40, 0, 0, I, 0, 2][..], 0, false),
    ] {
        let mut cpu = Cpu::<M6502>::new(Registers { p: initial, ..AT });
        for (index, &data) in bytes.iter().enumerate() {
            cycle(
                &mut cpu,
                index as u64 * 3,
                data,
                Lines {
                    irq_low: true,
                    ..Lines::default()
                },
            );
        }
        assert_eq!(
            cpu.proposal().unwrap().kind,
            if vectors { DiscardedOpcode } else { Opcode }
        );
    }
}

#[test]
fn nmi_cutoff_preserves_vector_pair_and_frame() {
    for irq in [false, true] {
        for pulse in [4, 5] {
            let mut cpu = Cpu::<M6502>::new(AT);
            if irq {
                cycle(
                    &mut cpu,
                    0,
                    0xea,
                    Lines {
                        irq_low: true,
                        ..Lines::default()
                    },
                );
                cycle(&mut cpu, 3, 0xea, Lines::default());
            }
            let entry_pc = cpu.registers().pc;
            let return_pc = if irq { entry_pc } else { entry_pc + 2 };
            let vector = if pulse == 4 { 0xfffa } else { 0xfffe };
            let script = [
                step(entry_pc, if irq { DiscardedOpcode } else { Opcode }, 0),
                step(if irq { entry_pc } else { entry_pc + 1 }, DummyRead, 0),
                step(0x0100, StackPush, (return_pc >> 8) as u8),
                step(0x01ff, StackPush, return_pc.to_le_bytes()[0]),
                step(0x01fe, StackPush, if irq { 0x20 } else { 0x30 }),
                step(vector, Vector, 0x00),
                step(vector + 1, Vector, 0x80),
            ];
            for (index, expected) in script.into_iter().enumerate() {
                check::<M6502>(cpu.proposal().unwrap(), expected);
                cycle(
                    &mut cpu,
                    6 + index as u64 * 3,
                    expected.data,
                    Lines {
                        nmi_low: index + 1 == pulse,
                        ..Lines::default()
                    },
                );
            }
            assert_eq!(cpu.registers().pc, 0x8000);
            cycle(&mut cpu, 27, 0xea, Lines::default());
            cycle(&mut cpu, 30, 0xea, Lines::default());
            assert_eq!(
                cpu.proposal().unwrap().kind,
                if pulse == 5 { DiscardedOpcode } else { Opcode }
            );
        }
    }
}

#[test]
fn jam_persists_until_reset_and_6507_masks_every_pin_address() {
    let mut cpu = Cpu::<M6507>::new(Registers {
        pc: 0xffff,
        p: D | C,
        ..AT
    });
    for (index, (address, byte)) in [
        (0xffff, 0x02),
        (0, 0xea),
        (0xffff, 0xaa),
        (0xfffe, 0xbb),
        (0xfffe, 0xbb),
        (0xffff, 0xaa),
        (0xffff, 0xaa),
    ]
    .into_iter()
    .enumerate()
    {
        let request = cpu.proposal().unwrap();
        assert_eq!(request.logical_address, address);
        assert_eq!(request.pin_address, address & 0x1fff);
        assert_eq!(request.pin_sync, None);
        cycle(
            &mut cpu,
            index as u64 * 3,
            byte,
            Lines {
                irq_low: true,
                nmi_low: true,
                so_low: true,
            },
        );
    }
    assert!(cpu.jammed());
    cpu.reset(true);
    assert!(cpu.proposal().is_none());
    cpu.reset(false);
    for (index, (address, byte)) in [
        (0, 0xea),
        (0, 0xea),
        (0x100, 0),
        (0x1ff, 0),
        (0x1fe, 0),
        (0xfffc, 0xff),
        (0xfffd, 0x1f),
    ]
    .into_iter()
    .enumerate()
    {
        let request = cpu.proposal().unwrap();
        assert_eq!(request.logical_address, address);
        assert_eq!(request.pin_address, address & 0x1fff);
        cycle(&mut cpu, 21 + index as u64 * 3, byte, Lines::default());
    }
    assert!(!cpu.jammed());
    assert_eq!(
        cpu.registers(),
        Registers {
            pc: 0x1fff,
            s: 0xfd,
            p: D | C | I,
            ..AT
        }
    );
    assert_eq!(cpu.proposal().unwrap().pin_address, 0x1fff);
}

#[test]
fn profile_identity_and_file_layout() {
    let mut cpu = Cpu::<Rp2a07>::new(AT);
    assert_eq!(
        cpu.restore(&Cpu::<Rp2a03>::new(AT).snapshot()),
        Err(StateError::Identity)
    );
    assert_eq!(file::layout::<Snapshot>(), 0x0d08_9419_8535_c90f);
    assert_eq!(Cpu::<M6502>::VERSION, 1);
}

#[test]
fn so_is_present_on_full_nmos_only() {
    fn run<P: Profile>() -> u8 {
        let mut cpu = Cpu::<P>::new(AT);
        cycle(
            &mut cpu,
            0,
            0xea,
            Lines {
                so_low: true,
                ..Lines::default()
            },
        );
        cycle(&mut cpu, 3, 0xea, Lines::default());
        cpu.registers().p
    }
    assert_eq!(run::<M6502>(), V);
    assert_eq!(run::<M6507>(), 0);
    assert_eq!(run::<Rp2a03>(), 0);
    assert_eq!(run::<Rp2a07>(), 0);
}

struct HoldableWrite;
impl crate::cpu::sealed::Sealed for HoldableWrite {
    const OPCODES: [(crate::decode::Op, crate::decode::Mode); 256] = crate::decode::NMOS;
}
impl Profile for HoldableWrite {
    const ID: u8 = 255;
    const ADDRESS_MASK: u16 = M6502::ADDRESS_MASK;
    const DECIMAL: bool = M6502::DECIMAL;
    const INTERRUPTS: bool = M6502::INTERRUPTS;
    const SO: bool = M6502::SO;
    const SYNC: bool = M6502::SYNC;
    const HOLD_WRITES: bool = true;
    const UNSTABLE_MAGIC: u8 = M6502::UNSTABLE_MAGIC;
}

fn write_at_cut(cut: u64) -> (Snapshot, [u64; 4], u8) {
    let mut cpu = Cpu::<HoldableWrite>::new(AT);
    cycle(&mut cpu, 0, 0x85, Lines::default());
    cycle(&mut cpu, 3, 0x42, Lines::default());
    let request = cpu.proposal().unwrap();
    check::<HoldableWrite>(request, step(0x0042, DataWrite, 0x55));
    assert!(request.hold_eligible);
    assert!(!request.would_read_now());
    let mut event_ticks = [u64::MAX; 4];
    let mut memory = 0;
    for tick in 0..=10 {
        if tick == cut {
            cpu = reload(&cpu);
            assert_eq!(event_ticks[0] != u64::MAX, tick > 2);
            assert_eq!(event_ticks[1] != u64::MAX, tick > 4);
            assert_eq!(event_ticks[2] != u64::MAX, tick > 8);
            assert_eq!(memory == 0x55, tick > 8);
            assert_eq!(event_ticks[3] != u64::MAX, tick > 10);
        }
        match tick {
            0 | 1 => {
                cpu.hold(request.id, Lines::default()).unwrap();
                assert_eq!(cpu.proposal(), Some(request));
            }
            2 => {
                cpu.grant(request.id, tick + 6, Timing::timed(14, 10, 16))
                    .unwrap();
                event_ticks[0] = tick;
            }
            4 => {
                cpu.sample(request.id, tick + 6, Lines::default()).unwrap();
                event_ticks[1] = tick;
            }
            8 => {
                cpu.effect(request.id, tick + 6, |proposal| {
                    let Direction::Write(data) = proposal.direction else {
                        panic!("expected write")
                    };
                    memory = data;
                    event_ticks[2] = tick;
                    0
                })
                .unwrap();
            }
            10 => {
                assert_eq!(cpu.complete(request.id, tick + 6), Ok(8));
                event_ticks[3] = tick;
            }
            _ => {}
        }
    }
    assert!(cpu.at_instruction_boundary());
    (cpu.snapshot(), event_ticks, memory)
}

#[test]
fn holdable_write_replays_at_every_exclusive_cut() {
    let baseline = write_at_cut(11);
    assert_eq!(baseline.1, [2, 4, 8, 10]);
    assert_eq!(baseline.2, 0x55);
    for cut in 0..=10 {
        assert_eq!(write_at_cut(cut), baseline);
    }
}

#[test]
fn open_receipt_keeps_sample_through_ready_reissue_and_captures_read_once() {
    let mut cpu = Cpu::<M6502>::new(AT);
    let id = cpu.proposal().unwrap().id;
    let open = Timing {
        sample: Some(4),
        ..Timing::default()
    };
    cpu.grant(id, 2, open).unwrap();
    cpu = reload(&cpu);
    cpu.sample(
        id,
        4,
        Lines {
            nmi_low: true,
            ..Lines::default()
        },
    )
    .unwrap();
    // The board publishes readiness at 5. Until reissue, the CPU retains
    // the old receipt and its consumed sample.
    cpu = reload(&cpu);
    assert_eq!(cpu.in_flight().unwrap().2, open);
    assert_eq!(cpu.complete(id, 5), Err(BusError::PhaseNotDue));
    assert_eq!(
        cpu.reissue(id, 5, Timing::timed(8, 5, 10)),
        Err(BusError::InvalidTiming)
    );
    cpu.reissue(id, 5, Timing::timed(8, 4, 10)).unwrap();
    assert_eq!(
        cpu.sample(id, 4, Lines::default()),
        Err(BusError::PhaseNotDue)
    );
    let mut device = 0xea;
    assert_eq!(
        cpu.effect(id, 8, |_| core::mem::take(&mut device))
            .unwrap()
            .data,
        0xea
    );
    cpu = reload(&cpu);
    assert_eq!(
        cpu.effect(id, 8, |_| panic!("duplicate read")),
        Err(BusError::PhaseNotDue)
    );
    assert_eq!(cpu.registers().pc, AT.pc);
    assert_eq!(cpu.complete(id, 10), Ok(8));
    assert_eq!(device, 0);
    assert_eq!(cpu.registers().pc, AT.pc + 1);
    cycle(&mut cpu, 10, 0xff, Lines::default());
    assert_eq!(cpu.proposal().unwrap().kind, DiscardedOpcode);
}

#[test]
fn jsr_latches_operand_low_before_stack_alias_overwrites_target_high() {
    let mut cpu = Cpu::<M6502>::new(Registers {
        pc: 0x01fd,
        s: 0xff,
        ..AT
    });
    let mut ram = [0x20, 0x34, 0x12];
    for (tick, expected) in [
        step(0x01fd, Opcode, 0x20),
        step(0x01fe, Operand, 0x34),
        step(0x01ff, DummyRead, 0x12),
        step(0x01ff, StackPush, 0x01),
        step(0x01fe, StackPush, 0xff),
        step(0x01ff, Operand, 0x01),
    ]
    .into_iter()
    .enumerate()
    {
        let request = cpu.proposal().unwrap();
        check::<M6502>(request, expected);
        let cell = &mut ram[usize::from(request.pin_address - 0x01fd)];
        if let Direction::Write(data) = request.direction {
            *cell = data;
        }
        cycle(&mut cpu, tick as u64 * 3, *cell, Lines::default());
    }
    assert_eq!(cpu.registers().pc, 0x0134);
    assert_eq!(cpu.registers().s, 0xfd);
}

#[test]
fn reset_supersedes_a_held_fetch_and_drains_a_granted_write() {
    let mut cpu = Cpu::<M6502>::new(AT);
    let id = cpu.proposal().unwrap().id;
    cpu.hold(id, Lines::default()).unwrap();
    cpu.reset(true);
    cpu = reload(&cpu);
    assert!(cpu.proposal().is_none());
    cpu.reset(false);
    assert_ne!(cpu.proposal().unwrap().id, id);
    assert_eq!(cpu.proposal().unwrap().kind, DiscardedOpcode);

    for reset_tick in [7, 9] {
        let mut cpu = Cpu::<M6502>::new(AT);
        cycle(&mut cpu, 0, 0x85, Lines::default());
        cycle(&mut cpu, 3, 0x42, Lines::default());
        let request = cpu.proposal().unwrap();
        cpu.grant(request.id, 6, Timing::timed(8, 8, 10)).unwrap();
        let mut writes = 0;
        for tick in 7..=10 {
            if tick == reset_tick {
                cpu.reset(true);
            }
            cpu = reload(&cpu);
            if tick == 8 {
                cpu.sample(request.id, tick, Lines::default()).unwrap();
                cpu.effect(request.id, tick, |proposal| {
                    check::<M6502>(proposal, step(0x0042, DataWrite, 0x55));
                    writes += 1;
                    0
                })
                .unwrap();
            }
            if tick == 10 {
                cpu.complete(request.id, tick).unwrap();
            }
            assert!(cpu.proposal().is_none());
        }
        assert_eq!(writes, 1);
        cpu.reset(false);
        check::<M6502>(cpu.proposal().unwrap(), step(0x0202, DiscardedOpcode, 0));
    }
}

#[test]
fn registers_poke_only_between_instructions() {
    let mut cpu = Cpu::<M6507>::new(Registers {
        pc: 0x1000,
        a: 1,
        x: 2,
        y: 3,
        s: 0xfd,
        p: 0,
    });
    assert!(cpu.debug_between_instructions());
    cpu.debug_poke(DebugRegister::A, 0x80).unwrap();
    cpu.debug_poke(DebugRegister::P, 0xff).unwrap();
    assert_eq!(cpu.registers().a, 0x80);
    // Only the six live flags survive, as a pull from the stack leaves them.
    assert_eq!(cpu.registers().p, 0xcf);
    assert_eq!(DebugRegister::P.masked(0xff), Ok(0xcf));
    assert_eq!(
        cpu.debug_poke(DebugRegister::X, 0x100),
        Err(DebugPokeError::InvalidTarget)
    );
    assert_eq!(
        cpu.debug_poke(DebugRegister::Pc, 0x1_0000),
        Err(DebugPokeError::InvalidTarget)
    );
    // A granted fetch reads its address when it strobes, so a PC poke redirects it.
    let request = cpu.proposal().unwrap();
    cpu.grant(request.id, 0, Timing::timed(1, 0, 3)).unwrap();
    assert!(cpu.debug_between_instructions());
    cpu.debug_poke(DebugRegister::Pc, 0x2000).unwrap();
    assert_eq!(cpu.in_flight().unwrap().0.logical_address, 0x2000);
    cpu.sample(request.id, 0, Lines::default()).unwrap();
    cpu.effect(request.id, 1, |proposal| {
        assert_eq!(proposal.logical_address, 0x2000);
        0xa9
    })
    .unwrap();
    cpu.complete(request.id, 3).unwrap();
    // The operand fetch of `LDA #` is inside an instruction.
    assert!(!cpu.debug_between_instructions());
    assert_eq!(
        cpu.debug_poke(DebugRegister::A, 1),
        Err(DebugPokeError::Unavailable)
    );
    assert_eq!(cpu.registers().a, 0x80);
}
