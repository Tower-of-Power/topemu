// SPDX-License-Identifier: MPL-2.0
//! Stopped Neo Geo debugger logs. Validate the whole request before changing
//! collection. A view never calls a setter, even when the log is disabled.

use serde_json::{Value, json};
use top_host_api::{
    DebugError, NeoBusView, NeoEvent, NeoEventCategory, NeoEventKind, NeoFaultKind, NeoFinding,
    NeoIrqOutcome, NeoMailbox, NeoMailboxKind, NeoMasterWaits, NeoResetCause, NeoSpacingRule,
    NeoWaitCause, NeoWatchdogKind, Probe, ProfileCost, ProfileCpu, SourceId, neo_irq_names,
    observe::{StackBoundary, StackFlow, StackLevel},
};

use crate::{Result, Server, ToolError, args::Args, catalog, ngcd, server::Output};

#[derive(Clone, Copy)]
struct Page {
    from: usize,
    limit: usize,
}

impl Page {
    fn parse(args: &Args) -> Result<Self> {
        Ok(Self {
            from: usize::try_from(args.int("from").unwrap_or(0))
                .map_err(|_| ToolError::new("Log offset is too large."))?,
            limit: usize::try_from(args.count("limit", 16, 64)?).unwrap_or(64),
        })
    }

    // Only project the requested rows, including for the 32K event ring.
    fn rows<T>(self, rows: &[T], project: impl Fn(&T) -> Value) -> Value {
        self.indexed(rows, |_, row| project(row))
    }

    fn indexed<T>(self, rows: &[T], project: impl Fn(usize, &T) -> Value) -> Value {
        let records: Vec<_> = rows
            .iter()
            .enumerate()
            .skip(self.from)
            .take(self.limit)
            .map(|(i, row)| project(i, row))
            .collect();
        let next = self.from.saturating_add(records.len());
        json!({
            "from": self.from, "matched": rows.len(), "next": (next < rows.len()).then_some(next),
            "records": records,
        })
    }
}

