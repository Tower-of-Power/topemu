// SPDX-License-Identifier: MPL-2.0
//! TLCS-900/H programs and ADR-0019 physical expansion (EXTRACT-FORMAT v2).
mod physical;
#[path = "../../../crates/top-tlcs900/src/timing.rs"]
mod timing;
use crate::{
    Signatures,
    emit::Generated,
    model::{Map, Result, require, unique_map},
    validate::Digest,
};
use serde::Deserialize;
use std::{collections::BTreeSet, fmt::Write as _, path::Path};
use timing::Op;

pub fn split(s: &str) -> (&str, &str) {
    s.find("\n# tlcs900 ")
        .map_or((s, ""), |i| s.split_at(i + 1))
}

type PathSpec = (serde_json::Value, String);
#[derive(Deserialize)]
struct Description {
    version: u8,
    cpu: String,
    unit: String,
    demand: String,
    fallback: String,
    signals: serde_json::Value,
    counts: serde_json::Value,
    #[serde(deserialize_with = "unique_map")]
    prefixes: Map<Vec<[String; 3]>>,
    #[serde(deserialize_with = "unique_map")]
    forms: Map<Form>,
    #[serde(deserialize_with = "unique_map")]
    entries: Map<PathSpec>,
}
#[derive(Deserialize)]
struct Form {
    space: String,
    opcode: String,
    instruction: String,
    size: String,
    sample: Option<String>,
    #[serde(deserialize_with = "unique_map")]
    paths: Map<PathSpec>,
}
const SPACES: [&str; 9] = [
    "base", "regB", "regW", "regL", "srcB", "srcW", "srcL", "dst", "relative",
];
fn space(name: &str) -> Result<usize> {
    SPACES
        .iter()
        .position(|v| *v == name)
        .ok_or_else(|| format!("bad space {name}"))
}
fn hex(s: &str) -> Result<u8> {
    u8::from_str_radix(s, 16).map_err(|e| e.to_string())
}
fn range(s: &str) -> Result<core::ops::RangeInclusive<u8>> {
    let (l, r) = s.split_once('-').unwrap_or((s, s));
    let r = hex(l)?..=hex(r)?;
    require(!r.is_empty(), || format!("empty range {s}"))?;
    Ok(r)
}
fn number(s: &str, max: u8) -> Result<u8> {
    s.parse::<u8>()
        .ok()
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| format!("invalid count {s}"))
}
fn operand(s: &str) -> Result<&'static str> {
    Ok(match s {
        "" => "None",
        "R" => "Short",
        "r" => "Reg",
        "RR" => "Pair",
        "rr" => "Wide",
        "cr" => "Control",
        "A" => "A",
        "WA" => "Wa",
        "F" => "Flags",
        "F'" => "Alt",
        "SR" => "Status",
        "(M)" => "Mem",
        "M" => "Address",
        "(a8)" => "Direct",
        "(a16)" => "Fixed",
        "(R)" => "Pointer",
        "(dst)" => "Dest",
        "(src)" => "Source",
        "#" => "Literal",
        "#3" | "#3 / DI" => "Small",
        "#4" => "Nibble",
        "cc" => "Condition",
        "d8" => "Rel8",
        "d16" => "Rel16",
        "a16" | "a24" => "Abs",
        _ => return Err(format!("bad operand {s}")),
    })
}
fn title(s: &str) -> String {
    format!("{}{}", s[..1].to_uppercase(), s[1..].to_ascii_lowercase())
}

