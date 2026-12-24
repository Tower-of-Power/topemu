// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::graph::{Edge, Graph, Target};
use crate::model::{Map, Result, require};
use crate::validate::{Digest, Program};

pub struct Generated {
    source: String,
    behaviour: Digest,
}

impl Generated {
    pub fn new(cpu: &str) -> Self {
        let mut behaviour = Digest::new();
        behaviour.frame(b"tablegen/behaviour/v1");
        behaviour.frame(cpu.as_bytes());
        Self {
            source: String::new(),
            behaviour,
        }
    }

    pub fn behaviour_item(&mut self, emit: impl FnOnce(&mut String)) {
        self.try_behaviour_item(|out| {
            emit(out);
            Ok(())
        })
        .expect("infallible generated item");
    }

    pub fn try_behaviour_item(
        &mut self,
        emit: impl FnOnce(&mut String) -> Result<()>,
    ) -> Result<()> {
        let start = self.source.len();
        emit(&mut self.source)?;
        self.behaviour.frame(&self.source.as_bytes()[start..]);
        Ok(())
    }

    // These are the packed encoding of graphs and entries already digested
    // by the validator using form-local positions instead of table ordinals.
    pub fn form_items(&mut self, emit: impl FnOnce(&mut String) -> Result<()>) -> Result<()> {
        emit(&mut self.source)
    }

    pub fn file_revision(&mut self, revision: u16) -> Result<()> {
        self.form_items(|out| {
            writeln!(out, "pub(crate) const BEHAVIOUR_REV: u32 = {revision};")
                .map_err(|e| e.to_string())
        })
    }

    pub fn finish(self) -> (String, Digest) {
        (self.source, self.behaviour)
    }
}

pub fn index(n: usize) -> Result<u16> {
    u16::try_from(n).map_err(|_| format!("generated table exceeds u16 index at {n}"))
}

fn span(start: usize, len: usize) -> Result<String> {
    Ok(format!(
        "Span {{ start: {}, len: {} }}",
        index(start)?,
        index(len)?
    ))
}

fn option_mode(mode: Option<&str>) -> Result<&'static str> {
    Ok(match mode {
        None => "None",
        Some("Dn") => "Some(Mode::Dn)",
        Some("An") => "Some(Mode::An)",
        Some("ind") => "Some(Mode::Indirect)",
        Some("post") => "Some(Mode::Postincrement)",
        Some("pre") => "Some(Mode::Predecrement)",
        Some("disp") => "Some(Mode::Displacement)",
        Some("idx") => "Some(Mode::Index)",
        Some("absW") => "Some(Mode::AbsoluteWord)",
        Some("absL") => "Some(Mode::AbsoluteLong)",
        Some("pcDisp") => "Some(Mode::PcDisplacement)",
        Some("pcIdx") => "Some(Mode::PcIndex)",
        Some("imm") => "Some(Mode::Immediate)",
        Some(mode) => return Err(format!("unknown operand mode {mode}")),
    })
}

fn size(s: &str) -> Result<&'static str> {
    match s {
        "B" => Ok("Byte"),
        "W" => Ok("Word"),
        "L" => Ok("Long"),
        "-" => Ok("Unsized"),
        _ => Err(format!("unknown operand size {s}")),
    }
}

#[derive(Default)]
struct Tables {
    ops: Vec<String>,
    clocks: Vec<u8>,
    node_edges: Vec<String>,
    edges: Vec<String>,
    loops: Vec<String>,
}

impl Tables {
    fn edges(&mut self, edges: &[Edge], base: usize) -> Result<String> {
        let span = span(self.edges.len(), edges.len())?;
        for edge in edges {
            let target = match edge.target {
                Target::Pc(i) => format!("Target::Pc({})", index(base + i)?),
                other => format!("Target::Exit(Exit::{other:?})"),
            };
            self.edges.push(format!(
                "Edge {{ cond: Cond::{}, target: {} }}",
                edge.cond, target
            ));
        }
        Ok(span)
    }

    fn graph(&mut self, graph: &Graph, counters: &BTreeSet<&str>) -> Result<(String, String)> {
        let base = self.ops.len();
        let code = span(base, graph.nodes.len())?;
        for node in &graph.nodes {
            self.ops.push(format!(
                "Uop {{ kind: Kind::{:?}, flags: UopFlags({}), act: Act::{} }}",
                node.op.kind, node.op.flags, node.action
            ));
            self.clocks.push(node.clocks);
            let edges = self.edges(&node.edges, base)?;
            self.node_edges.push(format!(
                "NodeEdges {{ success: {edges}, fault: Fault::{:?} }}",
                node.fault
            ));
        }
        for lp in &graph.loops {
            let body = span(base + lp.head, lp.len)?;
            let counter = counters
                .iter()
                .position(|name| *name == lp.name)
                .ok_or("missing generated counter")?;
            require(u8::try_from(counter).is_ok(), || "too many counters".into())?;
            self.loops.push(format!(
                "Loop {{ body: {body}, counter: {counter}, min: {}, max: {}, subtract: {} }}",
                lp.low, lp.high, lp.subtract
            ));
        }
        Ok((code, self.edges(&graph.starts, base)?))
    }
}