fn choice(args: &Args, key: &str, values: &[&'static str]) -> Result<Option<&'static str>> {
    let Some(value) = args.text(key) else {
        return Ok(None);
    };
    values
        .iter()
        .copied()
        .find(|&v| v == value)
        .map(Some)
        .ok_or_else(|| {
            ToolError(format!(
                "Expected {key} to be one of {}.",
                values.join(", ")
            ))
        })
}

#[derive(Clone, Copy)]
enum Log {
    Events,
    Bus,
    Faults,
    Profile,
}

impl Log {
    fn enabled(self, probe: &dyn Probe) -> Result<bool> {
        match self {
            Self::Events => probe.neo_events_tracking(),
            Self::Bus => probe.neo_bus_tracking(),
            Self::Faults => probe.neo_faults_tracking(),
            Self::Profile => probe.md_profiler_enabled(),
        }
        .ok_or_else(|| DebugError::Refused.into())
    }

    fn set(self, probe: &mut dyn Probe, enabled: bool) -> Result<()> {
        match self {
            Self::Events => probe.set_neo_events(enabled),
            Self::Bus => probe.set_neo_bus(enabled),
            Self::Faults => probe.set_neo_faults(enabled),
            Self::Profile => probe.set_md_profiler(enabled),
        }
        .map_err(Into::into)
    }

    fn clear(self, probe: &mut dyn Probe) -> Result<()> {
        if !self.enabled(probe)? {
            return Err(ToolError::new("Cannot clear a disabled collector."));
        }
        match self {
            Self::Events => probe.clear_neo_events(),
            Self::Bus => probe.clear_neo_bus(),
            Self::Faults => probe.clear_neo_faults(),
            Self::Profile => probe.clear_md_profiler(),
        }
        .map_err(Into::into)
    }
}

fn is_cd(probe: &dyn Probe) -> Result<bool> {
    if probe.ngcd_ext().is_some() {
        Ok(true)
    } else if probe.neogeo_ext().is_some() {
        Ok(false)
    } else {
        Err(ToolError::new(
            "An admitted Neo Geo AES, MVS or CD session is required.",
        ))
    }
}

fn capture(
    server: &mut Server,
    args: &Args,
    log: Log,
    read: impl FnOnce(&dyn Probe, Page) -> Result<Value> + Send + 'static,
) -> Result<Value> {
    let action = choice(args, "action", &["view", "enable", "disable", "clear"])?;
    let page = Page::parse(args)?;
    let session = server.session()?;
    let cut = session.machine.cut();
    session.probe(move |probe| {
        // MD implements the same profiler. Check family admission before any setter.
        let cd = is_cd(probe)?;
        match action {
            Some("enable") => log.set(probe, true)?,
            Some("disable") => log.set(probe, false)?,
            Some("clear") => log.clear(probe)?,
            _ => {}
        }
        let enabled = log.enabled(probe)?;
        let mut result = if enabled {
            read(probe, page)?
        } else {
            json!({"epoch": null, "gaps": null})
        };
        result["enabled"] = json!(enabled);
        result["cut"] = json!(cut.edge);
        result["clock_domain"] = json!(format!("{:?}", cut.domain));
        result["cd"] = json!(cd);
        Ok(result)
    })
}

fn category(kind: NeoEventCategory) -> &'static str {
    match kind {
        NeoEventCategory::Lspc => "lspc",
        NeoEventCategory::Palette => "palette",
        NeoEventCategory::Irq => "irq",
        NeoEventCategory::Mailbox => "mailbox",
        NeoEventCategory::Ym => "ym",
        NeoEventCategory::Cd => "cd",
        NeoEventCategory::Dma => "dma",
        NeoEventCategory::Reset => "reset",
    }
}

pub(crate) fn producer(row: &mut Value, origin: Option<top_host_api::NeoGeoProducerPc>) {
    if let Some(origin) = origin {
        row["producer_pc"] = json!(origin.pc);
        if let Some(mapping) = origin.mapping {
            row["producer_context"] = crate::trace::mapping_json(mapping);
        }
    }
}

fn event(e: &NeoEvent) -> Value {
    use NeoEventKind as K;
    let mut row = match e.kind {
        K::LspcWrite { port, value } => json!({"kind":"lspc_write", "port":port, "value":value}),
        K::PaletteWrite {
            offset,
            value,
            lanes,
        } => {
            json!({"kind":"palette_write", "offset":offset, "value":value, "lanes":lanes})
        }
        K::YmWrite { port, value } => json!({"kind":"ym_write", "port":port, "value":value}),
        K::Irq { level, sources } => json!({
            "kind":"irq", "level":level, "sources":sources, "source_names":neo_irq_names(sources),
        }),
        K::IrqAccepted { level, vector } => {
            json!({"kind":"irq_accepted", "level":level, "vector":vector})
        }
        K::CommandPosted { value, nmi } => {
            json!({"kind":"command_posted", "value":value, "nmi":nmi})
        }
        K::CommandRead { value } => json!({"kind":"command_read", "value":value}),
        K::ReplyPosted { value } => json!({"kind":"reply_posted", "value":value}),
        K::ReplyRead { value } => json!({"kind":"reply_read", "value":value}),
        K::Dma {
            target,
            from_decoder,
            words,
            release,
        } => json!({
            "kind":"dma", "target":ngcd::target_name(target), "from_decoder":from_decoder,
            "words":words, "release_edge":release,
        }),
        K::CdSector { lba } => json!({"kind":"cd_sector", "lba":lba}),
        K::Reset { cause } => {
            let cause = match cause {
                NeoResetCause::Watchdog => "watchdog",
                NeoResetCause::Host => "host",
            };
            json!({"kind":"reset", "cause":cause})
        }
    };
    producer(&mut row, e.producer);
    row["seq"] = json!(e.seq);
    row["at"] = json!(e.at.edge);
    row["category"] = json!(category(e.kind.category()));
    row["field"] = json!(e.beam.field);
    row["row"] = json!(e.beam.row);
    row["line"] = json!(e.beam.line);
    row["dot"] = json!(e.beam.dot);
    row
}

pub(crate) fn events(server: &mut Server, args: &Args) -> Result<Output> {
    let stream = choice(args, "stream", &["events", "bus"])?.unwrap_or("events");
    let field = args.int("field");
    let line = args.int("line");
    let mut result = if stream == "bus" {
        if field.is_some() || line.is_some() {
            return Err(ToolError::new(
                "Field and line filters require the events stream.",
            ));
        }
        let filter = choice(
            args,
            "category",
            &["wait", "irq", "mailbox", "watchdog", "dma"],
        )?;
        capture(server, args, Log::Bus, move |probe, page| {
            Ok(bus(&probe.neo_bus_view()?, page, filter))
        })?
    } else {
        let filter = choice(args, "category", &NeoEventCategory::ALL.map(category))?;
        capture(server, args, Log::Events, move |probe, page| {
            let mut view = probe.neo_events_view()?;
            let retained = view.events.len();
            view.events.retain(|e| {
                filter.is_none_or(|f| category(e.kind.category()) == f)
                    && field.is_none_or(|f| e.beam.field == f)
                    && line.is_none_or(|l| u64::from(e.beam.line) == l)
            });
            let mut result = page.rows(&view.events, event);
            result["epoch"] = json!(view.epoch);
            result["gaps"] = json!(view.gaps);
            result["dropped"] = json!(view.dropped);
            result["retained"] = json!(retained);
            result["grid"] = json!(view.profile.map(|p| json!({
                "dots":p.grid.dots(), "lines":p.grid.lines(), "cut_line":p.grid.cut_line(),
                "line_ticks":p.grid.line_ticks(),
            })));
            Ok(result)
        })?
    };
    result["stream"] = json!(stream);
    Ok(result.into())
}

fn mailbox(m: &NeoMailbox) -> Value {
    use NeoMailboxKind as K;
    let mut row = match m.kind {
        K::CommandPosted {
            value,
            nmi,
            dropped,
        } => {
            json!({"kind":"command_posted", "value":value, "nmi":nmi, "dropped":dropped})
        }
        K::CommandRead { value, delay_ticks } => {
            json!({"kind":"command_read", "value":value, "delay_ticks":delay_ticks})
        }
        K::ReplyPosted { value, dropped } => {
            json!({"kind":"reply_posted", "value":value, "dropped":dropped})
        }
        K::ReplyRead { value, delay_ticks } => {
            json!({"kind":"reply_read", "value":value, "delay_ticks":delay_ticks})
        }
        K::NmiGate { enabled } => json!({"kind":"nmi_gate", "enabled":enabled}),
    };
    producer(&mut row, m.producer);
    row["seq"] = json!(m.seq);
    row["at"] = json!(m.at.edge);
    row
}

fn cpu_id(source: SourceId) -> Option<&'static str> {
    match source {
        top_session::NEO_M68K => Some("m68k"),
        top_session::NEO_Z80 => Some("z80"),
        _ => None,
    }
}

