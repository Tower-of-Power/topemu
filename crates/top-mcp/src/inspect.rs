// SPDX-License-Identifier: MPL-2.0
//! Processors, registers, memory, disassembly and last writers.

use std::path::Path;

use serde_json::{Map, Value, json};
use top_host_api::{
    DebugError, LastWriter, LspcView, NeoGeoLspcCounters, NeoGeoProbeExt, Probe, RegisterPoke,
    WriterOrigin,
};

use crate::{
    Result, Server, ToolError,
    args::{Address, Args},
    catalog::{self, Space},
    neo_annotations, neo_symbols,
    server::{Backend, Output},
};

/// Bytes a client may read into its context in one call.
const MAX_INLINE: u64 = 65_536;
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

pub(crate) fn write_file(path: &str, bytes: &[u8]) -> Result<()> {
    std::fs::write(Path::new(path), bytes)
        .map_err(|error| ToolError(format!("Could not write {path}: {error}")))
}

pub(crate) fn list_cpus(server: &mut Server, _: &Args) -> Result<Output> {
    let cpus = server.session()?.probe(|probe| {
        Ok(catalog::cpus(probe)
            .iter()
            .map(|cpu| {
                let pc = probe.location(cpu.source).ok().map(|location| location.pc);
                json!({
                    "id": cpu.id,
                    "name": cpu.name,
                    "address_bits": cpu.digits * 4,
                    "pc": pc,
                    "pc_hex": pc.map(|pc| format!("0x{pc:0width$x}", width = cpu.digits)),
                    "conditions": probe.supports_conditional_access(cpu.source),
                    "steps_over_calls": probe.supports_navigation(cpu.source),
                })
            })
            .collect::<Vec<_>>())
    })?;
    Ok(json!({"cpus": cpus}).into())
}

pub(crate) fn registers(server: &mut Server, args: &Args) -> Result<Output> {
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    if let Backend::Mame(reference) = &mut session.machine {
        return reference.register(args).map(Output::from);
    }
    if args.has("register") {
        return Err(ToolError::new(
            "The register selector requires system mame.",
        ));
    }
    let (cpu, registers, pc) = session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let registers = probe.registers(cpu.source)?;
        let pc = probe.location(cpu.source).ok().map(|location| location.pc);
        Ok((cpu, registers, pc))
    })?;
    let seen = session.seen.entry(cpu.id.clone()).or_default();
    let mut rows = Vec::new();
    let mut out = Map::new();
    out.insert("cpu".into(), cpu.id.clone().into());
    let mut named_pc = None;
    for register in &registers {
        let name = register.name.to_ascii_lowercase();
        if name == "pc" {
            named_pc = Some(register.value);
        }
        let changed = seen
            .insert(register.name, register.value)
            .is_some_and(|before| before != register.value);
        let digits = usize::from(register.bits).div_ceil(4);
        rows.push(json!({
            "name": name,
            "value": register.value,
            "bits": register.bits,
            "display": format!("0x{:0digits$x}", register.value),
            "changed": changed,
        }));
        out.entry(name).or_insert_with(|| register.value.into());
    }
    let pc = pc.map(u64::from).or(named_pc);
    if named_pc.is_none()
        && let Some(pc) = pc
    {
        rows.push(json!({
            "name": "pc",
            "value": pc,
            "bits": cpu.digits * 4,
            "display": format!("0x{pc:0width$x}", width = cpu.digits),
            "changed": false,
        }));
    }
    out.insert("pc".into(), pc.into());
    out.insert(
        "pc_hex".into(),
        pc.map(|pc| format!("0x{pc:0width$x}", width = cpu.digits))
            .into(),
    );
    out.insert("pcDisplay".into(), pc.map(|pc| cpu.display(pc)).into());
    out.insert("registers".into(), rows.into());
    Ok(Value::Object(out).into())
}

