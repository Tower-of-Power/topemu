// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Contract, Kind, LOAD_IRD, Map, Op, Result, Term, require};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Target {
    Pc(usize),
    Segment,
    Boundary,
    Stop,
    Halt,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Edge {
    pub cond: String,
    pub target: Target,
    pub paths: Vec<String>,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Node {
    pub op: Op,
    pub action: String,
    pub edges: Vec<Edge>,
    pub fault: Fault,
    /// Internal clocks, for a processor with a clock table (`clocks.rs`): the
    /// length of an idle, or those a bus cycle has on top.
    pub clocks: u8,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Fault {
    None,
    Bus,
    AddressOrBus,
    DoubleBus,
    DoubleAddressOrBus,
    Spurious,
}

impl Fault {
    fn for_kind(kind: Kind, group_zero: bool) -> Self {
        if kind == Kind::Iack {
            return Self::Spurious;
        }
        match (kind.has_bus(), kind.is_byte(), group_zero) {
            (false, _, _) => Self::None,
            (true, true, false) => Self::Bus,
            (true, false, false) => Self::AddressOrBus,
            (true, true, true) => Self::DoubleBus,
            (true, false, true) => Self::DoubleAddressOrBus,
        }
    }
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Loop {
    pub head: usize,
    pub name: String,
    pub low: u8,
    pub high: u8,
    pub subtract: u8,
    pub len: usize,
}

#[derive(Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub starts: Vec<Edge>,
    pub loops: Vec<Loop>,
}

type Path<'a> = (&'a str, &'a [Term], Contract);

fn terminal(contract: Contract) -> Target {
    match contract {
        Contract::Stop => Target::Stop,
        Contract::Halt => Target::Halt,
        _ => Target::Boundary,
    }
}

fn title(s: &str) -> String {
    match s {
        "bit<16" => "BitBelow16".into(),
        "bit>=16" => "BitAtLeast16".into(),
        "V=0" => "OverflowClear".into(),
        _ => {
            let mut chars = s.chars();
            chars
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(chars)
                .collect()
        }
    }
}

fn edge(target: Target, paths: &[Path<'_>]) -> Edge {
    let paths: Vec<_> = paths
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .collect();
    let cond = paths
        .iter()
        .map(|s| title(s))
        .collect::<Vec<_>>()
        .join("Or");
    Edge {
        cond,
        target,
        paths,
    }
}

fn finish_choices(choices: &mut [Edge]) -> Result<()> {
    if let [only] = choices {
        only.cond = "Next".into();
    }
    let mut seen = BTreeSet::new();
    for edge in choices {
        require(seen.insert(&edge.cond), || {
            format!("check 5: duplicate condition {}", edge.cond)
        })?;
    }
    Ok(())
}

impl Graph {
    pub fn compile(
        family: &str,
        paths: &Map<(Vec<Term>, Contract)>,
        count: Option<(&str, u8, u8)>,
        decode: bool,
    ) -> Result<Self> {
        let mut graph = Self::default();
        let paths: Vec<_> = paths
            .iter()
            .map(|(k, (v, c))| (k.as_str(), v.as_slice(), *c))
            .collect();
        graph.starts = graph.choices(family, &paths, count)?;
        // SPEC-QUESTION: 1
        // TRAPV's first cycle and pre-cycle sample both depend on SR.V. Its
        // selector runs at decode, before entering either timed micro-op.
        if graph.starts.len() > 1 {
            require(decode && family == "Trapv", || {
                format!(
                    "check 5: {family} needs a shared first action for {:?}",
                    graph.starts
                )
            })?;
        }
        if decode {
            for start in &graph.starts {
                if let Target::Pc(index) = start.target {
                    graph.nodes[index].op.flags |= LOAD_IRD;
                }
            }
        }
        Ok(graph)
    }

    pub fn segment(family: &str, steps: &[Term], decode: bool) -> Result<Self> {
        let mut graph = Self::default();
        let mut target = Target::Segment;
        for term in steps.iter().rev() {
            let Term::Step(op) = term else {
                return Err(format!("check 5: loop in shared segment {family}"));
            };
            let edges = vec![Edge {
                cond: "Next".into(),
                target,
                paths: vec!["normal".into()],
            }];
            target = graph.push(family, op, edges, false);
        }
        graph.nodes.reverse();
        let len = graph.nodes.len();
        for node in &mut graph.nodes {
            if let Target::Pc(pc) = &mut node.edges[0].target {
                *pc = len - 1 - *pc;
            }
        }
        require(len != 0, || format!("empty shared segment {family}"))?;
        graph.starts.push(Edge {
            cond: "Next".into(),
            target: Target::Pc(0),
            paths: vec!["normal".into()],
        });
        if decode {
            graph.nodes[0].op.flags |= LOAD_IRD;
        }
        Ok(graph)
    }

    fn declare(family: &str, op: &Op, edges: &[Edge]) -> String {
        let mut act = format!("{family}{}{:?}", op.stage, op.kind);
        if edges.len() > 1 {
            act.push_str("Select");
            for edge in edges {
                act.push_str(&edge.cond);
            }
        }
        act
    }

    fn push(&mut self, family: &str, op: &Op, edges: Vec<Edge>, group_zero: bool) -> Target {
        let action = Self::declare(family, op, &edges);
        let ix = self.nodes.len();
        let fault = Fault::for_kind(op.kind, group_zero);
        self.nodes.push(Node {
            op: op.clone(),
            action,
            edges,
            fault,
            clocks: 0,
        });
        Target::Pc(ix)
    }

    fn choices(
        &mut self,
        family: &str,
        paths: &[Path<'_>],
        count: Option<(&str, u8, u8)>,
    ) -> Result<Vec<Edge>> {
        let mut groups: BTreeMap<Option<&Term>, Vec<Path<'_>>> = BTreeMap::new();
        for &(name, steps, contract) in paths {
            let (head, tail) = steps
                .split_first()
                .map_or((None, steps), |(h, t)| (Some(h), t));
            groups.entry(head).or_default().push((name, tail, contract));
        }
        let mut edges = Vec::new();
        for (head, tails) in groups {
            let group_zero = tails.iter().all(|p| p.2 == Contract::Entry0);
            let target = match head {
                None => {
                    let target = terminal(tails[0].2);
                    require(tails.iter().all(|p| terminal(p.2) == target), || {
                        format!("check 5: contradictory terminals in {family}")
                    })?;
                    target
                }
                Some(Term::Step(op)) => {
                    // Reserve the parent first so each segment occupies a contiguous range
                    // in execution order until its first branch.
                    let target = self.push(family, op, Vec::new(), group_zero);
                    let children = self.choices(family, &tails, count)?;
                    let Target::Pc(index) = target else {
                        unreachable!()
                    };
                    self.nodes[index].action = Self::declare(family, op, &children);
                    self.nodes[index].edges = children;
                    target
                }
                Some(Term::Loop { body, subtract }) => {
                    let (name, low, high) =
                        count.ok_or_else(|| format!("check 5: unbounded loop in {family}"))?;
                    require(
                        low >= *subtract && high > *subtract && !body.is_empty(),
                        || format!("check 5: invalid loop bound for {family}.{name}"),
                    )?;
                    let head = self.nodes.len();
                    for op in body {
                        self.push(family, op, Vec::new(), group_zero);
                    }
                    let after = self.choices(family, &tails, count)?;
                    let [after] = after.as_slice() else {
                        return Err(format!("check 5: branch directly after a loop in {family}"));
                    };
                    let mut next = edge(Target::Pc(head), &tails);
                    next.cond = "CountMore".into();
                    let mut done = after.clone();
                    done.cond = "CountDone".into();
                    for offset in 0..body.len() {
                        let index = head + offset;
                        let children = if offset + 1 == body.len() {
                            vec![next.clone(), done.clone()]
                        } else {
                            let mut step = edge(Target::Pc(index + 1), &tails);
                            step.cond = "Next".into();
                            vec![step]
                        };
                        let node = &mut self.nodes[index];
                        node.action = Self::declare(family, &node.op, &children);
                        node.edges = children;
                    }
                    self.loops.push(Loop {
                        head,
                        name: name.into(),
                        low,
                        high,
                        subtract: *subtract,
                        len: body.len(),
                    });
                    if low == *subtract {
                        require(paths.len() == tails.len(), || {
                            format!(
                                "check 5: zero-count arm alongside a different outcome in {family}"
                            )
                        })?;
                        let mut enter = edge(Target::Pc(head), &tails);
                        enter.cond = "CountEnter".into();
                        let mut skip = after.clone();
                        skip.cond = "CountSkip".into();
                        edges.extend([enter, skip]);
                        continue;
                    }
                    Target::Pc(head)
                }
            };
            edges.push(edge(target, &tails));
        }
        finish_choices(&mut edges)?;
        Ok(edges)
    }

    /// Positions of the micro-operations of a path in order, and whether each
    /// is in a counted loop. The body of a loop appears once. `walk` checks the
    /// edges that this follows.
    pub fn route(&self, path: &str) -> Result<Vec<(usize, bool)>> {
        let next = |edges: &[Edge]| {
            edges
                .iter()
                .filter(|edge| edge.paths.iter().any(|p| p == path))
                .find(|edge| !matches!(edge.cond.as_str(), "CountMore" | "CountSkip"))
                .map(|edge| edge.target)
                .ok_or_else(|| format!("no edge for {path}"))
        };
        let mut route = Vec::new();
        let mut target = next(&self.starts)?;
        while let Target::Pc(index) = target {
            require(route.len() < self.nodes.len(), || {
                format!("a back edge in {path}")
            })?;
            let counted = |lp: &Loop| (lp.head..lp.head + lp.len).contains(&index);
            route.push((index, self.loops.iter().any(counted)));
            target = next(&self.nodes[index].edges)?;
        }
        Ok(route)
    }

    /// Reconstruct a symbolic path from the edges that will be emitted. A
    /// counted loop must have an intact body, back edge and exit; the zero-trip
    /// edge must reach that same exit.
    pub fn walk(&self, path: &str) -> Result<(Vec<Term>, Target)> {
        let choose = |edges: &[Edge]| {
            let relevant: Vec<_> = edges
                .iter()
                .filter(|edge| edge.paths.iter().any(|p| p == path))
                .collect();
            match relevant.as_slice() {
                [edge] => Ok((edge.target, None)),
                [a, b] if a.cond == "CountEnter" && b.cond == "CountSkip" => {
                    Ok((a.target, Some(b.target)))
                }
                _ => Err(format!("check 5: ambiguous edge for {path}")),
            }
        };
        let (mut target, mut skip) = choose(&self.starts)?;
        let mut seen = BTreeSet::new();
        let mut terms = Vec::new();
        while let Target::Pc(index) = target {
            require(seen.insert(index), || {
                format!("check 5: unbounded back edge in {path}")
            })?;
            if let Some(lp) = self.loops.iter().find(|lp| lp.head == index) {
                let mut body = Vec::new();
                for i in index..index + lp.len {
                    let node = &self.nodes[i];
                    body.push(node.op.clone());
                    if i + 1 != index + lp.len {
                        require(choose(&node.edges)? == (Target::Pc(i + 1), None), || {
                            format!("check 5: broken loop body in {path}")
                        })?;
                    }
                }
                let last = &self.nodes[index + lp.len - 1];
                if let [back, done] = last.edges.as_slice() {
                    require(
                        back.cond == "CountMore"
                            && back.target == target
                            && done.cond == "CountDone"
                            && (if lp.low == lp.subtract {
                                skip == Some(done.target)
                            } else {
                                skip.is_none()
                            }),
                        || format!("check 5: invalid count exits in {path}"),
                    )?;
                    target = done.target;
                    skip = None;
                } else {
                    return Err(format!("check 5: no back edge in {path}"));
                }
                terms.push(Term::Loop {
                    body,
                    subtract: lp.subtract,
                });
            } else {
                let node = &self.nodes[index];
                terms.push(Term::Step(node.op.clone()));
                (target, skip) = choose(&node.edges)?;
            }
        }
        require(skip.is_none(), || {
            format!("check 5: count edge without loop in {path}")
        })?;
        Ok((terms, target))
    }
}
