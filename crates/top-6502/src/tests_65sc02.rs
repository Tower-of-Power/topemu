// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::{vec, vec::Vec};

use top_state::{Pod, Put, StateError, Stateful, scalar_hash};

use crate::{
    AccessKind::{
        self, DataRead, DataWrite, DiscardedOpcode, DummyRead, DummyWrite, Opcode, Operand,
        StackPull, StackPush, Vector,
    },
    BusError, Cpu, Direction, Lines, M65sc02, M65sc02BitOps, M6502, Profile, Proposal, Registers,
    Snapshot, Timing,
    alu::{C, D, I, N, V, Z},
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
    assert_eq!(proposal.pin_sync, None);
    assert!(proposal.hold_eligible);
    assert_eq!(proposal.would_read_now(), !is_write(expected.kind));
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
    cpu.grant(id, tick, Timing::timed(tick + 4, tick + 4, tick + 5))
        .unwrap();
    *cpu = reload(cpu);
    cpu.sample(id, tick + 4, lines).unwrap();
    *cpu = reload(cpu);
    let transfer = cpu.effect(id, tick + 4, |_| data).unwrap();
    assert_eq!(transfer.proposal, proposal);
    assert_eq!(transfer.data, data);
    *cpu = reload(cpu);
    assert_eq!(cpu.complete(id, tick + 5), Ok(5));
    assert_eq!(cpu.complete(id, tick + 5), Err(BusError::WrongRequest));
}

fn run_script<P: Profile>(cpu: &mut Cpu<P>, script: &[Step], lines: Lines) {
    let mut tick = 0;
    for &expected in script {
        check::<P>(cpu.proposal().unwrap(), expected);
        cycle(cpu, tick, expected.data, lines);
        tick += 5;
    }
}

fn run_ram<P: Profile>(cpu: &mut Cpu<P>, ram: &mut [u8], max_cycles: usize) -> usize {
    let mut cycles = 0;
    let mut tick = 0;
    while cycles < max_cycles {
        let proposal = cpu.proposal().unwrap();
        let addr = usize::from(proposal.logical_address);
        let data = match proposal.direction {
            Direction::Read => ram[addr],
            Direction::Write(byte) => {
                ram[addr] = byte;
                byte
            }
        };
        cycle(cpu, tick, data, Lines::default());
        tick += 5;
        cycles += 1;
        if cpu.at_instruction_boundary() && ram[usize::from(cpu.registers().pc)] == 0x00 {
            break;
        }
    }
    cycles
}

const AT: Registers = Registers {
    pc: 0x0200,
    a: 0x55,
    x: 0x01,
    y: 0x02,
    s: 0xff,
    p: 0,
};

fn hold_at_cut<P: Profile>(cut: u64, is_write_cycle: bool) -> (Snapshot, [u64; 4], u8) {
    let mut cpu = Cpu::<P>::new(AT);
    if is_write_cycle {
        run_script(
            &mut cpu,
            &[step(0x0200, Opcode, 0x85), step(0x0201, Operand, 0x42)],
            Lines::default(),
        );
    }
    let request = cpu.proposal().unwrap();
    assert!(request.hold_eligible);
    assert_eq!(request.would_read_now(), !is_write_cycle);
    let mut event_ticks = [u64::MAX; 4];
    let mut observed = 0;
    for tick in 0..=10 {
        if tick == cut {
            cpu = reload(&cpu);
        }
        match tick {
            0 | 1 => {
                cpu.hold(request.id, Lines::default()).unwrap();
                assert!(cpu.was_held());
                assert_eq!(cpu.proposal(), Some(request));
            }
            2 => {
                cpu.grant(request.id, 2, Timing::timed(8, 4, 10)).unwrap();
                event_ticks[0] = 2;
            }
            4 => {
                cpu.sample(request.id, 4, Lines::default()).unwrap();
                event_ticks[1] = 4;
            }
            8 => {
                let transfer = cpu
                    .effect(request.id, 8, |proposal| {
                        observed = match proposal.direction {
                            Direction::Write(byte) => byte,
                            Direction::Read => 0xea,
                        };
                        observed
                    })
                    .unwrap();
                assert_eq!(transfer.data, observed);
                event_ticks[2] = 8;
            }
            10 => {
                assert_eq!(cpu.complete(request.id, 10), Ok(8));
                assert!(!cpu.was_held());
                event_ticks[3] = 10;
            }
            _ => {}
        }
    }
    (cpu.snapshot(), event_ticks, observed)
}