fn waits(w: NeoMasterWaits) -> Value {
    json!({"waits":w.waits, "dma_hold_ticks":w.dma_hold_ticks, "sound_bus_hold_ticks":w.sound_bus_hold_ticks})
}

fn bus_summary(view: &NeoBusView) -> Value {
    let t = view.totals;
    let d = t.dma;
    let s = &view.snapshot;
    json!({
        "epoch":view.epoch, "gaps":view.gaps,
        "capabilities":view.profile.map(|p| json!({
            "dma_hold":p.dma_hold, "sound_bus_request":p.sound_bus_request,
            "watchdog_period_ticks":p.watchdog_period_ticks,
        })),
        "totals":{
            "m68k":waits(t.m68k), "z80":waits(t.z80),
            "irqs_asserted":t.irqs_asserted, "irqs_accepted":t.irqs_accepted,
            "irqs_withdrawn":t.irqs_withdrawn, "irqs_preempted":t.irqs_preempted,
            "irq_accepts_unmatched":t.irq_accepts_unmatched, "nmis_raised":t.nmis_raised,
            "commands_posted":t.commands_posted, "commands_read":t.commands_read,
            "commands_dropped":t.commands_dropped, "command_polls":t.command_polls,
            "replies_posted":t.replies_posted, "replies_read":t.replies_read,
            "replies_dropped":t.replies_dropped, "reply_polls":t.reply_polls,
            "watchdog_kicks":t.watchdog_kicks, "watchdog_resets":t.watchdog_resets,
            "host_resets":t.host_resets, "longest_kick_gap_ticks":t.longest_kick_gap_ticks,
            "dma":{
                "transfers":d.transfers, "rejected":d.rejected, "from_decoder":d.from_decoder,
                "stored_words":d.stored_words, "hold_ticks":d.hold_ticks,
                "longest_hold_ticks":d.longest_hold_ticks, "parked_ticks":d.parked_ticks,
                "contended":d.contended, "sectors_buffered":d.sectors_buffered,
                "unattributed":d.unattributed,
            },
        },
        "snapshot":{
            "pending_irq":s.pending_irq.map(|i| json!({
                "level":i.level, "sources":i.sources, "source_names":neo_irq_names(i.sources),
                "asserted_at":i.asserted_at.edge,
            })),
            "sound_bus_held":s.sound_bus_held, "sound_bus_held_since":s.sound_bus_held_since.map(|t| t.edge),
            "unread_command":s.unread_command.map(|(v,t)| json!({"value":v, "at":t.edge})),
            "unread_reply":s.unread_reply.map(|(v,t)| json!({"value":v, "at":t.edge})),
            "nmi_enabled":s.nmi_enabled, "watchdog_armed":s.watchdog_armed,
            "last_kick":s.last_kick.map(|t| t.edge), "dma_hold_until":s.dma_hold_until.map(|t| t.edge),
        },
    })
}

