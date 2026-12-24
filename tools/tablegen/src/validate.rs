// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};

use crate::clocks::{Clocks, Long};
use crate::graph::{Graph, Target};
use crate::model::{
    Contract, Description, Extract, Form, Kind, Map, POLL, Result, Term, require, signature, totals,
};

pub const OPCODES: usize = 1 << 16;

pub struct Program {
    pub condition_ids: Map<u8>,
    pub decode: Vec<u16>,
    pub entries: Vec<Entry>,
    pub ea: BTreeMap<(String, bool), Graph>,
    pub actions: Map<BTreeSet<String>>,
    pub paths: usize,
}

pub struct Entry {
    pub id: u16,
    pub name: String,
    pub source: Option<String>,
    pub destination: Option<String>,
    pub privileged: bool,
    pub size: String,
    pub ea: Option<String>,
    pub dst: Option<String>,
    pub graph: Graph,
    pub continuation: u64,
    /// Paths that run longer than the clock table says.
    pub long: Vec<Long>,
}

#[derive(Clone, Copy)]
struct Bits {
    fixed_mask: u16,
    fixed_value: u16,
    nonzero_mask: u16,
}

impl Bits {
    fn parse(pattern: &str, nonzero: Option<char>) -> Result<Self> {
        require(pattern.len() == 16, || {
            format!("check 1: invalid pattern {pattern}")
        })?;
        let mut bits = Self {
            fixed_mask: 0,
            fixed_value: 0,
            nonzero_mask: 0,
        };
        for (bit, letter) in pattern.chars().rev().enumerate() {
            let mask = 1 << bit;
            match letter {
                '0' => bits.fixed_mask |= mask,
                '1' => {
                    bits.fixed_mask |= mask;
                    bits.fixed_value |= mask;
                }
                'a'..='z' => {
                    if nonzero == Some(letter) {
                        bits.nonzero_mask |= mask;
                    }
                }
                _ => return Err(format!("check 1: invalid pattern {pattern}")),
            }
        }
        require(nonzero.is_none() || bits.nonzero_mask != 0, || {
            format!("check 1: missing field in {pattern}")
        })?;
        Ok(bits)
    }

    fn fill(self, decode: &mut [u16], entry: u16) -> Result<()> {
        let free = !self.fixed_mask;
        let mut subset = free;
        loop {
            if self.nonzero_mask == 0 || subset & self.nonzero_mask != 0 {
                let opcode = self.fixed_value | subset;
                let slot = &mut decode[usize::from(opcode)];
                require(*slot == u16::MAX, || {
                    format!("check 1: duplicate opcode {opcode:04x}")
                })?;
                *slot = entry;
            }
            if subset == 0 {
                break;
            }
            subset = subset.wrapping_sub(1) & free;
        }
        Ok(())
    }
}

pub fn decode(forms: &[&Form]) -> Result<Vec<u16>> {
    use crate::model::Pattern::{Many, One};
    let mut decode = vec![u16::MAX; OPCODES];
    for (index, form) in forms.iter().enumerate() {
        if let Some(pattern) = &form.patterns {
            let patterns = match pattern {
                One(pattern) => std::slice::from_ref(pattern),
                Many(patterns) => patterns,
            };
            let entry = u16::try_from(index).map_err(|e| e.to_string())?;
            for pattern in patterns {
                Bits::parse(pattern, form.nonzero)?.fill(&mut decode, entry)?;
            }
        }
    }
    require(!decode.contains(&u16::MAX), || {
        let missing = decode
            .iter()
            .position(|&i| i == u16::MAX)
            .unwrap_or_default();
        format!("check 1: missing opcode {missing:04x}")
    })?;
    Ok(decode)
}

fn sample_contract(terms: &[Term], contract: Contract, end: Target) -> Result<()> {
    let mut marked = Vec::new();
    for (index, term) in terms.iter().enumerate() {
        match term {
            Term::Step(op) if op.flags & POLL != 0 => marked.push((index, op.kind)),
            Term::Loop { body, .. } => {
                require(body.iter().all(|op| op.flags & POLL == 0), || {
                    "check 4: sample in a variable iteration".into()
                })?;
            }
            Term::Step(_) => {}
        }
    }
    let prefetch = |kind| matches!(kind, Kind::Fetch | Kind::SupervisorFetch);
    let correct = match (contract, marked.as_slice()) {
        (Contract::Halt, []) => end == Target::Halt && terms.is_empty(),
        (Contract::Stop, []) => {
            end == Target::Stop
                && matches!(terms.last(), Some(Term::Step(op)) if op.kind == Kind::StopEnter)
        }
        (
            Contract::PollA
            | Contract::Reset
            | Contract::Entry0
            | Contract::Entry1
            | Contract::Entry2,
            &[(i, kind)],
        ) => prefetch(kind) && i + 1 == terms.len() && end == Target::Boundary,
        (Contract::PollB, &[(i, kind)]) => {
            kind.totals()[2] == 1
                && i + 1 == terms.len()
                && terms[..i]
                    .iter()
                    .any(|t| matches!(t, Term::Step(op) if prefetch(op.kind)))
        }
        (Contract::PollC, &[(i, kind)]) => {
            prefetch(kind)
                && i + 1 < terms.len()
                && terms[i + 1..].iter().all(|t| match t {
                    Term::Step(op) => !op.kind.has_bus(),
                    Term::Loop { body, .. } => body.iter().all(|op| !op.kind.has_bus()),
                })
        }
        _ => false,
    };
    require(correct, || {
        format!("check 4: {contract}: wrong sample locations {marked:?}")
    })
}

