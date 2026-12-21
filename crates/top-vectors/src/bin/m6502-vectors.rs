// SPDX-License-Identifier: MPL-2.0
//! Run the pinned `SingleStepTests` and Dormann oracles from `TOP_CORPUS_DIR`.
//! Optional arguments `6502`, `nes6502`, `sally`, `m65sc02` (or `wdc65c02`) and `dormann`
//! select one suite. Place vectors under their manifest paths and Dormann
//! binaries under `dormann/<sha1>`. See the CPU crate's harness specification
//! for the pinned sources and AS65 options. The `DORMANN` table pins the binary
//! hashes.
use std::{collections::BTreeMap, env, fs, path::Path, time::Instant};

use serde::Deserialize;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_6502::{
    BusError, Cpu, Direction, Lines, M65sc02, M65sc02BitOps, M6502, M6507, Profile, Registers,
    Rp2a03, Rp2a07, Sally, Timing,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const MANIFEST: &str = include_str!("../../../../corpus/singlestep/m6502.sha256");
const MANIFEST_65SC02: &str = include_str!("../../../../corpus/singlestep/m65sc02.sha256");
const NMOS: &str = include_str!("../../../../corpus/singlestep/m6502.exceptions.tsv");
const MOS_6507: &str = include_str!("../../../../corpus/singlestep/m6507.exceptions.tsv");
const RICOH: &str = include_str!("../../../../corpus/singlestep/rp2a03.exceptions.tsv");
const M65SC02_EXCEPTIONS: &str =
    include_str!("../../../../corpus/singlestep/m65sc02.exceptions.tsv");
#[cfg(test)]
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

// Each selector is one named case in one file. Adding a waiver requires a
// cited TSV row and an independently pinned occurrence count here.
const NMOS_COUNTS: &[(&str, usize)] = &[];
const MOS_6507_COUNTS: &[(&str, usize)] = &[];
const RICOH_COUNTS: &[(&str, usize)] = &[];

// Pinned per-file exception replacement counts for the Lynx 65SC02 profiles
// (see crates/top-6502/src/lib.rs §1.6).
const LYNX_I_COUNTS: &[(&str, usize)] = &[
    ("lynx-i/wdc65c02/v1/07.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/0f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/17.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/1f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/27.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/2f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/37.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/3f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/47.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/4f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/57.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/5f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/67.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/6f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/77.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/7f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/87.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/8f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/97.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/9f.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/a7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/af.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/b7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/bf.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/c7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/cf.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/d7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/df.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/e7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/ef.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/f7.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/ff.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/5c.json:all", 10_000),
    ("lynx-i/wdc65c02/v1/11.json:cross", 5_023),
    ("lynx-i/wdc65c02/v1/31.json:cross", 5_011),
    ("lynx-i/wdc65c02/v1/51.json:cross", 4_969),
    ("lynx-i/wdc65c02/v1/71.json:cross", 4_920),
    ("lynx-i/wdc65c02/v1/b1.json:cross", 4_885),
    ("lynx-i/wdc65c02/v1/d1.json:cross", 5_022),
    ("lynx-i/wdc65c02/v1/f1.json:cross", 4_942),
    ("lynx-i/wdc65c02/v1/1d.json:cross", 4_965),
    ("lynx-i/wdc65c02/v1/3c.json:cross", 5_003),
    ("lynx-i/wdc65c02/v1/3d.json:cross", 5_005),
    ("lynx-i/wdc65c02/v1/5d.json:cross", 4_961),
    ("lynx-i/wdc65c02/v1/7d.json:cross", 5_060),
    ("lynx-i/wdc65c02/v1/bc.json:cross", 4_999),
    ("lynx-i/wdc65c02/v1/bd.json:cross", 4_941),
    ("lynx-i/wdc65c02/v1/dd.json:cross", 4_998),
    ("lynx-i/wdc65c02/v1/fd.json:cross", 4_933),
    ("lynx-i/wdc65c02/v1/19.json:cross", 4_905),
    ("lynx-i/wdc65c02/v1/39.json:cross", 4_907),
    ("lynx-i/wdc65c02/v1/59.json:cross", 4_965),
    ("lynx-i/wdc65c02/v1/79.json:cross", 4_941),
    ("lynx-i/wdc65c02/v1/b9.json:cross", 4_929),
    ("lynx-i/wdc65c02/v1/be.json:cross", 4_960),
    ("lynx-i/wdc65c02/v1/d9.json:cross", 4_933),
    ("lynx-i/wdc65c02/v1/f9.json:cross", 4_921),
    ("lynx-i/wdc65c02/v1/1e.json:cross", 4_966),
    ("lynx-i/wdc65c02/v1/3e.json:cross", 5_006),
    ("lynx-i/wdc65c02/v1/5e.json:cross", 4_912),
    ("lynx-i/wdc65c02/v1/7e.json:cross", 4_968),
];

const LYNX_II_COUNTS: &[(&str, usize)] = &[
    ("lynx-ii/wdc65c02/v1/5c.json:all", 10_000),
    ("lynx-ii/wdc65c02/v1/11.json:cross", 5_023),
    ("lynx-ii/wdc65c02/v1/31.json:cross", 5_011),
    ("lynx-ii/wdc65c02/v1/51.json:cross", 4_969),
    ("lynx-ii/wdc65c02/v1/71.json:cross", 4_920),
    ("lynx-ii/wdc65c02/v1/b1.json:cross", 4_885),
    ("lynx-ii/wdc65c02/v1/d1.json:cross", 5_022),
    ("lynx-ii/wdc65c02/v1/f1.json:cross", 4_942),
    ("lynx-ii/wdc65c02/v1/1d.json:cross", 4_965),
    ("lynx-ii/wdc65c02/v1/3c.json:cross", 5_003),
    ("lynx-ii/wdc65c02/v1/3d.json:cross", 5_005),
    ("lynx-ii/wdc65c02/v1/5d.json:cross", 4_961),
    ("lynx-ii/wdc65c02/v1/7d.json:cross", 5_060),
    ("lynx-ii/wdc65c02/v1/bc.json:cross", 4_999),
    ("lynx-ii/wdc65c02/v1/bd.json:cross", 4_941),
    ("lynx-ii/wdc65c02/v1/dd.json:cross", 4_998),
    ("lynx-ii/wdc65c02/v1/fd.json:cross", 4_933),
    ("lynx-ii/wdc65c02/v1/19.json:cross", 4_905),
    ("lynx-ii/wdc65c02/v1/39.json:cross", 4_907),
    ("lynx-ii/wdc65c02/v1/59.json:cross", 4_965),
    ("lynx-ii/wdc65c02/v1/79.json:cross", 4_941),
    ("lynx-ii/wdc65c02/v1/b9.json:cross", 4_929),
    ("lynx-ii/wdc65c02/v1/be.json:cross", 4_960),
    ("lynx-ii/wdc65c02/v1/d9.json:cross", 4_933),
    ("lynx-ii/wdc65c02/v1/f9.json:cross", 4_921),
    ("lynx-ii/wdc65c02/v1/1e.json:cross", 4_966),
    ("lynx-ii/wdc65c02/v1/3e.json:cross", 5_006),
    ("lynx-ii/wdc65c02/v1/5e.json:cross", 4_912),
    ("lynx-ii/wdc65c02/v1/7e.json:cross", 4_968),
];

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

struct CmosExceptions {
    profile: &'static str,
    rows: BTreeMap<String, usize>,
    hits: BTreeMap<String, usize>,
}

impl CmosExceptions {
    fn new(tsv: &str, profile: &'static str, counts: &[(&str, usize)]) -> Result<Self> {
        let prefix = format!("{profile}/wdc65c02/v1/");
        let mut rows = BTreeMap::new();
        for row in tsv.lines().filter(|row| !row.starts_with('#')) {
            let (selector, reason) = row.split_once('\t').ok_or("missing exception reason")?;
            if reason.is_empty() || reason.contains('\t') {
                return Err(format!("invalid exception reason {row:?}").into());
            }
            if !selector.starts_with(&prefix) {
                continue;
            }
            let (_, kind) = selector.split_once(':').ok_or("missing selector kind")?;
            if !matches!(kind, "all" | "cross") {
                return Err(format!("invalid CMOS exception selector {selector:?}").into());
            }
            let (_, count) = counts
                .iter()
                .find(|(key, _)| *key == selector)
                .ok_or_else(|| format!("exception {selector} has no pinned count"))?;
            if *count == 0 || rows.insert(selector.to_owned(), *count).is_some() {
                return Err(format!("invalid count or duplicate selector {selector}").into());
            }
        }
        if rows.len() != counts.len() {
            return Err(format!("unmatched pinned exception count for {profile}").into());
        }
        Ok(Self {
            profile,
            rows,
            hits: BTreeMap::new(),
        })
    }

    fn record(&mut self, file: &str, kind: &str) -> Result<()> {
        let selector = format!("{}/{file}:{kind}", self.profile);
        if self.rows.contains_key(&selector) {
            *self.hits.entry(selector).or_default() += 1;
            Ok(())
        } else {
            Err(format!("unlisted CMOS exception {selector}").into())
        }
    }

    fn verify(&self) -> Result<()> {
        if self.hits != self.rows {
            return Err(format!(
                "{} exception counts differ: expected {:?}, got {:?}",
                self.profile, self.rows, self.hits
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize)]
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

#[derive(Clone, Deserialize)]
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

fn seed_ram(ram: &mut Vec<(u16, u8)>, address: u16) -> u8 {
    if let Some(byte) = cell(ram, address) {
        byte
    } else {
        ram.push((address, 0));
        0
    }
}

fn is_crossing_ind_y(case: &Case) -> std::result::Result<bool, String> {
    let z = cell(&case.initial.ram, case.initial.pc.wrapping_add(1))
        .ok_or("missing (zp),Y zero-page operand")?;
    let base_lo = cell(&case.initial.ram, u16::from(z)).ok_or("missing (zp),Y pointer low")?;
    Ok(u16::from(base_lo) + u16::from(case.initial.y) > 0xff)
}

fn is_crossing_abs_idx(case: &Case, use_y: bool) -> std::result::Result<bool, String> {
    let base_lo = cell(&case.initial.ram, case.initial.pc.wrapping_add(1))
        .ok_or("missing indexed base low byte")?;
    let index = if use_y {
        case.initial.y
    } else {
        case.initial.x
    };
    Ok(u16::from(base_lo) + u16::from(index) > 0xff)
}

fn lynx_replacement(
    case: &Case,
    opcode: u8,
    has_bit_ops: bool,
) -> std::result::Result<Option<(&'static str, Case)>, String> {
    if !has_bit_ops && (opcode & 0x07) == 0x07 {
        let mut replaced = case.clone();
        replaced.end = case.initial.clone();
        replaced.end.pc = case.initial.pc.wrapping_add(1);
        replaced.cycles = vec![(case.initial.pc, opcode, Rw::Read)];
        return Ok(Some(("all", replaced)));
    }
    if opcode == 0x5c {
        let mut replaced = case.clone();
        let pc = case.initial.pc;
        let q1 = pc.wrapping_add(1);
        let q2 = pc.wrapping_add(2);
        let z = seed_ram(&mut replaced.initial.ram, q1);
        let r2 = seed_ram(&mut replaced.initial.ram, q2);
        let addr3 = 0xff00 | u16::from(z);
        let r3 = seed_ram(&mut replaced.initial.ram, addr3);
        let r4 = seed_ram(&mut replaced.initial.ram, 0xffff);
        replaced.cycles = vec![
            (pc, opcode, Rw::Read),
            (q1, z, Rw::Read),
            (q2, r2, Rw::Read),
            (addr3, r3, Rw::Read),
            (0xffff, r4, Rw::Read),
            (0xffff, r4, Rw::Read),
            (0xffff, r4, Rw::Read),
            (0xffff, r4, Rw::Read),
        ];
        return Ok(Some(("all", replaced)));
    }
    if matches!(opcode, 0x11 | 0x31 | 0x51 | 0x71 | 0xb1 | 0xd1 | 0xf1) && is_crossing_ind_y(case)?
    {
        let mut replaced = case.clone();
        if replaced.cycles.len() < 6 {
            return Err("short crossing (zp),Y trace".into());
        }
        replaced.cycles.remove(4);
        return Ok(Some(("cross", replaced)));
    }
    let abs_y = matches!(
        opcode,
        0x19 | 0x39 | 0x59 | 0x79 | 0xb9 | 0xbe | 0xd9 | 0xf9
    );
    let abs_x = matches!(
        opcode,
        0x1d | 0x3c | 0x3d | 0x5d | 0x7d | 0xbc | 0xbd | 0xdd | 0xfd | 0x1e | 0x3e | 0x5e | 0x7e
    );
    if (abs_x || abs_y) && is_crossing_abs_idx(case, abs_y)? {
        let mut replaced = case.clone();
        if replaced.cycles.len() < 5 {
            return Err("short crossing absolute-indexed trace".into());
        }
        replaced.cycles.remove(3);
        return Ok(Some(("cross", replaced)));
    }
    Ok(None)
}

fn replay<P: Profile>(case: &Case, opcode: u8, allow_jam: bool) -> std::result::Result<(), String> {
    replay_with_holds::<P>(case, opcode, allow_jam, |_| 0)
}

fn replay_with_holds<P: Profile>(
    case: &Case,
    opcode: u8,
    allow_jam: bool,
    holds: impl Fn(usize) -> u64,
) -> std::result::Result<(), String> {
    let mut ram = case.initial.ram.clone();
    if cell(&ram, case.initial.pc) != Some(opcode) || case.cycles.is_empty() {
        return Err("invalid initial opcode or empty cycle trace".into());
    }
    let jam = allow_jam
        && matches!(
            opcode,
            0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xb2 | 0xd2 | 0xf2
        );
    let mut cpu = Cpu::<P>::new(case.initial.registers());
    let mut tick = 0;
    for (cycle, &expected) in case.cycles.iter().enumerate() {
        if cycle != 0 && cpu.at_instruction_boundary() {
            return Err(format!("retired before cycle {}", cycle + 1));
        }
        let proposal = cpu.proposal().ok_or("missing proposal")?;
        for _ in 0..holds(cycle) {
            hold_sally_cycle(&mut cpu, proposal)
                .map_err(|problem| format!("cycle {} hold: {problem}", cycle + 1))?;
            tick += 1;
        }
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
        run_cycle(&mut cpu, tick, |proposal| {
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
        tick += 1;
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

fn hold_sally_cycle<P: Profile>(
    cpu: &mut Cpu<P>,
    proposal: top_6502::Proposal,
) -> std::result::Result<(), String> {
    let registers = cpu.registers();
    cpu.hold(proposal.id, Lines::default())
        .map_err(|error| error.to_string())?;
    if cpu.proposal() != Some(proposal)
        || cpu.registers() != registers
        || cpu.in_flight().is_some()
        || !cpu.was_held()
    {
        return Err("denied cycle changed the request or advanced the CPU".into());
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

fn parse_manifest(
    text: &'static str,
    expected_len: usize,
) -> Result<BTreeMap<&'static str, &'static str>> {
    let mut entries = BTreeMap::new();
    for row in text.lines().filter(|row| !row.starts_with('#')) {
        let (digest, file) = row.split_once("  ").ok_or("invalid manifest row")?;
        if digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || entries.insert(file, digest).is_some()
        {
            return Err(format!("invalid manifest row {row:?}").into());
        }
    }
    if entries.len() != expected_len {
        return Err(format!("expected {expected_len} files in the manifest").into());
    }
    Ok(entries)
}

fn manifest() -> Result<BTreeMap<&'static str, &'static str>> {
    parse_manifest(MANIFEST, 512)
}

fn manifest_65sc02() -> Result<BTreeMap<&'static str, &'static str>> {
    parse_manifest(MANIFEST_65SC02, 256)
}

fn load_nmos_cases(root: &Path, manifest: &BTreeMap<&str, &str>, file: &str) -> Result<Vec<Case>> {
    let bytes = fs::read(root.join(file))?;
    let expected = manifest.get(file).ok_or("missing manifest entry")?;
    if format!("{:x}", Sha256::digest(&bytes)) != *expected {
        return Err(format!("SHA-256 mismatch for {file}").into());
    }
    let cases: Vec<Case> = serde_json::from_slice(&bytes)?;
    if cases.len() != 10_000 {
        return Err(format!("{file}: expected 10000 cases, found {}", cases.len()).into());
    }
    Ok(cases)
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
        let cases = load_nmos_cases(root, manifest, &file)?;
        for case in &cases {
            if let Err(problem) = replay::<P>(case, opcode, true) {
                exceptions_p.failure(&file, &case.name, &format!("{name_p}: {problem}"))?;
            }
            if let Err(problem) = replay::<Q>(case, opcode, true) {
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

fn suite_sally(root: &Path, manifest: &BTreeMap<&str, &str>) -> Result<()> {
    let lengths = [1, 2, 7];
    let mut total = 0;
    for opcode in 0..=u8::MAX {
        let file = format!("6502/v1/{opcode:02x}.json");
        let cases = load_nmos_cases(root, manifest, &file)?;
        for (index, case) in cases.iter().enumerate() {
            let check = |result: std::result::Result<(), String>| {
                result.map_err(|problem| format!("{file} {}: {problem}", case.name))
            };
            check(replay::<Sally>(case, opcode, true))?;
            check(replay_with_holds::<Sally>(case, opcode, true, |cycle| {
                lengths[cycle % lengths.len()]
            }))?;
            // Move one hold through every position in a fixed sample per opcode.
            if index % 625 == 0 {
                for position in 0..case.cycles.len() {
                    check(replay_with_holds::<Sally>(case, opcode, true, |cycle| {
                        if cycle == position {
                            lengths[position % lengths.len()]
                        } else {
                            0
                        }
                    }))?;
                }
            }
        }
        total += cases.len();
    }
    println!("6502 SALLY: {total}/{total} passed with and without HALT");
    Ok(())
}

fn check_cmos_case<P: Profile>(
    case: &Case,
    opcode: u8,
    file: &str,
    ordinal: usize,
    has_bit_ops: bool,
    exceptions: &mut CmosExceptions,
) -> Result<()> {
    if let Some((kind, replaced)) = lynx_replacement(case, opcode, has_bit_ops)? {
        exceptions.record(file, kind)?;
        replay::<P>(&replaced, opcode, false).map_err(|problem| {
            format!(
                "{}/{file}:{ordinal} ({}): {problem}",
                exceptions.profile, case.name
            )
        })?;
    } else {
        replay::<P>(case, opcode, false).map_err(|problem| {
            format!(
                "{}/{file}:{ordinal} ({}): {problem}",
                exceptions.profile, case.name
            )
        })?;
    }
    Ok(())
}

fn suite_65sc02(root: &Path, manifest: &BTreeMap<&str, &str>) -> Result<()> {
    let start = Instant::now();
    let mut lynx_i = CmosExceptions::new(M65SC02_EXCEPTIONS, "lynx-i", LYNX_I_COUNTS)?;
    let mut lynx_ii = CmosExceptions::new(M65SC02_EXCEPTIONS, "lynx-ii", LYNX_II_COUNTS)?;
    let mut total = 0;
    for opcode in 0..=u8::MAX {
        let file = format!("wdc65c02/v1/{opcode:02x}.json");
        let bytes = fs::read(root.join(&file))?;
        let expected = manifest
            .get(file.as_str())
            .ok_or("missing manifest entry")?;
        if format!("{:x}", Sha256::digest(&bytes)) != *expected {
            return Err(format!("SHA-256 mismatch for {file}").into());
        }
        if matches!(opcode, 0xcb | 0xdb) {
            if !bytes.is_empty() {
                return Err(
                    format!("{file}: expected empty file, found {} bytes", bytes.len()).into(),
                );
            }
            continue;
        }
        let cases: Vec<Case> = serde_json::from_slice(&bytes)?;
        if cases.len() != 10_000 {
            return Err(format!("{file}: expected 10000 cases, found {}", cases.len()).into());
        }
        for (index, case) in cases.iter().enumerate() {
            let ordinal = index + 1;
            check_cmos_case::<M65sc02>(case, opcode, &file, ordinal, false, &mut lynx_i)?;
            check_cmos_case::<M65sc02BitOps>(case, opcode, &file, ordinal, true, &mut lynx_ii)?;
        }
        total += cases.len();
    }
    for (variant, exceptions) in [("Lynx I 65SC02", lynx_i), ("Lynx II 65SC02", lynx_ii)] {
        exceptions.verify()?;
        let replaced = exceptions.hits.values().sum::<usize>();
        println!(
            "wdc65c02 {variant}: {total}/{total} passed ({replaced} expected-trace replacements)"
        );
    }
    println!("wdc65c02 elapsed {:.3}s", start.elapsed().as_secs_f64());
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
    let manifest_cmos = manifest_65sc02()?;
    match mode.as_deref() {
        None | Some("6502" | "nes6502" | "sally" | "m65sc02" | "wdc65c02" | "dormann") => {}
        _ => {
            return Err(
                "usage: m6502-vectors [6502|nes6502|sally|m65sc02|wdc65c02|dormann]".into(),
            );
        }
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
    if mode.as_deref() == Some("sally") {
        suite_sally(root, &manifest)?;
    }
    if mode
        .as_deref()
        .is_none_or(|mode| matches!(mode, "m65sc02" | "wdc65c02"))
    {
        suite_65sc02(root, &manifest_cmos)?;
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

    #[test]
    fn lynx_cpu_singlestep_wdc65c02_both_profiles() {
        let entries = manifest_65sc02().unwrap();
        for opcode in 0..=u8::MAX {
            let key = format!("wdc65c02/v1/{opcode:02x}.json");
            let digest = entries.get(key.as_str()).unwrap();
            if matches!(opcode, 0xcb | 0xdb) {
                assert_eq!(*digest, EMPTY_SHA256);
            } else {
                assert_ne!(*digest, EMPTY_SHA256);
            }
        }
        for (profile, counts) in [("lynx-i", LYNX_I_COUNTS), ("lynx-ii", LYNX_II_COUNTS)] {
            let mut exceptions = CmosExceptions::new(M65SC02_EXCEPTIONS, profile, counts).unwrap();
            for &(selector, count) in counts {
                let rest = selector
                    .strip_prefix(&format!("{profile}/"))
                    .expect("profile prefix");
                let (file, kind) = rest.split_once(':').unwrap();
                for _ in 0..count {
                    exceptions.record(file, kind).unwrap();
                }
            }
            exceptions.verify().unwrap();
            assert!(exceptions.record("wdc65c02/v1/ea.json", "all").is_err());
        }
    }

    #[test]
    fn lynx_replacement_handles_bitops_5c_and_crossing_indexed() {
        // Verify expected-trace replacement for Lynx I bit-op ($07), $5C with
        // missing + aliased read addresses, and crossing indexed read ($1D).
        let bitop = Case {
            name: "07 probe".into(),
            initial: Image {
                pc: 0x0200,
                s: 0xff,
                a: 0,
                x: 0,
                y: 0,
                p: 0x20,
                ram: vec![(0x0200, 0x07), (0x0201, 0x40), (0x0040, 0xff)],
            },
            end: Image {
                pc: 0x0202,
                s: 0xff,
                a: 0,
                x: 0,
                y: 0,
                p: 0x20,
                ram: vec![(0x0200, 0x07), (0x0201, 0x40), (0x0040, 0xfe)],
            },
            cycles: vec![
                (0x0200, 0x07, Rw::Read),
                (0x0201, 0x40, Rw::Read),
                (0x0040, 0xff, Rw::Read),
                (0x0040, 0xff, Rw::Read),
                (0x0040, 0xfe, Rw::Write),
            ],
        };
        let (kind, replaced) = lynx_replacement(&bitop, 0x07, false).unwrap().unwrap();
        assert_eq!(kind, "all");
        replay::<M65sc02>(&replaced, 0x07, false).unwrap();
        assert!(lynx_replacement(&bitop, 0x07, true).unwrap().is_none());
        replay::<M65sc02BitOps>(&bitop, 0x07, false).unwrap();

        let nop5c = Case {
            name: "5c alias".into(),
            initial: Image {
                pc: 0xfffe,
                s: 0x80,
                a: 0,
                x: 0,
                y: 0,
                p: 0x20,
                ram: vec![(0xfffe, 0x5c), (0xffff, 0x34), (0x0000, 0x12)],
            },
            end: Image {
                pc: 0x0001,
                s: 0x80,
                a: 0,
                x: 0,
                y: 0,
                p: 0x20,
                ram: vec![(0xfffe, 0x5c), (0xffff, 0x34), (0x0000, 0x12)],
            },
            cycles: vec![
                (0xfffe, 0x5c, Rw::Read),
                (0xffff, 0x34, Rw::Read),
                (0x0000, 0x12, Rw::Read),
                (0x0000, 0x12, Rw::Read),
            ],
        };
        let (kind, replaced) = lynx_replacement(&nop5c, 0x5c, false).unwrap().unwrap();
        assert_eq!(kind, "all");
        assert_eq!(replaced.cycles.len(), 8);
        assert_eq!(replaced.cycles[3], (0xff34, 0x00, Rw::Read));
        assert_eq!(replaced.cycles[4], (0xffff, 0x34, Rw::Read));
        replay::<M65sc02>(&replaced, 0x5c, false).unwrap();
        replay::<M65sc02BitOps>(&replaced, 0x5c, false).unwrap();
    }

    #[test]
    fn lynx_replacement_handles_crossing_indexed_reads() {
        let cross_ora = Case {
            name: "1d cross".into(),
            initial: Image {
                pc: 0x1000,
                s: 0xf0,
                a: 0x0f,
                x: 0x10,
                y: 0,
                p: 0x20,
                ram: vec![
                    (0x1000, 0x1d),
                    (0x1001, 0xf8),
                    (0x1002, 0x20),
                    (0x2108, 0x80),
                ],
            },
            end: Image {
                pc: 0x1003,
                s: 0xf0,
                a: 0x8f,
                x: 0x10,
                y: 0,
                p: 0xa0,
                ram: vec![
                    (0x1000, 0x1d),
                    (0x1001, 0xf8),
                    (0x1002, 0x20),
                    (0x2108, 0x80),
                ],
            },
            cycles: vec![
                (0x1000, 0x1d, Rw::Read),
                (0x1001, 0xf8, Rw::Read),
                (0x1002, 0x20, Rw::Read),
                (0x1002, 0x20, Rw::Read),
                (0x2108, 0x80, Rw::Read),
            ],
        };
        let (kind, replaced) = lynx_replacement(&cross_ora, 0x1d, false).unwrap().unwrap();
        assert_eq!(kind, "cross");
        assert_eq!(replaced.cycles.len(), 4);
        replay::<M65sc02>(&replaced, 0x1d, false).unwrap();
        replay::<M65sc02BitOps>(&replaced, 0x1d, false).unwrap();
    }
}
