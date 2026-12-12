// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeMap;

use crate::model::{Map, Result, require};

use super::model::{Cycle, Exit};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Cond {
    Next,
    Fallthrough,
    Taken,
    Final,
    Repeat,
}

impl Cond {
    fn outcome(name: &str) -> Result<Self> {
        match name {
            "fallthrough" => Ok(Self::Fallthrough),
            "taken" => Ok(Self::Taken),
            "final" => Ok(Self::Final),
            "repeat" => Ok(Self::Repeat),
            _ => Err(format!("check 5: unknown Z80 outcome {name}")),
        }
    }

    fn path(self, default: &str) -> &str {
        match self {
            Self::Next => default,
            Self::Fallthrough => "fallthrough",
            Self::Taken => "taken",
            Self::Final => "final",
            Self::Repeat => "repeat",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Target {
    Pc(usize),
    Exit(Exit),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Edge {
    pub cond: Cond,
    pub target: Target,
    pub interrupts: bool,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Node {
    pub cycle: Cycle,
    pub role: String,
    pub action: String,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Graph(pub Vec<Node>);

pub type Path = (Vec<Cycle>, Exit);
pub type Trace = (Vec<(Cycle, bool)>, Exit);

impl Graph {
    pub fn compile(family: &str, roles: &[String], paths: &Map<Path>) -> Result<Self> {
        require(
            paths.values().map(|(cycles, _)| cycles.len()).max() == Some(roles.len()),
            || format!("check 5: {family} requires a phase role for every cycle"),
        )?;
        let mut graph = Self::default();
        let paths: Vec<_> = paths
            .iter()
            .map(|(name, (cycles, exit))| (name.as_str(), cycles.as_slice(), *exit))
            .collect();
        let starts = graph.choices(family, &paths, roles, 0)?;
        require(
            starts.as_slice()
                == [Edge {
                    cond: Cond::Next,
                    target: Target::Pc(0),
                    interrupts: false,
                }],
            || format!("check 5: {family} must start with a shared M-cycle"),
        )?;
        Ok(graph)
    }

    fn choices(
        &mut self,
        family: &str,
        paths: &[(&str, &[Cycle], Exit)],
        roles: &[String],
        step: usize,
    ) -> Result<Vec<Edge>> {
        let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for &(name, cycles, exit) in paths {
            let (choice, rest) = if let Some((&cycle, tail)) = cycles.split_first() {
                (Ok(cycle), tail)
            } else {
                (Err(exit), cycles)
            };
            groups.entry(choice).or_default().push((name, rest, exit));
        }
        let branching = groups.len() > 1;
        let mut edges = Vec::new();
        for (choice, paths) in groups {
            let cond = if branching {
                let [(name, _, _)] = paths.as_slice() else {
                    return Err(format!(
                        "check 5: {family} has multiple decisions in one path"
                    ));
                };
                Cond::outcome(name)?
            } else {
                Cond::Next
            };
            let (target, interrupts) = match choice {
                Err(exit) => (Target::Exit(exit), exit.interrupts()),
                Ok(cycle) => {
                    let index = self.0.len();
                    // SPEC-QUESTION: 3. A terminal read only declares
                    // the input latch here. Its dependent architectural
                    // result needs a commit contract in the engine.
                    // SPEC-QUESTION: 4. EX (SP),rr write roles are ordered
                    // but leave the addresses and data to the action.
                    let role = &roles[step];
                    self.0.push(Node {
                        cycle,
                        role: role.clone(),
                        action: String::new(),
                        edges: Vec::new(),
                    });
                    let children = self.choices(family, &paths, roles, step + 1)?;
                    let mut action = format!("{family}{}Step{}", role, step + 1);
                    if children.len() > 1 {
                        action.push_str("Select");
                    }
                    self.0[index].action = action;
                    self.0[index].edges = children;
                    (Target::Pc(index), false)
                }
            };
            edges.push(Edge {
                cond,
                target,
                interrupts,
            });
        }
        Ok(edges)
    }

    pub fn traces(&self, default_path: &str) -> Result<Map<Trace>> {
        let mut traces = Map::new();
        self.walk(0, default_path, &mut Vec::new(), &mut traces)?;
        Ok(traces)
    }

    fn walk(
        &self,
        index: usize,
        path: &str,
        prefix: &mut Vec<(Cycle, bool)>,
        traces: &mut Map<Trace>,
    ) -> Result<()> {
        let node = &self.0[index];
        for edge in &node.edges {
            let path = edge.cond.path(path);
            prefix.push((node.cycle, edge.interrupts));
            match edge.target {
                Target::Pc(next) => self.walk(next, path, prefix, traces)?,
                Target::Exit(exit) => {
                    require(
                        traces.insert(path.into(), (prefix.clone(), exit)).is_none(),
                        || format!("check 5: duplicate path {path}"),
                    )?;
                }
            }
            prefix.pop();
        }
        Ok(())
    }
}
