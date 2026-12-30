// SPDX-License-Identifier: MPL-2.0
//! Instruction traces, and Mesen's `trace.start`/`trace.stop` time window.

mod diff;
pub(crate) use diff::diff;

use serde_json::{Value, json};
use top_host_api::{
    DEFAULT_TRACE_CAPACITY, MAX_TRACE_CAPACITY, Probe, TraceConfig, TraceCpuMask, TraceEntry,
    TraceRegisters,
    evidence::{ContextDictionary, ContextId, InstructionMapping},
};
use top_probe::{
    listing::{self, Cpu as Decoder},
    mos6502,
};

use crate::{
    Result, Server, ToolError,
    args::Args,
    catalog::{self, Cpu},
    inspect::{hex, label, split},
    server::Output,
};

/// The probe's selection bit for one processor, or for all of them.
pub(crate) fn mask(probe: &dyn Probe, want: Option<&str>) -> Result<TraceCpuMask> {
    let supported = probe.trace_cpus();
    if supported.is_empty() {
        return Err(ToolError::new(
            "This system's debugger has no trace or code/data logger.",
        ));
    }
    let Some(want) = want else {
        return Ok(supported);
    };
    let cpu = catalog::find_cpu(probe, Some(want))?;
    let choices = probe.trace_cpu_choices();
    choices
        .iter()
        .find(|(_, name)| *name == cpu.name)
        // The lone choice is that processor, whatever the probe calls it.
        .or_else(|| {
            choices
                .first()
                .filter(|_| choices.len() == 1 && probe.cpus().len() == 1)
        })
        .map(|(mask, _)| *mask)
        .ok_or_else(|| {
            ToolError(format!(
                "The {} cannot be traced. Traced here: {}.",
                cpu.name,
                choices
                    .iter()
                    .map(|(_, name)| *name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

pub(crate) fn enable(server: &mut Server, args: &Args) -> Result<Output> {
    let capacity = args.count(
        "length",
        DEFAULT_TRACE_CAPACITY as u64,
        MAX_TRACE_CAPACITY as u64,
    )?;
    let capacity = usize::try_from(capacity).unwrap_or(MAX_TRACE_CAPACITY);
    let capture_registers = args.flag("registers", false);
    let want = args.text("cpu").map(str::to_owned);
    server.session()?.probe(move |probe| {
        let cpus = mask(probe, want.as_deref())?;
        Ok(probe.set_trace_logging(Some(TraceConfig {
            capacity,
            cpus,
            capture_registers,
        }))?)
    })?;
    Ok(json!({"enabled": true, "length": capacity}).into())
}

pub(crate) fn disable(server: &mut Server, _: &Args) -> Result<Output> {
    server
        .session()?
        .probe(|probe| Ok(probe.set_trace_logging(None)?))?;
    Ok(json!({"enabled": false}).into())
}

pub(crate) fn clear(server: &mut Server, _: &Args) -> Result<Output> {
    server
        .session()?
        .probe(|probe| Ok(probe.clear_trace_log()?))?;
    Ok(json!({"cleared": true}).into())
}

fn decode(probe: &dyn Probe, cpu: Option<&Cpu>, entry: &TraceEntry) -> Option<String> {
    if let Some(text) = probe.disassemble_trace(entry) {
        return Some(text);
    }
    // The probes of these three leave decoding to the shared decoders.
    let bytes = entry.instruction_bytes();
    match cpu?.name {
        "68000" | "Main 68000" | "Sub 68000" => {
            listing::decode(Decoder::M68k, entry.pc, bytes).map(|row| row.instruction)
        }
        "Z80" => listing::decode(Decoder::Z80, entry.pc, bytes).map(|row| row.instruction),
        "6507" => mos6502::decode(u16::try_from(entry.pc).ok()?, bytes).map(|row| row.text.clone()),
        _ => None,
    }
}

fn trace_registers(registers: TraceRegisters) -> Value {
    match registers {
        TraceRegisters::M68k { d, a, sr } => json!({
            "d0": d[0], "d1": d[1], "d2": d[2], "d3": d[3],
            "d4": d[4], "d5": d[5], "d6": d[6], "d7": d[7],
            "a0": a[0], "a1": a[1], "a2": a[2], "a3": a[3],
            "a4": a[4], "a5": a[5], "a6": a[6], "a7": a[7],
            "sr": sr,
        }),
        TraceRegisters::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        } => json!({
            "af": af, "bc": bc, "de": de, "hl": hl, "ix": ix, "iy": iy,
            "sp": sp, "i": i, "r": r, "iff1": iff1, "iff2": iff2, "im": im,
        }),
        TraceRegisters::Tlcs900h {
            banks,
            index,
            sr,
            f_alt,
        } => json!({"banks": banks, "index": index, "sr": sr, "f_alt": f_alt}),
        TraceRegisters::W65c816 {
            a,
            x,
            y,
            s,
            d,
            dbr,
            p,
        } => json!({"a": a, "x": x, "y": y, "s": s, "d": d, "dbr": dbr, "p": p}),
        TraceRegisters::Spc700 { a, x, y, sp, psw } => {
            json!({"a": a, "x": x, "y": y, "sp": sp, "psw": psw})
        }
        TraceRegisters::GbaArm { args, sp, cpsr } => json!({
            "r0": args[0], "r1": args[1], "r2": args[2], "r3": args[3], "sp": sp, "cpsr": cpsr,
        }),
        TraceRegisters::V810 { gpr, psw } => json!({"gpr": gpr, "psw": psw}),
        TraceRegisters::Huc6280 { a, x, y, s, p, mpr } => {
            json!({"a": a, "x": x, "y": y, "s": s, "p": p, "mpr": mpr})
        }
        TraceRegisters::Mos6502 { a, x, y, s, p } => {
            json!({"a": a, "x": x, "y": y, "s": s, "p": p})
        }
    }
}

pub(crate) fn mapping_json(mapping: InstructionMapping) -> Value {
    let scope = mapping.scope;
    let window = scope.logical();
    let occurrence = scope.occurrence();
    json!({
        "producer": scope.plane().producer.0,
        "cpu_source": scope.cpu().map(|source| source.0),
        "store": scope.plane().store.0,
        "space": scope.space().0,
        "unit": scope.unit().get(),
        "logical_start": window.start.to_string(),
        "logical_end": window.end.to_string(),
        "physical_start": scope.physical_start().to_string(),
        "segment": occurrence.segment.0.to_string(),
        "ordinal": occurrence.ordinal.to_string(),
        "slot": mapping.slot.map(|n| n.to_string()),
        "bank": mapping.bank.map(|n| n.to_string()),
    })
}

pub(crate) fn annotate(row: &mut Value, context: Option<ContextId>, contexts: &ContextDictionary) {
    if let Some(id) = context {
        if let Some(mapping) = contexts.get(id) {
            row["context_id"] = id.index().into();
            row["context"] = mapping_json(mapping);
        } else {
            row["context_lost"] = true.into();
        }
    }
}

fn describe(probe: &dyn Probe, cpus: &[Cpu], entry: &TraceEntry) -> Value {
    let cpu = cpus.iter().find(|cpu| cpu.source == entry.source);
    let width = cpu.map_or(8, |cpu| cpu.digits);
    let text = decode(probe, cpu, entry).or_else(|| {
        // A stopped cartridge CPU may still be fetching extension bytes.
        // Keep the text field readable without consulting a later bank.
        (entry.context.is_some() && probe.neogeo_ext().is_some()).then(|| "<incomplete>".to_owned())
    });
    let (mnemonic, operands) = text.as_deref().map(split).unzip();
    let id = cpu.map(|cpu| cpu.id.as_str());
    let address = format!("0x{:0width$x}", entry.pc);
    let symbol =
        if entry.context.is_none() && probe.neogeo_ext().is_none() && probe.md_ext().is_none() {
            probe.symbol_at(entry.source, entry.pc, entry.bank)
        } else {
            None
        };
    json!({
        "seq": entry.seq,
        "cpu": id,
        "component": id,
        "address": entry.pc,
        "address_hex": address,
        "pc": entry.pc,
        "pc_hex": address,
        "bank": entry.bank,
        "opcode": hex(entry.instruction_bytes()),
        "width": entry.len,
        "mnemonic": mnemonic,
        "operands": operands,
        "text": text,
        "cycle": entry.cut.edge,
        "masterClock": entry.cut.edge,
        "label": label(symbol.as_ref()),
        "registers": entry.registers.map(trace_registers),
    })
}

fn trace_label(
    symbols: &top_probe::symbols::QualifiedSymbols,
    window: Option<top_host_api::evidence::LocationScope>,
    pc: u32,
) -> Value {
    let binding = window
        .and_then(|w| w.at(u64::from(pc)))
        .and_then(|at| symbols.resolve(at));
    binding.map_or(Value::Null, |(label, offset)| {
        if offset == 0 {
            label.name.as_ref().into()
        } else {
            format!("{}+0x{offset:x}", label.name).into()
        }
    })
}

pub(crate) fn get(server: &mut Server, args: &Args) -> Result<Output> {
    let selected = crate::ngcd::selection(args)?;
    let limit = usize::try_from(args.count("limit", 100, 5000)?).unwrap_or(5000);
    let from = args.int("from");
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    let scope = args
        .has("scope")
        .then(|| crate::symbols::checked_scope(session, args))
        .transpose()?
        .map(|g| g.scope);
    let md = args.flag("md_annotations", false);
    let symbols = session.symbols.clone();
    let value = session.probe(move |probe| {
        let board = md
            .then(|| crate::md_annotations::board(probe))
            .transpose()?;
        if scope.is_some() && probe.md_ext().is_none() {
            return Err(ToolError::new("Scoped trace labels require an MD session."));
        }
        let mut windows = crate::md_annotations::Windows::new(&symbols.names);
        if board.is_some_and(|board| board.mars) {
            windows.capture_sh(probe);
        }
        let log = probe.trace_log()?;
        if log.config.is_none() {
            return Err(ToolError::new(
                "The trace is off. Call trace.enable, then run.",
            ));
        }
        let cpus = catalog::cpus(probe);
        let only = want
            .map(|want| catalog::find_cpu(probe, Some(&want)))
            .transpose()?;
        if selected.is_some() && probe.ngcd_ext().is_none() {
            return Err(ToolError::new(
                "This generation selector requires Neo Geo CD.",
            ));
        }
        let chosen: Vec<&TraceEntry> = log
            .entries
            .iter()
            .filter(|entry| only.as_ref().is_none_or(|cpu| cpu.source == entry.source))
            .filter(|entry| {
                selected.is_none_or(|id| {
                    entry
                        .context
                        .and_then(|key| log.contexts.get(key))
                        .is_some_and(|m| m.scope.occurrence() == id)
                })
            })
            .collect();
        // Without a start, the newest entries are the useful ones.
        let start = from.map_or(chosen.len().saturating_sub(limit), |from| {
            usize::try_from(from)
                .unwrap_or(usize::MAX)
                .min(chosen.len())
        });
        let entries: Vec<Value> = chosen[start..]
            .iter()
            .take(limit)
            .map(|entry| {
                let mut row = describe(probe, &cpus, entry);
                annotate(&mut row, entry.context, &log.contexts);
                if probe.md_ext().is_some() && (md || scope.is_some() || symbols.revision != 0) {
                    let (window, refs) =
                        crate::md_annotations::traced(probe, entry, &windows, board, scope);
                    row["label"] = trace_label(&symbols.names, window, entry.pc);
                    if md {
                        row["annotations"] =
                            crate::md_annotations::annotations(&symbols.names, &refs);
                    }
                } else if let Some(at) = entry
                    .context
                    .and_then(|key| log.contexts.get(key))
                    .filter(|m| symbols.accepts(m) && m.scope.cpu() == Some(entry.source))
                    .and_then(|m| m.scope.at(u64::from(entry.pc)))
                {
                    let name = symbols.names.resolve(at).and_then(|(label, delta)| {
                        Some((label.name.to_string(), u32::try_from(delta).ok()?))
                    });
                    row["label"] = json!(label(name.as_ref()));
                }
                row
            })
            .collect();
        let mut result = json!({
            "from": start,
            "returned": entries.len(),
            "retained": chosen.len(),
            "total_recorded": log.total_recorded,
            "epoch": log.epoch,
            "dropped": log.dropped,
            // The ares skill reads `lines`, the Exodus skill `entries`.
            "lines": entries.clone(),
            "entries": entries,
        });
        if log.contexts.dropped() != 0 {
            result["contexts_dropped"] = log.contexts.dropped().to_string().into();
        }
        Ok(result)
    })?;
    Ok(value.into())
}

pub(crate) fn start_window(server: &mut Server, _: &Args) -> Result<Output> {
    server.session()?;
    let handle = server.next_handle("trace");
    let session = server.session()?;
    let cut = session.machine.cut();
    session.window = Some((handle.clone(), session.frame, cut.edge));
    Ok(json!({
        "handle": handle,
        "frame": session.frame,
        "masterClock": cut.edge,
    })
    .into())
}

pub(crate) fn stop_window(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let (handle, frame, edge) = session
        .window
        .clone()
        .ok_or_else(|| ToolError::new("No window is open. Call trace.start first."))?;
    if let Some(want) = args.text("handle")
        && want != handle
    {
        return Err(ToolError(format!("The open window is `{handle}`.")));
    }
    session.window = None;
    let now = session.machine.cut().edge;
    Ok(json!({
        "handle": handle,
        "frames": session.frame.saturating_sub(frame),
        "masterClocks": now.saturating_sub(edge),
        // The debugger contract has no per-processor cycle counter.
        "cycles": null,
    })
    .into())
}

pub(crate) fn list_windows(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let open: Vec<Value> = session
        .window
        .iter()
        .map(|(handle, frame, _)| json!({"handle": handle, "startFrame": frame}))
        .collect();
    let config = session
        .probe(|probe| Ok(probe.trace_config()))
        .ok()
        .flatten();
    Ok(json!({
        "traces": open,
        "instruction_trace": config.map(|config| json!({
            "length": config.capacity,
            "registers": config.capture_registers,
        })),
    })
    .into())
}
