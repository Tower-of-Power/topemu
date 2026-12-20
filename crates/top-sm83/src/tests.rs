// SPDX-License-Identifier: MPL-2.0
use crate::{
    BusEvent, Completion, CycleError, Dormant, Effect, Idu, Inputs, Kind, Model, Proposal,
    Registers, Role, Sm83, Timing,
};

const QUIET: Inputs = Inputs {
    ie: 0,
    interrupt_flags: 0,
    joypad_wake: false,
    speed_armed: false,
};
const IRQ: Inputs = Inputs {
    ie: 0x1f,
    interrupt_flags: 0x15,
    ..QUIET
};

fn new(regs: Registers) -> Sm83 {
    Sm83::new(Model::Dmg, regs)
}

fn cycle(cpu: &mut Sm83, data: u8, inputs: Inputs) -> (Proposal, Completion) {
    cycle_with_if(cpu, data, inputs, 0)
}

fn cycle_with_if(
    cpu: &mut Sm83,
    data: u8,
    inputs: Inputs,
    if_before_write: u8,
) -> (Proposal, Completion) {
    let p = cpu.proposal().unwrap();
    let timing = Timing {
        start: 0,
        effect: (p.kind != Kind::Internal).then_some(12),
        end: 16,
    };
    cpu.grant(p.seq, timing).unwrap();
    if let Some(edge) = timing.effect {
        cpu.effect(
            p.seq,
            edge,
            Effect {
                data,
                if_before_write,
            },
        )
        .unwrap();
    }
    let output = cpu.complete(p.seq, timing.end, inputs).unwrap();
    (p, output)
}

fn fetch(cpu: &mut Sm83, op: u8, inputs: Inputs) -> Proposal {
    let p = cycle(cpu, op, inputs).0;
    assert_eq!((p.kind, p.role), (Kind::Fetch, Role::Opcode));
    p
}

fn assert_row(p: Proposal, kind: Kind, addr: u16, data: u8) {
    assert_eq!((p.kind, p.addr, p.data), (kind, addr, data));
}

#[test]
fn daa_uses_original_a_and_masks_flags() {
    for (a, f, adjusted, flags) in [
        (0x99, 0x20, 0x9f, 0x00),
        (0x9a, 0x00, 0x00, 0x90),
        (0x9f, 0x00, 0x05, 0x10),
        (0x00, 0x60, 0xfa, 0x40),
        (0x66, 0x70, 0x00, 0xd0),
        (0x01, 0x50, 0xa1, 0x50),
    ] {
        let mut cpu = new(Registers {
            a,
            f: f | 0x0f,
            ..Registers::default()
        });
        assert_eq!(cpu.registers().f, f);
        fetch(&mut cpu, 0x27, QUIET);
        assert_eq!((cpu.registers().a, cpu.registers().f), (adjusted, flags));
    }
}

#[test]
fn af_pop_masks_and_push_keeps_low_nibble_zero() {
    let mut cpu = new(Registers {
        sp: 0xffff,
        ..Registers::default()
    });
    fetch(&mut cpu, 0xf1, QUIET);
    assert_row(cycle(&mut cpu, 0xaf, QUIET).0, Kind::Read, 0xffff, 0);
    assert_row(cycle(&mut cpu, 0x72, QUIET).0, Kind::Read, 0, 0);
    assert_eq!((cpu.registers().a, cpu.registers().f), (0x72, 0xa0));

    fetch(&mut cpu, 0xf5, QUIET);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Internal, 1, 0);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Write, 0, 0x72);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Write, 0xffff, 0xa0);
    assert_eq!(cpu.registers().sp, 0xffff);
}