// Sequence numbers and eviction counts are local to each bus ring.
fn bus(view: &NeoBusView, page: Page, filter: Option<&str>) -> Value {
    let mut result = bus_summary(view);
    let include = |name| filter.is_none_or(|f| f == name);
    if include("wait") {
        result["wait"] = page.rows(&view.waits, |w| {
            let cause = match w.cause {
                NeoWaitCause::DmaHold => "dma_hold",
                NeoWaitCause::SoundBusHold => "sound_bus_hold",
            };
            json!({
                "seq":w.seq, "at":w.at.edge, "source":w.source.0, "cpu":cpu_id(w.source), "cause":cause,
                "wait_ticks":w.wait_ticks, "request_edge":w.request_edge, "grant_edge":w.grant_edge,
            })
        });
        result["wait"]["dropped"] = json!(view.dropped_waits);
    }
    if include("irq") {
        result["irq"] = page.rows(&view.irqs, |i| {
            let outcome = match i.outcome {
                NeoIrqOutcome::Accepted => "accepted",
                NeoIrqOutcome::Withdrawn => "withdrawn",
                NeoIrqOutcome::Preempted => "preempted",
            };
            json!({
                "seq":i.seq, "level":i.level, "sources":i.sources, "source_names":neo_irq_names(i.sources),
                "vector":i.vector,
                "asserted_at":i.asserted_at.edge, "ended_at":i.ended_at.edge,
                "latency_ticks":i.latency_ticks, "outcome":outcome,
            })
        });
        result["irq"]["dropped"] = json!(view.dropped_irqs);
    }
    if include("mailbox") {
        result["mailbox"] = page.rows(&view.mailbox, mailbox);
        result["mailbox"]["dropped"] = json!(view.dropped_mailbox);
    }
    if include("watchdog") {
        result["watchdog"] = page.rows(&view.watchdog, |w| {
            let (kind, gap) = match w.kind {
                NeoWatchdogKind::Kick { gap_ticks } => ("kick", gap_ticks),
                NeoWatchdogKind::Armed => ("armed", None),
                NeoWatchdogKind::Disarmed => ("disarmed", None),
                NeoWatchdogKind::Reset => ("reset", None),
            };
            let mut row = json!({"seq":w.seq, "at":w.at.edge, "kind":kind, "gap_ticks":gap});
            producer(&mut row, w.producer);
            row
        });
        result["watchdog"]["dropped"] = json!(view.dropped_watchdog);
    }
    if include("dma") {
        result["dma"] = page.rows(&view.dma, ngcd::record);
        result["dma"]["dropped"] = json!(view.dropped_dma);
    }
    result
}

