// SPDX-License-Identifier: MPL-2.0
//! Display-only MD names. Trace PCs use retained opcode lanes. A trace
//! never uses today's mapping to qualify a historical memory operand.

use crate::{Result, Server, ToolError, args::Args, inspect, server::Output};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt::Write};
use top_host_api::{
    ListingLine, MD_SSP1601, Probe, SourceId, TraceEntry,
    evidence::{LocationScope, StoreId},
};
use top_probe::{
    listing::sh2::{self, Context, Target},
    md::{Board, Processor, operands},
    symbols::QualifiedSymbols,
};
use top_session::{M68K, SH_MASTER, SH_SLAVE, SUB_68K, Z80};

pub(crate) fn board(probe: &dyn Probe) -> Result<Board> {
    let md = probe
        .md_ext()
        .ok_or_else(|| ToolError::new("Annotations require an MD session."))?;
    // Check admission even for an empty listing.
    md.md_sound_ram()?;
    let has = |source| probe.cpus().iter().any(|cpu| cpu.source == source);
    Ok(Board {
        cd: has(SUB_68K),
        mars: has(SH_MASTER),
    })
}

pub(crate) fn processor(source: SourceId) -> Result<Processor> {
    match source {
        M68K => Ok(Processor::Main),
        Z80 => Ok(Processor::Sound),
        SUB_68K => Ok(Processor::Sub),
        SH_MASTER => Ok(Processor::Master),
        SH_SLAVE => Ok(Processor::Slave),
        _ if source == MD_SSP1601.source => Ok(Processor::Svp),
        _ => Err(ToolError::new("Unknown MD processor.")),
    }
}

pub(crate) struct Reference {
    pub site: &'static str,
    pub address: u32,
    pub scope: Option<LocationScope>,
    pub flat: Option<String>,
    pub builtin: Option<String>,
}

pub(crate) fn annotations(symbols: &QualifiedSymbols, refs: &[Reference]) -> Value {
    Value::Array(
        refs.iter()
            .filter_map(|r| {
                let at = r.scope.and_then(|scope| scope.at(u64::from(r.address)));
                let scoped = at.and_then(|at| symbols.aliases(at).first());
                let user = scoped
                    .map(|label| label.name.as_ref())
                    .or(r.flat.as_deref());
                let name = user.or(r.builtin.as_deref())?;
                let mut row = json!({
                    "site": r.site, "address": r.address, "name": name,
                    "origin": if user.is_some() { "user" } else { "builtin" }
                });
                if let Some(label) = scoped {
                    row["symbol_provenance"] =
                        crate::neo_annotations::provenance(label.provenance).into();
                    if let Some(size) = at.and_then(|at| symbols.size(at, &label.name)) {
                        row["size"] = size.into();
                    }
                }
                Some(row)
            })
            .collect(),
    )
}

// Aligned power-of-two windows up to 4096 address units. Retain the full
// translation, so two slots or banks with the same PC cannot alias.
type WindowKey = (SourceId, u64, u64, StoreId, u64);

#[derive(Default)]
pub(crate) struct Windows {
    windows: BTreeMap<WindowKey, LocationScope>,
    sh_operands: BTreeMap<(SourceId, u64, u32), Vec<u32>>,
}

impl Windows {
    pub fn new(symbols: &QualifiedSymbols) -> Self {
        let mut index = Self::default();
        for window in symbols.loaded_scopes() {
            if let Some(source) = window.cpu() {
                let range = window.logical();
                index.windows.insert(
                    (
                        source,
                        range.start,
                        range.end,
                        window.plane().store,
                        window.physical_start(),
                    ),
                    window,
                );
            }
        }
        index
    }

    // Pair each completed SH operand with its retained instruction on
    // that chip. An evicted start or a loss leaves no usable association.
    fn capture_sh(&mut self, probe: &dyn Probe) {
        use top_host_api::observe::Sh2TraceKind;
        let Some(log) = probe.md_ext().and_then(|md| md.md_sh2_trace().ok()) else {
            return;
        };
        let mut active = [None; 2];
        for event in log.events {
            let (chip, source) = match event.master {
                3 => (0, SH_MASTER),
                4 => (1, SH_SLAVE),
                _ => continue,
            };
            match event.kind {
                Sh2TraceKind::Instruction { word } => {
                    active[chip] = word.map(|_| (event.at, event.pc));
                }
                Sh2TraceKind::Operand { address, .. } => {
                    let Some((at, pc)) = active[chip] else {
                        continue;
                    };
                    if pc == event.pc {
                        self.sh_operands
                            .entry((source, at, pc))
                            .or_default()
                            .push(address);
                    }
                }
            }
        }
    }