#[test]
fn ei_waits_one_instruction_and_di_cancels_it() {
    let mut cpu = new(Registers::default());
    fetch(&mut cpu, 0xfb, IRQ);
    assert!(cpu.ei_armed());
    assert!(!cpu.ime());
    fetch(&mut cpu, 0xf3, IRQ);
    assert!(!cpu.ei_armed());
    assert!(!cpu.ime());

    fetch(&mut cpu, 0xfb, IRQ);
    fetch(&mut cpu, 0xfb, IRQ);
    assert!(cpu.ime());
    assert!(!cpu.ei_armed());
    assert_eq!(cpu.proposal().unwrap().role, Role::Dispatch);
}

#[test]
fn reti_and_cb_prefix_have_distinct_interrupt_boundaries() {
    let mut cpu = new(Registers {
        sp: 0x9000,
        ..Registers::default()
    });
    fetch(&mut cpu, 0xd9, IRQ);
    cycle(&mut cpu, 0x34, IRQ);
    cycle(&mut cpu, 0x12, IRQ);
    assert!(!cpu.ime());
    assert_row(cycle(&mut cpu, 0, IRQ).0, Kind::Internal, 0, 0);
    assert!(cpu.ime());
    assert_row(cpu.proposal().unwrap(), Kind::Fetch, 0x1234, 0);
    assert_eq!(cpu.proposal().unwrap().role, Role::Dispatch);

    cpu.reset(Registers {
        b: 0x80,
        ..Registers::default()
    });
    cpu.load_interrupt_state(true, false).unwrap();
    fetch(&mut cpu, 0xcb, IRQ);
    fetch(&mut cpu, 0x00, IRQ);
    assert_eq!(cpu.registers().b, 1);
    assert_eq!(cpu.registers().f, 0x10);
    assert_eq!(cpu.proposal().unwrap().role, Role::Dispatch);
}

#[test]
fn halt_bug_latches_irq_at_opcode_fetch_and_duplicates_next_read() {
    let mut cpu = Sm83::new(Model::Cgb, Registers::default());
    fetch(&mut cpu, 0x76, IRQ);
    let p = cycle(&mut cpu, 0x06, QUIET).0;
    assert_row(p, Kind::Read, 1, 0);
    assert_eq!(p.role, Role::Dummy);
    assert_eq!(cpu.ir(), 0x06);
    let p = fetch(&mut cpu, 0x06, QUIET);
    assert_eq!((p.addr, p.idu), (1, Idu::None));
    assert_row(cycle(&mut cpu, 0x06, QUIET).0, Kind::Read, 1, 0);
    assert_eq!((cpu.registers().pc, cpu.registers().b), (2, 0x06));
}

#[test]
fn halt_wake_delivers_the_next_fetch_at_each_models_sample_phase() {
    for (model, offset) in [(Model::Dmg, 2), (Model::Cgb, 0)] {
        for ime in [false, true] {
            let mut cpu = Sm83::new(model, Registers::default());
            cpu.load_interrupt_state(ime, false).unwrap();
            fetch(&mut cpu, 0x76, QUIET);
            cycle(&mut cpu, 0, QUIET);
            assert_eq!(cpu.dormant(), Some(Dormant::Halted));
            assert_eq!(cpu.halt_sample_offset(), Some(0));
            assert_eq!(cpu.sample_dormant(QUIET), Completion::None);
            assert_eq!(cpu.halt_sample_offset(), Some(offset));
            assert_eq!(cpu.sample_dormant(IRQ), Completion::None);
            assert_eq!(cpu.dormant(), None);
            let p = cpu.proposal().unwrap();
            assert_eq!(p.addr, 1);
            assert_eq!(p.role, if ime { Role::Dispatch } else { Role::Opcode });
        }
    }
}

