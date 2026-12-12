// SPDX-License-Identifier: MPL-2.0
use top_bus::{Access, Bus, CycleKind, CycleReq, CycleStatus, Finish, SampleAt, Size};
use top_time::Time;
use top_vectors::{
    Corpus, CycleScript, InputChange, RESET_LINE, Registers, Scripted, SplitPlan, TestBus, Trace,
    Tstate, Vector, Verdict, Z80Registers, run_vector,
};

fn tstate(addr: u16, data: Option<u8>, pins: u8) -> Tstate {
    Tstate {
        addr: Some(addr),
        data,
        pins,
    }
}

fn vector() -> Vector {
    let registers = Registers::Z80(Z80Registers {
        pc: 0x1234,
        i: 0x80,
        r: 0x7F,
        ..Z80Registers::default()
    });
    Vector {
        name: "synthetic retained read".into(),
        file: "synthetic.json".into(),
        corpus: Corpus::Z80,
        initial: registers.clone(),
        expected: registers,
        ram: [(0x1234, 0x76)].into(),
        final_ram: [(0x1234, 0)].into(),
        trace: Trace::Z80 {
            rows: vec![
                tstate(0x1234, None, 0),
                tstate(0x1234, None, Tstate::RD | Tstate::MREQ),
                tstate(0x807F, Some(0x76), 0),
                tstate(0x807F, None, 0),
                tstate(0x1234, None, 0),
                tstate(0x1234, None, Tstate::RD | Tstate::MREQ),
                tstate(0x1234, Some(0), 0),
            ],
            ports: Vec::new(),
        },
        clocks: 7,
        inputs: vec![
            InputChange {
                at: 3,
                line: 1,
                level: 1,
            },
            InputChange {
                at: 5,
                line: 1,
                level: 0,
            },
        ],
        cycles: vec![CycleScript {
            seq: 0,
            posted: 3,
            pending: 3,
            open: true,
            effect_after: Some(2),
            read_to_clear: true,
            ..CycleScript::default()
        }],
    }
}

#[test]
fn effect_and_retained_result_survive_fresh_rig_restores() {
    let vector = vector();
    for plan in [
        SplitPlan::Straight,
        SplitPlan::EveryStopPoint(7),
        SplitPlan::Random(2),
    ] {
        assert_eq!(run_vector::<Scripted>(&vector, plan), Verdict::Pass);
    }
}

#[test]
fn wrong_address_reports_first_edge() {
    let verdict = run_vector::<Scripted<true>>(&vector(), SplitPlan::EveryStopPoint(7));
    let Verdict::Fail(diff) = verdict else {
        panic!("broken toy passed")
    };
    assert_eq!(diff.edge, 0);
}

#[test]
fn reset_revokes_a_post_or_open_cycle_without_touching_ram() {
    let req = CycleReq {
        seq: 0,
        kind: CycleKind::Fetch,
        addr: 0x1234,
        size: Size::Byte,
        refresh: Some(0x807F),
        ..CycleReq::default()
    };
    let mut vector = vector();
    vector.inputs = vec![InputChange {
        at: 1,
        line: RESET_LINE,
        level: 1,
    }];
    let resumed = CycleReq {
        request: Time::md(2),
        ..req
    };

    let mut bus = TestBus::new(&vector, SplitPlan::Straight);
    assert_eq!(bus.cycle(&req), Access::Posted);
    bus.advance_inputs(2);
    assert_eq!(bus.abandon(0, 2), 2);
    assert_eq!(bus.cycle(&resumed), Access::Posted);

    let mut bus = TestBus::new(&vector, SplitPlan::Straight);
    assert_eq!(bus.cycle(&req), Access::Posted);
    assert_eq!(bus.cycle(&req), Access::Posted);
    assert_eq!(bus.cycle(&req), Access::Posted);
    assert!(matches!(bus.cycle(&req), Access::Granted(timing) if timing.sample == SampleAt::Open));
    bus.advance_inputs(2);
    assert_eq!(bus.abandon(0, 2), 2);
    assert_eq!(bus.peek(0x1234), Some(0x76));
    assert_eq!(bus.cycle(&resumed), Access::Posted);
}

#[test]
fn fault_status_is_retained_until_finish() {
    let mut vector = vector();
    vector.cycles = vec![CycleScript {
        status: CycleStatus::BusError,
        pending: 1,
        wait: 2,
        ..CycleScript::default()
    }];
    let mut bus = TestBus::new(&vector, SplitPlan::Straight);
    let req = CycleReq {
        kind: CycleKind::Read,
        addr: 0x1234,
        request: Time::md(4),
        ..CycleReq::default()
    };
    assert!(matches!(bus.cycle(&req), Access::Granted(timing) if timing.sample == SampleAt::At(8)));
    assert_eq!(bus.finish(0, 0), Finish::Pending);
    assert!(
        matches!(bus.finish(0, 0), Finish::Done(cycle) if cycle.status == CycleStatus::BusError && cycle.sample == SampleAt::None)
    );
    assert_eq!(bus.peek(0x1234), Some(0x76));
}

#[test]
fn a_run_that_never_ends_reports_where_it_left_the_oracle() {
    // The oracle says five clocks; the scripted master replays seven rows.
    let mut vector = vector();
    vector.clocks = 5;
    vector.inputs.clear();
    vector.cycles.clear();
    let Verdict::Fail(diff) = run_vector::<Scripted>(&vector, SplitPlan::Straight) else {
        panic!("a run past the vector's clocks passed")
    };
    assert_eq!(diff.edge, 4, "{diff:?}");
    assert!(diff.detail.contains("did not reach a terminal probe"));
}

#[test]
fn busreq_dormancy_between_operand_and_store_is_not_the_instruction_end() {
    let initial = Z80Registers {
        h: 0x20,
        ..Z80Registers::default()
    };
    let case = Vector {
        name: "LD (HL),n, BUSREQ before write".into(),
        file: "synthetic".into(),
        corpus: Corpus::Z80,
        initial: Registers::Z80(initial.clone()),
        expected: Registers::Z80(Z80Registers {
            pc: 2,
            r: 1,
            ..initial
        }),
        ram: [(0, 0x36), (1, 0x5a)].into(),
        final_ram: [(0x2000, 0x5a)].into(),
        trace: Trace::Z80 {
            rows: vec![
                tstate(0, None, 0),
                tstate(0, None, Tstate::RD | Tstate::MREQ),
                tstate(0, Some(0x36), 0),
                tstate(0, None, 0),
                tstate(1, None, 0),
                tstate(1, None, Tstate::RD | Tstate::MREQ),
                tstate(1, Some(0x5a), 0),
                tstate(1, None, 0),
                tstate(1, None, 0),
                tstate(0x2000, None, 0),
                tstate(0x2000, Some(0x5a), Tstate::WR | Tstate::MREQ),
                tstate(0x2000, None, 0),
            ],
            ports: Vec::new(),
        },
        clocks: 12,
        inputs: vec![
            InputChange {
                at: 4,
                line: 1,
                level: 1,
            },
            InputChange {
                at: 8,
                line: 1,
                level: 0,
            },
        ],
        cycles: vec![],
    };
    for plan in [
        SplitPlan::Straight,
        SplitPlan::EveryStopPoint(7),
        SplitPlan::Random(2),
    ] {
        let result = run_vector::<top_z80::Z80>(&case, plan);
        assert_eq!(result, Verdict::Pass, "{plan:?} {result}");
    }
}