    fn trace(
        &self,
        source: SourceId,
        pc: u32,
        lane: top_host_api::MdTraceByte,
    ) -> Option<LocationScope> {
        use top_host_api::MdWordView;
        let pc = u64::from(pc);
        let top_host_api::MdTraceByte {
            store,
            offset,
            word_view,
        } = lane;
        let expected: Option<u64> = match word_view {
            Some(MdWordView::Linear) => Some(4096),
            Some(MdWordView::Cell | MdWordView::Packed) => Some(2),
            Some(MdWordView::Dot) => Some(1),
            Some(MdWordView::Stamp | MdWordView::Dma) => return None,
            None => None,
        };
        let unit = if source == MD_SSP1601.source { 2 } else { 1 };
        let mut matches = (0..=12).filter_map(|shift| {
            let count = 1_u64 << shift;
            if expected.is_some_and(|len| count != len) {
                return None;
            }
            let first = pc & !(count - 1);
            let start = u64::from(offset).checked_sub((pc - first) * unit)?;
            self.windows
                .get(&(source, first, first + count, store, start))
                .copied()
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    fn contains(&self, window: LocationScope) -> bool {
        let Some(source) = window.cpu() else {
            return false;
        };
        let range = window.logical();
        self.windows.get(&(
            source,
            range.start,
            range.end,
            window.plane().store,
            window.physical_start(),
        )) == Some(&window)
    }

    fn possible(&self, source: SourceId, pc: u32) -> bool {
        let pc = u64::from(pc);
        (0..=12).any(|shift| {
            let count = 1_u64 << shift;
            let first = pc & !(count - 1);
            let key = (source, first, first + count, StoreId(0), 0);
            self.windows
                .range(key..)
                .next()
                .is_some_and(|(&(cpu, start, end, _, _), _)| {
                    (cpu, start, end) == (source, first, first + count)
                })
        })
    }
}

fn sh_targets(probe: &dyn Probe, source: SourceId, lines: &[ListingLine]) -> Vec<Option<Target>> {
    let Some(first) = lines.first() else {
        return Vec::new();
    };
    let Some(cpu) = probe.cpus().iter().find(|cpu| cpu.source == source) else {
        return Vec::new();
    };
    let read = |address: u32| {
        let mut byte = [0];
        probe.peek(cpu.space, u64::from(address), &mut byte).ok()?;
        Some(byte[0])
    };
    sh2::listing(first.pc, lines.len(), Context::Ordinary, read, read)
        .map(|row| row.target)
        .collect()
}

pub(crate) fn live(
    probe: &dyn Probe,
    source: SourceId,
    lines: &[ListingLine],
    scope: Option<LocationScope>,
    windows: &Windows,
    annotate: bool,
) -> Result<Vec<Vec<Reference>>> {
    let board = board(probe)?;
    let cpu = processor(source)?;
    let targets = if annotate && matches!(cpu, Processor::Master | Processor::Slave) {
        sh_targets(probe, source, lines)
    } else {
        Vec::new()
    };
    let mut cache = BTreeMap::new();
    if let Some(window) = scope {
        cache.insert(window.logical().start, window);
    }
    let mut reference = |site, address, width| {
        let pc = u64::from(address);
        let mut cached = cache
            .range(..=pc)
            .next_back()
            .map(|(_, &window)| window)
            .filter(|window| window.logical().contains(&pc));
        if cached.is_none() && windows.possible(source, address) {
            cached = probe
                .md_ext()
                .and_then(|md| md.md_symbol_scope(source, address).ok());
            if let Some(window) = cached {
                cache.insert(window.logical().start, window);
            }
        }
        let flat = (annotate && scope.is_none())
            .then(|| probe.symbol_at(source, address, None))
            .flatten()
            .and_then(|(name, delta)| (delta == 0).then_some(name));
        Reference {
            site,
            address,
            flat,
            scope: cached.filter(|window| windows.contains(*window)),
            builtin: annotate
                .then(|| board.access_name(cpu, address, width))
                .flatten(),
        }
    };
    Ok(lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let mut refs = vec![reference("instruction", line.pc, None)];
            if !annotate {
                return refs;
            }
            for (address, width) in operands(cpu, line.pc, &line.bytes) {
                refs.push(reference("memory", address, width));
            }
            match targets.get(i).copied().flatten() {
                Some(Target::Branch(at) | Target::Address(at)) => {
                    refs.push(reference("memory", at, None));
                }
                Some(Target::Word { address, value } | Target::Long { address, value }) => {
                    refs.push(reference("memory", address, None));
                    if let Some(value) = value.filter(|v| *v >= 0x100) {
                        refs.push(reference("literal", value, None));
                    }
                }
                None => {}
            }
            refs
        })
        .collect())
}

pub(crate) struct TraceNames {
    windows: Windows,
    board: Option<Board>,
    guard: Option<LocationScope>,
}

impl TraceNames {
    pub fn new(
        probe: &dyn Probe,
        table: &crate::symbols::Table,
        annotate: bool,
        guard: Option<LocationScope>,
    ) -> Result<Option<Self>> {
        let board = annotate.then(|| board(probe)).transpose()?;
        if guard.is_some() && probe.md_ext().is_none() {
            return Err(ToolError::new("Scoped trace labels require an MD session."));
        }
        if probe.md_ext().is_none() || (!annotate && table.revision == 0) {
            return Ok(None);
        }
        let mut windows = Windows::new(&table.names);
        if board.is_some_and(|board| board.mars) {
            windows.capture_sh(probe);
        }
        Ok(Some(Self {
            windows,
            board,
            guard,
        }))
    }

