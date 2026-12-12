// SPDX-License-Identifier: MPL-2.0
//! Gate the real Z80 with the hash-pinned `SingleStepTests` corpus.
use std::{
    env,
    path::Path,
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

use top_bus::{Limit, Master};
use top_vectors::{
    Corpus, SplitPlan, TestBus, VectorMaster, Verdict, load_pinned_file, run_vector,
};
use top_z80::{Z80, Z80Inputs};

const PLANS: [SplitPlan; 3] = [
    SplitPlan::Straight,
    SplitPlan::EveryStopPoint(0x4367),
    SplitPlan::Random(0x89ab),
];

struct Report {
    file: String,
    tried: usize,
    passed: [usize; 3],
    first_failure: [Option<String>; 3],
    ns: u128,
}

fn run_file(path: &Path, file: &str, digest: &str, sample: bool) -> Result<Report, String> {
    let vectors = load_pinned_file(Corpus::Z80, &path.join(file), digest)
        .map_err(|error| format!("{file} — {error}"))?;
    if vectors.is_empty() {
        return Err(format!("{file} — empty corpus file"));
    }
    let tried = if sample { 1 } else { vectors.len() };
    let mut report = Report {
        file: file.to_owned(),
        tried,
        passed: [0; 3],
        first_failure: [None, None, None],
        ns: 0,
    };
    for vector in vectors.iter().take(tried) {
        let (mut core, _) = Z80::from_vector(vector).map_err(str::to_owned)?;
        let mut bus = TestBus::new(vector, SplitPlan::Straight);
        let start = Instant::now();
        core.run(
            &mut bus,
            &Z80Inputs::default(),
            Limit {
                until: vector.clocks + 1,
                steps: u32::MAX,
            },
        );
        report.ns += start.elapsed().as_nanos();

        for (i, plan) in PLANS.into_iter().enumerate() {
            match run_vector::<Z80>(vector, plan) {
                Verdict::Pass => report.passed[i] += 1,
                Verdict::Fail(error) => {
                    report.first_failure[i].get_or_insert_with(|| {
                        format!("{} {plan:?} — {}", vector.name, Verdict::Fail(error))
                    });
                }
            }
        }
    }
    Ok(report)
}

fn run(root: &Path, sample: bool, filter: Option<&str>) -> bool {
    let corpus = Corpus::Z80;
    let path = root.join("singlestep").join(corpus.directory());
    let files: Vec<_> = corpus
        .manifest()
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|&(_, file)| filter.is_none_or(|filter| file.contains(filter)))
        .collect();
    let each = AtomicUsize::new(0);
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(files.len());
    let reports = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut reports = Vec::new();
                    while let Some(&(digest, file)) =
                        files.get(each.fetch_add(1, Ordering::Relaxed))
                    {
                        reports.push((file, run_file(&path, file, digest, sample)));
                    }
                    reports
                })
            })
            .collect();
        let mut reports: Vec<_> = handles
            .into_iter()
            .flat_map(|job| job.join().expect("corpus worker panicked"))
            .collect();
        reports.sort_unstable_by_key(|&(file, _)| file);
        reports
    });
    let mut tried = 0;
    let mut passed = [0; 3];
    let mut file_count = 0;
    let mut ns = 0;
    for (_, report) in reports {
        match report {
            Ok(report) => {
                file_count += 1;
                tried += report.tried;
                ns += report.ns;
                for (total, count) in passed.iter_mut().zip(report.passed) {
                    *total += count;
                }
                let [straight, every, random] = report.passed;
                println!(
                    "{}\t{}\t{straight}\t{every}\t{random}",
                    report.file, report.tried
                );
                for error in report.first_failure.into_iter().flatten() {
                    eprintln!("{} — {error}", report.file);
                }
            }
            Err(error) => eprintln!("{error}"),
        }
    }
    let [straight, every, random] = passed;
    let count = files.len();
    println!(
        "Files {file_count}/{count}; Straight {straight}/{tried}; EveryStopPoint {every}/{tried}; Random {random}/{tried}"
    );
    if tried != 0 {
        println!(
            "{} host ns/instruction (observed core and TestBus, setup excluded)",
            ns / tried as u128
        );
    }
    tried != 0 && file_count == count && passed == [tried; 3]
}

fn main() -> ExitCode {
    let mut sample = false;
    let mut filter = None;
    for arg in env::args().skip(1) {
        if arg == "--sample" {
            sample = true;
        } else if filter.is_none() {
            filter = Some(arg);
        } else {
            eprintln!("Usage: z80-vectors [--sample] [file substring]");
            return ExitCode::FAILURE;
        }
    }
    let Some(root) = env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("Set TOP_CORPUS_DIR to the hash-pinned local corpus root");
        return ExitCode::FAILURE;
    };
    if run(Path::new(&root), sample, filter.as_deref()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