#[test]
fn lynx_cpu_hold_reads_writes_and_resumable_receipt() {
    for is_write_cycle in [false, true] {
        let base_i = hold_at_cut::<M65sc02>(11, is_write_cycle);
        let base_ii = hold_at_cut::<M65sc02BitOps>(11, is_write_cycle);
        assert_eq!(base_i.1, [2, 4, 8, 10]);
        assert_eq!(base_ii.1, [2, 4, 8, 10]);
        assert_eq!(base_i.2, if is_write_cycle { 0x55 } else { 0xea });
        assert_eq!(base_ii.2, base_i.2);
        for cut in 0..=10 {
            assert_eq!(hold_at_cut::<M65sc02>(cut, is_write_cycle), base_i);
            assert_eq!(hold_at_cut::<M65sc02BitOps>(cut, is_write_cycle), base_ii);
        }
    }

    // Profiles have distinct snapshot identities and ignore NMI / SO pins.
    let mut cpu_i = Cpu::<M65sc02>::new(AT);
    let mut cpu_ii = Cpu::<M65sc02BitOps>::new(AT);
    assert_eq!(cpu_i.restore(&cpu_ii.snapshot()), Err(StateError::Identity));
    assert_eq!(cpu_ii.restore(&cpu_i.snapshot()), Err(StateError::Identity));
    assert_eq!(
        cpu_i.restore(&Cpu::<M6502>::new(AT).snapshot()),
        Err(StateError::Identity)
    );
    let nmi_so = Lines {
        irq_low: false,
        nmi_low: true,
        so_low: true,
    };
    run_script(
        &mut cpu_i,
        &[step(0x0200, Opcode, 0xea), step(0x0201, DummyRead, 0xea)],
        nmi_so,
    );
    assert_eq!(cpu_i.registers().p, 0);
    assert_eq!(cpu_i.proposal().unwrap().kind, Opcode);
}

fn run_cpu_lnx_test7<P: Profile>() -> [u8; 4] {
    // Mirrors cpu.lnx test 7 at zero-page $EA:
    //   1) $07 $EA on $FF -> FF (Lynx I) vs FE (Lynx II)
    //   2) $87 $EA on $00 -> 00 (Lynx I) vs 01 (Lynx II)
    //   3) $0F $EA $03 with $EA = $FE (branch skips INC A) -> 02 vs 01
    //   4) $8F $EA $03 with $EA = $01 (branch skips INC A) -> 02 vs 01
    let mut out = [0u8; 4];

    for (slot, (op, initial)) in [(0x07, 0xff), (0x87, 0x00)].into_iter().enumerate() {
        let mut ram = vec![0u8; 65_536];
        ram[0x00ea] = initial;
        ram[0x0200] = op;
        ram[0x0201] = 0xea;
        ram[0x0202] = 0x00;
        let mut cpu = Cpu::<P>::new(AT);
        run_ram(&mut cpu, &mut ram, 16);
        out[slot] = ram[0x00ea];
    }

    for (slot, (op, initial)) in [(0x0f, 0xfe), (0x8f, 0x01)].into_iter().enumerate() {
        let mut ram = vec![0u8; 65_536];
        ram[0x00ea] = initial;
        ram[0x0200] = op;
        ram[0x0201] = 0xea;
        ram[0x0202] = 0x03; // 1-cycle NOP on Lynx I; +3 displacement on Lynx II
        ram[0x0203] = 0x1a; // INC A (runs only on Lynx I)
        ram[0x0204] = 0xea;
        ram[0x0205] = 0x03;
        ram[0x0206] = 0x00;
        let mut cpu = Cpu::<P>::new(Registers { a: 0x01, ..AT });
        run_ram(&mut cpu, &mut ram, 32);
        out[slot + 2] = cpu.registers().a;
    }

    out
}