fn finding(f: &NeoFinding) -> Value {
    let rule = f.rule.map(|rule| match rule {
        NeoSpacingRule::AddressToRead => "address_to_read",
        NeoSpacingRule::DataToCrossingAddress => "data_to_crossing_address",
        NeoSpacingRule::DataToNext => "data_to_next",
    });
    json!({
        "kind":f.kind.id(), "first":f.first.edge, "last":f.last.edge, "count":f.count,
        "source":f.source.map(|s| s.0), "cpu":f.source.and_then(cpu_id),
        "pc":f.pc, "line":f.line, "rule":rule,
        "measured":f.measured, "bound":f.bound, "worst":f.worst,
    })
}

pub(crate) fn faults(server: &mut Server, args: &Args) -> Result<Output> {
    let filter = choice(args, "kind", &NeoFaultKind::ALL.map(NeoFaultKind::id))?;
    let mut result = capture(server, args, Log::Faults, move |probe, page| {
        let mut view = probe.neo_faults_view()?;
        view.found
            .retain(|f| filter.is_none_or(|id| id == f.kind.id()));
        let mut result = page.rows(&view.found, finding);
        result["epoch"] = json!(view.epoch);
        result["gaps"] = json!(view.gaps);
        Ok(result)
    })?;
    result["detectors"] = json!(NeoFaultKind::ALL.map(|k| json!({
        "kind":k.id(), "title":k.title(), "evidence":k.evidence(),
    })));
    Ok(result.into())
}

fn cost(c: ProfileCost) -> Value {
    json!({"executions":c.executions, "ticks":c.ticks})
}

fn cpu_profile(cpu: &ProfileCpu, table: &str, page: Page) -> Value {
    let qualify = |mut row: Value, address: top_host_api::ProfileAddress| {
        row["pc"] = json!(address.pc);
        row["bank"] = json!(address.bank);
        crate::trace::annotate(&mut row, address.context, &cpu.contexts);
        row
    };
    let mut result = match table {
        "functions" => page.rows(&cpu.functions, |f| {
            qualify(
                json!({
                    "symbol":f.symbol, "entries":f.entries,
                    "self_cost":cost(f.self_cost), "inclusive_cost":cost(f.inclusive_cost),
                    "approximate_self":cost(f.approximate_self),
                    "approximate_inclusive":cost(f.approximate_inclusive),
                }),
                f.entry,
            )
        }),
        "calls" => {
            let inclusive = cpu.calls.inclusive();
            page.indexed(&cpu.calls.nodes, |i, node| {
                qualify(
                    json!({
                        "index":i, "parent":node.parent,
                        "symbol":node.symbol, "entries":node.entries, "self_cost":cost(node.self_cost),
                        "inclusive_cost":cost(inclusive[i]),
                    }),
                    node.entry,
                )
            })
        }
        _ => page.rows(&cpu.pcs, |row| {
            qualify(json!({"cost":cost(row.cost)}), row.address)
        }),
    };
    if cpu.contexts.dropped() != 0 {
        result["contexts_dropped"] = cpu.contexts.dropped().to_string().into();
    }
    result["total"] = cost(cpu.total);
    result["resets"] = json!(cpu.resets);
    let loss = &cpu.loss;
    result["loss"] = json!({
        "omitted_pcs":cost(loss.omitted_pcs), "omitted_calls":cost(cpu.calls.omitted),
        "omitted_function_self":cost(loss.omitted_function_self),
        "omitted_function_inclusive":cost(loss.omitted_function_inclusive),
        "omitted_function_entries":loss.omitted_function_entries,
        "dropped_events":loss.dropped_events, "dropped_ticks":loss.dropped_ticks,
        "unpaired_boundaries":loss.unpaired_boundaries, "abandoned_starts":loss.abandoned_starts,
        "stack_discontinuities":loss.stack_discontinuities, "stack_overflows":loss.stack_overflows,
    });
    result
}

