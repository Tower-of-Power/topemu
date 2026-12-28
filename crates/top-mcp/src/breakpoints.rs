// SPDX-License-Identifier: MPL-2.0
//! Breakpoints and watchpoints over the session's rules.
//!
//! Every point installs a stopping rule. The run loop counts the hit and
//! continues by itself when the point only logs or still skips hits, so
//! logging works the same on systems whose rules can only stop.

use std::{collections::BTreeMap, ops::RangeInclusive};

use serde_json::{Value, json};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, DebugError, GBA_ARM_BUS, GbaWatch, Probe,
    Rule, RuleAction, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleTrigger,
};

use crate::{
    Result, Server, ToolError,
    args::Args,
    catalog::{self, Cpu},
    server::{Output, Session},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Group {
    Break,
    Watch,
}

pub(crate) struct Point {
    pub handle: String,
    pub group: Group,
    pub name: Option<String>,
    pub cpu: Cpu,
    pub start: u64,
    pub end: u64,
    pub access: Vec<AccessKind>,
    pub value: Option<u64>,
    pub condition: Option<String>,
    pub rules: Vec<RuleId>,
    /// Stop the run, after `skip` hits.
    pub stop: bool,
    pub skip: u64,
    pub log: bool,
    pub hits: u64,
    /// Failed evaluations of the condition that ended a run already.
    pub faults_reported: u64,
}

/// A condition the session could not evaluate. The session records it on the
/// rule and lets the machine run on, so nothing stops by itself.
struct ConditionFault {
    offset: usize,
    reason: &'static str,
    /// Clock edge of the attempt, when the session still holds its record.
    edge: Option<u64>,
    /// The session switched the rule off.
    disabled: bool,
    /// Failed evaluations since the rule started or restarted.
    count: u64,
}

impl ConditionFault {
    fn text(&self) -> String {
        let mut text = format!(
            "The condition could not be evaluated at character {}: {}.",
            self.offset, self.reason
        );
        if self.disabled {
            text.push_str(" The debugger switched this point off. Create it again with another condition, or without one.");
        }
        text
    }
}

fn condition_faults(probe: &dyn Probe, rules: &[RuleId]) -> BTreeMap<RuleId, ConditionFault> {
    rules
        .iter()
        .filter_map(|&id| {
            let status = probe
                .rule_status(id)
                .filter(|status| status.unavailable != 0)?;
            let mut fault = ConditionFault {
                offset: 0,
                reason: "operand unavailable",
                edge: None,
                disabled: status.disabled,
                count: status.unavailable,
            };
            // A rule that stays on can match again, so its last record may be
            // a normal hit.
            let record = status.last.into_iter().chain(
                probe
                    .rule_hits()
                    .into_iter()
                    .rev()
                    .filter(|hit| hit.rule_id == id),
            );
            for hit in record {
                if let RuleHitCategory::Unavailable { offset, reason } = hit.category {
                    fault.offset = offset;
                    fault.reason = reason;
                    fault.edge = Some(hit.at.edge);
                    break;
                }
            }
            Some((id, fault))
        })
        .collect()
}

impl Session {
    /// The first point whose condition could not be evaluated, in the shape of
    /// a stop. A point is returned again only after another failure, so a rule
    /// that the session switched off is returned once.
    pub(crate) fn condition_fault(&mut self) -> Result<Option<Value>> {
        let rules: Vec<RuleId> = self
            .points
            .iter()
            .filter(|point| point.condition.is_some())
            .flat_map(|point| point.rules.iter().copied())
            .collect();
        if rules.is_empty() {
            return Ok(None);
        }
        let faults = self.probe(move |probe| Ok(condition_faults(probe, &rules)))?;
        let mut report = None;
        for point in &mut self.points {
            let failed: Vec<&ConditionFault> =
                point.rules.iter().filter_map(|id| faults.get(id)).collect();
            let count: u64 = failed.iter().map(|fault| fault.count).sum();
            // A count that fell belongs to a history that started again.
            if count == point.faults_reported || report.is_some() {
                continue;
            }
            point.faults_reported = count;
            let Some(fault) = failed.into_iter().max_by_key(|fault| fault.edge) else {
                continue;
            };
            report = Some(json!({
                "hit": false,
                "handle": point.handle,
                "name": point.name,
                "cpu": point.cpu.id,
                "condition": point.condition,
                "error": fault.text(),
                "frame": self.frame,
                "masterClock": fault.edge,
            }));
        }
        Ok(report)
    }

    /// A reset or a loaded state starts the history of every rule again. The
    /// next failure is new even if it brings the same count as before.
    pub(crate) fn forget_condition_faults(&mut self) {
        for point in &mut self.points {
            point.faults_reported = 0;
        }
    }
}

pub(crate) const fn access_name(kind: AccessKind) -> &'static str {
    match kind {
        AccessKind::Read => "read",
        AccessKind::Write => "write",
        AccessKind::Execute => "exec",
    }
}