#[test]
fn lynx_cpu_model_probe_cpu_lnx_test7() {
    assert_eq!(run_cpu_lnx_test7::<M65sc02>(), [0xff, 0x00, 0x02, 0x02]);
    assert_eq!(
        run_cpu_lnx_test7::<M65sc02BitOps>(),
        [0xfe, 0x01, 0x01, 0x01]
    );
}

#[test]
fn cb_db_and_one_cycle_nops_fall_through_and_suppress_irq() {
    let irq = Lines {
        irq_low: true,
        ..Lines::default()
    };
    for &op in &[0x03, 0x0b, 0xcb, 0xdb, 0xeb] {
        // With IRQ clear, masked (I=1), and held (I=0), $CB/$DB and x3/xB
        // retire in 1 cycle and suppress IRQ entry until an $EA control block.
        for (p, lines) in [(0, Lines::default()), (I, irq), (0, irq)] {
            let mut cpu = Cpu::<M65sc02>::new(Registers { p, ..AT });
            run_script(
                &mut cpu,
                &[
                    step(0x0200, Opcode, op),
                    step(0x0201, Opcode, op),
                    step(0x0202, Opcode, 0xea),
                    step(0x0203, DummyRead, 0xea),
                ],
                lines,
            );
            let expected_kind = if p == 0 && lines.irq_low {
                DiscardedOpcode
            } else {
                Opcode
            };
            assert_eq!(cpu.proposal().unwrap().kind, expected_kind);
            assert_eq!(cpu.registers().pc, 0x0203);
        }
    }
    // On Lynx I, $07 and $0F are also 1-cycle IRQ-suppressing NOPs.
    let mut cpu = Cpu::<M65sc02>::new(AT);
    run_script(
        &mut cpu,
        &[step(0x0200, Opcode, 0x07), step(0x0201, Opcode, 0x0f)],
        irq,
    );
    assert_eq!(cpu.proposal().unwrap().kind, Opcode);
    assert_eq!(cpu.registers().pc, 0x0202);
}

#[test]
fn irq_polling_through_cli_sei_plp_rti_and_d_clear() {
    let irq = Lines {
        irq_low: true,
        ..Lines::default()
    };

    // Held IRQ: CLI followed by INC zp completes INC before IRQ entry.
    let mut cpu = Cpu::<M65sc02BitOps>::new(Registers { p: I | D, ..AT });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x58), // CLI
            step(0x0201, DummyRead, 0xe6),
            step(0x0201, Opcode, 0xe6), // INC $10
            step(0x0202, Operand, 0x10),
            step(0x0010, DataRead, 0x41),
            step(0x0010, DummyRead, 0x99),
            step(0x0010, DataWrite, 0x42),
            // IRQ entry: F!, D(U), push PCH, PCL, P (old D=1, I=0, B=0), vector
            step(0x0203, DiscardedOpcode, 0xea),
            step(0x0203, DummyRead, 0xea),
            step(0x01ff, StackPush, 0x02),
            step(0x01fe, StackPush, 0x03),
            step(0x01fd, StackPush, D | 0x20),
            step(0xfffe, Vector, 0x34),
            step(0xffff, Vector, 0x12),
        ],
        irq,
    );
    assert_eq!(cpu.registers().pc, 0x1234);
    assert_eq!(cpu.registers().p, I); // D cleared, I set

    // SEI with old I=0 still selects IRQ at opcode fetch.
    let mut cpu = Cpu::<M65sc02>::new(Registers { p: 0, ..AT });
    run_script(
        &mut cpu,
        &[step(0x0200, Opcode, 0x78), step(0x0201, DummyRead, 0xea)],
        irq,
    );
    assert_eq!(cpu.proposal().unwrap().kind, DiscardedOpcode);

    // PLP restoring I=0 delays IRQ; PLP setting I=1 still takes IRQ.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        p: I,
        s: 0xfe,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x28),
            step(0x0201, DummyRead, 0xea),
            step(0x01fe, DummyRead, 0x00),
            step(0x01ff, StackPull, 0x00),
        ],
        irq,
    );
    assert_eq!(cpu.proposal().unwrap().kind, Opcode);

    // RTI restoring I=0 and D=1 selects asserted IRQ at RTI completion.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        p: I,
        s: 0xfc,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x40),
            step(0x0201, DummyRead, 0xea),
            step(0x01fc, DummyRead, 0x00),
            step(0x01fd, StackPull, D),
            step(0x01fe, StackPull, 0x00),
            step(0x01ff, StackPull, 0x40),
        ],
        irq,
    );
    assert_eq!(cpu.registers().pc, 0x4000);
    assert_eq!(cpu.registers().p, D);
    assert_eq!(cpu.proposal().unwrap().kind, DiscardedOpcode);
}