pub fn array(out: &mut String, name: &str, ty: &str, values: &[String]) {
    writeln!(
        out,
        "#[rustfmt::skip]\npub static {name}: [{ty}; {}] = [",
        values.len()
    )
    .expect("write to String");
    for value in values {
        writeln!(out, "    {value},").expect("write to String");
    }
    out.push_str("];\n\n");
}

pub fn variants<'a>(
    out: &mut String,
    name: &str,
    repr: &str,
    values: impl IntoIterator<Item = &'a str>,
) {
    let values: Vec<_> = values.into_iter().collect();
    writeln!(
        out,
        "#[derive(Clone, Copy, Debug)]\n#[repr({repr})]\npub enum {name} {{"
    )
    .expect("write to String");
    for value in &values {
        writeln!(out, "    {value},").expect("write to String");
    }
    writeln!(out, "}}\n\nimpl {name} {{").expect("write to String");
    let long_match = if values.len() >= 98 {
        "    #[allow(clippy::too_many_lines)]\n"
    } else {
        ""
    };
    writeln!(
        out,
        "    /// Decode a raw selector, rejecting values outside the table alphabet.\n    #[must_use]\n{long_match}    pub const fn from_raw(raw: {repr}) -> Option<Self> {{\n        match raw {{"
    )
    .expect("write to String");
    for (raw, value) in values.iter().enumerate() {
        writeln!(out, "            {raw} => Some(Self::{value}),").expect("write to String");
    }
    out.push_str("            _ => None,\n        }\n    }\n\n");
    writeln!(
        out,
        "    /// Encode this selector for storage or a table lookup.\n    #[must_use]\n{long_match}    pub const fn raw(self) -> {repr} {{\n        match self {{"
    )
    .expect("write to String");
    for (raw, value) in values.iter().enumerate() {
        writeln!(out, "            Self::{value} => {raw},").expect("write to String");
    }
    out.push_str("        }\n    }\n}\n\n");
}

/// Condition ids are stored directly in CPU latches. Gaps and retired ids
/// remain in the description so an insertion cannot renumber a saved value.
pub fn condition_enum(ids: &Map<u8>, actions: &Map<BTreeSet<String>>) -> Result<String> {
    let used: BTreeSet<_> = actions.values().flatten().collect();
    require(used.iter().all(|name| ids.contains_key(*name)), || {
        "check 6: a condition has no stable id; condition_ids is append-only, so give it an unused id and leave every other row alone".into()
    })?;
    require(
        ids.values().collect::<BTreeSet<_>>().len() == ids.len(),
        || {
            "check 6: duplicate stable condition id; condition_ids is append-only, and a retired name keeps its id".into()
        },
    )?;
    let mut out = String::from("#[derive(Clone, Copy, Debug)]\n#[repr(u8)]\npub enum Cond {\n");
    for name in &used {
        writeln!(out, "    {name} = {},", ids[*name]).expect("write to String");
    }
    out.push_str(
        "}\n\nimpl Cond {\n    #[must_use]\n    pub const fn from_raw(raw: u8) -> Option<Self> {\n        match raw {\n",
    );
    for name in &used {
        writeln!(out, "            {} => Some(Self::{name}),", ids[*name])
            .expect("write to String");
    }
    out.push_str(
        "            _ => None,\n        }\n    }\n\n    #[must_use]\n    pub const fn raw(self) -> u8 {\n        self as u8\n    }\n}\n\n",
    );
    Ok(out)
}