#[test]
fn ei_before_halt_dispatches_back_to_halt() {
    let mut cpu = new(Registers {
        pc: 0x3455,
        sp: 0xfe10,
        ..Registers::default()
    });
    fetch(&mut cpu, 0xfb, IRQ);
    let halt = fetch(&mut cpu, 0x76, IRQ).addr;
    assert_eq!(halt, 0x3456);
    cycle(&mut cpu, 0x00, IRQ);
    assert_eq!(cpu.registers().pc, halt);
    assert_eq!(cpu.proposal().unwrap().role, Role::Dispatch);
    let d0 = cycle(&mut cpu, 0, IRQ).0;
    assert_row(d0, Kind::Fetch, halt, 0);
    let d1 = cycle(&mut cpu, 0, IRQ).0;
    assert_row(d1, Kind::Internal, halt + 1, 0);
    assert_eq!(
        d1.bus_events()[1],
        Some(BusEvent {
            kind: Kind::Internal,
            addr: 0xfe10,
            idu: Idu::Dec
        })
    );
    let d2 = cycle(&mut cpu, 0, IRQ).0;
    assert_row(d2, Kind::Internal, 0xfe10, 0);
    assert_eq!(d2.bus_events(), [None, None]);
    assert_row(cycle(&mut cpu, 0, IRQ).0, Kind::Write, 0xfe0f, 0x34);
    let (p, ack) = cycle(&mut cpu, 0, IRQ);
    assert_row(p, Kind::Write, 0xfe0e, 0x56);
    assert_eq!(ack, Completion::Acknowledge(0));
    assert_eq!(
        (cpu.registers().pc, cpu.registers().sp, cpu.ime()),
        (0x40, 0xfe0e, false)
    );
}

#[test]
fn dispatch_samples_ie_after_high_push_and_if_before_low_self_write() {
    let mut cpu = new(Registers {
        pc: 0x1200,
        ..Registers::default()
    });
    cpu.load_interrupt_state(true, false).unwrap();
    fetch(&mut cpu, 0, IRQ);
    for kind in [Kind::Fetch, Kind::Internal, Kind::Internal] {
        assert_eq!(cycle(&mut cpu, 0, IRQ).0.kind, kind);
    }
    // D3 writes PCH=$12 to IE. Only bit 4 remains enabled in IF.
    let after_ie_write = Inputs { ie: 0x12, ..IRQ };
    assert_row(
        cycle(&mut cpu, 0, after_ie_write).0,
        Kind::Write,
        0xffff,
        0x12,
    );
    let (p, output) = cycle(&mut cpu, 0, IRQ);
    assert_row(p, Kind::Write, 0xfffe, 1);
    assert_eq!(output, Completion::Acknowledge(4));
    assert_eq!(cpu.registers().pc, 0x60);

    cpu.reset(Registers {
        pc: 0x2000,
        ..Registers::default()
    });
    cpu.load_interrupt_state(true, false).unwrap();
    fetch(&mut cpu, 0, IRQ);
    for _ in 0..3 {
        cycle(&mut cpu, 0, IRQ);
    }
    assert_row(
        cycle(&mut cpu, 0, Inputs { ie: 0x20, ..IRQ }).0,
        Kind::Write,
        0xffff,
        0x20,
    );
    assert_eq!(cycle(&mut cpu, 0, IRQ).1, Completion::None);
    assert_eq!(cpu.registers().pc, 0);

    cpu.reset(Registers {
        pc: 0x1200,
        sp: 0xff11,
        ..Registers::default()
    });
    cpu.load_interrupt_state(true, false).unwrap();
    fetch(&mut cpu, 0, IRQ);
    for _ in 0..4 {
        cycle(&mut cpu, 0, IRQ);
    }
    let after_if_write = Inputs {
        interrupt_flags: 1,
        ..IRQ
    };
    let (p, output) = cycle_with_if(&mut cpu, 0, after_if_write, 4);
    assert_row(p, Kind::Write, 0xff0f, 1);
    assert_eq!(output, Completion::Acknowledge(2));
    assert_eq!(cpu.registers().pc, 0x50);
}