#[derive(Debug)]
struct Program {
    inline: u8,
    ops: Vec<Op>,
}
fn program((total, seq): &PathSpec, entry: Option<&str>) -> Result<Program> {
    let mut tokens = seq.split_whitespace().peekable();
    let mut inline = 0;
    if entry.is_none() {
        require(tokens.next() == Some("f"), || {
            format!("missing opcode {seq}")
        })?;
        if let Some(s) = tokens.peek().and_then(|s| s.strip_prefix('d')) {
            inline = number(s, 5)?;
            tokens.next();
        }
    }
    let mut ops = Vec::new();
    let mut states = 0u32;
    let mut dynamic = false;
    while let Some(t) = tokens.next() {
        let (op, cost) = match t {
            "idle" => (Op::Idle, 1),
            "x" => (Op::Redirect, 0),
            "halt" => (Op::Halt, 0),
            "v" => (Op::Vector, 4),
            "vReset" => (Op::Reset, 4),
            "rDE" => (Op::De, 2),
            "rHL" => (Op::Hl, 2),
            "pushPC" => (Op::PushPc, 4),
            "popPC" => (Op::PopPc, 4),
            "pushSR" => (Op::PushSr, 2),
            "popSR" => (Op::PopSr, 2),
            _ if t.starts_with('i') => {
                let n = number(&t[1..], 26)?;
                if tokens.peek() == Some(&"ik") {
                    tokens.next();
                    dynamic = true;
                    (Op::Shift(n), n)
                } else {
                    (Op::Window(n), n)
                }
            }
            _ => {
                let (verb, w) = t.split_at(t.len() - 1);
                let n = match w {
                    "B" => 1,
                    "W" => 2,
                    "L" => 4,
                    _ => return Err(format!("bad width {t}")),
                };
                let op = match verb {
                    "r" => Op::Read(n),
                    "w" => Op::Write(n),
                    "push" => Op::Push(n),
                    "pop" => Op::Pop(n),
                    _ => return Err(format!("bad op {t}")),
                };
                (op, if n == 4 { 4 } else { 2 })
            }
        };
        states += u32::from(cost);
        ops.push(op);
    }
    states += match entry {
        Some("irq8x8") => 10,
        Some("irq16x8") => 4,
        Some("irq8x16") => 6,
        _ => 0,
    };
    require(
        states > 0
            && ops.len() <= 8
            && match entry {
                Some("reset") => total.is_null() && seq == "vReset x",
                _ if dynamic => total == "3+k" && states == 3,
                _ => total == states,
            },
        || format!("bad total for {seq}: {states} vs {total}"),
    )?;
    Ok(Program { inline, ops })
}