pub(crate) fn write_registers(server: &mut Server, args: &Args) -> Result<Output> {
    let want = args.text("cpu").map(str::to_owned);
    let wanted = args
        .any("values")
        .and_then(Value::as_object)
        .filter(|values| !values.is_empty())
        .ok_or_else(|| ToolError::new("`values` must be an object such as {\"d0\": 1}."))?
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Value::Number(number) => number.as_u64(),
                Value::String(text) => crate::args::parse_number(text),
                _ => None,
            };
            value
                .map(|value| (name.clone(), value))
                .ok_or_else(|| ToolError(format!("The value for `{name}` is not a number.")))
        })
        .collect::<Result<Vec<_>>>()?;
    let cpu = server.session()?.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let known = probe.registers(cpu.source)?;
        let pokes = wanted
            .iter()
            .map(|(name, value)| {
                known
                    .iter()
                    .find(|register| register.name.eq_ignore_ascii_case(name))
                    .map(|register| RegisterPoke {
                        master: cpu.source,
                        name: register.name,
                        value: *value,
                    })
                    .ok_or_else(|| ToolError(format!("The {} has no register `{name}`.", cpu.name)))
            })
            .collect::<Result<Vec<_>>>()?;
        probe.poke_registers(&pokes)?;
        Ok(cpu.id)
    })?;
    registers(server, &Args::default().with("cpu", cpu.into()))
}

/// Where a memory tool points: the named memory, or a processor's bus.
fn place(
    probe: &dyn Probe,
    prefix: &str,
    cpu: Option<&str>,
    memory: Option<&str>,
) -> Result<Space> {
    match memory {
        Some(memory) => {
            let space = catalog::find_space(probe, prefix, memory)?;
            if space.cpu.is_some() && space.base == 0 && space.len.is_none() {
                let owner = catalog::find_cpu(probe, space.cpu.as_deref())?;
                return catalog::bus(probe, &owner);
            }
            Ok(space)
        }
        None => catalog::bus(probe, &catalog::find_cpu(probe, cpu)?),
    }
}

fn read(probe: &dyn Probe, place: &Space, start: u64, len: u64) -> Result<Vec<u8>> {
    let end = start
        .checked_add(len)
        .ok_or_else(|| ToolError::new("The range is too long."))?;
    if let Some(limit) = place.len.map(|len| place.base + len)
        && end > limit
    {
        return Err(ToolError(format!(
            "The range ends at 0x{end:x}, past the end of {} at 0x{limit:x}.",
            place.name
        )));
    }
    let size = usize::try_from(len).map_err(|_| ToolError::new("The range is too long."))?;
    let mut bytes = vec![0; size];
    if let Err(error) = probe.peek(place.id, start, &mut bytes) {
        let first = (start..end)
            .find(|&at| probe.peek(place.id, at, &mut [0]).is_err())
            .unwrap_or(start);
        return Err(ToolError(format!(
            "{} cannot be read at 0x{first:x}. {}",
            place.name,
            ToolError::from(error)
        )));
    }
    Ok(bytes)
}

fn regions<'a>(
    machine: &'a mut Backend,
    args: &Args,
) -> Result<Option<&'a mut dyn crate::RegionMemory>> {
    let regions = machine.region_memory();
    if args.has("region") && (args.has("memory") || regions.is_none()) {
        return Err(ToolError::new(
            "Use region only on a native or hosted session and omit memory.",
        ));
    }
    Ok(regions)
}

