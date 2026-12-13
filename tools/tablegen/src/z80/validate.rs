// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Map, Result, require};
use crate::validate::Digest;

use super::graph::{Graph, Path, Trace};
use super::model::{Commit, Cycle, Description, Exit, Extract, Form, Kind, Space};

const OPCODES: usize = 256;
pub const SPECIAL: [(&str, &str, Exit); 7] = [
    ("@IM0-RST", "im0_rst", Exit::Boundary),
    ("@IM1", "im1", Exit::Handler),
    ("@IM2", "im2", Exit::Handler),
    ("@NMI", "nmi", Exit::Handler),
    ("@HALT", "halt", Exit::Halt),
    ("@RESET", "reset", Exit::ResetHeld),
    ("@INDEX", "index_displacement", Exit::IndexedOpcode),
];

pub struct Entry {
    pub id: u16,
    pub name: String,
    pub graph: Graph,
    pub im0: Option<Graph>,
    pub repeat_max: u32,
    pub continuation: u64,
}

pub struct Program {
    pub condition_ids: Map<u8>,
    pub decode: [[u16; OPCODES]; 7],
    pub entries: Vec<Entry>,
    pub actions: Map<BTreeSet<String>>,
    pub paths: usize,
    pub commits: BTreeMap<Kind, Commit>,
    pub indexed_opcode_extra_clocks: u8,
}

fn totals(cycles: &[Cycle]) -> [u16; 2] {
    let t = cycles.iter().map(|c| u16::from(c.timing.t)).sum();
    let m = cycles.iter().filter(|c| c.kind != Kind::Reset).count();
    [t, u16::try_from(m).expect("M-cycle count fits")]
}

// SPEC-QUESTION: 6. §9.1 and §7.1 itemize internal time. Use the extract's
// M-cycle boundaries, including the bus-cycle extensions described by §9.2.
fn reference(sequence: &str) -> Result<Vec<Cycle>> {
    sequence.split_whitespace().map(Cycle::reference).collect()
}

fn spec_contract(extract: &Extract) -> Result<()> {
    require(extract.version == 1 && extract.cpu == "z80", || {
        "expected Z80 v1 extract".into()
    })?;
    let signals = [
        ("BUSREQ", "each.last.rising"),
        ("INT", "terminal.last.rising"),
        ("NMI", "edge-latch; terminal.last.rising"),
        ("WAIT.memory", "T2.falling and each Tw.falling"),
        (
            "WAIT.io",
            "automatic Tw.falling and each inserted Tw.falling",
        ),
        (
            "WAIT.ack",
            "last automatic Tw.falling and each inserted Tw.falling",
        ),
        ("refresh", "M1 T3,T4 (after inserted Tw)"),
    ];
    require(
        extract.signals.len() == signals.len()
            && signals.iter().all(|(key, expected)| {
                extract
                    .signals
                    .get(*key)
                    .is_some_and(|actual| actual == expected)
            }),
        || "check 4: unrecognized Z80 extract signal rules".into(),
    )?;
    require(
        extract.im0.space == Space::Base
            && extract.im0.replace_first == "ack"
            && extract.im0.add_t == 2
            && extract.im0.add_m == 0,
        || "unrecognized extract IM 0 rule".into(),
    )
}

