// SPDX-License-Identifier: MPL-2.0
//! Run the pinned MC68000 corpus against the real CPU in all three split plans.
//! With `--scc68070` first, the SCC68070 profile runs it instead, for the
//! registers and the memory at the end, without the vectors that differ there.
use std::{env, path::Path, process::ExitCode};

mod bench;

use top_m68000::{Cpu, FaultDivergence, M68000, Scc68070, address_error_divergence};
use top_vectors::{
    Corpus, Registers, RowKind, SplitPlan, Trace, Vector, Verdict, differs_on_scc68070,
    load_pinned_file, run_vector,
};

const PLANS: [SplitPlan; 3] = [
    SplitPlan::Straight,
    SplitPlan::EveryStopPoint(0x4367),
    SplitPlan::Random(0x89ab),
];

const DIVERGENCES: [&str; 5] = [
    "address-error-postincrement",
    "address-error-dbcc",
    "address-error-jsr",
    "address-error-movem",
    "address-error-move-word-ird",
];

#[derive(Default)]
struct ExceptionCounts {
    divergence: [usize; DIVERGENCES.len()],
    address_error: usize,
    read_data: usize,
    new_lane: usize,
}

impl ExceptionCounts {
    fn report(&self) {
        for (name, count) in DIVERGENCES.into_iter().zip(self.divergence) {
            println!("EXCEPTION\t{name}\t{count}");
        }
        println!("EXCEPTION\taddress-error-memory\t{}", self.address_error);
        println!("EXCEPTION\taddress-error-read-data\t{}", self.read_data);
        println!("EXCEPTION\tuntouched-new-lane\t{}", self.new_lane);
    }

    fn classify(&mut self, case: &Vector) -> Option<usize> {
        let Trace::M68000(rows) = &case.trace else {
            return None;
        };
        let Registers::M68000(initial) = &case.initial else {
            return None;
        };
        let mut accesses = 0;
        for row in rows {
            if row.kind != RowKind::Idle {
                accesses += 1;
            }
            if !matches!(
                row.kind,
                RowKind::ReadAddressError | RowKind::WriteAddressError
            ) {
                continue;
            }
            self.address_error += 1;
            let write = row.kind == RowKind::WriteAddressError;
            self.read_data += usize::from(!write);
            // The fourth stack write contains the advanced IRD for MOVE.W
            // to predecrement. Other fault paths ignore this word.
            let next_opcode = rows
                .iter()
                .filter(|after| after.start > row.start && after.kind == RowKind::Write)
                .nth(3)
                .and_then(|ird| u16::try_from(ird.data).ok())
                .unwrap_or(initial.irc);
            let divergence =
                address_error_divergence(initial.ird, next_opcode, initial.sr, accesses, write);
            let index = match divergence {
                FaultDivergence::None => break,
                FaultDivergence::Postincrement => 0,
                FaultDivergence::Dbcc => 1,
                FaultDivergence::Jsr => 2,
                FaultDivergence::Movem => 3,
                FaultDivergence::MoveWordIrd => 4,
            };
            if case.corpus.exception(DIVERGENCES[index]).is_some() {
                self.divergence[index] += 1;
                return Some(index);
            }
            break;
        }
        self.new_lane += usize::from(
            case.corpus.exception("untouched-new-lane").is_some()
                && rows.iter().any(|row| {
                    if row.kind != RowKind::Write || row.signals.upper == row.signals.lower {
                        return false;
                    }
                    let untouched = row.addr + u32::from(row.signals.upper);
                    !case.ram.contains_key(&row.addr)
                        && !case.ram.contains_key(&(row.addr + 1))
                        && case.final_ram.get(&untouched) == Some(&0)
                        && !rows.iter().any(|other| {
                            other.kind == RowKind::Write
                                && other.addr == row.addr
                                && if untouched & 1 == 0 {
                                    other.signals.upper
                                } else {
                                    other.signals.lower
                                }
                        })
                }),
        );
        None
    }
}

type Run = fn(&Vector, SplitPlan) -> Verdict;
type LeaveOut = fn(&Vector) -> bool;