pub(crate) fn read_tool(server: &mut Server, args: &Args) -> Result<Output> {
    let file = args.text("path").map(str::to_owned);
    let len = args.count(
        "length",
        16,
        if file.is_some() { MAX_FILE } else { MAX_INLINE },
    )?;
    let address = args.address("address").unwrap_or(Address::Number(0));
    let cpu = args.text("cpu").map(str::to_owned);
    let memory = args.text("memory").map(str::to_owned);
    let session = server.session()?;
    let prefix = session.memory_prefix();
    let (name, start, bytes) = if let Backend::Mame(reference) = &mut session.machine {
        reference.ram(args, &address, len)?
    } else if let Some(port) = regions(&mut session.machine, args)? {
        let (region, start) = port.range(args, &prefix, &address, len, false)?;
        let bytes = port.read(region.id, start, len)?;
        (region.name, start, bytes)
    } else {
        session.probe(move |probe| {
            let place = place(probe, &prefix, cpu.as_deref(), memory.as_deref())?;
            let start = catalog::resolve_in(probe, &place, &address)?;
            let bytes = read(probe, &place, start, len)?;
            Ok((place.name, start, bytes))
        })?
    };

    let mut value = json!({
        "memory": name,
        "address": start,
        "address_hex": format!("0x{start:06x}"),
        "length": bytes.len(),
    });
    if let Some(path) = file {
        write_file(&path, &bytes)?;
        value["path"] = path.into();
    } else {
        value["hex"] = hex(&bytes).into();
        value["bytes"] = bytes.into();
    }
    Ok(value.into())
}

pub(crate) fn write_tool(server: &mut Server, args: &Args) -> Result<Output> {
    let bytes = args
        .bytes("bytes")
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| ToolError::new("`bytes` must hold at least one byte."))?;
    let address = args
        .address("address")
        .ok_or_else(|| ToolError::new("`address` is required."))?;
    let cpu = args.text("cpu").map(str::to_owned);
    let memory = args.text("memory").map(str::to_owned);
    let session = server.session()?;
    let prefix = session.memory_prefix();
    let cut = session.machine.cut();
    let (name, start, written, back) = if let Some(port) = regions(&mut session.machine, args)? {
        let len = bytes.len() as u64;
        let (region, start) = port.range(args, &prefix, &address, len, true)?;
        port.write(region.id, start, bytes.clone())?;
        let back = port.read(region.id, start, len)?;
        (region.name, start, bytes, Some(back))
    } else {
        session.probe(move |probe| {
            let place = place(probe, &prefix, cpu.as_deref(), memory.as_deref())?;
            let start = catalog::resolve_in(probe, &place, &address)?;
            // Editors take physical storage. The debugger write also takes a
            // processor's bus on the systems that admit it.
            if let Err(first) = probe.edit_memory(place.id, start, &bytes) {
                probe
                .write_bytes(place.id, start, &bytes, cut)
                .map_err(|second| {
                    let editable: Vec<String> = catalog::spaces(probe)
                        .into_iter()
                        .filter(|space| space.editable)
                        .map(|space| space.name)
                        .collect();
                    let mut reason = ToolError::from(first).0;
                    let fallback = ToolError::from(second).0;
                    if reason != fallback {
                        reason.push(' ');
                        reason.push_str(&fallback);
                    }
                    ToolError(format!(
                        "{} did not accept the write at 0x{start:x}. {reason} Writable memories: {}.",
                        place.name,
                        editable.join(", ")
                    ))
                })?;
            }
            let back = read(probe, &place, start, bytes.len() as u64).ok();
            Ok((place.name, start, bytes, back))
        })?
    };
    Ok(json!({
        "memory": name,
        "address": start,
        "length": written.len(),
        // Null when the address cannot be read back.
        "verified": back.map(|back| back == written),
    })
    .into())
}

pub(crate) fn list_memories(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let prefix = session.memory_prefix();
    let memories = if let Some(port) = session.machine.region_memory() {
        port.regions()?
            .into_iter()
            .map(|region| region.describe(&prefix))
            .collect()
    } else {
        session.probe(move |probe| {
            Ok(catalog::spaces(probe)
                .iter()
                .enumerate()
                .map(|(index, space)| {
                    json!({
                        "handle": format!("{prefix}{index}"),
                        "name": space.name,
                        "bus_address": space.cpu.as_ref().map(|_| space.base),
                        "size": space.len,
                        "cpu": space.cpu,
                        "writable": space.editable,
                    })
                })
                .collect::<Vec<_>>())
        })?
    };

    Ok(json!({"memories": memories}).into())
}

