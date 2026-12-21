// SPDX-License-Identifier: MPL-2.0
//! Single-step the SHA-256-pinned 65816 corpus with a flat, sparse RAM bus.
//! Python 3 supplies JSON decoding and SHA-256 outside the core dependency graph.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    process::Command,
};

use top_w65c816::{
    Cpu, CycleCompletion, CycleKind, CycleProposal, Dormant, InterruptLines, Registers,
};

const MANIFEST: &str = include_str!("../../../corpus/singlestep/w65c816.sha256");
const EXCEPTIONS: &str = include_str!("../../../corpus/singlestep/w65c816.exceptions.tsv");

const DECODE: &str = r#"
from hashlib import sha256
import json
from pathlib import Path
import sys

if len(sys.argv) != 3:
    raise SystemExit("usage: decode <file> <sha256>")

file = Path(sys.argv[1])
raw = file.read_bytes()
if sha256(raw).hexdigest() != sys.argv[2]:
    raise ValueError(f"{file}: SHA-256 mismatch")

def image(state):
    regs = ("pc", "s", "p", "a", "x", "y", "dbr", "d", "pbr", "e")
    return " ".join(str(state[key]) for key in regs) + " " + pairs(state["ram"])

def pairs(rows):
    return " ".join(",".join(str(item) for item in row) for row in rows)

for case in json.loads(raw):
    print(case["name"], image(case["initial"]), image(case["final"]),
          pairs(case["cycles"]), sep="\t")
"#;

type Ram = BTreeMap<u32, u8>;
type Check<T> = Result<T, String>;

fn image(image: &str) -> (Registers, Ram) {
    let mut fields = image.split_whitespace();
    let mut next = || fields.next().expect("missing register");
    let regs = Registers {
        pc: next().parse().unwrap(),
        s: next().parse().unwrap(),
        p: next().parse().unwrap(),
        a: next().parse().unwrap(),
        x: next().parse().unwrap(),
        y: next().parse().unwrap(),
        dbr: next().parse().unwrap(),
        d: next().parse().unwrap(),
        k: next().parse().unwrap(),
        e: match next() {
            "0" => false,
            "1" => true,
            other => panic!("invalid E flag {other}"),
        },
    };
    let ram = fields
        .map(|row| {
            let (addr, data) = row.split_once(',').unwrap();
            (addr.parse().unwrap(), data.parse().unwrap())
        })
        .collect();
    (regs, ram)
}

fn pins(cycle: CycleProposal) -> [u8; 8] {
    [
        if cycle.vda { b'd' } else { b'-' },
        if cycle.vpa { b'p' } else { b'-' },
        if cycle.vector_pull() { b'v' } else { b'-' },
        if cycle.is_write() { b'w' } else { b'r' },
        if cycle.emulation { b'e' } else { b'-' },
        if cycle.m_flag { b'm' } else { b'-' },
        if cycle.x_flag { b'x' } else { b'-' },
        if cycle.mlb { b'l' } else { b'-' },
    ]
}

fn run_case(initial: &str, final_image: &str, trace: &str) -> Check<()> {
    let (initial, mut ram) = image(initial);
    let (final_regs, final_ram) = image(final_image);
    let initial_op = ram
        .get(&((u32::from(initial.k) << 16) | u32::from(initial.pc)))
        .copied();
    let mut core = Cpu::from_registers(initial);
    let lines = InterruptLines::default();
    let mut writes = BTreeSet::new();
    for (index, row) in trace.split_whitespace().enumerate() {
        if row == "None,None,--------" {
            if core.propose_cycle(lines).is_some() || core.dormant() == Dormant::Running {
                return Err(format!(
                    "expected dormant CPU at cycle {}, got {:?}",
                    index + 1,
                    core.dormant()
                ));
            }
            continue;
        }
        if index != 0 && core.at_instruction_boundary() && !matches!(initial_op, Some(0x44 | 0x54))
        {
            return Err(format!("retired before trace cycle {}", index + 1));
        }
        let (addr, rest) = row.split_once(',').unwrap();
        let (data, expected_pins) = rest.split_once(',').unwrap();
        let expected_addr = (addr != "None").then(|| addr.parse::<u32>().unwrap());
        let expected_data = (data != "None").then(|| data.parse::<u8>().unwrap());
        let cycle = core
            .propose_cycle(lines)
            .ok_or("CPU went dormant inside the trace")?;

        // The outstanding transfer and resume point must survive a snapshot.
        let mut restored = core;
        if restored.propose_cycle(lines) != Some(cycle) {
            return Err(format!("snapshot changed proposal at cycle {}", index + 1));
        }
        if expected_pins.as_bytes() != pins(cycle).as_slice()
            || expected_addr.is_some_and(|expected| cycle.addr != expected)
        {
            return Err(format!("cycle {} expected {row}, got {cycle:?}", index + 1));
        }
        let observed = match cycle.kind {
            CycleKind::Internal => None,
            CycleKind::ValidDataWrite | CycleKind::DummyWrite => {
                writes.insert(cycle.addr);
                ram.insert(cycle.addr, cycle.data);
                Some(cycle.data)
            }
            _ => Some(*ram.get(&cycle.addr).ok_or_else(|| {
                format!("cycle {} read missing RAM at {:06x}", index + 1, cycle.addr)
            })?),
        };
        if observed != expected_data {
            return Err(format!(
                "cycle {} expected data {expected_data:?}, got {observed:?}",
                index + 1
            ));
        }
        let completion = CycleCompletion {
            data: observed.unwrap_or_default(),
            lines,
        };
        assert!(core.complete_cycle(completion));
        assert!(restored.complete_cycle(completion));
        assert_eq!(core, restored);
    }
    if !core.at_instruction_boundary() {
        return Err("trace ended before retirement".into());
    }
    if core.registers() != final_regs {
        return Err(format!(
            "expected {final_regs:?}, got {:?}",
            core.registers()
        ));
    }
    for (addr, data) in &final_ram {
        if ram.get(addr) != Some(data) {
            return Err(format!(
                "RAM at {addr:06x}: expected {data:02x}, got {:?}",
                ram.get(addr)
            ));
        }
    }
    if let Some(addr) = writes.iter().find(|addr| !final_ram.contains_key(*addr)) {
        return Err(format!("write to unlisted RAM at {addr:06x}"));
    }
    Ok(())
}