fn compare_path(
    actual: &[Term],
    expected: &str,
    printed: &[crate::model::Formula; 3],
    extract: &Extract,
) -> Result<()> {
    let actual = signature(actual);
    let reference = signature(&Term::parse(expected, true)?);
    require(actual == reference, || {
        format!(
            "check 2: ordered events differ\n  description: {actual:?}\n  extract:     {reference:?}"
        )
    })?;
    totals(&actual, printed)?;
    let expected_totals = extract
        .sequences
        .get(expected)
        .ok_or_else(|| format!("check 2: extract has no totals for {expected:?}"))?;
    totals(&actual, expected_totals)
}

fn expected_paths(form: &Form, extract: &Extract) -> Result<Map<String>> {
    if form.name == "@halt" {
        require(
            form.patterns.is_none()
                && form.paths.keys().map(String::as_str).eq(["normal"])
                && form.paths["normal"].contract == Contract::Halt,
            || "invalid double-fault entry".into(),
        )?;
        return Ok(Map::new());
    }
    if let Some(entry) = form.name.strip_prefix('@') {
        require(form.patterns.is_none(), || {
            format!("{entry}: out-of-band entry has an opcode")
        })?;
        let seq = extract
            .entries
            .get(entry)
            .ok_or_else(|| format!("unknown entry {entry}"))?;
        return Ok(Map::from([("normal".into(), seq.clone())]));
    }
    let reference = extract
        .forms
        .get(&form.name)
        .ok_or_else(|| format!("check 2: unknown form {}", form.name))?;
    require(
        form.patterns.as_ref() == Some(&reference.pattern)
            && form.nonzero == reference.nonzero
            && form.size == reference.size
            && form.ea == reference.ea
            && form.dst == reference.dst
            && form.privileged == reference.privileged
            && form.count == reference.count,
        || {
            format!(
                "check 1: encoding or operands for {} differ from extract",
                form.name
            )
        },
    )?;
    Ok(reference.paths.clone())
}

fn continuation(
    form: &Form,
    exec: &Graph,
    operands: &[&Graph],
    revisions: Revisions<'_>,
) -> Result<u64> {
    let Revisions {
        identity,
        actions,
        behaviour: behaviour_rev,
        clocks,
    } = revisions;
    // Relative PCs are deliberately local to the form's segments. Table packing
    // and unrelated forms may change without changing the saved meaning.
    let mut digest = Digest::new();
    digest.add(&format!(
        "{identity}:{behaviour_rev}:{}:{}:{:?}:{:?}:{:?}:{}\n",
        form.name, form.size, form.ea, form.dst, form.count, form.privileged
    ));
    digest.add(&format!("{:?}:{:?}\n", form.source, form.destination));
    for (name, p) in &form.paths {
        digest.add(&format!("{name}:{}\n", p.contract));
    }
    for graph in operands.iter().copied().chain([exec]) {
        digest.add(&format!("{:?}\n{:?}\n", graph.starts, graph.loops));
        for n in &graph.nodes {
            let rev = actions
                .get(&n.action)
                .ok_or_else(|| format!("check 5: undefined action {}", n.action))?;
            digest.add(&format!(
                "{:?}:{}:{rev}:{:?}:{:?}\n",
                n.op, n.action, n.edges, n.fault
            ));
            if clocks.is_some() {
                digest.add(&format!("clocks:{}\n", n.clocks));
            }
        }
    }
    if exec.starts.len() > 1 {
        digest.add(&format!(
            "DecodeTrapV:{}\n",
            actions
                .get("DecodeTrapV")
                .ok_or("check 5: undefined action DecodeTrapV")?
        ));
    }
    Ok(digest.finish())
}

pub struct Digest(u64);

impl Digest {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn add(&mut self, bytes: &str) {
        self.add_bytes(bytes.as_bytes());
    }