fn listing_start(
    probe: &dyn Probe,
    cpu: &catalog::Cpu,
    address: Option<&Address>,
    guard: Option<&crate::symbols::Binding>,
    windows: &neo_symbols::Windows,
    table: &crate::symbols::Table,
) -> Result<u32> {
    let scope = guard
        .map(|g| g.scope)
        .or_else(|| windows.image.as_ref()?.scope);
    let Some(address) = address else {
        return Ok(probe.location(cpu.source)?.pc);
    };
    if let Address::Text(text) = address {
        let text = text.trim();
        if let (Some(window), Some(name)) = (scope, text.strip_prefix("sym:")) {
            let at = table
                .names
                .lookup(name, Some(window))
                .ok_or_else(|| ToolError::new("Unknown or ambiguous scoped symbol."))?;
            return u32::try_from(at.logical()).map_err(|_| DebugError::InvalidTarget.into());
        }
        if text.contains(':') && probe.neogeo_ext().is_some() {
            let pc = if let Some(mapping) = guard.and_then(|g| g.mapping) {
                neo_symbols::address(&mapping, text).ok_or(DebugError::InvalidTarget)?
            } else {
                windows.resolve(cpu.source, text)?.1
            };
            return u32::try_from(pc).map_err(|_| DebugError::InvalidTarget.into());
        }
        if scope.is_some() && crate::args::parse_number(text).is_none() {
            return Err(ToolError::new(
                "Use a numeric address or sym:name for scoped disassembly.",
            ));
        }
    }
    u32::try_from(catalog::resolve(probe, cpu.space, address)?)
        .map_err(|_| ToolError::new("The address is too large."))
}

fn md_listing(
    session: &mut crate::server::Session,
    id: top_host_api::evidence::OccurrenceId,
    address: Option<&Address>,
    cpu: &catalog::Cpu,
    count: u64,
) -> Result<Output> {
    let start = match address {
        Some(Address::Number(n)) => Some(*n),
        Some(Address::Text(t)) => crate::args::parse_number(t),
        None => None,
    }
    .and_then(|n| u32::try_from(n).ok())
    .ok_or(DebugError::InvalidTarget)?;
    let lines = crate::evidence::md_overlays::listing(
        session,
        id,
        cpu.source,
        start,
        usize::try_from(count).unwrap_or(4096),
    )?;
    let windows = neo_symbols::Windows::default();
    let view = ListingSymbols {
        guard: None,
        windows: &windows,
        table: &session.symbols,
        cpu,
        historical: true,
    };
    Ok(view.output(&lines, None, None, false))
}

