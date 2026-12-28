// SPDX-License-Identifier: MPL-2.0
//! Compare two owned log snapshots. No live memory reads or disassembly:
//! the current mapping may differ from the one at fetch.

use serde_json::{Value, json};
use top_host_api::{SourceId, TraceEntry, TraceLogView};
use top_probe::trace::diff::{Gap, anchored, elapsed};

use super::{annotate, mask, trace_registers};
use crate::{
    Result, Server, ToolError,
    args::Args,
    catalog,
    compare::pair_handles,
    inspect::hex,
    server::{Output, Session},
};

struct Snapshot {
    log: TraceLogView,
    source: SourceId,
    start: u64,
    epoch: Option<u64>,
    meta: Value,
}

impl Snapshot {
    fn read(session: &mut Session, args: &Args, side: &str) -> Result<Self> {
        let want = args.text(&format!("cpu_{side}")).unwrap().to_owned();
        let start = args.int(&format!("seq_{side}")).unwrap();
        let epoch = args.int(&format!("epoch_{side}"));
        let (cpu, log) = session.probe(move |probe| {
            let cpu = catalog::find_cpu(probe, Some(&want))?;
            let log = probe.trace_log()?;
            if let Some(config) = log.config
                && !config.cpus.contains(mask(probe, Some(&want))?)
            {
                return Err(ToolError(format!("Trace logging excludes {}.", cpu.id)));
            }
            Ok((cpu, log))
        })?;
        let meta = json!({
            "session": session.handle, "system": session.info.system, "cpu": cpu.id,
            "seq": start, "epoch": log.epoch, "dropped": log.dropped,
            "total_recorded": log.total_recorded, "retained": log.entries.len(),
            "oldest_seq": log.entries.first().map(|row| row.seq),
            "newest_seq": log.entries.last().map(|row| row.seq),
        });
        Ok(Self {
            log,
            source: cpu.source,
            start,
            epoch,
            meta,
        })
    }

    fn stream<'a>(&'a mut self, mappings: Option<&'a Value>) -> Option<Stream<'a>> {
        match anchored(&self.log, self.source, self.start, self.epoch) {
            Ok(rows) => {
                self.meta["selected"] = rows.len().into();
                Some(Stream {
                    rows,
                    mappings,
                    contexts: &self.log.contexts,
                })
            }
            Err(gap) => {
                self.meta["gap"] = match gap {
                    Gap::Disabled => "disabled",
                    Gap::EpochChanged => "epoch_changed",
                    Gap::StartUnavailable => "start_unavailable",
                    Gap::WrongCpu => "wrong_cpu",
                    Gap::Discontinuous => "discontinuous",
                }
                .into();
                None
            }
        }
    }
}

struct Stream<'a> {
    rows: Vec<&'a TraceEntry>,
    contexts: &'a top_host_api::evidence::ContextDictionary,
    mappings: Option<&'a Value>,
}

impl Stream<'_> {
    fn mapping(&self, index: usize) -> Option<&str> {
        self.mappings?
            .get(self.rows[index].seq.to_string())?
            .as_str()
    }

    fn ticks(&self, index: usize) -> Option<u64> {
        elapsed(self.rows[0], self.rows[index])
    }

    fn describe(&self, index: usize) -> Option<Value> {
        let row = self.rows.get(index)?;
        let mut value = json!({
            "seq": row.seq, "pc": row.pc, "bank": row.bank, "mapping": self.mapping(index),
            "opcode": hex(row.instruction_bytes()), "registers": row.registers.map(trace_registers),
            "clock_domain": format!("{:?}", row.cut.domain), "tick": row.cut.edge,
            "elapsed_ticks": self.ticks(index),
        });
        annotate(&mut value, row.context, self.contexts);
        Some(value)
    }
}

#[derive(Default)]
struct Fields {
    different: Vec<String>,
    missing: Vec<String>,
}

impl Fields {
    fn check<T: PartialEq>(&mut self, field: &str, a: Option<T>, b: Option<T>) {
        match (a, b) {
            (Some(x), Some(y)) if x == y => {}
            (Some(_), Some(_)) => self.different.push(field.into()),
            _ => self.missing.push(field.into()),
        }
    }

    fn registers(&mut self, names: &[String], a: &TraceEntry, b: &TraceEntry) {
        if names.is_empty() {
            return;
        }
        let left = a.registers.map(trace_registers).unwrap_or_default();
        let right = b.registers.map(trace_registers).unwrap_or_default();
        if names[0] == "*" {
            let mut found = false;
            if let Some(map) = left.as_object() {
                for (name, value) in map {
                    if let Some(other) = right.get(name) {
                        found = true;
                        if other != value {
                            self.different.push(format!("registers.{name}"));
                        }
                    }
                }
            }
            if !found {
                self.missing.push("registers".into());
            }
        } else {
            for name in names {
                self.check(
                    &format!("registers.{name}"),
                    left.get(name),
                    right.get(name),
                );
            }
        }
    }
}

struct Options {
    before: usize,
    after: usize,
    registers: Vec<String>,
    ticks: bool,
    compatible: bool,
}