    fn add_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn frame(&mut self, bytes: &[u8]) {
        self.add_bytes(&(bytes.len() as u64).to_le_bytes());
        self.add_bytes(bytes);
    }

    pub fn finish(self) -> u64 {
        self.0
    }
}

pub fn action_signatures(
    graphs: impl IntoIterator<Item = impl std::borrow::Borrow<Graph>>,
) -> Result<Map<BTreeSet<String>>> {
    let mut found = Map::new();
    for graph in graphs {
        let graph = graph.borrow();
        if graph.starts.len() > 1 {
            found.insert(
                "DecodeTrapV".into(),
                graph.starts.iter().map(|edge| edge.cond.clone()).collect(),
            );
        }
        for node in &graph.nodes {
            let conds = node.edges.iter().map(|edge| edge.cond.clone()).collect();
            if let Some(other) = found.insert(node.action.clone(), conds) {
                require(found[&node.action] == other, || {
                    format!("check 5: inconsistent conditions on {}", node.action)
                })?;
            }
        }
    }
    Ok(found)
}

pub fn verify_actions(
    actual: &Map<BTreeSet<String>>,
    declared: &Map<(u16, BTreeSet<String>)>,
) -> Result<()> {
    for (name, conds) in actual {
        let decl = declared
            .get(name)
            .ok_or_else(|| format!("check 5: undefined action {name}"))?;
        require(&decl.1 == conds, || {
            format!(
                "check 5: {name} declares {:?}, edges have {conds:?}",
                decl.1
            )
        })?;
    }
    require(
        declared.keys().all(|name| actual.contains_key(name)),
        || {
            let unused = declared.keys().find(|name| !actual.contains_key(*name));
            format!("check 5: unused action {unused:?}")
        },
    )
}

fn parse_shared(desc: &Description, name: &str) -> Result<Vec<Term>> {
    Term::parse(
        desc.ea
            .get(name)
            .ok_or_else(|| format!("unknown EA segment {name}"))?,
        false,
    )
}

fn shared<'a>(
    desc: &Description,
    form: &Form,
    clocks: Option<&Clocks>,
    bank: &'a mut BTreeMap<(String, bool), Graph>,
) -> Result<Vec<&'a Graph>> {
    let mut keys = Vec::new();
    for name in [form.source.as_ref(), form.destination.as_ref()]
        .into_iter()
        .flatten()
    {
        let key = (name.clone(), keys.is_empty());
        if let std::collections::btree_map::Entry::Vacant(slot) = bank.entry(key.clone()) {
            let mut graph = Graph::segment(name, &parse_shared(desc, name)?, key.1)?;
            if let Some(clocks) = clocks {
                clocks.segment(name, &mut graph)?;
            }
            slot.insert(graph);
        }
        keys.push(key);
    }
    Ok(keys.iter().map(|key| &bank[key]).collect())
}

/// What a continuation digest takes from the processor besides its forms.
#[derive(Clone, Copy)]
pub struct Revisions<'a> {
    /// Digest prefix: the processor and the version of the digest's own rule.
    pub identity: &'a str,
    /// No revisions means that the actions are only being listed.
    pub actions: &'a Map<u16>,
    pub behaviour: u16,
    /// The processor's own times. Without them an idle has 2 clocks and a bus
    /// cycle 4.
    pub clocks: Option<&'a Clocks>,
}

pub fn validate(
    desc: &Description,
    extract: &Extract,
    revs: &Map<u16>,
    behaviour_rev: u16,
) -> Result<Program> {
    let revisions = Revisions {
        identity: "m68000.v2",
        actions: revs,
        behaviour: behaviour_rev,
        clocks: None,
    };
    validate_as(desc, extract, revisions)
}