#[test]
fn brk_irq_collision_and_reset_clear_decimal() {
    let irq = Lines {
        irq_low: true,
        ..Lines::default()
    };

    // IRQ coinciding with BRK fetch: complete BRK, then enter IRQ at BRK target
    // with post-BRK I=1 and D=0.
    let mut cpu = Cpu::<M65sc02BitOps>::new(Registers { p: D, ..AT });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x00),
            step(0x0201, DummyRead, 0xea),
            step(0x01ff, StackPush, 0x02),
            step(0x01fe, StackPush, 0x02),
            step(0x01fd, StackPush, D | 0x30),
            step(0xfffe, Vector, 0x00),
            step(0xffff, Vector, 0x50),
            // Selected IRQ immediately enters at $5000 with post-BRK I=1, D=0.
            step(0x5000, DiscardedOpcode, 0xea),
            step(0x5000, DummyRead, 0xea),
            step(0x01fc, StackPush, 0x50),
            step(0x01fb, StackPush, 0x00),
            step(0x01fa, StackPush, I | 0x20),
            step(0xfffe, Vector, 0x00),
            step(0xffff, Vector, 0x60),
        ],
        irq,
    );
    assert_eq!(cpu.registers().pc, 0x6000);
    assert_eq!(cpu.registers().p, I);
    assert_eq!(cpu.proposal().unwrap().kind, Opcode);

    // IRQ asserted after BRK fetch waits while I is set.
    let mut cpu = Cpu::<M65sc02BitOps>::new(Registers { p: D, ..AT });
    cycle(&mut cpu, 0, 0x00, Lines::default());
    run_script(
        &mut cpu,
        &[
            step(0x0201, DummyRead, 0xea),
            step(0x01ff, StackPush, 0x02),
            step(0x01fe, StackPush, 0x02),
            step(0x01fd, StackPush, D | 0x30),
            step(0xfffe, Vector, 0x00),
            step(0xffff, Vector, 0x50),
        ],
        irq,
    );
    assert_eq!(cpu.registers().pc, 0x5000);
    assert_eq!(cpu.registers().p, I);
    assert_eq!(cpu.proposal().unwrap().kind, Opcode);

    // Reset clears D, sets I, and reads $FFFC/$FFFD.
    let mut cpu = Cpu::<M65sc02>::new(Registers { p: D, s: 0, ..AT });
    cpu.reset(true);
    assert!(cpu.proposal().is_none());
    cpu.reset(false);
    run_script(
        &mut cpu,
        &[
            step(0x0200, DiscardedOpcode, 0xea),
            step(0x0200, DummyRead, 0xea),
            step(0x0100, DummyRead, 0x00),
            step(0x01ff, DummyRead, 0x00),
            step(0x01fe, DummyRead, 0x00),
            step(0xfffc, Vector, 0x00),
            step(0xfffd, Vector, 0xfe),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().pc, 0xfe00);
    assert_eq!(cpu.registers().s, 0xfd);
    assert_eq!(cpu.registers().p, I);
}

#[test]
fn cmos_decimal_mode_extra_cycle_flags_and_invalid_digits() {
    // Immediate ADC with D=1 takes 3 cycles (extra D($007F)) and computes valid N/Z.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x79,
        p: D | C,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x69),
            step(0x0201, Operand, 0x00),
            step(0x007f, DummyRead, 0xaa),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x80);
    assert_eq!(cpu.registers().p, N | V | D);

    // 0x99 + 0x01 with D=1 -> 0x00 with Z=1, C=1, N=0.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x99,
        p: D,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x65),
            step(0x0201, Operand, 0x20),
            step(0x0020, DataRead, 0x01),
            step(0x0020, DummyRead, 0xff),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x00);
    assert_eq!(cpu.registers().p, D | Z | C);

    // Immediate SBC with D=1 takes 3 cycles (extra D($0000)); invalid digit
    // 0x20 - 0x0F - 1 = 0x10 - 0x06 = 0x0A (CMOS rule, distinct from NMOS 0x1A).
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x20,
        p: D,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0xe9),
            step(0x0201, Operand, 0x0f),
            step(0x0000, DummyRead, 0x55),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x0a);
    assert_eq!(cpu.registers().p, D | C);

    // Binary ADC (D=0) takes only 2 cycles.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x09,
        p: 0,
        ..AT
    });
    run_script(
        &mut cpu,
        &[step(0x0200, Opcode, 0x69), step(0x0201, Operand, 0x01)],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x0a);
    assert_eq!(cpu.proposal().unwrap().kind, Opcode);
}

