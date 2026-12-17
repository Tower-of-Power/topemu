// SPDX-License-Identifier: MPL-2.0
//! Run the pinned `SingleStepTests` and Dormann oracles from `TOP_CORPUS_DIR`.
//! Optional arguments `6502`, `nes6502` and `dormann` select one suite.
//! Place vectors under their manifest paths and Dormann binaries under
//! `dormann/<sha1>`. See the CPU crate's harness specification for the
//! pinned sources and AS65 options. The `DORMANN` table pins the binary hashes.
use std::{collections::BTreeMap, env, fs, path::Path, time::Instant};

use serde::Deserialize;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_6502::{
    BusError, Cpu, Direction, Lines, M6502, M6507, Profile, Registers, Rp2a03, Rp2a07, Timing,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const MANIFEST: &str = include_str!("../../../../corpus/singlestep/m6502.sha256");
const NMOS: &str = include_str!("../../../../corpus/singlestep/m6502.exceptions.tsv");
const MOS_6507: &str = include_str!("../../../../corpus/singlestep/m6507.exceptions.tsv");
const RICOH: &str = include_str!("../../../../corpus/singlestep/rp2a03.exceptions.tsv");

// Each selector is one named case in one file. Adding a waiver requires a
// cited TSV row and an independently pinned occurrence count here.
const NMOS_COUNTS: &[(&str, usize)] = &[];
const MOS_6507_COUNTS: &[(&str, usize)] = &[];
const RICOH_COUNTS: &[(&str, usize)] = &[];

struct Exceptions {
    rows: BTreeMap<String, usize>,
    hits: BTreeMap<String, usize>,
}

impl Exceptions {
    fn new(tsv: &str, counts: &[(&str, usize)]) -> Result<Self> {
        let mut rows = BTreeMap::new();
        for row in tsv.lines().filter(|row| !row.starts_with('#')) {
            let (selector, reason) = row.split_once('\t').ok_or("missing exception reason")?;
            let (file, case) = selector.split_once(':').ok_or("missing case selector")?;
            let (_, opcode) = file.split_once("/v1/").ok_or("invalid exception path")?;
            let unstable = [
                "8b.json", "ab.json", "93.json", "9b.json", "9c.json", "9e.json", "9f.json",
            ];
            if !unstable.contains(&opcode)
                || case.is_empty()
                || reason.is_empty()
                || reason.contains('\t')
            {
                return Err(format!("invalid unstable-opcode exception {row:?}").into());
            }
            let (_, count) = counts
                .iter()
                .find(|(key, _)| *key == selector)
                .ok_or("exception has no pinned count")?;
            if *count == 0 || rows.insert(selector.to_owned(), *count).is_some() {
                return Err(format!("invalid count or duplicate selector {selector}").into());
            }
        }
        if rows.len() != counts.len() {
            return Err("unmatched pinned exception count".into());
        }
        Ok(Self {
            rows,
            hits: BTreeMap::new(),
        })
    }

    fn failure(&mut self, file: &str, name: &str, problem: &str) -> Result<()> {
        let selector = format!("{file}:{name}");
        if self.rows.contains_key(&selector) {
            *self.hits.entry(selector).or_default() += 1;
            Ok(())
        } else {
            Err(format!("{selector}: {problem}").into())
        }
    }

    fn verify(&self) -> Result<()> {
        if self.hits != self.rows {
            return Err(format!(
                "exception counts differ: expected {:?}, got {:?}",
                self.rows, self.hits
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Image {
    pc: u16,
    s: u8,
    a: u8,
    x: u8,
    y: u8,
    p: u8,
    ram: Vec<(u16, u8)>,
}

impl Image {
    fn registers(&self) -> Registers {
        Registers {
            pc: self.pc,
            s: self.s,
            a: self.a,
            x: self.x,
            y: self.y,
            p: self.p & 0xcf,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Rw {
    Read,
    Write,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    initial: Image,
    #[serde(rename = "final")]
    end: Image,
    cycles: Vec<(u16, u8, Rw)>,
}

fn cell(ram: &[(u16, u8)], address: u16) -> Option<u8> {
    ram.iter()
        .find(|&&(key, _)| key == address)
        .map(|&(_, byte)| byte)
}

fn replay<P: Profile>(case: &Case, opcode: u8) -> std::result::Result<(), String> {
    let mut ram = case.initial.ram.clone();
    if cell(&ram, case.initial.pc) != Some(opcode) || case.cycles.is_empty() {
        return Err("invalid initial opcode or empty cycle trace".into());
    }
    let jam = matches!(
        opcode,
        0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xb2 | 0xd2 | 0xf2
    );
    let mut cpu = Cpu::<P>::new(case.initial.registers());
    for (cycle, &expected) in case.cycles.iter().enumerate() {
        if cycle != 0 && cpu.at_instruction_boundary() {
            return Err(format!("retired before cycle {}", cycle + 1));
        }
        let proposal = cpu.proposal().ok_or("missing proposal")?;
        let address = proposal.logical_address;
        let (byte, rw) = match proposal.direction {
            Direction::Read => (
                cell(&ram, address)
                    .ok_or_else(|| format!("uninitialized read at ${address:04x}"))?,
                Rw::Read,
            ),
            Direction::Write(byte) => (byte, Rw::Write),
        };
        let actual = (address, byte, rw);
        if actual != expected {
            return Err(format!(
                "cycle {} {:?}: expected {expected:?}, got {actual:?}",
                cycle + 1,
                proposal.kind
            ));
        }
        run_cycle(&mut cpu, cycle as u64, |proposal| {
            if let Direction::Write(data) = proposal.direction {
                if let Some((_, value)) = ram.iter_mut().find(|(key, _)| *key == address) {
                    *value = data;
                } else {
                    ram.push((address, data));
                }
            }
            byte
        })
        .map_err(|error| format!("cycle {} bus protocol: {error}", cycle + 1))?;
    }
    if if jam {
        !cpu.jammed()
    } else {
        !cpu.at_instruction_boundary()
    } {
        return Err("wrong final execution boundary".into());
    }
    if cpu.registers() != case.end.registers() {
        return Err(format!(
            "registers expected {:?}, got {:?}",
            case.end.registers(),
            cpu.registers()
        ));
    }
    for &(address, byte) in &case.end.ram {
        if cell(&ram, address) != Some(byte) {
            return Err(format!("final RAM at ${address:04x} expected ${byte:02x}"));
        }
    }
    Ok(())
}

fn run_cycle<P: Profile>(
    cpu: &mut Cpu<P>,
    tick: u64,
    apply: impl FnOnce(top_6502::Proposal) -> u8,
) -> std::result::Result<(), BusError> {
    let id = cpu.proposal().ok_or(BusError::WrongRequest)?.id;
    cpu.grant(id, tick, Timing::timed(tick, tick, tick + 1))?;
    cpu.sample(id, tick, Lines::default())?;
    cpu.effect(id, tick, apply)?;
    cpu.complete(id, tick + 1)?;
    Ok(())
}

fn manifest() -> Result<BTreeMap<&'static str, &'static str>> {
    let mut entries = BTreeMap::new();
    for row in MANIFEST.lines().filter(|row| !row.starts_with('#')) {
        let (digest, file) = row.split_once("  ").ok_or("invalid manifest row")?;
        if digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || entries.insert(file, digest).is_some()
        {
            return Err(format!("invalid manifest row {row:?}").into());
        }
    }
    if entries.len() != 512 {
        return Err("expected 512 files in the manifest".into());
    }
    Ok(entries)
}

fn suite<P: Profile, Q: Profile>(
    root: &Path,
    manifest: &BTreeMap<&str, &str>,
    set: &str,
    profiles: [(&str, Exceptions); 2],
) -> Result<()> {
    let start = Instant::now();
    let [(name_p, mut exceptions_p), (name_q, mut exceptions_q)] = profiles;
    let mut total = 0;
    for opcode in 0..=u8::MAX {
        let file = format!("{set}/v1/{opcode:02x}.json");
        let bytes = fs::read(root.join(&file))?;
        let expected = manifest
            .get(file.as_str())
            .ok_or("missing manifest entry")?;
        if format!("{:x}", Sha256::digest(&bytes)) != *expected {
            return Err(format!("SHA-256 mismatch for {file}").into());
        }
        let cases: Vec<Case> = serde_json::from_slice(&bytes)?;
        if cases.len() != 10_000 {
            return Err(format!("{file}: expected 10000 cases, found {}", cases.len()).into());
        }
        for case in &cases {
            if let Err(problem) = replay::<P>(case, opcode) {
                exceptions_p.failure(&file, &case.name, &format!("{name_p}: {problem}"))?;
            }
            if let Err(problem) = replay::<Q>(case, opcode) {
                exceptions_q.failure(&file, &case.name, &format!("{name_q}: {problem}"))?;
            }
        }
        total += cases.len();
    }
    for (variant, exceptions) in [(name_p, exceptions_p), (name_q, exceptions_q)] {
        exceptions.verify()?;
        let waived = exceptions.hits.values().sum::<usize>();
        println!(
            "{set} {variant}: {}/{} passed, {waived} exceptions {:?}",
            total - waived,
            total,
            exceptions.hits
        );
    }
    println!("{set} elapsed {:.3}s", start.elapsed().as_secs_f64());
    Ok(())
}

struct Dormann {
    label: &'static str,
    sha1: &'static str,
    start: u16,
    success: u16,
    load: u16,
    decimal: bool,
}

const DORMANN: [Dormann; 3] = [
    Dormann {
        label: "functional",
        sha1: "55c9ab5b137c8ced3c666bfdb55c8285782baad9",
        start: 0x0400,
        success: 0x3469,
        load: 0,
        decimal: false,
    },
    Dormann {
        label: "decimal A/C",
        sha1: "ee58ff7c30a9659c437cc2f8fb7f0b167dd4707f",
        start: 0x0200,
        success: 0x024b,
        load: 0x0200,
        decimal: true,
    },
    Dormann {
        label: "decimal A/C/N/V/Z",
        sha1: "ee3b51e2cf4a49493fe40b2f37d3ef0018a568ce",
        start: 0x0200,
        success: 0x024b,
        load: 0x0200,
        decimal: true,
    },
];

fn dormann(root: &Path, test: &Dormann) -> Result<()> {
    let start = Instant::now();
    let image = fs::read(root.join("dormann").join(test.sha1))?;
    if format!("{:x}", Sha1::digest(&image)) != test.sha1 {
        return Err(format!("SHA-1 mismatch for {}", test.label).into());
    }
    let mut ram = vec![0; 65536];
    let load = usize::from(test.load);
    ram[load..load + image.len()].copy_from_slice(&image);
    let mut cpu = Cpu::<M6502>::new(Registers {
        pc: test.start,
        ..Registers::ZERO
    });
    let mut last_pc = None;
    for tick in 0..200_000_000 {
        if cpu.jammed() {
            return Err(format!("{} jammed at ${:04x}", test.label, cpu.registers().pc).into());
        }
        if cpu.at_instruction_boundary() {
            let pc = cpu.registers().pc;
            if pc == test.success && (test.decimal || last_pc == Some(pc)) {
                if test.decimal && ram[0x0b] != 0 {
                    return Err(format!("{} set ERROR to {}", test.label, ram[0x0b]).into());
                }
                println!(
                    "Dormann {}: passed at ${pc:04x}, {tick} cycles ({:.3}s)",
                    test.label,
                    start.elapsed().as_secs_f64()
                );
                return Ok(());
            }
            if last_pc == Some(pc) {
                return Err(format!("{} trapped at ${pc:04x}", test.label).into());
            }
            last_pc = Some(pc);
        }
        run_cycle(&mut cpu, tick, |proposal| {
            let value = &mut ram[usize::from(proposal.logical_address)];
            if let Direction::Write(data) = proposal.direction {
                *value = data;
            }
            *value
        })
        .map_err(|error| format!("{} cycle {} bus protocol: {error}", test.label, tick + 1))?;
    }
    Err(format!("{} timed out", test.label).into())
}

fn main() -> Result<()> {
    let root =
        env::var_os("TOP_CORPUS_DIR").ok_or("set TOP_CORPUS_DIR to the 65x02 corpus root")?;
    let root = Path::new(&root);
    let mode = env::args().nth(1);
    let manifest = manifest()?;
    match mode.as_deref() {
        None | Some("6502" | "nes6502" | "dormann") => {}
        _ => return Err("usage: m6502-vectors [6502|nes6502|dormann]".into()),
    }
    if mode.as_deref().is_none_or(|mode| mode == "6502") {
        suite::<M6502, M6507>(
            root,
            &manifest,
            "6502",
            [
                ("NMOS 6502", Exceptions::new(NMOS, NMOS_COUNTS)?),
                ("6507", Exceptions::new(MOS_6507, MOS_6507_COUNTS)?),
            ],
        )?;
    }
    if mode.as_deref().is_none_or(|mode| mode == "nes6502") {
        suite::<Rp2a03, Rp2a07>(
            root,
            &manifest,
            "nes6502",
            [
                ("RP2A03", Exceptions::new(RICOH, RICOH_COUNTS)?),
                ("RP2A07", Exceptions::new(RICOH, RICOH_COUNTS)?),
            ],
        )?;
    }
    if mode.as_deref().is_none_or(|mode| mode == "dormann") {
        for test in &DORMANN {
            dormann(root, test)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_protocol_error_returns_to_the_runner() {
        let mut cpu = Cpu::<M6502>::new(Registers::ZERO);
        cpu.reset(true);
        assert_eq!(
            run_cycle(&mut cpu, 0, |_| panic!("unexpected bus effect")),
            Err(BusError::WrongRequest)
        );
    }

    #[test]
    fn manifest_and_exception_pins() {
        let entries = manifest().unwrap();
        for set in ["6502", "nes6502"] {
            for opcode in 0..=u8::MAX {
                assert!(entries.contains_key(format!("{set}/v1/{opcode:02x}.json").as_str()));
            }
        }
        for (tsv, counts) in [
            (NMOS, NMOS_COUNTS),
            (MOS_6507, MOS_6507_COUNTS),
            (RICOH, RICOH_COUNTS),
        ] {
            let mut exceptions = Exceptions::new(tsv, counts).unwrap();
            for &(selector, count) in counts {
                let (file, case) = selector.split_once(':').unwrap();
                for _ in 0..count {
                    exceptions
                        .failure(file, case, "qualification probe")
                        .unwrap();
                }
            }
            exceptions.verify().unwrap();
            assert!(
                exceptions
                    .failure("6502/v1/ea.json", "unlisted", "unexpected")
                    .is_err()
            );
        }
    }
}