pub fn validate_as(
    desc: &Description,
    extract: &Extract,
    revisions: Revisions<'_>,
) -> Result<Program> {
    require(extract.version == 1 && extract.cpu == "m68000", || {
        "unsupported extract".into()
    })?;
    // Successful paths fix every possible completed prefix. The faulting
    // transfer's kind selects the fault edge, and its suffix is an independently
    // checked entry. This also covers a fault in any iteration of a loop.
    let exits = [
        ("privileged & user", "privilege"),
        ("unaligned word", "addressError"),
        ("BERR on transfer", "busError"),
        ("BERR on IACK", "spurious vector 24"),
        ("fault in group 0", "halt"),
        ("instruction end with trace", "trace"),
        ("pending at boundary", "interrupt"),
    ];
    require(
        extract.exits.len() == exits.len()
            && exits.iter().all(|&(condition, entry)| {
                extract
                    .exits
                    .get(condition)
                    .is_some_and(|actual| actual == entry)
            }),
        || "check 2: extract exit rules differ from generated fault and boundary edges".into(),
    )?;
    let mut forms: Vec<_> = desc.forms.iter().collect();
    forms.sort_by_key(|f| f.id);
    let expected = extract.forms.len() + extract.entries.len() + 1;
    let decode = decode(&forms)?;
    let names: BTreeSet<_> = forms.iter().map(|f| &f.name).collect();
    require(
        forms.len() == expected
            && names.len() == expected
            && forms.windows(2).all(|pair| pair[0].id != pair[1].id),
        || "check 1: missing or duplicate form name or id".into(),
    )?;
    require(desc.counts == extract.counts, || {
        "check 2: count definitions or bounds differ".into()
    })?;
    let mut program = Program {
        condition_ids: desc.condition_ids.clone(),
        decode,
        entries: Vec::new(),
        ea: BTreeMap::new(),
        actions: Map::new(),
        paths: 0,
    };
    for form in forms {
        let entry = build_entry(form, desc, extract, revisions, &mut program.ea)
            .map_err(|e| format!("{}: {e}", form.name))?;
        program.paths += form.paths.len();
        program.entries.push(entry);
    }
    let privilege = program
        .entries
        .iter()
        .find(|entry| entry.name == "@privilege")
        .ok_or("check 1: missing privilege entry")?;
    let (privilege_path, end) = privilege.graph.walk("normal")?;
    let privilege_reference = extract
        .entries
        .get("privilege")
        .ok_or("check 2: missing privilege reference")?;
    let privilege_totals = extract
        .sequences
        .get(privilege_reference)
        .ok_or("check 2: missing privilege totals")?;
    for entry in program.entries.iter().filter(|entry| entry.privileged) {
        compare_path(
            &privilege_path,
            privilege_reference,
            privilege_totals,
            extract,
        )
        .map_err(|error| format!("{} user-mode substitution: {error}", entry.name))?;
        sample_contract(&privilege_path, Contract::Entry1, end)?;
        program.paths += 1;
    }
    program.actions = action_signatures(
        program
            .entries
            .iter()
            .map(|e| &e.graph)
            .chain(program.ea.values()),
    )?;
    Ok(program)
}

fn build_entry(
    form: &Form,
    desc: &Description,
    extract: &Extract,
    revisions: Revisions<'_>,
    ea: &mut BTreeMap<(String, bool), Graph>,
) -> Result<Entry> {
    let expected = expected_paths(form, extract)?;
    let count = form
        .count
        .as_ref()
        .map(|name| {
            desc.counts
                .get(name)
                .map(|(low, high, _)| (name.as_str(), *low, *high))
                .ok_or_else(|| format!("check 5: counter {name} has no definition"))
        })
        .transpose()?;
    require(
        !form.paths.is_empty() && (expected.is_empty() || expected.keys().eq(form.paths.keys())),
        || "check 2: wrong set of outcomes".into(),
    )?;
    let operands = shared(desc, form, revisions.clocks, ea)?;
    let mut prefix = Vec::new();
    for graph in &operands {
        let (steps, end) = graph.walk("normal")?;
        require(end == Target::Segment, || {
            "check 5: EA bypasses execute segment".into()
        })?;
        prefix.extend(steps);
    }
    let paths: Map<_> = form
        .paths
        .iter()
        .map(|(name, p)| Ok((name.clone(), (Term::parse(&p.code, false)?, p.contract))))
        .collect::<Result<_>>()?;
    let mut graph = Graph::compile(
        &form.family,
        &paths,
        count,
        operands.is_empty() && form.patterns.is_some(),
    )?;
    for (name, p) in &form.paths {
        let (code, end) = graph.walk(name)?;
        let mut full = prefix.clone();
        full.extend(code);
        if let Some(reference) = expected.get(name) {
            compare_path(&full, reference, &p.totals, extract)
                .map_err(|e| format!("path {name}: {e}"))?;
        } else {
            totals(&signature(&full), &p.totals)?;
        }
        sample_contract(&full, p.contract, end)?;
    }
    let long = match revisions.clocks {
        Some(clocks) => clocks.form(form, &mut graph, &operands)?,
        None => Vec::new(),
    };
    let continuation = if revisions.actions.is_empty() {
        0
    } else {
        continuation(form, &graph, &operands, revisions)?
    };
    Ok(Entry {
        id: form.id,
        name: form.name.clone(),
        source: form.source.clone(),
        destination: form.destination.clone(),
        privileged: form.privileged,
        size: form.size.clone(),
        ea: form.ea.clone(),
        dst: form.dst.clone(),
        graph,
        continuation,
        long,
    })
}
