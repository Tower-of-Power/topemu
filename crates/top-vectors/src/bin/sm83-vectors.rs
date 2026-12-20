// SPDX-License-Identifier: MPL-2.0
//! Run the real SM83 on the SHA-1-pinned corpus at
//! `$TOP_CORPUS_DIR/singlestep/sm83`. Optional arguments are `--sample`
//! (one case per file) and a manifest path or substring filter.

use std::{collections::BTreeMap, env, fs, path::Path, process::ExitCode};

use serde::Deserialize;
use sha1::{Digest, Sha1};
use top_sm83::{Completion, Effect, Inputs, Kind, Model, Registers, Sm83, Timing};
use top_state::{Pod, Put, StateError};
use top_vectors::SplitPlan;

const MANIFEST: &str = include_str!("../../../../corpus/singlestep/sm83.sha1");
const EXCEPTIONS: &str = include_str!("../../../../corpus/singlestep/sm83.exceptions.tsv");
const FILE_CASES: usize = 1_000;
const PLANS: [SplitPlan; 3] = [
    SplitPlan::Straight,
    SplitPlan::EveryStopPoint(0x4367),
    SplitPlan::Random(0x89ab),
];

type Result<T> = std::result::Result<T, String>;
type Ram = BTreeMap<u16, u8>;

#[derive(Deserialize)]
struct Image {
    pc: u16,
    sp: u16,
    a: u8,
    f: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    h: u8,
    l: u8,
    ime: u8,
    #[serde(default)]
    ei: u8,
    ram: Vec<(u16, u8)>,
}