pub(crate) fn disassemble(server: &mut Server, args: &Args) -> Result<Output> {
    let selected = crate::ngcd::selection(args)?;
    if selected.is_some() && !args.has("address") {
        return Err(ToolError::new(
            "Historical disassembly requires an address.",
        ));
    }
    let count = args.count("count", 16, 4096)?;
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    let guard = args
        .has("scope")
        .then(|| crate::symbols::checked_scope(session, args))
        .transpose()?;
    let scope = guard.as_ref().map(|g| g.scope);
    let address = args.address("address");
    let bases = neo_annotations::options(args)?;
    let md = args.flag("md_annotations", false);
    if md && (bases.is_some() || selected.is_some()) {
        return Err(ToolError::new("MD annotations require a live MD listing."));
    }
    let table = session.symbols.clone();
    if let Some(id) = selected {
        let requested = want.clone();
        let md = session.probe(move |probe| {
            if probe.md_ext().is_some() {
                Ok(Some(catalog::find_cpu(probe, requested.as_deref())?))
            } else {
                Ok(None)
            }
        })?;
        if let Some(cpu) = md {
            if guard.is_some() || bases.is_some() {
                return Err(DebugError::InvalidTarget.into());
            }
            return md_listing(session, id, address.as_ref(), &cpu, count);
        }
    }
    let (cpu, lines, annotations, windows, md_rows) = session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let qualified = matches!(&address, Some(Address::Text(text)) if text.contains(':'));
        let windows =
            if qualified || selected.is_some() || guard.is_some() || !table.windows.is_empty() {
                neo_symbols::Windows::read(probe, selected)?
            } else {
                neo_symbols::Windows::default()
            };
        let start = listing_start(
            probe,
            &cpu,
            address.as_ref(),
            guard.as_ref(),
            &windows,
            &table,
        )?;
        if guard
            .as_ref()
            .and_then(|g| g.mapping)
            .is_some_and(|mapping| {
                !windows
                    .rows
                    .iter()
                    .any(|w| w.mapping == mapping && w.contains(cpu.source, u64::from(start)))
                    || (table.windows.contains_key(&mapping.scope) && !table.accepts(&mapping))
            })
        {
            return Err(ToolError::new("Stale selector or generation."));
        }
        if scope.is_some_and(|mapping| mapping.at(u64::from(start)).is_none()) {
            return Err(ToolError::new("Start address outside symbol mapping."));
        }
        let rows = usize::try_from(count).unwrap_or(usize::MAX);
        let lines = if let Some(image) = &windows.image {
            crate::ngcd::listing(image, cpu.source, start, rows)?
        } else {
            probe.listing(cpu.source, start, rows)?
        };
        let skip_flat = scope.is_some() || selected.is_some();
        let annotations = bases
            .map(|bases| neo_annotations::live(probe, cpu.source, &lines, bases, skip_flat))
            .transpose()?;
        let md_rows = if md || (probe.md_ext().is_some() && table.revision != 0) {
            let index = crate::md_annotations::Windows::new(&table.names);
            Some(crate::md_annotations::live(
                probe, cpu.source, &lines, scope, &index, md,
            )?)
        } else {
            None
        };
        Ok((cpu, lines, annotations, windows, md_rows))
    })?;
    let view = ListingSymbols {
        guard: scope,
        windows: &windows,
        table: &session.symbols,
        cpu: &cpu,
        historical: selected.is_some(),
    };
    Ok(view.output(&lines, annotations.as_deref(), md_rows.as_deref(), md))
}

struct ListingSymbols<'a> {
    guard: Option<top_host_api::evidence::LocationScope>,
    windows: &'a neo_symbols::Windows,
    table: &'a crate::symbols::Table,
    cpu: &'a catalog::Cpu,
    historical: bool,
}

