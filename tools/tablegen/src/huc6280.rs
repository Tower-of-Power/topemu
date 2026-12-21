// SPDX-License-Identifier: MPL-2.0
//! `HuC6280` execution table, checked against the CSV and its ordered bus recipes.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::{
    locks,
    model::{Result, require},
    read,
    validate::Digest,
    write,
};

pub fn split(lock: &str) -> (&str, &str) {
    lock.find("\n# huc6280 ")
        .map_or((lock, ""), |i| lock.split_at(i + 1))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Slot<'a> {
    micro: &'a str,
    guard: &'a str,
}

impl<'a> Slot<'a> {
    fn parse(token: &'a str) -> Self {
        let (micro, guard) = token.split_once(':').unwrap_or((token, "Always"));
        Self { micro, guard }
    }

    fn active(self, path: PathCases) -> Result<bool> {
        match self.guard {
            "Always" => Ok(true),
            "Taken" => Ok(path.taken),
            "T" => Ok(path.t),
            "DecimalT" => Ok(path.decimal && path.t),
            "DecimalNoT" => Ok(path.decimal && !path.t),
            _ => Err(format!("unknown cycle guard {}", self.guard)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PathCases {
    taken: bool,
    t: bool,
    decimal: bool,
}

impl PathCases {
    fn all() -> impl Iterator<Item = Self> {
        (0..8).map(|bits| Self {
            taken: bits & 1 != 0,
            t: bits & 2 != 0,
            decimal: bits & 4 != 0,
        })
    }
}

struct Row<'a> {
    opcode: u8,
    mnemonic: &'a str,
    mode: &'a str,
    bytes: u8,
    cycles: u8,
    sequence: &'a str,
    extra: &'a str,
}

impl Row<'_> {
    fn operation(&self) -> &str {
        match self.mnemonic.as_bytes() {
            [b'B', b'B', b'R' | b'S', b'0'..=b'7'] | [b'R' | b'S', b'M', b'B', b'0'..=b'7'] => {
                &self.mnemonic[..3]
            }
            _ => self.mnemonic,
        }
    }
}

fn extract(source: &str) -> Result<Vec<Row<'_>>> {
    const HEADER: &str = "opcode,mnemonic,mode,bytes,base_cycles,sequence,extra_cycles,flags";
    let mut lines = source.lines();
    require(lines.next() == Some(HEADER), || {
        "wrong HuC6280 extract header".into()
    })?;
    let rows = lines
        .map(|line| {
            let parts: Vec<_> = line.split(',').collect();
            let [
                opcode,
                mnemonic,
                mode,
                bytes,
                cycles,
                sequence,
                extra,
                _flags,
            ] = parts.as_slice()
            else {
                return Err(format!("invalid HuC6280 extract row {line}"));
            };
            let row = Row {
                opcode: u8::from_str_radix(opcode, 16).map_err(|e| e.to_string())?,
                mnemonic,
                mode,
                bytes: bytes.parse::<u8>().map_err(|e| e.to_string())?,
                cycles: cycles.parse::<u8>().map_err(|e| e.to_string())?,
                sequence,
                extra,
            };
            require(
                mnemonic
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                    && !mnemonic.is_empty()
                    && matches!(*extra, "-" | "6*N" | "D+1" | "T+3" | "T+3|D+1" | "taken+2"),
                || format!("invalid decode or surcharges for {opcode}"),
            )?;
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;
    require(rows.iter().map(|r| r.opcode).eq(0..=255), || {
        "HuC6280 extract must enumerate all 256 opcodes in order".into()
    })?;
    Ok(rows)
}

type Recipes<'a> = BTreeMap<(&'a str, &'a str), Vec<Slot<'a>>>;
type Entries = Vec<(u16, String, u64)>;

fn recipes(source: &str) -> Result<Recipes<'_>> {
    let mut recipes = BTreeMap::new();
    for line in source
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let mut words = line.split_ascii_whitespace();
        let group = words.next().unwrap_or_default();
        let name = words.next().ok_or_else(|| format!("no name in {line}"))?;
        require(
            matches!(group, "mode" | "suffix" | "full" | "special")
                && recipes
                    .insert((group, name), words.map(Slot::parse).collect())
                    .is_none(),
            || format!("invalid or duplicate recipe {line}"),
        )?;
    }
    Ok(recipes)
}

fn execution<'a>(row: &Row<'_>, recipes: &Recipes<'a>) -> Result<Vec<Slot<'a>>> {
    if let Some(full) = recipes.get(&("full", row.sequence)) {
        return Ok(full.clone());
    }
    let mut steps = recipes
        .get(&("mode", row.mode))
        .cloned()
        .ok_or_else(|| format!("missing mode {}", row.mode))?;
    if row.sequence == "read" && row.mode != "imm" {
        steps.push(Slot::parse("ReadData"));
    }
    let variant = match row.operation() {
        "ADC" => "read:adc",
        "SBC" => "read:sbc",
        "ORA" | "EOR" | "AND" => "read:t",
        _ => row.sequence,
    };
    steps.extend_from_slice(
        recipes
            .get(&("suffix", variant))
            .ok_or_else(|| format!("missing suffix {variant}"))?,
    );
    Ok(steps)
}

// Independent expansion of specification notes 4–8. Names encode the
// address source and latch identity as well as read/write/idle position.
fn expected(row: &Row<'_>, path: PathCases) -> Result<Vec<&'static str>> {
    let mut steps = vec!["Fetch"];
    let program = match row.sequence {
        "branch" => {
            if path.taken {
                "O0 Dummy Idle"
            } else {
                "O0"
            }
        }
        "branch-always" => "O0 Idle Idle",
        "branch-bit" => {
            if path.taken {
                "O0 Idle O1 Idle ReadData Idle Idle"
            } else {
                "O0 Idle O1 Idle ReadData"
            }
        }
        "call" => "O0 Idle PushPcHigh PushPcLow O1 Idle",
        "call-relative" => "O0 Idle PushReturnHigh PushReturnLow Idle Idle Idle",
        "return-subroutine" => "Dummy Idle PullLow PullHigh Idle Idle",
        "return-interrupt" => "Dummy Idle PullStatus PullLow PullPcHigh Idle",
        "break" => "O0 PushPcHigh PushPcLow PushBreak VectorLow VectorHigh Idle",
        "block" => "Dummy Idle PushY PushA PushX O0 O1 O2 O3 O4 O5 Idle",
        "speed" => "SpeedDummy Idle",
        _ => {
            steps.extend(
                match row.mode {
                    "imp" | "acc" => "Dummy",
                    "imm" => "O0",
                    "zp" | "zx" | "zy" => "O0 Idle",
                    "abs" | "ax" | "ay" | "ai" | "axi" | "iz" | "izx" => "O0 O1 Idle",
                    "ix" | "zi" | "iy" => "O0 Idle PointerLow PointerHigh Idle",
                    "ia" | "iax" => "O0 O1 O2 Idle",
                    _ => return Err(format!("unknown spec mode {}", row.mode)),
                }
                .split_ascii_whitespace(),
            );
            match row.sequence {
                "implied" | "jump" => "",
                "read" => {
                    if row.mode != "imm" {
                        steps.push("ReadData");
                    }
                    let redirected = path.t && row.extra.contains("T+3");
                    if redirected {
                        steps.extend(["TRead", "Idle"]);
                    }
                    if path.decimal && row.extra.contains("D+1") {
                        steps.push(if path.t { "Idle" } else { "Dummy" });
                    }
                    if redirected { "TWrite" } else { "" }
                }
                "write" => "WriteData",
                "modify" => "ReadData Idle WriteModified",
                "modify-bit" => "ReadData Idle Idle WriteModified",
                "test" => "Idle ReadData Idle",
                "push" => "PushRegister",
                "pull" => "Idle PullRegister",
                "swap" => "Idle",
                "map-read" => "Idle Idle",
                "map-write" => "Idle Idle Idle",
                "vdc-strobe" => "Idle Strobe",
                "jump-indirect" => "JumpLow JumpHigh Idle",
                _ => return Err(format!("unknown spec sequence {}", row.sequence)),
            }
        }
    };
    steps.extend(program.split_ascii_whitespace());
    Ok(steps)
}

fn check_paths(row: &Row<'_>, steps: &[Slot<'_>]) -> Result<()> {
    let mut reached = vec![false; steps.len()];
    for path in PathCases::all() {
        let mut actual = vec!["Fetch"];
        for (slot, reached) in steps.iter().zip(&mut reached) {
            if slot.active(path)? {
                *reached = true;
                actual.push(slot.micro);
            }
        }
        let expected = expected(row, path)?;
        let fetches = actual.iter().filter(|name| **name == "Fetch").count();
        let operands: Vec<_> = actual
            .iter()
            .copied()
            .filter(|name| name.starts_with('O'))
            .collect();
        let extra = (usize::from(path.taken && row.extra.contains("taken+2")) * 2)
            + (usize::from(path.t && row.extra.contains("T+3")) * 3)
            + usize::from(path.decimal && row.extra.contains("D+1"));
        require(
            actual == expected
                && fetches == 1
                && operands
                    == ["O0", "O1", "O2", "O3", "O4", "O5"]
                        [..usize::from(row.bytes.saturating_sub(1)).min(6)]
                && fetches + operands.len() == usize::from(row.bytes)
                && actual.len() + if row.sequence == "block" { 4 } else { 0 }
                    == usize::from(row.cycles) + extra,
            || {
                format!(
                    "HuC6280 {:02X} {path:?}: expected {expected:?}, got {actual:?}",
                    row.opcode
                )
            },
        )?;
    }
    require(reached.into_iter().all(|reachable| reachable), || {
        format!("HuC6280 {:02X}: unreachable cycle", row.opcode)
    })
}

fn rust_name(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .into_iter()
        .map(|c| c.to_ascii_uppercase())
        .chain(chars.map(|c| c.to_ascii_lowercase()))
        .collect()
}

fn emit_steps(out: &mut String, name: &str, steps: &[Slot<'_>]) {
    write!(out, "pub(crate) const {name}: &[Step] = &[").expect("write to String");
    for slot in steps {
        write!(out, "Step(Micro::{}, Guard::{}), ", slot.micro, slot.guard)
            .expect("write to String");
    }
    out.push_str("];\n");
}

fn digest_steps(digest: &mut Digest, steps: &[Slot<'_>]) {
    for slot in steps {
        digest.frame(slot.micro.as_bytes());
        digest.frame(slot.guard.as_bytes());
    }
}

fn special(out: &mut String, recipes: &Recipes<'_>, rev: u16) -> Result<Entries> {
    let mut entries = Vec::new();
    for (id, name, rust, spec) in [
        (
            256,
            "irq",
            "IRQ",
            "Dummy Dummy PushPcHigh PushPcLow PushInterrupt VectorLow VectorHigh Idle",
        ),
        (
            257,
            "block-byte",
            "BLOCK_BYTE",
            "Idle BlockRead Idle BlockWrite Idle Idle",
        ),
        (
            258,
            "block-finish",
            "BLOCK_FINISH",
            "Idle PullX PullA PullY",
        ),
    ] {
        let steps = recipes
            .get(&("special", name))
            .ok_or_else(|| format!("missing {name}"))?;
        require(
            steps
                .iter()
                .copied()
                .eq(spec.split_ascii_whitespace().map(Slot::parse)),
            || format!("bad {name} sequence"),
        )?;
        let mut digest = Digest::new();
        digest.frame(&rev.to_le_bytes());
        digest_steps(&mut digest, steps);
        entries.push((id, name.to_owned(), digest.finish()));
        emit_steps(out, rust, steps);
    }
    Ok(entries)
}

fn render(rows: &[Row<'_>], recipes: &Recipes<'_>, rev: u16) -> Result<(String, Entries)> {
    let mut out = String::from(
        "// SPDX-License-Identifier: MPL-2.0\n// Generated by tablegen from the HuC6280 extract and microprogram.\n\nuse crate::micro::{Decode, Guard, Micro, Mode, Opcode, Step};\n\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(crate) enum Operation {\n",
    );
    let ops: BTreeSet<_> = rows.iter().map(Row::operation).collect();
    for op in ops {
        writeln!(out, "    {},", rust_name(op)).expect("write to String");
    }
    out.push_str("}\n\n");
    let mut entries = special(&mut out, recipes, rev)?;
    let mut programs = BTreeMap::new();
    let mut decode = String::new();
    for row in rows {
        let steps = execution(row, recipes)?;
        check_paths(row, &steps)?;
        let count = programs.len();
        let id = *programs.entry(steps.clone()).or_insert_with(|| {
            emit_steps(&mut out, &format!("P{count}"), &steps);
            count
        });
        let mut digest = Digest::new();
        digest.frame(&rev.to_le_bytes());
        digest.frame(row.mnemonic.as_bytes());
        digest.frame(row.mode.as_bytes());
        digest_steps(&mut digest, &steps);
        let tag = row.opcode;
        let documented = row.mnemonic != "NOP" || tag == 0xea;
        entries.push((u16::from(tag), format!("Op{tag:02X}"), digest.finish()));
        writeln!(
            decode,
            "    Decode {{ opcode: Opcode {{ mnemonic: {:?}, mode: Mode::{}, bytes: {}, cycles: {}, documented: {documented} }}, operation: Operation::{}, steps: P{id} }},",
            row.mnemonic, rust_name(row.mode), row.bytes, row.cycles, rust_name(row.operation())
        ).expect("write to String");
    }
    entries.sort_by_key(|entry| entry.0);
    out.push_str("\npub(crate) const DECODE: [Decode; 256] = [\n");
    out.push_str(&decode);
    out.push_str("];\n");
    Ok((out, entries))
}

fn action_digests(chip: &Path) -> Result<BTreeMap<String, String>> {
    [
        ("Alu", &["alu.rs"][..]),
        ("Bus", &["bus.rs"][..]),
        ("Core", &["cpu.rs", "cpu/execute.rs"][..]),
        ("Io", &["io.rs"][..]),
        ("Micro", &["micro.rs"][..]),
    ]
    .into_iter()
    .map(|(name, files)| {
        let mut digest = Digest::new();
        for file in files {
            digest.frame(
                read(&chip.join("src").join(file))?
                    .replace("\r\n", "\n")
                    .as_bytes(),
            );
        }
        Ok((name.into(), format!("{:016x}", digest.finish())))
    })
    .collect()
}

pub fn generate(
    root: &Path,
    old_actions: &str,
    old_cont: &str,
    base: Option<&str>,
    check: bool,
) -> Result<(String, String)> {
    let chip = root.join("crates/top-huc6280");
    let file = chip.join("src/tables.rs");
    let actions = locks::parse_actions(&read(&chip.join("actions.txt"))?)?;
    let extract_source = read(&chip.join("opcodes.csv"))?;
    let microprogram = read(&chip.join("microprogram.txt"))?;
    let (generated, entries) = render(
        &extract(&extract_source)?,
        &recipes(&microprogram)?,
        actions.behaviour.rev,
    )?;
    let continuations = locks::continuation_lock(
        "huc6280",
        entries
            .iter()
            .map(|(id, name, digest)| (*id, name.as_str(), *digest)),
        old_cont,
    )?;
    let mut digest = Digest::new();
    digest.frame(generated.as_bytes());
    let behaviour = locks::behaviour_digest(&chip, &file, digest)?;
    let digests = action_digests(&chip)?;
    require(digests.keys().eq(actions.arms.keys()), || {
        "HuC6280 action declarations do not cover the implementation".into()
    })?;
    let action_lock =
        locks::lock_actions("huc6280", &actions, &digests, &behaviour, old_actions, base)?;
    if check {
        require(read(&file)? == generated, || {
            "HuC6280 generated table drift".into()
        })?;
    } else {
        write(&file, &generated)?;
    }
    println!(
        "huc6280: 256 opcodes, {} continuation forms, {} action groups",
        entries.len(),
        digests.len()
    );
    Ok((action_lock, continuations.text))
}