fn exception_rows() -> BTreeMap<&'static str, &'static str> {
    let mut exceptions = BTreeMap::new();
    for row in EXCEPTIONS
        .lines()
        .filter(|row| !row.trim().is_empty() && !row.starts_with('#'))
    {
        let (selector, reason) = row
            .split_once('\t')
            .expect("exception missing cited reason");
        assert!(selector.contains(':') && !reason.trim().is_empty() && !reason.contains('\t'));
        assert!(
            exceptions.insert(selector, reason).is_none(),
            "duplicate exception {selector}"
        );
    }
    exceptions
}

#[test]
#[ignore = "requires Python 3 and the pinned external 65816 corpus"]
fn singlestep_65816() {
    let root =
        env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR to the external corpus root");
    let root = Path::new(&root).join("singlestep/w65c816");
    let mut exceptions = exception_rows();
    let mut count = 0;
    let mut skipped = 0;
    let mut files = 0;
    let mut failures = 0;
    let mut by_file: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for row in MANIFEST
        .lines()
        .filter(|row| !row.starts_with('#') && !row.is_empty())
    {
        let (hash, file) = row.split_once("  ").expect("malformed hash manifest");
        let path = root.join(file);
        assert!(
            fs::metadata(&path).is_ok_and(|info| info.is_file()),
            "missing {}",
            path.display()
        );
        let output = Command::new("python3")
            .args(["-c", DECODE])
            .arg(path)
            .arg(hash)
            .output()
            .expect("start Python 3");
        assert!(
            output.status.success(),
            "{file}: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        files += 1;
        let cases = String::from_utf8(output.stdout).expect("decoded UTF-8");
        let mut names = BTreeSet::new();
        for case in cases.lines() {
            let fields: Vec<_> = case.split('\t').collect();
            let [name, initial, final_image, trace] = fields.as_slice() else {
                panic!("{file}: malformed decoded case");
            };
            assert!(names.insert(*name), "{file}: duplicate case {name}");
            let selector = format!("{file}:{name}");
            match (
                run_case(initial, final_image, trace),
                exceptions.remove(selector.as_str()),
            ) {
                (Err(problem), None) => {
                    failures += 1;
                    by_file
                        .entry(file.to_string())
                        .and_modify(|(n, _)| *n += 1)
                        .or_insert_with(|| (1, format!("{selector}: {problem}")));
                }
                (Ok(()), None) => count += 1,
                (Err(_), Some(_)) => skipped += 1,
                (Ok(()), Some(_)) => panic!("{selector}: stale exception now passes"),
            }
        }
        assert!(!names.is_empty(), "{file}: empty suite");
    }
    assert_eq!(files, 512);
    assert!(exceptions.is_empty(), "unmatched exceptions {exceptions:?}");
    let summary: Vec<String> = by_file
        .iter()
        .take(60)
        .map(|(file, (n, first))| format!("{file} ({n}): {first}"))
        .collect();
    assert_eq!(
        failures,
        0,
        "{}\n({} distinct failing files)\npassed {count}, waived {skipped}",
        summary.join("\n"),
        by_file.len(),
    );
    eprintln!("65816: passed {count} vectors, waived {skipped}, {files} files");
}