impl ListingSymbols<'_> {
    fn output(
        &self,
        lines: &[top_host_api::ListingLine],
        annotations: Option<&[neo_annotations::RowReferences]>,
        md_rows: Option<&[Vec<crate::md_annotations::Reference>]>,
        md: bool,
    ) -> Output {
        let instructions: Vec<Value> = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let refs = md_rows.map(|rows| rows[i].as_slice());
                let mut row = self.row(
                    line,
                    annotations.map(|refs| &refs[i]),
                    refs.and_then(|r| r.first()?.scope),
                );
                if let Some(refs) = refs.filter(|_| md) {
                    row["annotations"] =
                        crate::md_annotations::annotations(&self.table.names, refs);
                }
                row
            })
            .collect();
        json!({"cpu": self.cpu.id, "instructions": instructions}).into()
    }

    fn window(&self, pc: u64) -> Option<&neo_symbols::Window> {
        self.windows.rows.iter().find(|w| {
            w.contains(self.cpu.source, pc)
                && self.table.accepts(&w.mapping)
                && self.guard.is_none_or(|scope| scope == w.mapping.scope)
        })
    }

    fn row(
        &self,
        line: &top_host_api::ListingLine,
        references: Option<&neo_annotations::RowReferences>,
        md_scope: Option<top_host_api::evidence::LocationScope>,
    ) -> Value {
        let cpu = self.cpu;
        let names = &self.table.names;
        let (mnemonic, operands) = split(&line.text);
        let pc = u64::from(line.pc);
        let window = self.window(pc);
        let active = if self.windows.rows.is_empty() {
            self.guard.or(md_scope)
        } else {
            window.map(|w| w.mapping.scope)
        };
        let at = active.and_then(|scope| scope.at(pc));
        let (name, target) = if active.is_some() || self.guard.is_some() || self.historical {
            let name = at
                .and_then(|at| names.resolve(at))
                .and_then(|(label, delta)| {
                    if window.is_some_and(|w| !w.range.contains(&(pc - delta))) {
                        return None;
                    }
                    Some((label.name.to_string(), u32::try_from(delta).ok()?))
                });
            (label(name.as_ref()), None)
        } else {
            (label(line.label.as_ref()), label(line.target.as_ref()))
        };
        let mut row = json!({
            "address": line.pc,
            "address_hex": format!("0x{:0width$x}", line.pc, width = cpu.digits),
            "display": cpu.display(line.pc.into()),
            "bytes": hex(&line.bytes),
            "size": line.bytes.len(),
            "mnemonic": mnemonic,
            "operands": operands,
            "text": line.text,
            "label": name,
            "target": target,
        });
        if let Some(refs) = references {
            row["annotations"] = neo_annotations::json_rows(
                refs,
                |addr| self.window(addr).map(|w| w.mapping.scope),
                names,
            );
        }
        if let Some((file, number)) = at
            .and_then(|at| names.source_lines(at.scope()))
            .and_then(|lines| lines.line_for(line.pc))
        {
            row["source"] = json!({"file": file, "line": number});
        }
        row
    }
}

pub(crate) fn split(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(mnemonic, operands)| {
            (mnemonic, operands.trim_start())
        })
}

pub(crate) fn label(label: Option<&(String, u32)>) -> Option<String> {
    label.map(|(name, offset)| {
        if *offset == 0 {
            name.clone()
        } else {
            format!("{name}+0x{offset:x}")
        }
    })
}

pub(crate) fn track_writers(server: &mut Server, args: &Args) -> Result<Output> {
    let enabled = args.flag("enabled", true);
    server
        .session()?
        .probe(move |probe| Ok(probe.set_last_writer_tracking(enabled)?))?;
    Ok(json!({"enabled": enabled}).into())
}

pub(crate) fn lspc_counters(probe: &dyn Probe) -> Option<NeoGeoLspcCounters> {
    if let Some(counters) = probe
        .neogeo_ext()
        .and_then(NeoGeoProbeExt::neogeo_lspc_counters)
    {
        return Some(counters);
    }
    probe.lspc().as_ref().map(view_counters)
}

pub(crate) fn view_counters(view: &LspcView) -> NeoGeoLspcCounters {
    NeoGeoLspcCounters {
        animation: view.animation,
        animation_divider: view.animation_divider,
        animation_speed: view.animation_speed,
        substitution_disabled: view.substitution_disabled,
        mode_read: view.mode_read,
        beam_line: view.beam_line,
        beam_dot: view.beam_dot,
        vblank: view.vblank,
    }
}

pub(crate) fn lspc_json(counters: NeoGeoLspcCounters) -> Value {
    let mode_read = counters.mode_read;
    json!({
        "animation": counters.animation,
        "animation_divider": counters.animation_divider,
        "animation_speed": counters.animation_speed,
        "substitution_disabled": counters.substitution_disabled,
        "mode_read": mode_read,
        "mode_read_hex": format!("0x{mode_read:04x}"),
        "beam_line": counters.beam_line,
        "beam_dot": counters.beam_dot,
        "vblank": counters.vblank,
    })
}

pub(crate) fn lspc(server: &mut Server, _: &Args) -> Result<Output> {
    let counters = server.session()?.probe(|probe| {
        lspc_counters(probe).ok_or_else(|| ToolError::from(DebugError::Unsupported))
    })?;
    Ok(lspc_json(counters).into())
}