impl Point {
    pub fn describe(&self) -> Value {
        json!({
            "handle": self.handle,
            "name": self.name,
            "cpu": self.cpu.id,
            "address": self.start,
            "address_hex": format!("0x{:0width$x}", self.start, width = self.cpu.digits),
            "address_end": self.end,
            "display": self.cpu.display(self.start),
            "access": self.access.iter().copied().map(access_name).collect::<Vec<_>>(),
            "on_read": self.access.contains(&AccessKind::Read),
            "on_write": self.access.contains(&AccessKind::Write),
            "value": self.value,
            "condition": self.condition,
            "break": self.stop,
            "break_after_hits": self.skip,
            "log": self.log,
            "hit": self.hits != 0,
            "hit_count": self.hits,
        })
    }
}

struct Target {
    cpu: Cpu,
    space: AccessSpace,
    range: RangeInclusive<u64>,
    kind: AccessKind,
    value: Option<u64>,
    condition: Option<String>,
}

/// The rule shapes that can express `target`, most exact first. Systems
/// accept different shapes, and a refused rule changes nothing.
fn candidates(probe: &dyn Probe, target: &Target) -> Vec<RuleSelector> {
    let options = RuleOptions {
        condition: target.condition.clone(),
        ..RuleOptions::default()
    };
    let execute = target.kind == AccessKind::Execute;
    let mut out = Vec::new();
    if execute
        && target.range.start() == target.range.end()
        && target.space == AccessSpace::Architectural(target.cpu.space)
        && let Ok(pc) = u32::try_from(*target.range.start())
    {
        if target.condition.is_none() {
            out.push(RuleSelector::Instruction { pc });
        }
        out.push(RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options: options.clone(),
        });
    }
    let phases: &[AccessPhase] = if execute {
        &[AccessPhase::Post, AccessPhase::Pre]
    } else {
        &[AccessPhase::Post]
    };
    if probe.supports_conditional_access(target.cpu.source) {
        for &phase in phases {
            out.push(RuleSelector::ConditionalAccess {
                access: AccessFilter {
                    space: target.space,
                    addresses: target.range.clone(),
                    kind: target.kind,
                    lanes: 0,
                    phase,
                    value: target.value,
                    status: None,
                },
                options: options.clone(),
            });
        }
    }
    if target.condition.is_some() {
        return out;
    }
    if target.space == AccessSpace::Architectural(GBA_ARM_BUS)
        && let (Ok(start), Ok(end)) = (
            u32::try_from(*target.range.start()),
            u32::try_from(*target.range.end()),
        )
        && let Ok(value) = target.value.map(u32::try_from).transpose()
    {
        out.push(RuleSelector::GbaWatch(GbaWatch {
            addresses: start..=end,
            kind: target.kind,
            width: None,
            value,
        }));
    }
    // Widest mask first, so a system with a wide bus never gets a rule that
    // sees only some of its lanes.
    let mut lanes: Vec<u8> = if execute {
        vec![0, 1]
    } else {
        vec![0xff, 0x0f, 3, 1, 0]
    };
    if !execute && let Some((_, mask)) = probe.ram_write_watch(target.cpu.source) {
        lanes.insert(0, mask);
    }
    for &phase in phases {
        for &lanes in &lanes {
            out.push(RuleSelector::Access {
                space: target.space,
                addresses: target.range.clone(),
                kind: target.kind,
                lanes,
                phase,
                value: target.value,
                status: None,
                action: RuleAction::Stop,
            });
        }
    }
    out
}

