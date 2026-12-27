// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::vec::Vec;

use top_state::{Pod, Put, StateError, Stateful, file, scalar_hash};

use crate::{
    AccessKind::{self, *},
    alu::{C, D, I, N, V, Z},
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
    let proposal = cpu.proposal().unwrap();
    let id = proposal.id;
    cpu.grant(id, tick, Timing::timed(tick + 1, tick, tick + 3))
        .unwrap();
    *cpu = reload(cpu);
    cpu.sample(id, tick, lines).unwrap();
    *cpu = reload(cpu);
    let transfer = cpu.effect(id, tick + 1, |_| data).unwrap();
    assert_eq!(transfer.proposal, proposal);
    assert_eq!(transfer.data, data);
    *cpu = reload(cpu);
    assert_eq!(cpu.complete(id, tick + 3), Ok(3));
    assert_eq!(cpu.complete(id, tick + 3), Err(BusError::WrongRequest));
}

#[test]
fn sally_granted_slots_match_split_cycles_for_every_opcode() {
    for opcode in 0..=u8::MAX {
        for interrupt in [2, 5, 9] {
            let registers = Registers {
                pc: 0x40fd,
                a: 0xdf,
                x: 7,
                y: 3,
                s: 0xfe,
                p: if interrupt == 5 { D | C } else { 0 },
            };
            let mut split = Cpu::<Sally>::new(registers);
            let mut combined = Cpu::<Sally>::new(registers);
            for slot in 0..40u64 {
                let at = 2 * slot;
                let phi2 = at + 1;
                let end = at + 2;
                let lines = Lines {
                    nmi_low: slot == interrupt || slot == interrupt + 11,
                    irq_low: (interrupt + 1..interrupt + 10).contains(&slot),
                    so_low: slot % 2 == 0,
                };
                if let Some(id) = split.occupied() {
                    assert_eq!(split.proposed_pins(), None);
                    split.complete(id, at).unwrap();
                }
                let proposal = split.proposal().unwrap();
                assert_eq!(
                    split.proposed_pins(),
                    Some((proposal.id, proposal.pin_address, proposal.direction))
                );
                assert_eq!(
                    proposal.would_read_now(),
                    proposal.direction == Direction::Read
                );
                if slot % 7 == 2 || slot % 7 == 3 && proposal.would_read_now() {
                    if let Some(id) = combined.occupied() {
                        combined.complete(id, at).unwrap();
                    }
                    combined.hold_offered_cycle(lines);
                    split.hold(proposal.id, lines).unwrap();
                } else {
                    let (address, direction) = combined.begin_granted_slot(at);
                    assert_eq!(combined.snapshot(), split.snapshot());
                    assert_eq!(
                        (address, direction),
                        (proposal.pin_address, proposal.direction)
                    );
                    let read = match address {
                        0x40fd if slot == 0 => opcode,
                        0x40fe => 0xff,
                        0x40ff => 0x20,
                        _ => address.to_le_bytes()[0] ^ slot.to_le_bytes()[0],
                    };
                    split
                        .grant(proposal.id, at, Timing::timed(phi2, phi2, end))
                        .unwrap();
                    let transfer = split.effect_on(proposal, phi2, |_| read).unwrap();
                    split.sample(proposal.id, phi2, lines).unwrap();
                    let data = match direction {
                        Direction::Read => read,
                        Direction::Write(byte) => byte,
                    };
                    assert_eq!(data, transfer.data);
                    combined.sample_granted_slot(at, phi2, end, data, lines);
                }
                assert_eq!(
                    combined.snapshot(),
                    split.snapshot(),
                    "opcode {opcode:02x}, slot {slot}"
                );
            }
        }
    }
}

#[test]
fn sally_proposed_pins_follow_reset_and_release() {
    let mut cpu = Cpu::<Sally>::new(AT);
    cpu.reset(true);
    assert_eq!(cpu.proposed_pins(), None);
    cpu.reset(false);
    for tick in 0..7 {
        let p = cpu.proposal().unwrap();
        assert_eq!(
            cpu.proposed_pins(),
            Some((p.id, p.pin_address, p.direction))
        );
        cycle(&mut cpu, 3 * tick, 0, Lines::default());
    }
}

