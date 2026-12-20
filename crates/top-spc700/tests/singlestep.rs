// SPDX-License-Identifier: MPL-2.0

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::PathBuf,
    process::Command,
};

use top_spc700::{Bus, Cpu, Cycle, Registers};

const MANIFEST: &str = include_str!("../../../corpus/singlestep/spc700.sha256");
const EXCEPTIONS: &str = include_str!("../../../corpus/singlestep/spc700.exceptions.tsv");

// Cargo.lock is maintained by the epic verification pass. Use Python's
// standard library for SHA-256 and JSON, and keep the CPU oracle in Rust.
// Each record is: name, initial state, final state, then bus cycles.
const READ_VECTORS: &str = r"
import hashlib
import json
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
raw = path.read_bytes()
if hashlib.sha256(raw).hexdigest() != sys.argv[2]:
    raise SystemExit(f'SHA-256 mismatch: {path}')

def state(snapshot):
    registers = [snapshot[key] for key in ('pc', 'a', 'x', 'y', 'sp', 'psw')]
    memory = [item for pair in snapshot['ram'] for item in pair]
    return ' '.join(map(str, registers + memory))

for vector in json.loads(raw):
    cycles = ' '.join(str(item) for cycle in vector['cycles'] for item in cycle)
    print(vector['name'], state(vector['initial']), state(vector['final']),
          cycles, sep=chr(9))
";

#[derive(Default)]
struct Ram(BTreeMap<u16, u8>);

impl Bus for Ram {
    fn read(&mut self, address: u16) -> u8 {
        self.0.get(&address).copied().unwrap_or(0)
    }

    fn write(&mut self, address: u16, value: u8) {
        self.0.insert(address, value);
    }

    fn idle(&mut self) {}
}

fn data_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

fn number<T: std::str::FromStr>(field: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    field.parse().unwrap()
}

fn parse_snapshot(field: &str) -> (Registers, Ram) {
    let mut fields = field.split_whitespace();
    let mut next = || fields.next().expect("missing register");
    let registers = Registers {
        pc: number(next()),
        a: number(next()),
        x: number(next()),
        y: number(next()),
        sp: number(next()),
        psw: number(next()),
    };
    let mut ram = Ram::default();
    while let Some(address) = fields.next() {
        ram.write(
            number(address),
            number(fields.next().expect("missing RAM byte")),
        );
    }
    (registers, ram)
}

fn check_cycle(actual: Cycle, address: &str, data: &str, kind: &str, context: &str, index: usize) {
    match (actual, kind) {
        (Cycle::Read(actual_address, actual_data), "read") => {
            assert_eq!(
                actual_address,
                number(address),
                "{context} cycle {index}: read address"
            );
            // The producer omits the sampled byte on some discard reads.
            if data != "None" {
                assert_eq!(
                    actual_data,
                    number(data),
                    "{context} cycle {index}: read value"
                );
            }
        }
        (Cycle::Write(actual_address, actual_data), "write") => {
            assert_eq!(
                actual_address,
                number(address),
                "{context} cycle {index}: write address"
            );
            assert_eq!(
                actual_data,
                number(data),
                "{context} cycle {index}: write value"
            );
        }
        (Cycle::Internal, "wait") => {
            assert_eq!(
                (address, data),
                ("None", "None"),
                "{context} cycle {index}: idle"
            );
        }
        _ => panic!("{context} cycle {index}: expected {kind} {address} {data}, got {actual:?}"),
    }
}

fn check_vector(initial: &str, expected: &str, trace: &str, context: &str, opcode: u8) {
    let (registers, initial_ram) = parse_snapshot(initial);
    let mut ram = Ram(initial_ram.0.clone());
    assert_eq!(
        ram.0.get(&registers.pc),
        Some(&opcode),
        "{context}: initial opcode"
    );
    let (expected_registers, expected_ram) = parse_snapshot(expected);
    let mut cpu = Cpu::new(registers);
    let mut fields = trace.split_whitespace();
    let mut index = 0;
    while let Some(address) = fields.next() {
        assert!(
            index == 0 || !cpu.instruction_boundary(),
            "{context}: early retirement"
        );
        let data = fields.next().expect("missing cycle data");
        let kind = fields.next().expect("missing cycle kind");
        let actual = cpu
            .step_cycle(&mut ram)
            .unwrap_or_else(|| panic!("{context}: halted early"));
        check_cycle(actual, address, data, kind, context, index);
        index += 1;
    }
    assert!(
        index > 0 && cpu.instruction_boundary(),
        "{context}: missing retirement"
    );
    assert_eq!(cpu.registers(), expected_registers, "{context}: registers");
    for (&address, &expected) in &expected_ram.0 {
        assert_eq!(ram.read(address), expected, "{context}: RAM {address:#06x}");
    }
    for (address, value) in ram.0 {
        if !expected_ram.0.contains_key(&address) {
            assert_eq!(
                value,
                initial_ram.0.get(&address).copied().unwrap_or_default(),
                "{context}: unlisted RAM change at {address:#06x}",
            );
        }
    }
}

#[test]
#[ignore = "requires Python 3 and the pinned TOP_CORPUS_DIR SPC700 corpus"]
fn sst_spc700_all_opcodes() {
    let root = PathBuf::from(env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR"))
        .join("singlestep/spc700");
    let pinned: BTreeMap<_, _> = data_lines(MANIFEST)
        .map(|line| {
            let (digest, file) = line.split_once("  ").expect("SHA-256 manifest row");
            (file, digest)
        })
        .collect();
    assert_eq!(pinned.len(), 256, "manifest must pin every opcode file");

    // Selectors are a manifest-relative file or file#vector name.
    let mut exceptions = BTreeMap::new();
    for line in data_lines(EXCEPTIONS) {
        let (selector, reason) = line.split_once('\t').expect("TSV exception row");
        assert!(!reason.is_empty(), "exception without a reason: {selector}");
        assert!(
            exceptions.insert(selector, reason).is_none(),
            "duplicate exception: {selector}"
        );
    }
    let mut used = BTreeSet::new();
    let mut count = 0;
    for opcode in 0..=u8::MAX {
        let file = format!("v1/{opcode:02x}.json");
        let digest = pinned[file.as_str()];
        let path = root.join(&file);
        let output = Command::new("python3")
            .arg("-c")
            .arg(READ_VECTORS)
            .arg(&path)
            .arg(digest)
            .output()
            .expect("launch Python 3");
        assert!(
            output.status.success(),
            "{}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        let records = std::str::from_utf8(&output.stdout).expect("UTF-8 vector records");
        assert!(!records.is_empty(), "{file}: no vectors");
        if let Some(reason) = exceptions.get(file.as_str()) {
            eprintln!("Skipping {file}: {reason}");
            used.insert(file);
            continue;
        }
        for record in records.lines() {
            let fields: Vec<_> = record.split('\t').collect();
            let [name, initial, expected, trace] = fields.as_slice() else {
                panic!("{file}: malformed vector record");
            };
            let context = format!("{file}#{name}");
            if let Some(reason) = exceptions.get(context.as_str()) {
                eprintln!("Skipping {context}: {reason}");
                used.insert(context);
                continue;
            }
            check_vector(initial, expected, trace, &context, opcode);
            count += 1;
        }
    }
    for selector in exceptions.keys() {
        assert!(used.contains(*selector), "unused exception: {selector}");
    }
    assert!(count > 0, "no vectors compared");
    eprintln!("Compared {count} SPC700 vectors");
}