fn name_part(field: &str) -> bool {
    field.starts_with(|c: char| c.is_ascii_uppercase())
        && field.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn description_paths(desc: &Description, form: &Form) -> Result<Map<Path>> {
    require(
        name_part(&form.family) && form.roles.iter().all(|role| name_part(role)),
        || format!("{}: invalid action family or phase role", form.name),
    )?;
    form.paths
        .iter()
        .map(|(outcome, path)| {
            let profile = desc
                .sequences
                .get(&path.sequence)
                .ok_or_else(|| format!("unknown cycle profile {}", path.sequence))?;
            let cycles: Vec<_> = profile
                .cycles
                .split_whitespace()
                .map(Cycle::parse)
                .collect::<Result<_>>()?;
            require(totals(&cycles) == profile.totals, || {
                format!("check 2: incorrect description totals in {}", path.sequence)
            })?;
            Ok((outcome.clone(), (cycles, path.exit)))
        })
        .collect()
}

fn decode(forms: &[&Form]) -> Result<[[u16; OPCODES]; 7]> {
    let mut decode = [[None; OPCODES]; 7];
    for (index, form) in forms.iter().enumerate() {
        match (form.space, &form.pattern) {
            (Some(space), Some(pattern)) => {
                let opcode = usize::from(
                    u8::from_str_radix(pattern, 2)
                        .map_err(|_| format!("bad opcode pattern {pattern}"))?,
                );
                require(
                    pattern.len() == 8 && pattern.bytes().all(|b| matches!(b, b'0' | b'1')),
                    || format!("bad opcode pattern {pattern}"),
                )?;
                let index = crate::emit::index(index)?;
                require(
                    decode[space as usize][opcode].replace(index).is_none(),
                    || format!("check 1: duplicate {space:?} opcode {opcode:02x}"),
                )?;
            }
            (None, None) => {}
            _ => return Err(format!("{} needs both opcode space and pattern", form.name)),
        }
    }
    let mut result = [[0; OPCODES]; 7];
    for space in Space::ALL {
        for (opcode, entry) in decode[space as usize].into_iter().enumerate() {
            result[space as usize][opcode] =
                entry.ok_or_else(|| format!("check 1: missing {space:?} opcode {opcode:02x}"))?;
        }
    }
    Ok(result)
}

fn build_entry(
    desc: &Description,
    form: &Form,
    extract: &Extract,
    revs: &Map<u16>,
    behaviour_rev: u16,
) -> Result<Entry> {
    let repeat_max = match &form.repeat {
        None => 0,
        Some(counter) => {
            let maximum = *desc
                .repeat_bounds
                .get(counter)
                .ok_or("check 5: missing block repeat bound")?;
            let &(lo, hi, _) = extract
                .counts
                .get(counter)
                .ok_or("check 5: unknown block counter")?;
            require(lo == 1 && maximum == hi && hi > lo, || {
                "check 5: invalid block repeat bound".into()
            })?;
            maximum
        }
    };
    let mut paths = description_paths(desc, form)?;
    let graph = Graph::compile(&form.family, &form.roles, &paths)?;
    // IM 0 inherits the data-timed extension of the selected opcode.
    let im0 = if form.space == Some(Space::Base) {
        let ack = Cycle::parse(&desc.im0.cycle)?;
        require(desc.im0.add_t == extract.im0.add_t, || {
            "check 2: IM 0 wait count differs".into()
        })?;
        for (cycles, _) in paths.values_mut() {
            let first = &mut cycles[0];
            require(first.kind == Kind::Opcode, || {
                "IM 0 must replace an opcode fetch".into()
            })?;
            let extension = first.timing.t - Kind::Opcode.nominal();
            *first = ack;
            first.timing.t = ack
                .timing
                .t
                .checked_add(extension)
                .ok_or("IM 0 timing overflow")?;
            first.timing.busreq = ack
                .timing
                .busreq
                .and_then(|phase| phase.checked_add(extension));
        }
        Some(Graph::compile(&form.family, &form.roles, &paths)?)
    } else {
        None
    };
    let mut digest = Digest::new();
    digest.add(&format!(
        "z80/v3:{behaviour_rev}:{}:{:?}:{:?}:{}:{:?}:{repeat_max}:",
        form.name, form.space, form.pattern, form.size, form.operands
    ));
    for g in std::iter::once(&graph).chain(im0.iter()) {
        digest.add(&format!("{g:?}"));
        for node in &g.0 {
            let rev = revs.get(&node.action).copied().unwrap_or(1);
            digest.add(&format!(
                "rev:{rev};commit:{:?};",
                desc.commits[&node.cycle.kind]
            ));
        }
    }
    Ok(Entry {
        id: form.id,
        name: form.name.clone(),
        graph,
        im0,
        repeat_max,
        continuation: digest.finish(),
    })
}

fn entry_trace(entry: &Entry) -> Result<Trace> {
    entry
        .graph
        .traces("normal")?
        .remove("normal")
        .ok_or_else(|| format!("{}: expected an unconditional path", entry.name))
}

fn extend_prefix(prefix: &mut Vec<(Cycle, bool)>, entry: &Entry, target: Exit) -> Result<()> {
    let (cycles, exit) = entry_trace(entry)?;
    require(exit == target, || {
        format!(
            "check 2: {} goes to {exit:?}, expected {target:?}",
            entry.name
        )
    })?;
    prefix.extend(cycles);
    Ok(())
}

fn preludes(program: &Program) -> Result<[Vec<(Cycle, bool)>; 7]> {
    let get = |space: Space, byte: usize| {
        &program.entries[usize::from(program.decode[space as usize][byte])]
    };
    let index = program
        .entries
        .iter()
        .find(|e| e.name == "@INDEX")
        .ok_or("missing indexed displacement entry")?;
    let mut prefixes = std::array::from_fn(|_| Vec::new());
    for (space, byte) in [
        (Space::Cb, 0xcb),
        (Space::Ed, 0xed),
        (Space::Dd, 0xdd),
        (Space::Fd, 0xfd),
    ] {
        extend_prefix(
            &mut prefixes[space as usize],
            get(Space::Base, byte),
            Exit::Prefix(space),
        )?;
    }
    for (index_space, final_space) in [(Space::Dd, Space::Ddcb), (Space::Fd, Space::Fdcb)] {
        let mut prefix = prefixes[index_space as usize].clone();
        extend_prefix(
            &mut prefix,
            get(index_space, 0xcb),
            Exit::Prefix(final_space),
        )?;
        extend_prefix(&mut prefix, index, Exit::IndexedOpcode)?;
        prefixes[final_space as usize] = prefix;
    }
    Ok(prefixes)
}

fn check_trace(
    name: &str,
    outcome: &str,
    prefix: &[(Cycle, bool)],
    trace: &Trace,
    cycles: &[Cycle],
    exit: Exit,
) -> Result<()> {
    let actual = prefix.iter().chain(&trace.0);
    let expected = cycles
        .iter()
        .enumerate()
        .map(|(i, cycle)| (*cycle, i + 1 == cycles.len() && exit.interrupts()));
    require(trace.1 == exit, || {
        format!(
            "check 4: {name}/{outcome} exits {:?}, expected {exit:?}",
            trace.1
        )
    })?;
    require(prefix.len() + trace.0.len() == cycles.len(), || {
        format!("check 2: {name}/{outcome} M-cycle count differs")
    })?;
    for (i, (actual, expected)) in actual.zip(expected).enumerate() {
        require(*actual == expected, || {
            format!(
                "check 2: {name}/{outcome} M-cycle {} has {actual:?}, expected {expected:?}",
                i + 1
            )
        })?;
    }
    Ok(())
}

fn check_instruction(
    form: &Form,
    entry: &Entry,
    extract: &Extract,
    prefix: &[(Cycle, bool)],
) -> Result<usize> {
    let spec = extract
        .forms
        .get(&form.name)
        .ok_or_else(|| format!("no extract form {}", form.name))?;
    require(
        Some(&spec.pattern) == form.pattern.as_ref()
            && Some(spec.space) == form.space
            && spec.size == form.size
            && spec.operands == form.operands
            && spec.count == form.repeat,
        || {
            format!(
                "check 2: {} operand, opcode or counter declaration differs from extract",
                form.name
            )
        },
    )?;
    let default = spec
        .paths
        .keys()
        .next()
        .ok_or("extract form has no paths")?;
    let traces = entry.graph.traces(default)?;
    require(
        form.paths.keys().eq(spec.paths.keys()) && traces.keys().eq(spec.paths.keys()),
        || format!("check 2: {} outcome coverage differs", form.name),
    )?;
    let im0 = entry.im0.as_ref().map(|g| g.traces(default)).transpose()?;
    for (outcome, sequence) in &spec.paths {
        let mut cycles = reference(sequence)?;
        let printed = extract
            .sequences
            .get(sequence)
            .ok_or("missing extract totals")?;
        require(totals(&cycles) == *printed, || {
            format!("check 2: extract totals differ for {sequence}")
        })?;
        let exit = match (
            spec.next,
            outcome.as_str(),
            spec.pattern.as_str(),
            spec.space,
        ) {
            (Some(space), _, _, _) => Exit::Prefix(space),
            (_, "repeat", _, _) => Exit::Repeat,
            (_, _, "01110110", Space::Base | Space::Dd | Space::Fd) => Exit::Halt,
            // SPEC-QUESTION: 5. EX DE,HL consumes DD/FD (§5.4 and the
            // extract); §6's parenthetical suggests carrying it forward.
            _ => Exit::Boundary,
        };
        check_trace(&form.name, outcome, prefix, &traces[outcome], &cycles, exit)?;
        if let Some(traces) = &im0 {
            let length = cycles[0].timing.t + extract.im0.add_t;
            cycles[0] = Cycle::reference(&format!("a{length}"))?;
            check_trace(
                &form.name,
                &format!("IM0/{outcome}"),
                &[],
                &traces[outcome],
                &cycles,
                exit,
            )?;
            require(
                totals(&cycles) == [printed[0] + u16::from(extract.im0.add_t), printed[1]],
                || "check 2: IM 0 must preserve M count and add two T".into(),
            )?;
        }
    }
    Ok(traces.len() * if im0.is_some() { 2 } else { 1 })
}

fn check_special(form: &Form, entry: &Entry, extract: &Extract) -> Result<()> {
    require(
        form.paths.len() == 1 && form.paths.contains_key("normal") && form.repeat.is_none(),
        || {
            format!(
                "check 5: {} requires a single unconditional path",
                entry.name
            )
        },
    )?;
    let (name, _, exit) = SPECIAL
        .iter()
        .find(|(name, _, _)| *name == entry.name)
        .ok_or_else(|| format!("unknown Z80 special entry {}", entry.name))?;
    // SPEC-QUESTION: 1. Reset is a 3-T minimum pin assertion (§1.2), not
    // a bus cycle or a 3-T post-release startup delay. The extract omits it.
    let sequence = match *name {
        "@RESET" => "z3",
        "@INDEX" => "f3",
        _ => extract
            .entries
            .get(&name[1..])
            .ok_or("missing special path in extract")?,
    };
    let cycles = reference(sequence)?;
    if let Some(expected) = extract.sequences.get(sequence) {
        require(totals(&cycles) == *expected, || {
            format!("check 2: extract totals differ for {sequence}")
        })?;
    }
    check_trace(name, "normal", &[], &entry_trace(entry)?, &cycles, *exit)
}

fn verify_body(program: &mut Program, forms: &[&Form], extract: &Extract) -> Result<()> {
    let prefix = preludes(program)?;
    for (form, entry) in forms.iter().zip(&program.entries) {
        program.paths += if let Some(space) = form.space {
            check_instruction(form, entry, extract, &prefix[space as usize])?
        } else {
            check_special(form, entry, extract)?;
            1
        };
        for graph in std::iter::once(&entry.graph).chain(entry.im0.iter()) {
            for node in &graph.0 {
                let conds: BTreeSet<_> = node
                    .edges
                    .iter()
                    .map(|edge| format!("{:?}", edge.cond))
                    .collect();
                if let Some(other) = program.actions.insert(node.action.clone(), conds) {
                    require(program.actions[&node.action] == other, || {
                        format!("check 5: inconsistent conditions on {}", node.action)
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// Check 8. Only Opcode (M1) and Acknowledge can vary with the byte
/// they read. An indexed-CB opcode is an ordinary bus read, so all
/// entries it can select must start with the same known extension.
fn indexed_opcode_extension(entries: &[Entry], decode: &[[u16; OPCODES]; 7]) -> Result<u8> {
    let extension = |id: u16| entries[usize::from(id)].graph.0[0].cycle;
    let first = extension(decode[Space::Ddcb as usize][0]).extra_clocks();
    for space in [Space::Ddcb, Space::Fdcb] {
        for &id in &decode[space as usize] {
            let cycle = extension(id);
            require(
                cycle.kind == Kind::Operand && cycle.extra_clocks() == first,
                || {
                    format!(
                        "check 8: {} indexed opcode read must have the same fixed extension",
                        entries[usize::from(id)].name
                    )
                },
            )?;
        }
    }
    Ok(first)
}

pub fn validate(
    desc: &Description,
    extract: &Extract,
    revs: &Map<u16>,
    behaviour_rev: u16,
) -> Result<Program> {
    spec_contract(extract)?;
    require(
        desc.data_timed == BTreeSet::from([Kind::Opcode, Kind::Acknowledge]),
        || "check 8: only Opcode and Acknowledge are data-timed".into(),
    )?;
    require(
        Kind::ALL
            .iter()
            .all(|kind| desc.commits.get(kind) == Some(&kind.reference_commit())),
        || "check 3: cycle commit contract differs from crates/top-z80/src/engine.rs §§8–9".into(),
    )?;
    let mut forms: Vec<_> = desc.forms.iter().collect();
    forms.sort_unstable_by_key(|form| form.id);
    let decode = decode(&forms)?;
    let names: BTreeSet<_> = forms.iter().map(|form| form.name.as_str()).collect();
    require(
        names.len() == forms.len() && forms.windows(2).all(|pair| pair[0].id != pair[1].id),
        || "check 6: duplicate Z80 form name or ID".into(),
    )?;
    require(
        forms.iter().filter(|form| form.space.is_some()).count() == extract.forms.len()
            && forms.len() == extract.forms.len() + SPECIAL.len()
            && SPECIAL.iter().all(|(name, _, _)| names.contains(name)),
        || "check 1: Z80 instruction or special-entry coverage differs".into(),
    )?;
    let entries: Vec<_> = forms
        .iter()
        .map(|form| {
            build_entry(desc, form, extract, revs, behaviour_rev)
                .map_err(|error| format!("{}: {error}", form.name))
        })
        .collect::<Result<_>>()?;
    let indexed_opcode_extra_clocks = indexed_opcode_extension(&entries, &decode)?;
    let mut program = Program {
        condition_ids: desc.condition_ids.clone(),
        decode,
        entries,
        actions: Map::new(),
        paths: 0,
        commits: desc.commits.clone(),
        indexed_opcode_extra_clocks,
    };
    verify_body(&mut program, &forms, extract)?;
    Ok(program)
}