fn run_steps<P: Profile>(cpu: &mut Cpu<P>, tick: &mut u64, script: &[Step]) {
    for &expected in script {
        check::<P>(cpu.proposal().unwrap(), expected);
        cycle(cpu, *tick, expected.data, Lines::default());
        *tick += 3;
    }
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

const PUSH_A: [Step; 3] = [
    step(0x0200, Opcode, 0x48),
    step(0x0201, DummyRead, 0x68),
    step(0x0100, StackPush, 0x55),
];
const DECIMAL_ADC: (u8, u8) = (0x69, 0);

fn cpu_bytes<P: Profile>(cpu: &Cpu<P>) -> Vec<u8> {
    let mut bytes = Bytes::default();
    cpu.snapshot().put(&mut bytes);
    bytes.0
}

fn compare_uninterrupted<P: Profile>(cpu: &mut Cpu<P>, tick: u64, byte: u8, lines: Lines) {
    let proposal = cpu.proposal().unwrap();
    let mut fused = Cpu::<P>::new(Registers::ZERO);
    fused.load_scalars(&cpu.snapshot());
    fused
        .complete_uninterrupted(
            proposal.id,
            byte,
            lines,
            GrantPins {
                rdy_low: matches!(proposal.direction, Direction::Write(_)),
                ..GrantPins::RELEASED
            },
        )
        .unwrap();
    cycle(cpu, tick, byte, lines);
    assert_eq!(cpu_bytes(&fused), cpu_bytes(cpu));
    assert_eq!(fused.proposal(), cpu.proposal());
    assert!(fused.in_flight().is_none());
}

fn rejected_uninterrupted<P: Profile>(cpu: &mut Cpu<P>, id: u64, pins: GrantPins, error: BusError) {
    let before = cpu_bytes(cpu);
    assert_eq!(
        cpu.complete_uninterrupted(id, 0, Lines::default(), pins),
        Err(error)
    );
    assert_eq!(cpu_bytes(cpu), before);
}

fn uninterrupted_profile<P: Profile>() {
    let mut cpu = Cpu::<P>::new(AT);
    let id = cpu.proposal().unwrap().id;
    rejected_uninterrupted(
        &mut cpu,
        id.wrapping_add(1),
        GrantPins::RELEASED,
        BusError::WrongRequest,
    );
    rejected_uninterrupted(
        &mut cpu,
        id,
        GrantPins {
            rdy_low: true,
            ..GrantPins::RELEASED
        },
        BusError::PhaseNotDue,
    );
    if P::ID == Sally::ID {
        rejected_uninterrupted(
            &mut cpu,
            id,
            GrantPins {
                halt_low: true,
                ..GrantPins::RELEASED
            },
            BusError::PhaseNotDue,
        );
    }
    let mut occupied = Cpu::<P>::new(AT);
    occupied.grant(id, 0, Timing::timed(1, 1, 3)).unwrap();
    rejected_uninterrupted(
        &mut occupied,
        id,
        GrantPins::RELEASED,
        BusError::WrongRequest,
    );
    let mut reset = Cpu::<P>::new(AT);
    reset.reset(true);
    let reset_id = reset.snapshot().id;
    rejected_uninterrupted(
        &mut reset,
        reset_id,
        GrantPins::RELEASED,
        BusError::WrongRequest,
    );

    for (i, phase) in PUSH_A.into_iter().enumerate() {
        let proposal = cpu.proposal().unwrap();
        assert_eq!(proposal.kind, phase.kind);
        assert_eq!(
            proposal.direction,
            if i == 2 {
                Direction::Write(phase.data)
            } else {
                Direction::Read
            }
        );
        if i == 2 && P::ID == Sally::ID {
            rejected_uninterrupted(
                &mut cpu,
                proposal.id,
                GrantPins {
                    halt_low: true,
                    ..GrantPins::RELEASED
                },
                BusError::PhaseNotDue,
            );
        }
        compare_uninterrupted(
            &mut cpu,
            i as u64 * 3,
            phase.data,
            Lines {
                irq_low: i == 1,
                nmi_low: i == 2,
                so_low: false,
            },
        );
    }
    let mut cpu = Cpu::<P>::new(Registers {
        a: 0x79,
        p: D | C,
        ..AT
    });
    compare_uninterrupted(&mut cpu, 0, DECIMAL_ADC.0, Lines::default());
    compare_uninterrupted(&mut cpu, 3, DECIMAL_ADC.1, Lines::default());
    if !cpu.at_instruction_boundary() {
        // The CMOS decimal correction consumes the extra read.
        compare_uninterrupted(&mut cpu, 6, DECIMAL_ADC.1, Lines::default());
    }
    assert!(cpu.at_instruction_boundary());
}

#[test]
fn uninterrupted_cycles_match_the_staged_protocol_on_every_profile() {
    uninterrupted_profile::<M6502>();
    uninterrupted_profile::<M6507>();
    uninterrupted_profile::<Rp2a03>();
    uninterrupted_profile::<Rp2a07>();
    uninterrupted_profile::<Sally>();
    uninterrupted_profile::<M65sc02>();
    uninterrupted_profile::<M65sc02BitOps>();
}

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
            PUSH_A[0],
            PUSH_A[1],
            PUSH_A[2],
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

fn check_branches<P: Profile>() {
    for case in 0..3 {
        for pulse in 0..4 {
            let pc = if case == 2 { 0x12fd } else { 0x0200 };
            let mut cpu = Cpu::<P>::new(Registers {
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
            let target = [0x0202, 0x0204, 0x1301][case];
            check::<P>(
                cpu.proposal().unwrap(),
                step(target, if accepted { DiscardedOpcode } else { Opcode }, 0),
            );
        }
    }
}

#[test]
fn branches_poll_on_fetch_and_crossing_dummy_only() {
    check_branches::<M6502>();
    check_branches::<Rp2a03>();
    check_branches::<Rp2a07>();
}

fn check_mask_changes<P: Profile>() {
    for (bytes, initial, vectors) in [
        (&[0x58, 0][..], I, false),
        (&[0x78, 0][..], 0, true),
        (&[0x28, 0, 0, 0][..], I, false),
        (&[0x28, 0, 0, I][..], 0, true),
        (&[0x40, 0, 0, 0, 0, 2][..], I, true),
        (&[0x40, 0, 0, I, 0, 2][..], 0, false),
    ] {
        let mut cpu = Cpu::<P>::new(Registers { p: initial, ..AT });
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
        let target = if bytes[0] == 0x40 { 0x0200 } else { 0x0201 };
        check::<P>(
            cpu.proposal().unwrap(),
            step(target, if vectors { DiscardedOpcode } else { Opcode }, 0),
        );
    }
}

#[test]
fn mask_changes_poll_the_specified_i() {
    check_mask_changes::<M6502>();
    check_mask_changes::<Rp2a03>();
    check_mask_changes::<Rp2a07>();
}

fn check_nmi_cutoff<P: Profile>(p: u8) {
    for irq in [false, true] {
        for pulse in [4, 5] {
            let mut cpu = Cpu::<P>::new(Registers { p, ..AT });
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
                step(0x01fe, StackPush, p | if irq { 0x20 } else { 0x30 }),
                step(vector, Vector, 0x00),
                step(vector + 1, Vector, 0x80),
            ];
            for (index, expected) in script.into_iter().enumerate() {
                check::<P>(cpu.proposal().unwrap(), expected);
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
            assert_eq!(cpu.registers().p, p | I);
            let mut tick = 27;
            run_steps(
                &mut cpu,
                &mut tick,
                &[step(0x8000, Opcode, 0xea), step(0x8001, DummyRead, 0xea)],
            );
            if pulse == 5 {
                run_steps(
                    &mut cpu,
                    &mut tick,
                    &[
                        step(0x8001, DiscardedOpcode, 0),
                        step(0x8001, DummyRead, 0),
                        step(0x01fd, StackPush, 0x80),
                        step(0x01fc, StackPush, 0x01),
                        step(0x01fb, StackPush, 0x20 | p | I),
                        step(0xfffa, Vector, 0x40),
                        step(0xfffb, Vector, 0x90),
                    ],
                );
                check::<P>(cpu.proposal().unwrap(), step(0x9040, Opcode, 0xea));
            } else {
                check::<P>(cpu.proposal().unwrap(), step(0x8001, Opcode, 0xea));
            }
        }
    }
}

#[test]
fn nmi_cutoff_preserves_vector_pair_and_frame() {
    check_nmi_cutoff::<M6502>(0);
    check_nmi_cutoff::<Rp2a03>(0);
    check_nmi_cutoff::<Rp2a07>(0);
}

fn check_decimal_immediate<P: Profile>(op: u8, input: (u8, u8, u8), expected: (u8, u8)) {
    let (a, operand, carry) = input;
    let (result, flags) = expected;
    let mut cpu = Cpu::<P>::new(Registers {
        a,
        p: D | carry,
        ..AT
    });
    let mut tick = 0;
    run_steps(
        &mut cpu,
        &mut tick,
        &[step(0x0200, Opcode, op), step(0x0201, Operand, operand)],
    );
    assert!(cpu.at_instruction_boundary());
    assert_eq!((cpu.registers().a, cpu.registers().p), (result, D | flags));
}

fn check_ricoh_decimal<P: Profile>() {
    let mut cpu = Cpu::<P>::new(AT);
    let mut tick = 0;
    for (script, flags) in [
        (
            &[step(0x0200, Opcode, 0xf8), step(0x0201, DummyRead, 0)][..],
            D,
        ),
        (
            &[
                step(0x0201, Opcode, 0x08),
                step(0x0202, DummyRead, 0),
                step(0x0100, StackPush, 0x38),
            ][..],
            D,
        ),
        (
            &[step(0x0202, Opcode, 0xd8), step(0x0203, DummyRead, 0)][..],
            0,
        ),
        (
            &[
                step(0x0203, Opcode, 0x28),
                step(0x0204, DummyRead, 0),
                step(0x01ff, DummyRead, 0),
                step(0x0100, StackPull, 0x38),
            ][..],
            D,
        ),
    ] {
        run_steps(&mut cpu, &mut tick, script);
        assert_eq!(cpu.registers().p, flags);
    }
    check_nmi_cutoff::<P>(D);

    check_decimal_immediate::<P>(0x69, (0x79, 0x00, C), (0x7a, 0));
    check_decimal_immediate::<P>(0xe9, (0xba, 0x1b, 0), (0x9e, N | C));
    check_decimal_immediate::<P>(0x6b, (0x7f, 0x7f, C), (0xbf, N | V));

    // RRA shifts out a zero carry before ADC. ISC increments $FE before SBC.
    for (op, a, carry, old, new, result, flags) in [
        (0x67, 0x79, C, 0x02, 0x81, 0xfa, N),
        (0xe7, 0x00, 0, 0xfe, 0xff, 0x00, Z),
    ] {
        let mut cpu = Cpu::<P>::new(Registers {
            a,
            p: D | carry,
            ..AT
        });
        let mut tick = 0;
        run_steps(
            &mut cpu,
            &mut tick,
            &[
                step(0x0200, Opcode, op),
                step(0x0201, Operand, 0x10),
                step(0x0010, DataRead, old),
                step(0x0010, DummyWrite, old),
                step(0x0010, DataWrite, new),
            ],
        );
        assert!(cpu.at_instruction_boundary());
        assert_eq!((cpu.registers().a, cpu.registers().p), (result, D | flags));
    }
}

#[test]
fn ricoh_ignores_decimal_flag_while_preserving_d_bit() {
    check_ricoh_decimal::<Rp2a03>();
    check_ricoh_decimal::<Rp2a07>();
    check_decimal_immediate::<M6502>(DECIMAL_ADC.0, (0x79, DECIMAL_ADC.1, C), (0x80, N | V));
    check_decimal_immediate::<M6502>(0xe9, (0xba, 0x1b, 0), (0x98, N | C));
}

fn hold_ricoh_read<P: Profile>(cpu: &mut Cpu<P>, tick: &mut u64, retry_pin: u16) {
    let initial = cpu.proposal().unwrap();
    assert!(initial.hold_eligible);
    assert_eq!(initial.pin_sync, None);
    assert_eq!(initial.pin_address, initial.logical_address);
    let registers = cpu.registers();
    for _ in 0..2 {
        let pending = cpu.proposal().unwrap();
        assert!(pending.would_read_now());
        cpu.hold(pending.id, Lines::default()).unwrap();
        *tick += 3;
        *cpu = reload(cpu);
        assert_eq!(
            cpu.proposal(),
            Some(Proposal {
                pin_address: retry_pin,
                ..initial
            })
        );
        assert_eq!(cpu.registers(), registers);
        assert!(cpu.was_held());
        assert!(cpu.in_flight().is_none());
    }
}

fn complete_ricoh_write<P: Profile>(cpu: &mut Cpu<P>, tick: u64, expected: Step) {
    let proposal = cpu.proposal().unwrap();
    check::<P>(proposal, expected);
    assert!(!proposal.hold_eligible && !proposal.would_read_now());
    #[cfg(not(debug_assertions))]
    {
        let before = cpu.snapshot();
        assert_eq!(
            cpu.hold(proposal.id, Lines::default()),
            Err(BusError::IneligibleHold)
        );
        assert_eq!(cpu.snapshot(), before);
    }
    cycle(cpu, tick, expected.data, Lines::default());
}

fn check_ricoh_dma<P: Profile>() {
    // A pending DMA request must let both INC writes and every stack push
    // proceed. It can stop the following opcode, pull or vector read.
    let script = [
        step(0x0200, Opcode, 0xe6),
        step(0x0201, Operand, 0x10),
        step(0x0010, DataRead, 0x7f),
        step(0x0010, DummyWrite, 0x7f),
        step(0x0010, DataWrite, 0x80),
        step(0x0202, Opcode, 0x48),
        step(0x0203, DummyRead, 0),
        step(0x0100, StackPush, 0x55),
        step(0x0203, Opcode, 0x68),
        step(0x0204, DummyRead, 0),
        step(0x01ff, DummyRead, 0),
        step(0x0100, StackPull, 0x55),
        step(0x0204, Opcode, 0x00),
        step(0x0205, DummyRead, 0),
        step(0x0100, StackPush, 0x02),
        step(0x01ff, StackPush, 0x06),
        step(0x01fe, StackPush, 0x30),
        step(0xfffe, Vector, 0x00),
        step(0xffff, Vector, 0x80),
    ];
    let mut cpu = Cpu::<P>::new(AT);
    let mut tick = 0;
    for expected in script {
        if is_write(expected.kind) {
            complete_ricoh_write(&mut cpu, tick, expected);
        } else {
            check::<P>(cpu.proposal().unwrap(), expected);
            hold_ricoh_read(&mut cpu, &mut tick, expected.address);
            cycle(&mut cpu, tick, expected.data, Lines::default());
        }
        tick += 3;
        assert!(!cpu.was_held());
    }
    check::<P>(cpu.proposal().unwrap(), step(0x8000, Opcode, 0xea));
    let (baseline, baseline_ticks) = trace(Cpu::<P>::new(AT), &script, |_| 0);
    assert_eq!(cpu.snapshot(), baseline);
    assert_eq!(tick, baseline_ticks + 13 * 2 * 3);
}

fn check_ricoh_dma_unstable_stores<P: Profile>() {
    // U-1402 / section 8 (medium for Ricoh revisions). Split A and X so
    // an X-only mask would drive a different destination for SHA and TAS.
    for (op, x, y) in [
        (0x93, 0x3f, 1),
        (0x9b, 0x3f, 1),
        (0x9c, 1, 0x1d),
        (0x9e, 0x1d, 1),
        (0x9f, 0x3f, 1),
    ] {
        for hold_dummy in [false, true] {
            let mut cpu = Cpu::<P>::new(Registers {
                a: 0x5d,
                x,
                y,
                p: V | C,
                ..AT
            });
            let (prefix, operand) = if op == 0x93 {
                (
                    &[
                        step(0x0200, Opcode, op),
                        step(0x0201, Operand, 0x80),
                        step(0x0080, DataRead, 0xff),
                        step(0x0081, DataRead, 0x12),
                    ][..],
                    0x0201,
                )
            } else {
                (
                    &[
                        step(0x0200, Opcode, op),
                        step(0x0201, Operand, 0xff),
                        step(0x0202, Operand, 0x12),
                    ][..],
                    0x0202,
                )
            };
            let mut tick = 0;
            for &expected in prefix {
                check::<P>(cpu.proposal().unwrap(), expected);
                if !hold_dummy && expected.address == operand {
                    hold_ricoh_read(&mut cpu, &mut tick, operand);
                }
                cycle(&mut cpu, tick, expected.data, Lines::default());
                tick += 3;
            }

            let dummy = cpu.proposal().unwrap();
            check::<P>(dummy, step(0x1200, DummyRead, 0));
            assert!(dummy.would_read_now());
            if hold_dummy {
                hold_ricoh_read(&mut cpu, &mut tick, 0x1100);
            }
            cycle(&mut cpu, tick, 0, Lines::default());
            let value = if hold_dummy { 0x1d } else { 0x11 };
            complete_ricoh_write(&mut cpu, tick + 3, step(0x1100, DataWrite, value));
            assert!(cpu.at_instruction_boundary());
            assert_eq!(cpu.registers().s, if op == 0x9b { 0x1d } else { AT.s });
            assert_eq!(cpu.registers().p, V | C);
        }
    }
}

#[test]
fn ricoh_dma_holds_reads_only_and_preserves_contract() {
    check_ricoh_dma::<Rp2a03>();
    check_ricoh_dma::<Rp2a07>();
    check_ricoh_dma_unstable_stores::<Rp2a03>();
    check_ricoh_dma_unstable_stores::<Rp2a07>();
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