fn word_pixel(probe: &dyn Probe, writer: &top_host_api::MdWordWriter) -> Value {
    use top_host_api::MdWordView;
    let write = writer.write;
    let view = match writer.view {
        MdWordView::Linear => "linear",
        MdWordView::Packed => "packed",
        MdWordView::Cell => "cell",
        MdWordView::Dot => "dot",
        MdWordView::Stamp => "stamp",
        MdWordView::Dma => "dma",
    };
    let pc = match write.origin {
        WriterOrigin::Instruction { pc } => Some(pc),
        _ => None,
    };
    json!({
        "source": probe.sources().iter().find(|(id, _)| *id == write.source).map(|(_, name)| *name),
        "pc": pc, "logical": writer.logical, "physical": writer.offset,
        "mode": if writer.bank.is_some() { "1M" } else { "2M" },
        "view": view, "bank": writer.bank, "priority": writer.priority, "mask": writer.mask,
        "value": write.value, "clock_domain": format!("{:?}", write.at.domain),
        "masterClock": write.at.edge,
    })
}

pub(crate) fn last_writer(server: &mut Server, args: &Args) -> Result<Output> {
    let address = args
        .address("address")
        .ok_or_else(|| ToolError::new("`address` is required."))?;
    let cpu = args.text("cpu").map(str::to_owned);
    let memory = args.text("memory").map(str::to_owned);
    let session = server.session()?;
    let prefix = session.memory_prefix();
    let value = session.probe(move |probe| {
        if probe.last_writer_tracking() == Some(false) {
            return Err(ToolError::new(
                "Writers are not tracked yet. Call memory.track_writers, then run.",
            ));
        }
        let place = place(probe, &prefix, cpu.as_deref(), memory.as_deref())?;
        let start = catalog::resolve_in(probe, &place, &address)?;
        let (space, offset) = probe
            .last_writer_storage(place.id, start)
            .unwrap_or((place.id, start));
        Ok(match probe.last_writer(space, offset)? {
            LastWriter::UnknownBeforeCoverage { from, through } => json!({
                "known": false,
                "covered_from": from.edge,
                "covered_through": through.edge,
            }),
            LastWriter::Covered {
                from,
                through,
                write,
            } => {
                let (origin, pc) = match write.origin {
                    WriterOrigin::Unknown => ("unknown", None),
                    WriterOrigin::DebugMutation => ("debugger", None),
                    WriterOrigin::Echo => ("echo", None),
                    WriterOrigin::Instruction { pc } => ("instruction", Some(pc)),
                    WriterOrigin::Dma { .. } => ("dma", None),
                };
                let mut row = json!({
                    "known": true,
                    "origin": origin,
                    "source": probe
                        .sources()
                        .iter()
                        .find(|(id, _)| *id == write.source)
                        .map(|(_, name)| *name),
                    "pc": pc,
                    "pc_hex": pc.map(|pc| format!("0x{pc:06x}")),
                    "value": write.value,
                    "masterClock": write.at.edge,
                    "covered_from": from.edge,
                    "covered_through": through.edge,
                });
                if let Some(family) = probe.md_ext() {
                    match family.md_word_writers(space, offset) {
                        Ok(pixels) => {
                            row["nibbles"] = json!(pixels.each_ref().map(|pixel| {
                                pixel.as_ref().map(|writer| word_pixel(probe, writer))
                            }));
                        }
                        Err(DebugError::Unsupported) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                if let Some(family) = probe.neogeo_ext() {
                    row["lanes"] = json!(write.lanes);
                    row["bus_time"] = json!(write.at.edge);
                    row["clock_domain"] = json!(format!("{:?}", write.at.domain));
                    if let WriterOrigin::Dma { beat } = write.origin {
                        row["dma_beat"] = json!(beat);
                    }
                    crate::neo_debug::producer(&mut row, family.neogeo_writer_pc(write)?);
                }
                row
            }
        })
    })?;
    Ok(value.into())
}