impl Options {
    fn read(server: &Server, args: &Args, a: &str, b: &str) -> Result<Self> {
        let window = |name| {
            usize::try_from(args.int(name).unwrap_or(3))
                .ok()
                .filter(|&n| n <= 16)
                .ok_or_else(|| ToolError(format!("`{name}` must be from 0 to 16.")))
        };
        let registers: Vec<_> = args
            .any("registers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect();
        if registers.len() > 32
            || registers.iter().any(|name| {
                name.is_empty() || name.len() > 32 || (name == "*" && registers.len() != 1)
            })
        {
            return Err(ToolError::new(
                "Use up to 32 register names of 1–32 bytes or '*' alone.",
            ));
        }
        for key in ["mapping_a", "mapping_b"] {
            if let Some(map) = args.any(key).and_then(Value::as_object) {
                for (seq, id) in map {
                    if !seq.parse::<u64>().is_ok_and(|n| n.to_string() == *seq)
                        || !id.as_str().is_some_and(|id| (1..=256).contains(&id.len()))
                    {
                        return Err(ToolError::new(
                            "Use decimal sequence keys and mapping ids of 1–256 bytes.",
                        ));
                    }
                }
            }
        }
        // Some unrelated systems share a legacy wire domain. Require the
        // same board and video profile as well as matching per-entry tags.
        let rate = |s: &Session| s.machine.av_info().map(|av| (av.fps_num, av.fps_den));
        let left = &server.sessions[a];
        let right = &server.sessions[b];
        let ticks = args.flag("ticks", false);
        let compatible = ticks
            && left.info.system == right.info.system
            && rate(left)
                .is_some_and(|(num, den)| num > 0 && den > 0 && rate(right) == Some((num, den)));
        Ok(Self {
            before: window("before")?,
            after: window("after")?,
            registers,
            ticks,
            compatible,
        })
    }

    fn fields(&self, a: &Stream, b: &Stream, i: usize) -> Fields {
        let (left, right) = (a.rows[i], b.rows[i]);
        let mut fields = Fields::default();
        if left.pc != right.pc {
            fields.different.push("pc".into());
        }
        if left.bank.is_some() || right.bank.is_some() {
            fields.check("bank", left.bank, right.bank);
        }
        if left.context.is_some() || right.context.is_some() {
            fields.check(
                "context",
                left.context.and_then(|id| a.contexts.get(id)),
                right.context.and_then(|id| b.contexts.get(id)),
            );
        }
        let (ma, mb) = (a.mapping(i), b.mapping(i));
        if ma.is_some() || mb.is_some() {
            fields.check("mapping", ma, mb);
        }
        fields.check(
            "opcode",
            (left.len > 0).then(|| left.instruction_bytes()),
            (right.len > 0).then(|| right.instruction_bytes()),
        );
        fields.registers(&self.registers, left, right);
        if self.ticks {
            if self.compatible && left.cut.domain == right.cut.domain {
                fields.check("elapsed_ticks", a.ticks(i), b.ticks(i));
            } else {
                fields.missing.push("elapsed_ticks".into());
            }
        }
        fields
    }

    fn compare(&self, a: &Stream, b: &Stream) -> Value {
        let paired = a.rows.len().min(b.rows.len());
        let longest = a.rows.len().max(b.rows.len());
        let pair = |i: usize| json!({"offset": i, "a": a.describe(i), "b": b.describe(i)});
        let mut prefix = 0;
        let mut fields = Fields::default();
        while prefix < paired {
            fields = self.fields(a, b, prefix);
            if !fields.different.is_empty() || !fields.missing.is_empty() {
                break;
            }
            prefix += 1;
        }
        let status = if !fields.different.is_empty() {
            "mismatch"
        } else if !fields.missing.is_empty() {
            "missing_fields"
        } else if paired != longest {
            "unequal_tail"
        } else {
            "equal_retained"
        };
        let before: Vec<_> = (prefix.saturating_sub(self.before)..prefix)
            .map(pair)
            .collect();
        let after: Vec<_> = (prefix + 1..longest.min(prefix + 1 + self.after))
            .map(pair)
            .collect();
        json!({
            "status": status, "equal_prefix": prefix,
            "tail": {"a": a.rows.len() - paired, "b": b.rows.len() - paired},
            "different_fields": fields.different, "missing_fields": fields.missing,
            "before": before, "first": (prefix < longest).then(|| pair(prefix)), "after": after,
        })
    }
}

pub(crate) fn diff(server: &mut Server, args: &Args) -> Result<Output> {
    let (a, b) = pair_handles(server, args)?;
    let options = Options::read(server, args, &a, &b)?;
    let mut left = Snapshot::read(server.session_mut(&a)?, args, "a")?;
    let mut right = Snapshot::read(server.session_mut(&b)?, args, "b")?;
    let mut result = match (
        left.stream(args.any("mapping_a")),
        right.stream(args.any("mapping_b")),
    ) {
        (Some(x), Some(y)) => options.compare(&x, &y),
        _ => json!({"status": "inconclusive_gap", "equal_prefix": null}),
    };
    result["a"] = left.meta;
    result["b"] = right.meta;
    Ok(result.into())
}