impl Image {
    fn registers(&self) -> Registers {
        Registers {
            a: self.a,
            f: self.f,
            b: self.b,
            c: self.c,
            d: self.d,
            e: self.e,
            h: self.h,
            l: self.l,
            sp: self.sp,
            pc: self.pc,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
enum RowKind {
    #[serde(rename = "r-m")]
    Read,
    #[serde(rename = "-wm")]
    Write,
    #[serde(rename = "---")]
    Idle,
}

type Row = (u16, u8, RowKind);

#[derive(Deserialize)]
struct Case {
    name: String,
    initial: Image,
    #[serde(rename = "final")]
    end: Image,
    cycles: Vec<Row>,
}

#[derive(Default)]
struct Wire(Vec<u8>);

impl Put for Wire {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

struct Board {
    ram: Ram,
    now: u64,
}

struct Rig {
    board: Board,
    core: Sm83,
}

impl Rig {
    fn new(initial: &Image) -> Result<Self> {
        let mut core = Sm83::new(Model::Dmg, initial.registers());
        core.load_interrupt_state(initial.ime != 0, initial.ei != 0)
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            board: Board {
                now: 0,
                ram: initial.ram.iter().copied().collect(),
            },
            core,
        })
    }

    fn restore(&mut self) -> Result<()> {
        let mut wire = Wire::default();
        self.core.snapshot().put(&mut wire);
        self.board.now.put(&mut wire);
        u32::try_from(self.board.ram.len())
            .map_err(|error| error.to_string())?
            .put(&mut wire);
        for (&addr, &data) in &self.board.ram {
            addr.put(&mut wire);
            data.put(&mut wire);
        }

        *self = Self::decode_cut(&wire.0).map_err(|error| format!("restore: {error:?}"))?;
        Ok(())
    }

    fn decode_cut(mut encoded: &[u8]) -> std::result::Result<Self, StateError> {
        let mut core = Sm83::new(Model::Dmg, Registers::default());
        let mut snapshot = core.snapshot();
        snapshot.get(&mut encoded)?;
        let mut now = 0u64;
        now.get(&mut encoded)?;
        let mut count = 0u32;
        count.get(&mut encoded)?;
        let mut ram = Ram::new();
        for _ in 0..count {
            let (mut addr, mut data) = (0u16, 0u8);
            addr.get(&mut encoded)?;
            data.get(&mut encoded)?;
            if ram.insert(addr, data).is_some() {
                return Err(StateError::InvalidScalar);
            }
        }
        if !encoded.is_empty() {
            return Err(StateError::InvalidScalar);
        }
        core.restore(&snapshot)?;
        Ok(Self {
            core,
            board: Board { now, ram },
        })
    }

    fn next_edge(&self) -> u64 {
        match self.core.granted() {
            Some((timing, false)) => timing.effect.unwrap_or(timing.end),
            Some((timing, true)) => timing.end,
            None => self.board.now,
        }
    }

    fn advance(&mut self, trace: &mut Vec<Row>) -> Result<()> {
        let p = self.core.proposal().ok_or("CPU unexpectedly dormant")?;
        let timing = match self.core.granted() {
            Some((timing, false)) if timing.effect.is_some() => {
                let edge = timing.effect.ok_or("missing strobe")?;
                let (data, kind) = match p.kind {
                    Kind::Fetch | Kind::Read => (
                        *self
                            .board
                            .ram
                            .get(&p.addr)
                            .ok_or_else(|| format!("unseeded read at {:04x}", p.addr))?,
                        RowKind::Read,
                    ),
                    Kind::Write => {
                        self.board.ram.insert(p.addr, p.data);
                        (p.data, RowKind::Write)
                    }
                    Kind::Internal => return Err("internal row has a strobe".to_owned()),
                };
                trace.push((p.addr, data, kind));
                return self
                    .core
                    .effect(
                        p.seq,
                        edge,
                        Effect {
                            data,
                            if_before_write: 0,
                        },
                    )
                    .map_err(|error| format!("strobe: {error:?}"));
            }
            Some((timing, _)) => timing,
            None => {
                let start = self.board.now;
                let timing = Timing {
                    start,
                    effect: (p.kind != Kind::Internal).then_some(start + 12),
                    end: start + 16,
                };
                return self
                    .core
                    .grant(p.seq, timing)
                    .map_err(|error| format!("grant: {error:?}"));
            }
        };
        let output = self
            .core
            .complete(p.seq, timing.end, Inputs::default())
            .map_err(|error| format!("retirement: {error:?}"))?;
        if output != Completion::None {
            return Err(format!("unexpected board output {output:?}"));
        }
        if p.kind == Kind::Internal {
            trace.push((p.addr, 0, RowKind::Idle));
        }
        self.board.now = timing.end;
        Ok(())
    }

    fn finished(&self) -> bool {
        self.board.now != 0 && self.core.instruction_boundary()
    }
}

fn replay(case: &Case, plan: SplitPlan, idle_address: bool) -> Result<Rig> {
    let mut rig = Rig::new(&case.initial)?;
    let mut trace = Vec::with_capacity(case.cycles.len());
    let mut limit = match plan {
        SplitPlan::Straight => u64::MAX,
        SplitPlan::EveryStopPoint(_) => 0,
        SplitPlan::Random(_) => 1,
    };
    let mut random = if let SplitPlan::Random(seed) = plan {
        seed
    } else {
        0
    };
    while !rig.finished() {
        let edge = rig.next_edge();
        if edge > 16 * 6 {
            return Err("did not retire within six M-cycles".to_owned());
        }
        if edge >= limit {
            // The bound is exclusive. Restore before the due operation.
            rig.restore()?;
            limit = match plan {
                SplitPlan::EveryStopPoint(_) if limit < edge => edge,
                SplitPlan::EveryStopPoint(_) => edge + 1,
                SplitPlan::Random(_) => {
                    random = random
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1);
                    limit + 1 + (random >> 60)
                }
                SplitPlan::Straight => return Err("unreachable straight-run bound".to_owned()),
            };
            continue;
        }
        rig.advance(&mut trace)?;
        if matches!(plan, SplitPlan::EveryStopPoint(_)) {
            // Also stop between commit and grant when they share an edge.
            rig.restore()?;
        }
    }
    if trace.len() != case.cycles.len() {
        return Err(format!(
            "expected {} rows, got {}",
            case.cycles.len(),
            trace.len()
        ));
    }
    for (index, (&actual, &expected)) in trace.iter().zip(&case.cycles).enumerate() {
        if actual != expected
            && !(idle_address && actual.2 == RowKind::Idle && expected.2 == RowKind::Idle)
        {
            return Err(format!(
                "row {index}: expected {expected:?}, got {actual:?}"
            ));
        }
    }
    let expected = case.end.registers();
    let actual = rig.core.registers();
    if actual != expected {
        return Err(format!("expected {expected:?}, got {actual:?}"));
    }
    // §5: an EI with IME already set adds no delay. Upstream writes
    // final.ei=1 for every EI, including its 485 already-enabled cases.
    if rig.core.ime() != (case.end.ime != 0)
        || rig.core.ei_armed() != (case.end.ei != 0 && case.end.ime == 0)
    {
        return Err("IME or effective EI latch differs".to_owned());
    }
    for &(addr, data) in &case.end.ram {
        if rig.board.ram.get(&addr) != Some(&data) {
            return Err(format!("final RAM differs at {addr:04x}"));
        }
    }
    Ok(rig)
}

fn prove(case: &Case, idle_address: bool) -> Result<()> {
    let straight = replay(case, PLANS[0], idle_address)?;
    for plan in &PLANS[1..] {
        let split =
            replay(case, *plan, idle_address).map_err(|error| format!("{plan:?}: {error}"))?;
        if split.core.snapshot() != straight.core.snapshot()
            || split.board.now != straight.board.now
            || split.board.ram != straight.board.ram
        {
            return Err(format!("{plan:?}: final rig differs from straight"));
        }
    }
    Ok(())
}

fn run_file(
    root: &Path,
    file: &str,
    digest: &str,
    sample: bool,
    exceptions: &BTreeMap<&str, &str>,
) -> Result<usize> {
    let bytes = fs::read(root.join(file)).map_err(|error| error.to_string())?;
    if format!("{:x}", Sha1::digest(&bytes)) != digest {
        return Err("SHA-1 mismatch".to_owned());
    }
    let cases: Vec<Case> = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if cases.len() != FILE_CASES {
        return Err(format!(
            "expected {FILE_CASES} cases, found {}",
            cases.len()
        ));
    }
    if let Some(reason) = exceptions.get(file) {
        println!("EXCLUDED {file} ({FILE_CASES} cases) — {reason}");
        return Ok(0);
    }
    let count = if sample { 1 } else { FILE_CASES };
    for case in cases.iter().take(count) {
        prove(case, exceptions.contains_key("idle-address"))
            .map_err(|error| format!("{}: {error}", case.name))?;
    }
    Ok(count)
}

fn run(root: &Path, sample: bool, filter: Option<&str>) -> Result<()> {
    let exceptions: BTreeMap<_, _> = EXCEPTIONS
        .lines()
        .filter(|row| !row.starts_with('#'))
        .map(|row| {
            row.split_once('\t')
                .ok_or("invalid exception row".to_owned())
        })
        .collect::<Result<_>>()?;
    if exceptions.keys().copied().collect::<Vec<_>>()
        != ["idle-address", "v1/10.json", "v1/76.json"]
        || exceptions.values().any(|reason| reason.is_empty())
    {
        return Err("unexpected selectors or empty reason in SM83 exceptions".to_owned());
    }
    let mut cases = 0;
    let mut files = 0;
    let mut failures = 0;
    for (digest, file) in MANIFEST.lines().filter_map(|row| row.split_once("  ")) {
        if filter.is_some_and(|filter| !file.contains(filter)) {
            continue;
        }
        files += 1;
        match run_file(root, file, digest, sample, &exceptions) {
            Ok(count) => cases += count,
            Err(error) => {
                eprintln!("FAIL {file}: {error}");
                failures += 1;
            }
        }
    }
    if files == 0 || (filter.is_none() && files != 500) || failures != 0 {
        return Err(format!(
            "SM83 gate failed ({failures} failed files of {files} selected)"
        ));
    }
    println!("SM83: {files} files verified; {cases} vectors passed all three plans");
    Ok(())
}

fn main() -> ExitCode {
    let mut sample = false;
    let mut filter = None;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--sample" => sample = true,
            _ if !arg.starts_with('-') && filter.is_none() => filter = Some(arg),
            _ => {
                eprintln!("Usage: sm83-vectors [--sample] [file-filter]");
                return ExitCode::FAILURE;
            }
        }
    }
    let Some(root) = env::var_os("TOP_CORPUS_DIR") else {
        println!("SKIP SM83 vectors (TOP_CORPUS_DIR is unset)");
        return ExitCode::SUCCESS;
    };
    match run(
        &Path::new(&root).join("singlestep/sm83"),
        sample,
        filter.as_deref(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