#[test]
fn stop_decodes_all_wpk_rows_and_clocks_two_idle_cycles_on_wake() {
    for (wake, pending, key, dormant, expected) in [
        (true, false, false, Some(Dormant::Halted), Completion::None),
        (true, false, true, Some(Dormant::Halted), Completion::None),
        (true, true, false, None, Completion::None),
        (true, true, true, None, Completion::None),
        (
            false,
            false,
            false,
            Some(Dormant::Stopped),
            Completion::StopEnter,
        ),
        (
            false,
            true,
            false,
            Some(Dormant::Stopped),
            Completion::StopEnter,
        ),
        (
            false,
            false,
            true,
            None,
            Completion::SpeedSwitch {
                pause_cpu_ticks: 131_080,
            },
        ),
        (
            false,
            true,
            true,
            None,
            Completion::SpeedSwitch { pause_cpu_ticks: 0 },
        ),
    ] {
        let mut cpu = Sm83::new(Model::Cgb, Registers::default());
        fetch(&mut cpu, 0x10, QUIET);
        let inputs = Inputs {
            joypad_wake: wake,
            speed_armed: key,
            ie: u8::from(pending),
            interrupt_flags: u8::from(pending),
        };
        let (p, output) = cycle(&mut cpu, 0xff, inputs);
        assert_row(p, Kind::Read, 1, 0);
        assert_eq!(cpu.registers().pc, if pending { 1 } else { 2 });
        assert_eq!(output, expected);
        assert_eq!(cpu.dormant(), dormant);
        if dormant == Some(Dormant::Stopped) {
            assert_eq!(cpu.sample_dormant(IRQ), Completion::None);
            assert!(cpu.proposal().is_none());
            assert_eq!(
                cpu.sample_dormant(Inputs {
                    joypad_wake: true,
                    ..QUIET
                }),
                Completion::StopLeave
            );
            for _ in 0..2 {
                let p = cycle(&mut cpu, 0, QUIET).0;
                assert_eq!((p.kind, p.driven), (Kind::Internal, false));
            }
            assert!(cpu.instruction_boundary());
        }
    }

    let mut cpu = new(Registers::default());
    fetch(&mut cpu, 0x10, QUIET);
    assert_eq!(
        cycle(
            &mut cpu,
            0,
            Inputs {
                speed_armed: true,
                ..QUIET
            }
        )
        .1,
        Completion::StopEnter
    );
}

#[test]
fn illegal_bytes_lock_without_writing_ie_and_only_reset_releases() {
    for op in [
        0xd3, 0xdb, 0xdd, 0xe3, 0xe4, 0xeb, 0xec, 0xed, 0xf4, 0xfc, 0xfd,
    ] {
        let mut cpu = new(Registers {
            pc: 0xffff,
            ..Registers::default()
        });
        cpu.load_interrupt_state(true, false).unwrap();
        fetch(&mut cpu, op, IRQ);
        assert_eq!(cpu.registers().pc, 0);
        assert_eq!(cpu.dormant(), Some(Dormant::Locked));
        assert_eq!(cpu.sample_dormant(IRQ), Completion::None);
        assert!(cpu.proposal().is_none());
        cpu.reset(Registers::default());
        assert_eq!(cpu.dormant(), None);
        assert!(!cpu.ime());
        assert_eq!(cpu.ir(), 0);
    }
}