#[test]
fn cmos_rmw_dummy_read_tsb_trb_and_jmp_indirect() {
    // TSB zp uses R(E), D(E), W(E, new) and keeps the first read as input.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x0f,
        p: N | V,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x04),
            step(0x0201, Operand, 0x30),
            step(0x0030, DataRead, 0xa0),
            step(0x0030, DummyRead, 0x00), // different byte discarded
            step(0x0030, DataWrite, 0xaf),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().p, N | V | Z);

    // TRB abs clears A bits and sets Z from (A & old) == 0.
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        a: 0x33,
        p: Z,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x1c),
            step(0x0201, Operand, 0x40),
            step(0x0202, Operand, 0x12),
            step(0x1240, DataRead, 0xf1),
            step(0x1240, DummyRead, 0x00),
            step(0x1240, DataWrite, 0xc0),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().p, 0);

    // JMP ($12FF): 6 cycles, D($1200) then R($1300) fixes the NMOS page bug.
    let mut cpu = Cpu::<M65sc02>::new(AT);
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x6c),
            step(0x0201, Operand, 0xff),
            step(0x0202, Operand, 0x12),
            step(0x12ff, DataRead, 0x78),
            step(0x1200, DummyRead, 0x99),
            step(0x1300, DataRead, 0x56),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().pc, 0x5678);

    // JMP ($12FE,X) with X=2: 6 cycles, D(Q+1) then R($1300), R($1301).
    let mut cpu = Cpu::<M65sc02>::new(Registers { x: 2, ..AT });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x7c),
            step(0x0201, Operand, 0xfe),
            step(0x0202, Operand, 0x12),
            step(0x0201, DummyRead, 0xfe),
            step(0x1300, DataRead, 0xbc),
            step(0x1301, DataRead, 0x9a),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().pc, 0x9abc);
}