fn forms(
    out: &mut String,
    program: &Program,
    tables: &mut Tables,
    counters: &BTreeSet<&str>,
    ty: &str,
) -> Result<()> {
    let mut shared = BTreeMap::new();
    for (key, graph) in &program.ea {
        let (code, _) = tables.graph(graph, counters)?;
        shared.insert(key, code);
    }
    let empty = span(0, 0)?;
    let mut entries = Vec::new();
    let mut execute = BTreeMap::new();
    for e in &program.entries {
        let (code, start) = match execute.entry(&e.graph) {
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(tables.graph(&e.graph, counters)?)
            }
        };
        let digest = format!("{:016x}", e.continuation);
        let digest = [&digest[..4], &digest[4..8], &digest[8..12], &digest[12..]].join("_");
        let operand = |name: Option<&String>, decode| {
            name.and_then(|name| shared.get(&(name.clone(), decode)))
                .unwrap_or(&empty)
        };
        let src = operand(e.source.as_ref(), true);
        let dst = operand(e.destination.as_ref(), e.source.is_none());
        let select = if e.graph.starts.len() > 1 {
            "Some(Act::DecodeTrapV)"
        } else {
            "None"
        };
        entries.push(format!(
            "Entry {{ id: {}, continuation: 0x{digest}, segments: [{src}, {dst}, {code}], execute: {start}, select: {select}, privileged: {}, size: Size::{}, ea: {}, dst: {} }}, // {}",
            e.id, e.privileged, size(&e.size)?, option_mode(e.ea.as_deref())?,
            option_mode(e.dst.as_deref())?, e.name,
        ));
    }
    writeln!(
        out,
        "#[rustfmt::skip]\npub static ENTRIES: [{ty}; {}] = [",
        entries.len()
    )
    .expect("write to String");
    for entry in entries {
        writeln!(out, "    {entry}").expect("write to String");
    }
    out.push_str("];\n\n");
    Ok(())
}

fn exceptions(out: &mut String, program: &Program) -> Result<()> {
    out.push_str("pub const EXCEPTIONS: ExceptionEntries = ExceptionEntries {\n");
    for (name, field) in [
        ("addressError", "address_error"),
        ("busError", "bus_error"),
        ("chkNegative", "chk_negative"),
        ("chkUpper", "chk_upper"),
        ("divideZero", "divide_zero"),
        ("halt", "halt"),
        ("illegal", "illegal"),
        ("interrupt", "interrupt"),
        ("lineA", "line_a"),
        ("lineF", "line_f"),
        ("privilege", "privilege"),
        ("reset", "reset"),
        ("trace", "trace"),
        ("trap", "trap"),
        ("trapV", "trap_v"),
    ] {
        let label = format!("@{name}");
        let index = program
            .entries
            .iter()
            .position(|e| e.name == label)
            .ok_or_else(|| format!("missing exception entry {label}"))?;
        writeln!(out, "    {field}: {index},").expect("write to String");
    }
    out.push_str("};\n");
    Ok(())
}

pub fn source(program: &Program) -> Result<(Generated, usize)> {
    use crate::model::Kind;
    let mut generated = Generated::new("m68000");
    generated.behaviour_item(|out| out.push_str(concat!(
        "// SPDX-License-Identifier: MPL-2.0\n",
        "// Generated by tablegen. Edit microprogram.json and actions.txt instead.\n\n",
        "use super::{\n",
        "    Edge, Entry, ExceptionEntries, Exit, Fault, FaultDivergence, FaultPath, FaultPc, FaultSr, Loop,\n",
        "    Mode, NodeEdges, Size, Span, Target, Uop, UopFlags,\n",
        "};\n\n",
    )));
    let kinds: Vec<_> = Kind::ALL.iter().map(|kind| format!("{kind:?}")).collect();
    generated.behaviour_item(|out| variants(out, "Kind", "u8", kinds.iter().map(String::as_str)));
    generated.behaviour_item(|out| {
        variants(
            out,
            "Act",
            "u16",
            program.actions.keys().map(String::as_str),
        );
    });
    let conditions = condition_enum(&program.condition_ids, &program.actions)?;
    generated.behaviour_item(|out| out.push_str(&conditions));
    generated.behaviour_item(|out| decode(out, program));

    let counters = counters(program);
    let mut tables = Tables::default();
    generated.form_items(|out| forms(out, program, &mut tables, &counters, "Entry"))?;
    let counter_names: Vec<_> = counters
        .into_iter()
        .map(|name| format!("{name:?}"))
        .collect();
    generated.behaviour_item(|out| array(out, "COUNTERS", "&str", &counter_names));

    // Every node, local successor, fault edge and loop appears in a form graph.
    generated.form_items(|out| {
        array(out, "MICRO_OPS", "Uop", &tables.ops);
        array(out, "NODE_EDGES", "NodeEdges", &tables.node_edges);
        array(out, "EDGE_LIST", "Edge", &tables.edges);
        array(out, "LOOPS", "Loop", &tables.loops);
        Ok(())
    })?;
    generated.try_behaviour_item(|out| exceptions(out, program))?;
    generated.try_behaviour_item(|out| crate::group0::emit(out, program))?;
    Ok((generated, tables.ops.len()))
}