fn profile_page(
    view: &top_host_api::MdProfilerView,
    cpu: Option<&str>,
    table: &str,
    page: Page,
) -> Value {
    let mut result = json!({
        "epoch":view.epoch, "gaps":view.gaps, "through":view.through.map(|t| t.edge),
    });
    for (name, data) in [("m68k", &view.m68k), ("z80", &view.z80)] {
        if cpu.is_none_or(|id| id == name) {
            result[name] = cpu_profile(data, table, page);
            if !data.contexts.rows().is_empty() || data.contexts.dropped() != 0 {
                result["address_qualification"] = json!("per_row");
            }
        }
    }
    result
}

pub(crate) fn profile(server: &mut Server, args: &Args) -> Result<Output> {
    let cpu = choice(args, "cpu", &["m68k", "z80"])?;
    let table = choice(args, "table", &["pcs", "functions", "calls"])?.unwrap_or("pcs");
    let mut result = capture(server, args, Log::Profile, move |probe, page| {
        let view = probe.md_profiler_view()?;
        Ok(profile_page(&view, cpu, table, page))
    })?;
    result["table"] = json!(table);
    if result.get("address_qualification").is_none() {
        result["address_qualification"] = json!("logical_only");
    }
    Ok(result.into())
}

fn level(l: StackLevel) -> Value {
    json!({"sp":l.sp, "supervisor":l.supervisor})
}

fn transfer((boundary, bank): &(StackBoundary, u16)) -> Value {
    let mut row = match boundary.flow {
        StackFlow::Ordinary => json!({"kind":"ordinary"}),
        StackFlow::Call { return_pc, caller } => {
            json!({"kind":"call", "return_pc":return_pc, "caller":level(caller)})
        }
        StackFlow::Return { popped } => json!({"kind":"return", "popped":level(popped)}),
        StackFlow::Exception {
            vector,
            return_pc,
            caller,
        } => {
            json!({"kind":"exception", "vector":vector, "return_pc":return_pc, "caller":level(caller)})
        }
        StackFlow::Interrupt => json!({"kind":"interrupt"}),
    };
    row["at"] = json!(boundary.at);
    row["pc"] = json!(boundary.pc);
    row["level"] = level(boundary.level);
    row["raw_bank"] = json!(bank);
    row["interrupt_frame"] = json!(
        boundary
            .interrupt_frame
            .map(|(pc, caller)| { json!({"return_pc":pc, "caller":level(caller)}) })
    );
    row
}

