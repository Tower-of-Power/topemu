// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;

use top_bus::CycleStatus;
use top_m68000::{Cpu, M68000, Scc68070};
use top_vectors::{
    Corpus, CycleScript, M68000Registers, Registers, RowKind, Signals, SplitPlan, Trace,
    TransactionRow, Vector, Verdict, differs_on_scc68070, run_vector,
};

fn word(start: u64, kind: RowKind, addr: u32, data: u32, fc: u8) -> TransactionRow {
    TransactionRow {
        start,
        clocks: 4,
        kind,
        addr,
        data,
        signals: Signals {
            function_code: fc,
            upper: true,
            lower: true,
        },
    }
}

fn idle(start: u64, clocks: u32) -> TransactionRow {
    TransactionRow {
        clocks,
        signals: Signals::default(),
        ..word(start, RowKind::Idle, 0, 0, 0)
    }
}

fn vector(
    name: &str,
    initial: M68000Registers,
    expected: M68000Registers,
    clocks: u64,
    rows: Vec<TransactionRow>,
) -> Vector {
    let mut vector = Vector {
        name: name.into(),
        file: "synthetic".into(),
        corpus: Corpus::M68000,
        initial: Registers::M68000(initial),
        expected: Registers::M68000(expected),
        ram: BTreeMap::new(),
        final_ram: BTreeMap::new(),
        trace: Trace::M68000(rows),
        clocks,
        inputs: vec![],
        cycles: vec![],
    };
    if let Trace::M68000(rows) = &vector.trace {
        for row in rows {
            let value = u16::try_from(row.data).unwrap().to_be_bytes();
            match row.kind {
                RowKind::Read => {
                    vector.ram.insert(row.addr, value[0]);
                    vector.ram.insert(row.addr + 1, value[1]);
                }
                RowKind::Write => {
                    vector.final_ram.insert(row.addr, value[0]);
                    vector.final_ram.insert(row.addr + 1, value[1]);
                }
                _ => {}
            }
        }
    }
    vector
}

/// The SCC68070 takes other frames and times, so it runs a vector for its
/// results, and only one that enters no exception.
fn pass_all(vector: &Vector, enters_exception: bool) {
    assert_eq!(differs_on_scc68070(vector), enters_exception);
    for plan in [
        SplitPlan::Straight,
        SplitPlan::EveryStopPoint(0x4367),
        SplitPlan::Random(0x89ab),
    ] {
        let result = run_vector::<M68000>(vector, plan);
        assert_eq!(result, Verdict::Pass, "{plan:?} {result}");
        if !enters_exception {
            let result = run_vector::<Cpu<Scc68070>>(vector, plan);
            assert_eq!(result, Verdict::Pass, "SCC68070 {plan:?} {result}");
        }
    }
}

#[test]
fn jsr_indirect_refills_around_stack_writes() {
    let initial = M68000Registers {
        a: [0x2000, 0, 0, 0, 0, 0, 0],
        ssp: 0x8000,
        au: 0x1004,
        ird: 0x4e90,
        irc: 0x4e71,
        sr: 0x2000,
        ..M68000Registers::default()
    };
    let expected = M68000Registers {
        ssp: 0x7ffc,
        au: 0x2004,
        ird: 0x7e02,
        irc: 0x4e71,
        ..initial.clone()
    };
    let vector = vector(
        "JSR (A0)",
        initial,
        expected,
        16,
        vec![
            word(0, RowKind::Read, 0x2000, 0x7e02, 6),
            word(4, RowKind::Write, 0x7ffc, 0, 5),
            word(8, RowKind::Write, 0x7ffe, 0x1002, 5),
            word(12, RowKind::Read, 0x2002, 0x4e71, 6),
        ],
    );
    pass_all(&vector, false);
}