// Lower the data dependencies independently of the ordered token stream.
// The printed state total funds the internal window after paying these
// transfers. A swapped read/write must fail even when the total agrees.
fn dependencies(f: &Form, edge: &str) -> Result<(u8, Vec<String>)> {
    let (name, args) = f
        .instruction
        .split_once(' ')
        .unwrap_or((&f.instruction, ""));
    let width = &f.size;
    let inline = match (name, args) {
        ("LDAR", _) => 0,
        ("LDX", _) => 5,
        ("EI" | "LDF" | "LDC", _) => 1,
        (_, s) if s.contains("d16") || s.contains("a16") => 2,
        (_, s) if s.contains("d8") || s.contains("#4") => 1,
        (_, "a24") => 3,
        (_, s) if s.split(',').any(|v| v == "#") => {
            (match width.as_str() {
                "B" => 1,
                "W" => 2,
                "L" => 4,
                _ => return Err("literal without width".into()),
            }) + u8::from(args.contains("a8"))
        }
        _ => 0,
    };
    let mut tail = match (name, edge) {
        (_, "fallthrough" | "high") => vec![],
        ("JP" | "JR" | "JRL" | "DJNZ", _) => vec!["Redirect".into(), "Window(2)".into()],
        ("CALL" | "CALR", _) => vec!["PushPc".into(), "Redirect".into(), "Window(2)".into()],
        ("RET" | "RETD", _) => vec!["PopPc".into(), "Redirect".into(), "Window(2)".into()],
        ("RETI", _) => vec![
            "PopSr".into(),
            "PopPc".into(),
            "Redirect".into(),
            "Window(2)".into(),
        ],
        ("SWI", _) => vec![
            "PushPc".into(),
            "PushSr".into(),
            "Vector".into(),
            "Redirect".into(),
            "Window(2)".into(),
        ],
        ("MULA", _) => vec!["De".into(), "Hl".into()],
        ("HALT", _) => vec!["Halt".into()],
        ("LINK", _) => vec!["Push(4)".into()],
        ("UNLK", _) => vec!["Pop(4)".into()],
        _ => {
            let w = match width.as_str() {
                "B" => 1,
                "W" => 2,
                "L" => 4,
                _ => 0,
            };
            let mut steps = vec![];
            let memory = args.contains('(');
            if name == "POP" {
                steps.push(if args == "SR" {
                    "PopSr".into()
                } else {
                    format!("Pop({w})")
                });
            }
            let source = args
                .split_once(',')
                .is_some_and(|(_, b)| b.starts_with('('));
            if memory && name != "POP" && name != "LDX" && (name != "LD" || source) {
                steps.push(format!("Read({w})"));
            }
            if name == "PUSH" {
                steps.push(if args == "SR" {
                    "PushSr".into()
                } else {
                    format!("Push({w})")
                });
            }
            let read_only = matches!(
                name,
                "BIT" | "ANDCF" | "ORCF" | "XORCF" | "LDCF" | "PUSH" | "CP"
            );
            if memory
                && !read_only
                && (args.starts_with('(')
                    || matches!(
                        name,
                        "INC" | "DEC" | "RLD" | "RRD" | "SET" | "TSET" | "RES" | "CHG" | "STCF"
                    ))
            {
                steps.push(format!("Write({w})"));
            }
            steps
        }
    };
    if edge == "final" {
        tail.push("Window(1)".into());
    }
    Ok((inline, tail))
}
fn check_dependencies(form: &Form, edge: &str, p: &Program) -> Result<()> {
    let (inline, tail) = dependencies(form, edge)?;
    require(
        p.inline == inline
            && matches!(p.ops.first(), Some(Op::Window(_) | Op::Shift(_)))
            && p.ops[1..]
                .iter()
                .map(|op| format!("{op:?}"))
                .eq(tail.iter().cloned()),
        || {
            format!(
                "{} {edge}: expected d{inline} and {tail:?}, got {p:?}",
                form.instruction
            )
        },
    )
}

type Output = (
    Generated,
    usize,
    usize,
    usize,
    Signatures,
    Vec<(u16, String, u64)>,
);
struct Seal {
    entries: Vec<(u16, String, u64)>,
    revision: String,
}
impl Seal {
    fn add(&mut self, id: u16, name: String, desc: &str) -> u64 {
        let mut d = Digest::new();
        for part in [
            "tlcs900/v2 decode-demand:4 window:budget/4 transfer:descriptor/offset/4 shift:16 repeat:element sample:last-or-candidate entry:defer halt:rise dma:boundary gear:anchor phases:start/wait/sample/finish/commit",
            &self.revision,
            &name,
            desc,
        ] {
            d.frame(part.as_bytes());
        }
        let digest = d.finish();
        self.entries.push((id, name, digest));
        digest
    }
}

