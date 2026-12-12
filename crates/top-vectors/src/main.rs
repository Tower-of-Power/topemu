// SPDX-License-Identifier: MPL-2.0
//! Corpus gate. Every file is hash-checked and every vector is parsed. The
//! scripted master then replays the first vector of each file under the
//! three split plans, or every vector with `--all`.
//!
//! Usage: `top-vectors [--all] [m68000|z80]`, with `TOP_CORPUS_DIR` set.
use std::{
    env,
    path::Path,
    process::ExitCode,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use top_vectors::{Corpus, Scripted, SplitPlan, Vector, Verdict, load_pinned_file, run_vector};

const PLANS: [SplitPlan; 3] = [
    SplitPlan::Straight,
    SplitPlan::EveryStopPoint(0x4367),
    SplitPlan::Random(0x89AB),
];

#[derive(Default)]
struct FileReport {
    lines: Vec<String>,
    parsed: bool,
    vectors: usize,
    run: usize,
    passed: usize,
    quarantined: bool,
    /// Whether the broken toy was rejected at edge 0, for the file that runs it.
    rejected: Option<bool>,
}

fn main() -> ExitCode {
    let mut all = false;
    let mut corpora = Vec::new();
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--all" => all = true,
            "m68000" => corpora.push(Corpus::M68000),
            "z80" => corpora.push(Corpus::Z80),
            other => {
                eprintln!("Unknown argument {other:?}. Usage: top-vectors [--all] [m68000|z80]");
                return ExitCode::FAILURE;
            }
        }
    }
    if corpora.is_empty() {
        corpora = vec![Corpus::M68000, Corpus::Z80];
    }
    let Some(root) = env::var_os("TOP_CORPUS_DIR") else {
        println!("SKIP SingleStepTests corpus gate (TOP_CORPUS_DIR is unset)");
        return ExitCode::SUCCESS;
    };
    let root = Path::new(&root).join("singlestep");
    let mut ok = true;
    for corpus in corpora {
        ok &= check(corpus, &root, all);
    }
    ExitCode::from(u8::from(!ok))
}

fn check(corpus: Corpus, root: &Path, all: bool) -> bool {
    let files: Vec<_> = corpus
        .manifest()
        .lines()
        .filter_map(|line| line.split_once("  "))
        .collect();
    let next = AtomicUsize::new(0);
    let reports = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(digest, file)) = files.get(index) else {
                        break;
                    };
                    let report = check_file(corpus, root, digest, file, all);
                    reports
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push((index, report));
                }
            });
        }
    });
    let mut reports = reports
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reports.sort_by_key(|&(index, _)| index);

    let mut total = FileReport::default();
    let (mut parsed, mut clean) = (0, 0);
    for (_, report) in &reports {
        for line in &report.lines {
            println!("{line}");
        }
        parsed += usize::from(report.parsed);
        clean += usize::from(report.parsed && report.run != 0 && report.passed == report.run);
        total.vectors += report.vectors;
        total.run += report.run;
        total.passed += report.passed;
        total.rejected = total.rejected.or(report.rejected);
    }
    let quarantined = reports.iter().filter(|(_, r)| r.quarantined).count();
    let rejected = total.rejected == Some(true);
    println!(
        "{}: parsed {parsed}/{} files ({} vectors); {}/{} scripted {} passed all three plans in {clean}/{} files ({quarantined} oracle-quarantined files); broken toy {}",
        corpus.directory(),
        files.len(),
        total.vectors,
        total.passed,
        total.run,
        if all { "vectors" } else { "samples" },
        files.len(),
        if rejected {
            "rejected at edge 0"
        } else {
            "gate failed"
        },
    );
    clean == files.len() && rejected
}

fn check_file(corpus: Corpus, root: &Path, digest: &str, file: &str, all: bool) -> FileReport {
    let mut report = FileReport::default();
    let path = root.join(corpus.directory()).join(file);
    let cases = match load_pinned_file(corpus, &path, digest) {
        Ok(cases) => cases,
        Err(error) => {
            report.lines.push(format!("FAIL {file} — {error}"));
            return report;
        }
    };
    report.parsed = true;
    report.vectors = cases.len();
    let Some(first) = cases.first() else {
        report.lines.push(format!("FAIL {file} — empty file"));
        return report;
    };
    let quarantine = first.quarantine_reason();
    report.quarantined = quarantine.is_some();
    let chosen = if all { &cases[..] } else { &cases[..1] };
    report.run = chosen.len();
    let mut failures = 0;
    for case in chosen {
        match prove(case) {
            Ok(()) => report.passed += 1,
            Err(line) => {
                failures += 1;
                // The first few failures of a file say what is wrong with it.
                if failures <= 3 {
                    report.lines.push(format!("{line} — {file}"));
                }
            }
        }
    }
    if failures == 0 {
        let scope = format!("{}/{} vectors run", report.run, report.vectors);
        report.lines.push(match quarantine {
            Some(reason) => {
                format!("PASS scripted proof {file} ({scope}). Oracle quarantine: {reason}")
            }
            None => format!("PASS {file} ({scope})"),
        });
    } else {
        report.lines.push(format!(
            "FAIL {file} — {failures} of {} vectors run",
            report.run
        ));
    }
    let broken_case = match corpus {
        Corpus::M68000 => "v1/NOP.json.bin",
        Corpus::Z80 => "v1/00.json",
    };
    if file == broken_case {
        let broken = run_vector::<Scripted<true>>(first, SplitPlan::Straight);
        let rejected = matches!(&broken, Verdict::Fail(diff) if diff.edge == 0);
        report.rejected = Some(rejected);
        report.lines.push(if rejected {
            format!("PASS broken toy rejected for {file} — {broken}")
        } else {
            format!("FAIL broken toy should diverge at edge 0 for {file}, got {broken}")
        });
    }
    report
}

fn prove(case: &Vector) -> Result<(), String> {
    for plan in PLANS {
        let result = run_vector::<Scripted>(case, plan);
        if result != Verdict::Pass {
            return Err(format!("{result} — {} / {plan:?}", case.name));
        }
    }
    Ok(())
}