fn options() -> ((Run, LeaveOut), Option<String>, Option<bench::BenchBus>) {
    let mut args = env::args().skip(1).peekable();
    if args.next_if(|arg| arg == "--scc68070").is_some() {
        let run = (
            run_vector::<Cpu<Scc68070>> as Run,
            differs_on_scc68070 as LeaveOut,
        );
        return (run, args.next(), None);
    }
    let run = (run_vector::<M68000> as Run, (|_| false) as LeaveOut);
    let filter = args.next();
    if filter.as_deref() == Some("--bench") {
        (run, args.next(), Some(bench::BenchBus::new()))
    } else {
        (run, filter, None)
    }
}

fn main() -> ExitCode {
    let Some(root) = env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("Set TOP_CORPUS_DIR to the pinned corpus root.");
        return ExitCode::FAILURE;
    };
    let root = Path::new(&root).join("singlestep").join("m68000");
    let ((run, leave_out), filter, mut bench) = options();
    let corpus = Corpus::M68000;
    let mut total = 0;
    let mut quarantine = 0;
    let mut counts = [0; 3];
    let mut by_kind = [[0; 4]; 3];
    let mut read_error = false;
    let mut exceptions = ExceptionCounts::default();
    let mut exempted = 0;
    for (hash, file) in corpus
        .manifest()
        .lines()
        .filter_map(|line| line.split_once("  "))
    {
        if filter.as_ref().is_some_and(|filter| !file.contains(filter)) {
            continue;
        }
        let cases = match load_pinned_file(corpus, &root.join(file), hash) {
            Ok(cases) => cases,
            Err(error) => {
                eprintln!("{file}: {error}");
                read_error = true;
                continue;
            }
        };
        if let Some(reason) = cases.first().and_then(Vector::quarantine_reason) {
            quarantine += cases.len();
            println!("{file}\tQUARANTINE\t{}\t{reason}", cases.len());
            continue;
        }
        let eligible: Vec<_> = cases
            .iter()
            .filter(|case| exceptions.classify(case).is_none() && !leave_out(case))
            .collect();
        let exempt = cases.len() - eligible.len();
        exempted += exempt;
        let mut passed = [0; 3];
        for (index, plan) in PLANS.into_iter().enumerate() {
            let mut first = [None, None, None];
            for case in &eligible {
                let class = trace_class(&case.trace);
                let verdict = run(case, plan);
                if index == 0 {
                    by_kind[class][0] += 1;
                }
                if verdict == Verdict::Pass {
                    passed[index] += 1;
                    by_kind[class][index + 1] += 1;
                    if index == 0 && class == 0 {
                        if let Some(bus) = &mut bench {
                            bus.measure(case);
                        }
                    }
                } else if first[class].is_none() {
                    first[class] = Some((&case.name, verdict));
                }
            }
            for (name, verdict) in first.into_iter().flatten() {
                eprintln!("{file} {plan:?} {name}: {verdict}");
            }
            counts[index] += passed[index];
        }
        println!(
            "{file}\t{}\t{}\t{}\t{}\t{exempt}",
            eligible.len(),
            passed[0],
            passed[1],
            passed[2]
        );
        total += eligible.len();
    }
    println!(
        "TOTAL\t{total}\t{}\t{}\t{}\tQUARANTINED {quarantine}\tEXEMPTED {exempted}",
        counts[0], counts[1], counts[2]
    );
    for (class, [vectors, straight, every_stop_point, random]) in [
        "NO_ADDRESS_ERROR",
        "READ_ADDRESS_ERROR",
        "WRITE_ADDRESS_ERROR",
    ]
    .into_iter()
    .zip(by_kind)
    {
        println!("{class}\t{vectors}\t{straight}\t{every_stop_point}\t{random}");
    }
    exceptions.report();
    if let Some(bus) = bench {
        bus.report();
    }
    ExitCode::from(u8::from(read_error || total == 0 || counts != [total; 3]))
}

fn trace_class(trace: &Trace) -> usize {
    let Trace::M68000(rows) = trace else {
        return 0;
    };
    rows.iter()
        .find_map(|row| match row.kind {
            RowKind::ReadAddressError => Some(1),
            RowKind::WriteAddressError => Some(2),
            _ => None,
        })
        .unwrap_or_default()
}