pub(crate) fn call_history(server: &mut Server, args: &Args) -> Result<Output> {
    let page = Page::parse(args)?;
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    let cut = session.machine.cut();
    let result = session.probe(move |probe| {
        let anchored = if let Some(cd) = probe.ngcd_ext() {
            cd.call_history_anchored()?
        } else if let Some(cart) = probe.neogeo_ext() {
            cart.call_history_anchored()?
        } else {
            return Err(ToolError::new(
                "An admitted Neo Geo AES, MVS or CD session is required.",
            ));
        };
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let history = probe
            .call_history(cpu.source)
            .ok_or(DebugError::Unavailable)?;
        let mut result = page.rows(&history.events, |entry| {
            let mut row = transfer(entry);
            if let Some(lookup) = probe
                .neogeo_ext()
                .and_then(|cart| cart.neogeo_transfer(cpu.source, entry.0.at).ok().flatten())
            {
                producer(&mut row, lookup.producer);
                if let Some(mapping) = lookup.destination {
                    row["context"] = crate::trace::mapping_json(mapping);
                }
            }
            row
        });
        result["cpu"] = json!(cpu.id);
        result["cut"] = json!(cut.edge);
        result["clock_domain"] = json!(format!("{:?}", cut.domain));
        result["anchored"] = json!(anchored);
        result["approximate"] = json!(history.approximate);
        result["dropped"] = Value::Null;
        if !anchored {
            result["note"] = json!("No observed run anchors the journal at this cut.");
        }
        Ok(result)
    })?;
    Ok(result.into())
}

#[test]
fn profile_pages_resolve_equal_pcs_with_each_cpu_dictionary() {
    use top_host_api::{
        AddressSpace, MdProfilerView, ProfileCallNode, ProfileFunction, ProfilePc,
        evidence::{
            ContinuitySegment, EvidencePlane, EvidenceView, InstructionMapping, OccurrenceId,
            PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor, StoreId,
        },
    };

    let mut view = MdProfilerView::default();
    let store = StoreId(1);
    for (index, cpu) in [(1, &mut view.m68k), (2, &mut view.z80)] {
        let producer = ProducerId(index);
        let producers = [ProducerDescriptor {
            id: producer,
            name: "test",
            source: None,
            kind: ProducerKind::Cpu { isa: "test" },
            space: AddressSpace(1),
            unit: std::num::NonZeroU8::MIN,
        }];
        let stores = [StoreDescriptor {
            id: store,
            name: "code",
            byte_len: 256,
        }];
        let planes = [EvidencePlane { producer, store }];
        let scope = EvidenceView::new(&producers, &stores, &planes, &[], 0)
            .unwrap()
            .location_scope(
                producer,
                0,
                PhysicalSpan {
                    store,
                    start: 0,
                    end: 256,
                },
                OccurrenceId {
                    segment: ContinuitySegment(1),
                    ordinal: 1,
                },
            )
            .unwrap();
        let mapping = |slot| InstructionMapping {
            scope,
            slot: Some(slot),
            bank: Some(0x1_0001),
        };
        let _ = cpu.contexts.project_mapping(256, mapping(0));
        for slot in [0, u64::MAX] {
            let entry = cpu.contexts.project_mapping(42, mapping(slot));
            let cost = ProfileCost {
                executions: 1,
                ticks: 3,
            };
            cpu.pcs.push(ProfilePc {
                address: entry,
                cost,
            });
            cpu.functions.push(ProfileFunction {
                entry,
                symbol: None,
                entries: 1,
                self_cost: cost,
                inclusive_cost: cost,
                approximate_self: ProfileCost::default(),
                approximate_inclusive: ProfileCost::default(),
            });
            cpu.calls.nodes.push(ProfileCallNode {
                parent: None,
                entry,
                symbol: None,
                entries: 1,
                self_cost: cost,
            });
        }
    }
    for table in ["pcs", "functions", "calls"] {
        let result = profile_page(&view, None, table, Page { from: 1, limit: 1 });
        assert_eq!(result["address_qualification"], "per_row");
        for (name, producer) in [("m68k", 1), ("z80", 2)] {
            assert_eq!(result[name]["contexts_dropped"], "1");
            let row = &result[name]["records"][0];
            assert_eq!(row["pc"], 42);
            assert!(row["bank"].is_null());
            assert_eq!(row["context_id"], 1);
            assert_eq!(row["context"]["producer"], producer);
            assert_eq!(row["context"]["slot"], u64::MAX.to_string());
            assert_eq!(row["context"]["bank"], "65537");
        }
    }
}