fn install(probe: &mut dyn Probe, target: &Target) -> Result<RuleId> {
    let mut last = DebugError::Unsupported;
    for selector in candidates(probe, target) {
        match probe.set_rule(Rule {
            source: target.cpu.source,
            selector,
        }) {
            Ok(id) => return Ok(id),
            // The shape does not fit. Another one may.
            Err(error @ (DebugError::Unsupported | DebugError::InvalidTarget)) => {
                if last == DebugError::Unsupported {
                    last = error;
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    let what = match (target.kind, target.condition.is_some()) {
        (_, true) => "conditions there",
        (AccessKind::Execute, false) => "an execution breakpoint there",
        (AccessKind::Read, false) => "a read watch there",
        (AccessKind::Write, false) => "a write watch there",
    };
    Err(ToolError(format!(
        "The {} debugger does not accept {what}. {}",
        target.cpu.name,
        ToolError::from(last)
    )))
}

fn parse_access(text: &str) -> Result<Vec<AccessKind>> {
    Ok(match text {
        "read" | "r" => vec![AccessKind::Read],
        "write" | "w" => vec![AccessKind::Write],
        "access" | "readwrite" | "rw" => vec![AccessKind::Read, AccessKind::Write],
        "exec" | "execute" | "x" => vec![AccessKind::Execute],
        _ => {
            return Err(ToolError(format!(
                "`access` must be read, write, access or exec, not `{text}`."
            )));
        }
    })
}

struct Defaults {
    group: Group,
    stop: bool,
    log: bool,
}

#[allow(clippy::too_many_lines)] // Checks one request, then installs it.
fn create(server: &mut Server, args: &Args, defaults: &Defaults) -> Result<Output> {
    let access = if let Some(text) = args.text("access") {
        if args.has("on_read") || args.has("on_write") {
            return Err(ToolError::new(
                "Give either `access`, or `on_read` and `on_write`.",
            ));
        }
        parse_access(text)?
    } else if defaults.group == Group::Break {
        vec![AccessKind::Execute]
    } else {
        // Naming one of the two flags means only that one.
        let mut kinds = Vec::new();
        if args.flag("on_read", false) {
            kinds.push(AccessKind::Read);
        }
        if args.flag("on_write", !args.flag("on_read", false)) {
            kinds.push(AccessKind::Write);
        }
        if kinds.is_empty() {
            return Err(ToolError::new(
                "The watchpoint would see nothing. Set `on_read` or `on_write`.",
            ));
        }
        kinds
    };
    if args.has("address_end") && args.has("length") {
        return Err(ToolError::new("Give either `address_end` or `length`."));
    }
    let want_cpu = args.text("cpu").map(str::to_owned);
    let want_memory = args.text("memory").map(str::to_owned);
    let address = args
        .address("address")
        .ok_or_else(|| ToolError::new("`address` is required."))?;
    let address_end = args.address("address_end");
    let length = args.count("length", 1, u64::from(u32::MAX))?;
    let value = args.int("value");
    let condition = args.text("condition").map(str::to_owned);
    let stop = args.flag("break", defaults.stop);
    let log = args.flag("log", defaults.log);
    let kinds = access.clone();
    if condition
        .as_deref()
        .is_some_and(|text| text.contains("sym:"))
    {
        return Err(ToolError::new(
            "Breakpoint conditions cannot guard scoped symbols.",
        ));
    }
    let shared_condition = condition.clone();
    let handle = server.next_handle(match defaults.group {
        Group::Break => "bp",
        Group::Watch => "wp",
    });
    let session = server.session()?;
    let prefix = session.memory_prefix();
    let (cpu, start, end, rules, note) = session.probe(move |probe| {
        let mut cpu = catalog::find_cpu(probe, want_cpu.as_deref())?;
        let mut space = catalog::bus(probe, &cpu)?;
        if let Some(memory) = want_memory {
            let found = catalog::find_space(probe, &prefix, &memory)?;
            if let Some(owner) = &found.cpu {
                cpu = catalog::find_cpu(probe, Some(owner))?;
            }
            space = found;
        }
        let start = catalog::resolve_in(probe, &space, &address)?;
        let end = match &address_end {
            Some(end) => catalog::resolve_in(probe, &space, end)?,
            None => start
                .checked_add(length - 1)
                .ok_or_else(|| ToolError::new("The range is too long."))?,
        };
        if end < start {
            return Err(ToolError::new("`address_end` is below `address`."));
        }
        let note = kinds
            .contains(&AccessKind::Read)
            .then(|| {
                probe
                    .md_ext()
                    .and_then(|md| md.md_read_watch_note(cpu.source))
            })
            .flatten();
        let mut rules = Vec::new();
        for kind in kinds {
            let target = Target {
                cpu: cpu.clone(),
                space: AccessSpace::Architectural(space.id),
                range: start..=end,
                kind,
                value,
                condition: shared_condition.clone(),
            };
            match install(probe, &target) {
                Ok(id) => rules.push(id),
                Err(error) => {
                    for id in rules {
                        let _ = probe.clear_rule(id);
                    }
                    return Err(error);
                }
            }
        }
        Ok((cpu, start, end, rules, note))
    })?;
    let point = Point {
        handle,
        group: defaults.group,
        name: args.text("name").map(str::to_owned),
        cpu,
        start,
        end,
        access,
        value,
        condition,
        rules,
        stop,
        skip: args.int("break_after_hits").unwrap_or(0),
        log,
        hits: 0,
        faults_reported: 0,
    };
    let mut description = point.describe();
    if let Some(note) = note {
        description["note"] = json!(note);
    }
    session.points.push(point);
    Ok(description.into())
}

pub(crate) fn create_break(server: &mut Server, args: &Args) -> Result<Output> {
    create(
        server,
        args,
        &Defaults {
            group: Group::Break,
            stop: true,
            log: false,
        },
    )
}

pub(crate) fn create_watchpoint(server: &mut Server, args: &Args) -> Result<Output> {
    create(
        server,
        args,
        &Defaults {
            group: Group::Watch,
            stop: true,
            log: true,
        },
    )
}

pub(crate) fn create_watch(server: &mut Server, args: &Args) -> Result<Output> {
    create(
        server,
        args,
        &Defaults {
            group: Group::Watch,
            stop: false,
            log: true,
        },
    )
}

fn list(server: &mut Server, args: &Args, group: Group) -> Result<Vec<Value>> {
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    if session.points.is_empty() {
        return Ok(Vec::new());
    }
    let (cpu, armed, faults) = session.probe(move |probe| {
        let cpu = want
            .map(|want| catalog::find_cpu(probe, Some(&want)))
            .transpose()?;
        let armed: Vec<RuleId> = probe.rules().into_iter().map(|(id, _)| id).collect();
        let faults = condition_faults(probe, &armed);
        Ok((cpu, armed, faults))
    })?;
    Ok(session
        .points
        .iter()
        .filter(|point| point.group == group)
        .filter(|point| cpu.as_ref().is_none_or(|cpu| cpu.id == point.cpu.id))
        .map(|point| {
            let mut value = point.describe();
            let fault = point.rules.iter().find_map(|id| faults.get(id));
            value["armed"] = (point.rules.iter().all(|id| armed.contains(id))
                && fault.is_none_or(|fault| !fault.disabled))
            .into();
            value["condition_error"] = fault.map(ConditionFault::text).into();
            value
        })
        .collect())
}

pub(crate) fn list_breaks(server: &mut Server, args: &Args) -> Result<Output> {
    Ok(json!({"breakpoints": list(server, args, Group::Break)?}).into())
}

pub(crate) fn list_watchpoints(server: &mut Server, args: &Args) -> Result<Output> {
    Ok(json!({"watchpoints": list(server, args, Group::Watch)?}).into())
}

/// Mesen's list carries the logged events too.
pub(crate) fn list_watches(server: &mut Server, args: &Args) -> Result<Output> {
    let watches = list(server, args, Group::Watch)?;
    let session = server.session()?;
    Ok(json!({
        "watches": watches,
        "events": session.events,
        "events_lost": session.events_lost,
    })
    .into())
}

pub(crate) fn clear_events(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let cleared = session.events.len();
    session.events.clear();
    session.events_lost = 0;
    Ok(json!({"cleared": cleared}).into())
}

fn delete(server: &mut Server, args: &Args, group: Group) -> Result<Output> {
    let handle = args.text("handle").unwrap_or_default().to_owned();
    let session = server.session()?;
    let index = session
        .points
        .iter()
        .position(|point| point.handle == handle && point.group == group)
        .ok_or_else(|| ToolError(format!("The handle `{handle}` names nothing here.")))?;
    // Two equal points can share one rule, which stays while either lives.
    let rules: Vec<RuleId> = session.points[index]
        .rules
        .iter()
        .copied()
        .filter(|id| {
            !session
                .points
                .iter()
                .enumerate()
                .any(|(other, point)| other != index && point.rules.contains(id))
        })
        .collect();
    session.probe(move |probe| {
        for id in rules {
            match probe.clear_rule(id) {
                Ok(()) | Err(DebugError::UnknownRule) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    })?;
    session.points.remove(index);
    Ok(json!({"deleted": handle}).into())
}

pub(crate) fn delete_break(server: &mut Server, args: &Args) -> Result<Output> {
    delete(server, args, Group::Break)
}

pub(crate) fn delete_watch(server: &mut Server, args: &Args) -> Result<Output> {
    delete(server, args, Group::Watch)
}