#[test]
fn oam_events_describe_pre_operation_addresses_once() {
    let mut cpu = new(Registers {
        pc: 0xfe00,
        h: 0xfe,
        sp: 0xfe20,
        ..Registers::default()
    });
    let event = |kind, addr, idu| [Some(BusEvent { kind, addr, idu }), None];
    assert_eq!(
        fetch(&mut cpu, 0x23, QUIET).bus_events(),
        event(Kind::Read, 0xfe00, Idu::Inc)
    );
    assert_eq!(
        cycle(&mut cpu, 0, QUIET).0.bus_events(),
        event(Kind::Internal, 0xfe00, Idu::Inc)
    );
    fetch(&mut cpu, 0x2b, QUIET);
    assert_eq!(
        cycle(&mut cpu, 0, QUIET).0.bus_events(),
        event(Kind::Internal, 0xfe01, Idu::Dec)
    );
    fetch(&mut cpu, 0x2a, QUIET);
    assert_eq!(
        cycle(&mut cpu, 0xa5, QUIET).0.bus_events(),
        event(Kind::Read, 0xfe00, Idu::Inc)
    );
    fetch(&mut cpu, 0x32, QUIET);
    let p = cycle(&mut cpu, 0, QUIET).0;
    assert_eq!(p.bus_events(), event(Kind::Write, 0xfe01, Idu::Dec));
    assert_eq!(p.data, 0xa5);
    fetch(&mut cpu, 0xc5, QUIET);
    for (kind, addr) in [
        (Kind::Internal, 0xfe20),
        (Kind::Write, 0xfe1f),
        (Kind::Write, 0xfe1e),
    ] {
        assert_eq!(
            cycle(&mut cpu, 0, QUIET).0.bus_events(),
            event(kind, addr, Idu::Dec)
        );
    }
    fetch(&mut cpu, 0xc1, QUIET);
    for addr in [0xfe1e, 0xfe1f] {
        assert_eq!(
            cycle(&mut cpu, 0, QUIET).0.bus_events(),
            event(Kind::Read, addr, Idu::Inc)
        );
    }
    fetch(&mut cpu, 0x09, QUIET);
    assert_eq!(cycle(&mut cpu, 0, QUIET).0.bus_events(), [None, None]);
}

#[test]
fn conditional_call_and_cb_memory_rows() {
    let mut cpu = new(Registers {
        pc: 0xfffe,
        sp: 1,
        h: 0xde,
        l: 0xad,
        ..Registers::default()
    });
    fetch(&mut cpu, 0xc4, QUIET);
    assert_row(cycle(&mut cpu, 0x34, QUIET).0, Kind::Read, 0xffff, 0);
    assert_row(cycle(&mut cpu, 0x12, QUIET).0, Kind::Read, 0, 0);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Internal, 1, 0);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Write, 0, 0);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Write, 0xffff, 1);
    assert_eq!(cpu.registers().pc, 0x1234);
    assert_eq!(cpu.registers().sp, 0xffff);

    fetch(&mut cpu, 0xcb, QUIET);
    fetch(&mut cpu, 0x06, QUIET);
    assert_row(cycle(&mut cpu, 0x80, QUIET).0, Kind::Read, 0xdead, 0);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Write, 0xdead, 1);
    fetch(&mut cpu, 0xcb, QUIET);
    fetch(&mut cpu, 0x46, QUIET);
    assert_row(cycle(&mut cpu, 0, QUIET).0, Kind::Read, 0xdead, 0);
    assert_eq!(cpu.registers().f, 0xb0);
    assert!(cpu.instruction_boundary());
}

#[test]
fn receipt_replays_proposal_without_repeating_the_effect() {
    let mut cpu = new(Registers::default());
    let p = cpu.proposal().unwrap();
    assert_eq!(cpu.proposal(), Some(p));
    cpu.grant(
        p.seq,
        Timing {
            start: 4,
            effect: Some(16),
            end: 20,
        },
    )
    .unwrap();
    assert_eq!(
        cpu.complete(p.seq, 20, QUIET),
        Err(CycleError::EffectPending)
    );
    cpu.effect(
        p.seq,
        16,
        Effect {
            data: 0x06,
            if_before_write: 0,
        },
    )
    .unwrap();
    let mut restored = new(Registers::default());
    restored.restore(&cpu.snapshot()).unwrap();
    assert_eq!(restored.proposal(), Some(p));
    assert_eq!(
        restored.effect(p.seq, 16, Effect::default()),
        Err(CycleError::EffectAlreadyTaken)
    );
    assert_eq!(restored.complete(p.seq, 20, QUIET), Ok(Completion::None));
    assert_eq!(cpu.complete(p.seq, 20, QUIET), Ok(Completion::None));
    assert_eq!(restored.snapshot(), cpu.snapshot());
    assert_eq!(restored.proposal().unwrap().role, Role::Operand);
}