#[test]
fn taken_trapv_reads_in_supervisor_space_and_stacks_original_sr() {
    for sr in [2, 0x2002] {
        let initial = M68000Registers {
            ssp: 0x8000,
            au: 0x1004,
            ird: 0x4e76,
            sr,
            ..M68000Registers::default()
        };
        let expected = M68000Registers {
            ssp: 0x7ffa,
            au: 0x2004,
            ird: 0x4e71,
            irc: 0xabcd,
            sr: 0x2002,
            ..initial.clone()
        };
        let vector = vector(
            "TRAPV",
            initial,
            expected,
            34,
            vec![
                word(0, RowKind::Read, 0x1004, 0x2222, 6),
                word(4, RowKind::Write, 0x7ffe, 0x1002, 5),
                word(8, RowKind::Write, 0x7ffa, u32::from(sr), 5),
                word(12, RowKind::Write, 0x7ffc, 0, 5),
                word(16, RowKind::Read, 28, 0, 5),
                word(20, RowKind::Read, 30, 0x2000, 5),
                word(24, RowKind::Read, 0x2000, 0x4e71, 6),
                idle(28, 2),
                word(30, RowKind::Read, 0x2002, 0xabcd, 6),
            ],
        );
        pass_all(&vector, true);
    }
}

#[test]
fn move_word_fault_frame_and_refill() {
    for address_error in [true, false] {
        let initial = M68000Registers {
            a: [0x3000 + u32::from(address_error), 0, 0, 0, 0, 0, 0],
            ssp: 0x8000,
            au: 0x1004,
            ird: 0x3010,
            ..M68000Registers::default()
        };
        let expected = M68000Registers {
            ssp: 0x7ff2,
            au: 0x2004,
            ird: 0x4e71,
            irc: 0xabcd,
            sr: 0x2000,
            ..initial.clone()
        };
        let vector_address = if address_error { 12 } else { 8 };
        let mut vector = vector(
            "MOVE.W (A0),D0",
            initial,
            expected,
            58,
            vec![
                word(
                    0,
                    if address_error {
                        RowKind::ReadAddressError
                    } else {
                        RowKind::Read
                    },
                    0x3000,
                    if address_error { 0x1234 } else { 0 },
                    1,
                ),
                idle(4, 8),
                word(12, RowKind::Write, 0x7ffe, 0x1002, 5),
                word(16, RowKind::Write, 0x7ffa, 0, 5),
                word(20, RowKind::Write, 0x7ffc, 0, 5),
                word(24, RowKind::Write, 0x7ff8, 0x3010, 5),
                word(
                    28,
                    RowKind::Write,
                    0x7ff6,
                    0x3000 + u32::from(address_error),
                    5,
                ),
                word(32, RowKind::Write, 0x7ff2, 0x3011, 5),
                word(36, RowKind::Write, 0x7ff4, 0, 5),
                word(40, RowKind::Read, vector_address, 0, 5),
                word(44, RowKind::Read, vector_address + 2, 0x2000, 5),
                word(48, RowKind::Read, 0x2000, 0x4e71, 6),
                idle(52, 2),
                word(54, RowKind::Read, 0x2002, 0xabcd, 6),
            ],
        );
        if !address_error {
            vector.cycles.push(CycleScript {
                status: CycleStatus::BusError,
                pending: 3,
                ..CycleScript::default()
            });
        }
        pass_all(&vector, true);
    }
}

#[test]
fn insn_end_precedes_trace_or_pending_interrupt_entry() {
    for sr in [0xa000, 0x2000] {
        let initial = M68000Registers {
            a: [0x2000, 0, 0, 0, 0, 0, 0],
            ssp: 0x8000,
            au: 0x1004,
            ird: 0x4e90,
            irc: 0x4e71,
            sr,
            ..M68000Registers::default()
        };
        let expected = M68000Registers {
            ssp: 0x7ffc,
            au: 0x2004,
            ird: 0x7e02,
            irc: 0x4e71,
            ..initial.clone()
        };
        let mut case = vector(
            "JSR boundary before exception",
            initial,
            expected,
            16,
            vec![
                word(0, RowKind::Read, 0x2000, 0x7e02, 6),
                word(4, RowKind::Write, 0x7ffc, 0, 5),
                word(8, RowKind::Write, 0x7ffe, 0x1002, 5),
                word(12, RowKind::Read, 0x2002, 0x4e71, 6),
            ],
        );
        if sr == 0x2000 {
            case.inputs.push(top_vectors::InputChange {
                at: 0,
                line: 1,
                level: 4,
            });
        }
        pass_all(&case, false);
    }
}