struct Prefix {
    space: usize,
    mode: String,
    signature: String,
    bytes: u8,
    window: u8,
    sequence: String,
}
fn prefix_tables(desc: &Description, seal: &mut Seal, out: &mut String) -> Result<Vec<Prefix>> {
    let mut prefixes = vec![Prefix {
        space: 0,
        mode: "base".into(),
        signature: String::new(),
        bytes: 0,
        window: 0,
        sequence: String::new(),
    }];
    let mut leads = [0u8; 256];
    let mut selectors = std::collections::BTreeMap::new();
    let mut rows = vec!["Prefix::BASE".into()];
    for (name, group) in &desc.prefixes {
        let index = space(name)?;
        require(index != 0, || "base prefix".into())?;
        for [selector, mode, seq] in group {
            let id = u8::try_from(rows.len()).map_err(|e| e.to_string())?;
            let (lead, second) = selector
                .split_once(' ')
                .map_or((selector.as_str(), None), |(a, b)| (a, Some(b)));
            for opcode in range(lead)? {
                let lead = &mut leads[usize::from(opcode)];
                if let Some(pattern) = second {
                    require(*lead == 0 || *lead == 255, || "ambiguous prefix".into())?;
                    *lead = 255;
                    let row = selectors.entry(opcode).or_insert([0u8; 256]);
                    let (mask, value) = match pattern {
                        "......00" => (3, 0),
                        "......01" => (3, 1),
                        _ => (255, hex(pattern)?),
                    };
                    for b in 0..=255u8 {
                        if b & mask == value {
                            require(row[usize::from(b)] == 0, || {
                                format!("duplicate selector {selector}")
                            })?;
                            row[usize::from(b)] = id;
                        }
                    }
                } else {
                    require(*lead == 0, || format!("duplicate lead {opcode}"))?;
                    *lead = id;
                }
            }
            let (bytes, window) = match seq.as_str() {
                "f" => (1, 0),
                "f d1 i1" => (2, 1),
                "f d2 i2" => (3, 2),
                "f d3 i3" => (4, 3),
                "f d3" => (4, 0),
                _ => return Err(format!("bad prefix {seq}")),
            };
            let signature = format!("{selector} {mode} {seq}");
            let digest = seal.add(u16::from(id), format!("decode.{name}.{mode}"), &signature);
            rows.push(format!("Prefix {{ space:{index}, mode: Mode::{}, bytes:{bytes}, window:{window}, digest:0x{digest:016x} }}",format_args!("{}{}",&mode[..1].to_uppercase(),&mode[1..])));
            prefixes.push(Prefix {
                space: index,
                mode: mode.clone(),
                signature,
                bytes,
                window,
                sequence: seq.clone(),
            });
        }
    }
    require(
        rows.len() < 255 && selectors[&0xf3][0x13] != selectors[&0xf3][3],
        || "relative selector".into(),
    )?;
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static PREFIXES: [Prefix; {}] = [\n{},\n];",
        rows.len(),
        rows.join(",\n")
    )
    .unwrap();
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static LEAD: [u8;256] = {leads:?};"
    )
    .unwrap();
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) fn selector(lead:u8, second:u8)->u8 {{ match lead {{"
    )
    .unwrap();
    for (lead, row) in selectors {
        writeln!(out, "{lead} => {row:?}[usize::from(second)],").unwrap();
    }
    out.push_str("_=>0,\n}}\n");
    Ok(prefixes)
}

fn edges(f: &Form) -> (&'static str, &'static str, &'static str) {
    match f.instruction.as_str() {
        "EI #3 / DI" => ("Mask", "enable", "disable"),
        "LDIR (dst),(src)" | "LDDR (dst),(src)" | "CPIR A,(R)" | "CPIR WA,(R)" | "CPDR A,(R)"
        | "CPDR WA,(R)" => ("Element", "repeat", "final"),
        s if s.contains(" cc") && !s.starts_with("SCC") || s.starts_with("DJNZ") => {
            ("Branch", "taken", "fallthrough")
        }
        s if f.space == "dst" && s.contains("CF A,") => ("Index", "valid", "high"),
        _ => ("Normal", "normal", ""),
    }
}

#[allow(clippy::too_many_lines)] // Keep the emission order and its digest together.
pub fn generate(root: &Path, revs: &Map<u16>, revision: u16) -> Result<Output> {
    let desc: Description = crate::read_json(&root.join("docs/specs/ngp/tlcs900h.extract.json"))?;
    require(
        desc.version == 2
            && desc.cpu == "tlcs900h"
            && desc.unit == "state"
            && desc.demand == "next-window"
            && desc.fallback == "illegal"
            && desc.forms.len() == 393,
        || "invalid TLCS extract".into(),
    )?;
    physical::contract(&desc)?;
    let mut generated = Generated::new("tlcs900");
    let mut out = String::from(
        "// SPDX-License-Identifier: MPL-2.0\n// Generated by tablegen.\n#![allow(clippy::unreadable_literal)]\n#[rustfmt::skip]\nuse super::{Form, Mode, Op::{Window, PushSr, PopSr, Halt, PopPc, Redirect, Write, Push, Pop, PushPc, Vector, Read, Shift, De, Hl, Reset, Idle}, Operand, Path, Prefix};\n",
    );
    let mut seal = Seal {
        entries: vec![],
        revision: format!("{revision} {revs:?}"),
    };
    let mut signatures = Signatures::new();
    let mut dispatch = [[0u16; 256]; 9];
    let mut nodes = 0;
    let mut paths = 0;
    let prefixes = prefix_tables(&desc, &mut seal, &mut out)?;
    let mut rows = Vec::new();
    let mut digests = vec![];
    for (key, f) in &desc.forms {
        let index = space(&f.space)?;
        require(prefixes.iter().any(|prefix| prefix.space == index), || {
            format!("unreachable {key}")
        })?;
        let codes = range(&f.opcode)?;
        let first = *codes.start();
        for code in codes {
            let slot = &mut dispatch[index][usize::from(code)];
            require(
                *slot == 0
                    && (index != 0
                        || !desc.prefixes.values().flatten().any(|[s, _, _]| {
                            range(s.split_whitespace().next().unwrap())
                                .unwrap()
                                .contains(&code)
                        })),
                || format!("duplicate {key}"),
            )?;
            *slot = crate::emit::index(rows.len() + 1)?;
        }
        let (name, args) = f
            .instruction
            .split_once(' ')
            .unwrap_or((&f.instruction, ""));
        let (a, b) = args.split_once(',').unwrap_or((args, ""));
        let (left, right) = (operand(a)?, operand(b)?);
        let size = match f.size.as_str() {
            "B" | "-" => 1,
            "W" => 2,
            "L" => 4,
            _ => return Err(format!("bad size {key}")),
        };
        let (path, yes, no) = edges(f);
        require(
            f.paths.len() == if no.is_empty() { 1 } else { 2 }
                && f.sample.as_deref() == (name == "SWI").then_some("defer"),
            || format!("edges for {key}"),
        )?;
        let act = title(name);
        let mut inline = None;
        let mut bodies = vec![];
        for edge in [yes, no] {
            if edge.is_empty() {
                bodies.push("&[]".to_string());
                continue;
            }
            let p = program(
                f.paths
                    .get(edge)
                    .ok_or_else(|| format!("{key} lacks {edge}"))?,
                None,
            )?;
            check_dependencies(f, edge, &p)?;
            for prefix in prefixes.iter().filter(|p| p.space == index) {
                physical::check(&f.paths[edge], &p, Some(prefix), edge, f.sample.is_some())
                    .map_err(|e| format!("{key}.{} {edge}: {e}", prefix.mode))?;
            }
            require(
                inline.replace(p.inline).is_none_or(|n| n == p.inline),
                || format!("stream mismatch {key}"),
            )?;
            signatures
                .entry(act.clone())
                .or_default()
                .insert(title(edge));
            paths += 1;
            nodes += p.ops.len();
            bodies.push(format!(
                "&[{}]",
                p.ops
                    .iter()
                    .map(|op| format!("{op:?}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if path == "Element" {
            require(
                bodies[1] == format!("{},Window(1)]", bodies[0].trim_end_matches(']')),
                || format!("bad element {key}"),
            )?;
        }
        let row = format!(
            "Form {{ act:Act::{act}, mnemonic:{name:?}, left:Operand::{left}, right:Operand::{right}, width:{size}, inline:{}, path:Path::{path}, body:{}, other:{} }}",
            inline.unwrap(),
            bodies[0],
            bodies[1]
        );
        for (i, prefix) in prefixes
            .iter()
            .enumerate()
            .filter(|(_, p)| p.space == index)
        {
            let Prefix {
                space: sp,
                mode,
                signature,
                ..
            } = prefix;
            require(
                usize::from(inline.unwrap()) + if *sp == 0 { 1 } else { 5 } <= 10,
                || "stream bound".into(),
            )?;
            let id = crate::emit::index((i + 1) * 256 + usize::from(first))?;
            let digest = seal.add(
                id,
                format!("{key}.{mode}"),
                &format!("{signature} {row} {}", f.opcode),
            );
            digests.push((id, digest));
        }
        rows.push((first, row));
    }
    let decode = seal.add(0, "decode.lead".into(), &out);
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) const DECODE_DIGEST:u64=0x{decode:016x};"
    )
    .unwrap();
    let actions = signatures.keys().cloned().collect::<Vec<_>>().join(",");
    writeln!(out,"#[rustfmt::skip]\n#[derive(Clone,Copy,Debug,Eq,PartialEq)]\npub(super) enum Act {{ {actions} }}").unwrap();
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static FORMS:[(u8,Form);{}]=[",
        rows.len()
    )
    .unwrap();
    for (first, row) in rows {
        writeln!(out, "({first},{row}),").unwrap();
    }
    out.push_str("];\n");
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static DISPATCH:[[u16;256];9]={dispatch:?};"
    )
    .unwrap();
    digests.sort_unstable();
    writeln!(
        out,
        "#[rustfmt::skip]\npub(super) static DIGESTS:[(u16,u64);{}]=[",
        digests.len()
    )
    .unwrap();
    for (id, digest) in digests {
        writeln!(out, "({id},0x{digest:016x}),").unwrap();
    }
    out.push_str("];\n");
    let entries = [
        "illegal", "reset", "irq", "nmi", "irq8x8", "irq8x16", "irq16x8", "haltRun",
    ];
    require(desc.entries.len() == entries.len(), || {
        "bad entry count".into()
    })?;
    out.push_str("#[rustfmt::skip]\npub(super) static ENTRIES:[(&[super::Op],u64);8]=[\n");
    for (i, name) in entries.into_iter().enumerate() {
        let p = program(
            desc.entries
                .get(name)
                .ok_or_else(|| format!("missing {name}"))?,
            Some(name),
        )?;
        physical::check(&desc.entries[name], &p, None, name, name != "haltRun")?;
        let digest = seal.add(
            128 + crate::emit::index(i)?,
            format!("entry.{name}"),
            &format!("{p:?}"),
        );
        writeln!(
            out,
            "(&[{}],0x{digest:016x}),",
            p.ops
                .iter()
                .map(|op| format!("{op:?}"))
                .collect::<Vec<_>>()
                .join(",")
        )
        .unwrap();
        nodes += p.ops.len();
        paths += 1;
    }
    out.push_str("];\n");
    generated.behaviour_item(|s| s.push_str(&out));
    let ids = seal.entries.iter().map(|e| e.0).collect::<BTreeSet<_>>();
    require(ids.len() == seal.entries.len(), || {
        "duplicate stable id".into()
    })?;
    Ok((
        generated,
        nodes,
        paths,
        dispatch.len() * 256,
        signatures,
        seal.entries,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn description() -> Description {
        serde_json::from_str(include_str!(
            "../../../docs/specs/ngp/tlcs900h.extract.json"
        ))
        .unwrap()
    }
    #[test]
    fn equal_cost_swapped_strobes_are_rejected() {
        let spec = description();
        let f = &spec.forms["srcB.19.LD.B"];
        let path = program(&(8.into(), "f d2 i4 wB rB".into()), None).unwrap();
        assert!(check_dependencies(f, "normal", &path).is_err());
    }
    #[test]
    fn duplicate_prefix_selector_is_rejected() {
        let mut spec = description();
        spec.prefixes.get_mut("relative").unwrap()[0][0] = "F3 03".into();
        let mut seal = Seal {
            entries: vec![],
            revision: String::new(),
        };
        assert!(prefix_tables(&spec, &mut seal, &mut String::new()).is_err());
    }
    #[test]
    fn rejects_unbounded_or_empty_steps() {
        for seq in ["f i0", "f i2 ik ik", "f d6 i2", "f", "f i27"] {
            assert!(program(&(2.into(), seq.into()), None).is_err());
        }
    }
}