fn counters(program: &Program) -> BTreeSet<&str> {
    program
        .entries
        .iter()
        .flat_map(|entry| entry.graph.loops.iter().map(|lp| lp.name.as_str()))
        .collect()
}

/// The tables of the SCC68070. The crate's types and bus kinds are shared; the
/// actions and conditions are its own, and `Act::body` names the MC68000 action
/// or the own one whose body runs. `base` holds the MC68000's actions.
pub fn scc68070(program: &Program, base: &Map<BTreeSet<String>>) -> Result<(Generated, usize)> {
    let mut generated = Generated::new("scc68070");
    generated.behaviour_item(|out| {
        out.push_str(concat!(
            "// SPDX-License-Identifier: MPL-2.0\n",
            "// Generated by tablegen. Edit microprogram.json, scc68070.json and scc68070.actions.txt instead.\n\n",
            "use crate::{\n",
            "    Edge, Entry, ExceptionEntries, Exit, Fault, Kind, Mode, NodeEdges, Size, Span, Target, Uop,\n",
            "    UopFlags,\n",
            "};\n\n",
        ));
    });
    generated.behaviour_item(|out| own_actions(out, &program.actions, base));
    let conditions = condition_enum(&program.condition_ids, &program.actions)?;
    generated.behaviour_item(|out| out.push_str(&conditions));
    generated.behaviour_item(|out| decode(out, program));
    let mut tables = Tables::default();
    generated
        .form_items(|out| forms(out, program, &mut tables, &counters(program), "Entry<Act>"))?;
    generated.form_items(|out| {
        array(out, "MICRO_OPS", "Uop<Act>", &tables.ops);
        clocks(out, &tables.clocks);
        array(out, "NODE_EDGES", "NodeEdges", &tables.node_edges);
        array(out, "EDGE_LIST", "Edge<Cond>", &tables.edges);
        Ok(())
    })?;
    generated.try_behaviour_item(|out| exceptions(out, program))?;
    Ok((generated, tables.ops.len()))
}

/// One value for each micro-operation, 32 to a line.
fn clocks(out: &mut String, values: &[u8]) {
    writeln!(
        out,
        "/// Length of an idle, or the clocks a bus cycle has on top of its own.\n#[rustfmt::skip]\npub static CLOCKS: [u8; {}] = [",
        values.len()
    )
    .expect("write to String");
    for line in values.chunks(32) {
        let line: Vec<_> = line.iter().map(u8::to_string).collect();
        writeln!(out, "    {},", line.join(", ")).expect("write to String");
    }
    out.push_str("];\n\n");
}

fn own_actions(out: &mut String, actions: &Map<BTreeSet<String>>, base: &Map<BTreeSet<String>>) {
    let own = || actions.keys().filter(|name| !base.contains_key(*name));
    for (name, variants) in [
        ("Act", actions.keys().collect::<Vec<_>>()),
        ("OwnAct", own().collect()),
    ] {
        writeln!(
            out,
            "#[derive(Clone, Copy, Debug)]\n#[repr(u16)]\npub enum {name} {{"
        )
        .expect("write to String");
        for variant in variants {
            writeln!(out, "    {variant},").expect("write to String");
        }
        out.push_str("}\n\n");
    }
    out.push_str(concat!(
        "/// Whose body an action runs.\n",
        "#[derive(Clone, Copy, Debug)]\npub enum Body {\n",
        "    Shared(crate::Act),\n    Own(OwnAct),\n}\n\n",
        "impl Act {\n    #[must_use]\n    #[allow(clippy::too_many_lines)]\n",
        "    pub const fn body(self) -> Body {\n        match self {\n",
    ));
    for name in actions.keys() {
        let body = if base.contains_key(name) {
            format!("Body::Shared(crate::Act::{name})")
        } else {
            format!("Body::Own(OwnAct::{name})")
        };
        let arm = format!("            Self::{name} => {body},");
        if arm.len() <= 100 {
            writeln!(out, "{arm}").expect("write to String");
        } else {
            writeln!(
                out,
                "            Self::{name} => {{\n                {body}\n            }}"
            )
            .expect("write to String");
        }
    }
    out.push_str("        }\n    }\n}\n\n");
}

fn decode(out: &mut String, program: &Program) {
    out.push_str("#[rustfmt::skip]\npub static DECODE: [u16; 65536] = [\n");
    for line in program.decode.chunks(16) {
        out.push_str("   ");
        for entry in line {
            write!(out, " {entry},").expect("write to String");
        }
        out.push('\n');
    }
    out.push_str("];\n\n");
}