    pub fn annotate(&self) -> bool {
        self.board.is_some()
    }

    pub fn references(
        &self,
        probe: &dyn Probe,
        entry: &TraceEntry,
    ) -> (Option<LocationScope>, Vec<Reference>) {
        let windows = &self.windows;
        let scope = probe
            .md_ext()
            .and_then(|md| md.md_trace_byte(entry.seq))
            .and_then(|lane| windows.trace(entry.source, entry.pc, lane))
            .filter(|scope| self.guard.is_none_or(|g| g == *scope));
        let (Some(board), Ok(cpu)) = (self.board, processor(entry.source)) else {
            return (scope, Vec::new());
        };
        let mut refs = vec![Reference {
            site: "instruction",
            address: entry.pc,
            scope,
            flat: None,
            builtin: board.name(cpu, entry.pc),
        }];
        let actual = windows
            .sh_operands
            .get(&(entry.source, entry.cut.edge, entry.pc));
        for (address, width) in operands(cpu, entry.pc, entry.instruction_bytes())
            .into_iter()
            .chain(actual.into_iter().flatten().map(|&address| (address, None)))
        {
            refs.push(Reference {
                site: "memory",
                address,
                scope: windows.trace(
                    entry.source,
                    address,
                    top_host_api::MdTraceByte {
                        store: top_probe::md::PORTS,
                        offset: address,
                        word_view: None,
                    },
                ),
                flat: None,
                builtin: board.access_name(cpu, address, width),
            });
        }
        (scope, refs)
    }
}

/// A live CPU listing is distinct from a physical coverage dump. Keep the
/// same window checks, decoded operands and literal context as disassembly.
pub(crate) fn assembly(server: &mut Server, args: &Args) -> Result<Output> {
    if args.int("version").unwrap_or(1) != 1
        || args.text("format") != Some("asm")
        || [
            "filter",
            "cursor",
            "memory",
            "dialect",
            "limit",
            "include_unknown",
            "max_regions",
        ]
        .iter()
        .any(|key| args.has(key))
    {
        return Err(ToolError::new(
            "MD CPU listings require version 1, format asm and CPU listing arguments.",
        ));
    }
    server.session()?.probe(|probe| board(probe).map(|_| ()))?;
    let listing = inspect::disassemble(server, args)?.value;
    let mut text = String::new();
    for row in listing["instructions"].as_array().into_iter().flatten() {
        let _ = write!(
            text,
            "{}  {}",
            row["address_hex"].as_str().unwrap_or_default(),
            row["text"].as_str().unwrap_or_default()
        );
        if let Some(label) = row["label"].as_str() {
            let _ = write!(text, " ; {}", label.escape_debug());
        }
        if let Some(file) = row["source"]["file"].as_str() {
            let line = row["source"]["line"].as_u64().unwrap_or_default();
            let _ = write!(text, " ; {}:{line}", file.escape_debug());
        }
        for item in row["annotations"].as_array().into_iter().flatten() {
            let name = item["name"].as_str().unwrap_or_default();
            if item["site"] == "instruction" && item["name"] == row["label"] {
                continue;
            }
            let _ = write!(
                text,
                " ; ${:X} {} {}",
                item["address"].as_u64().unwrap_or_default(),
                item["origin"].as_str().unwrap_or_default(),
                name.escape_debug()
            );
        }
        text.push('\n');
    }
    let mut value = json!({"format":"asm","dialect":"listing","cpu":listing["cpu"],"lines":text.lines().count()});
    if let Some(path) = args.text("path") {
        inspect::write_file(path, text.as_bytes())?;
        value["path"] = path.into();
    } else if text.len() <= 256 * 1024 {
        value["listing"] = text.into();
    } else {
        return Err(ToolError::new("Give path for a listing over 256 KiB."));
    }
    Ok(value.into())
}