#[test]
fn reserved_nops_and_lynx_indexed_timing_exceptions() {
    // 2B/2c NOP ($02), 2B/3c ($44), 2B/4c ($54), 3B/4c ($DC), 3B/8c ($5C).
    let mut cpu = Cpu::<M65sc02>::new(Registers { x: 0x05, ..AT });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x02),
            step(0x0201, DummyRead, 0xaa),
            step(0x0202, Opcode, 0x44),
            step(0x0203, DummyRead, 0x30),
            step(0x0030, DummyRead, 0xbb),
            step(0x0204, Opcode, 0x54),
            step(0x0205, DummyRead, 0xfe),
            step(0x00fe, DummyRead, 0xcc),
            step(0x0003, DummyRead, 0xdd),
            step(0x0206, Opcode, 0xdc),
            step(0x0207, DummyRead, 0x11),
            step(0x0208, DummyRead, 0x22),
            step(0x0208, DummyRead, 0x22),
            step(0x0209, Opcode, 0x5c),
            step(0x020a, DummyRead, 0x42),
            step(0x020b, DummyRead, 0x99),
            step(0xff42, DummyRead, 0x10),
            step(0xffff, DummyRead, 0xfe),
            step(0xffff, DummyRead, 0xfe),
            step(0xffff, DummyRead, 0xfe),
            step(0xffff, DummyRead, 0xfe),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().pc, 0x020c);
    assert!(!cpu.jammed());

    // Lynx fixed indexed timing: crossing (zp),Y (5c), crossing abs,X read (4c),
    // crossing abs,X shift (6c), while INC abs,X keeps D(Q+2) (7c) and STZ abs,X
    // keeps D(Q+2) (5c).
    let mut cpu = Cpu::<M65sc02>::new(Registers {
        x: 0x10,
        y: 0x10,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            // LDA ($40),Y crossing $12F8 + $10 = $1308 -> 5 cycles (no cycle 5 dummy)
            step(0x0200, Opcode, 0xb1),
            step(0x0201, Operand, 0x40),
            step(0x0040, DataRead, 0xf8),
            step(0x0041, DataRead, 0x12),
            step(0x1308, DataRead, 0x77),
            // BIT $12F8,X crossing -> 4 cycles (no cycle 4 dummy)
            step(0x0202, Opcode, 0x3c),
            step(0x0203, Operand, 0xf8),
            step(0x0204, Operand, 0x12),
            step(0x1308, DataRead, 0xc0),
            // ASL $12F8,X crossing -> 6 cycles (no cycle 4 dummy)
            step(0x0205, Opcode, 0x1e),
            step(0x0206, Operand, 0xf8),
            step(0x0207, Operand, 0x12),
            step(0x1308, DataRead, 0x40),
            step(0x1308, DummyRead, 0x40),
            step(0x1308, DataWrite, 0x80),
            // INC $1200,X non-crossing -> 7 cycles (keeps D(Q+2))
            step(0x0208, Opcode, 0xfe),
            step(0x0209, Operand, 0x00),
            step(0x020a, Operand, 0x12),
            step(0x020a, DummyRead, 0x12),
            step(0x1210, DataRead, 0x09),
            step(0x1210, DummyRead, 0x09),
            step(0x1210, DataWrite, 0x0a),
            // STZ $1200,X -> 5 cycles (keeps D(Q+2))
            step(0x020b, Opcode, 0x9e),
            step(0x020c, Operand, 0x00),
            step(0x020d, Operand, 0x12),
            step(0x020d, DummyRead, 0x12),
            step(0x1210, DataWrite, 0x00),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x77);
    assert_eq!(cpu.registers().pc, 0x020e);
}

#[test]
fn cmos_additions_bit_imm_zp_indirect_stack_and_bbr_bbs() {
    // BIT #imm affects Z only, preserving N and V; (zp) wraps $FF -> $00.
    let mut cpu = Cpu::<M65sc02BitOps>::new(Registers {
        a: 0x01,
        x: 0x33,
        y: 0x44,
        p: N | V,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x0200, Opcode, 0x89),
            step(0x0201, Operand, 0x00), // BIT #$00 -> Z=1, N/V preserved
            step(0x0202, Opcode, 0xb2),
            step(0x0203, Operand, 0xff), // LDA ($FF) wraps pointer to $00
            step(0x00ff, DataRead, 0x10),
            step(0x0000, DataRead, 0x30),
            step(0x3010, DataRead, 0x5a),
            step(0x0204, Opcode, 0xda), // PHX
            step(0x0205, DummyRead, 0x00),
            step(0x01ff, StackPush, 0x33),
            step(0x0205, Opcode, 0x7a), // PLY (loads 0x33 into Y)
            step(0x0206, DummyRead, 0x00),
            step(0x01fe, DummyRead, 0x00),
            step(0x01ff, StackPull, 0x33),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().a, 0x5a);
    assert_eq!(cpu.registers().y, 0x33);
    assert_eq!(cpu.registers().p, V); // BIT preserved V; LDA/PLY updated N/Z only

    // BBR0 taken across page (7 cycles: F, O, R(z), D(z), O, D(U), D(U)).
    // First read supplies bit 0 = 0; dummy read returns 0xFF and is ignored.
    let mut cpu = Cpu::<M65sc02BitOps>::new(Registers {
        pc: 0x02fb,
        p: N | C,
        ..AT
    });
    run_script(
        &mut cpu,
        &[
            step(0x02fb, Opcode, 0x0f),
            step(0x02fc, Operand, 0x20),
            step(0x0020, DataRead, 0xfe),
            step(0x0020, DummyRead, 0xff),
            step(0x02fd, Operand, 0x10),
            step(0x02fe, DummyRead, 0xaa),
            step(0x02fe, DummyRead, 0xaa),
        ],
        Lines::default(),
    );
    assert_eq!(cpu.registers().pc, 0x030e);
    assert_eq!(cpu.registers().p, N | C); // BBR does not change P
}
