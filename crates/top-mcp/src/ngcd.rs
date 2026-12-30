// SPDX-License-Identifier: MPL-2.0
//! Passive Neo Geo CD board state and optional program DMA history.

use serde_json::{Value, json};
use top_host_api::{
    DebugError, NeoBusView, NeoDma, NeoDmaMode, NeoDmaOutcome, NeoDmaSource, NeoDmaTarget,
    NgcdDriveState, NgcdState, neo_irq_names,
};

use crate::{Result, Server, ToolError, args::Args, server::Output};

pub(crate) fn state(server: &mut Server, args: &Args) -> Result<Output> {
    let from = usize::try_from(args.int("from").unwrap_or(0))
        .map_err(|_| ToolError::new("DMA history offset is too large."))?;
    let limit = usize::try_from(args.count("limit", 16, 64)?).unwrap_or(64);
    let (current, bus) = server.session()?.probe(|probe| {
        let cd = probe.ngcd_ext().ok_or_else(|| {
            ToolError::new("ngcd.state requires an admitted Neo Geo CD session. AES and MVS have no CD controller.")
        })?;
        let current = cd.ngcd_state()?;
        let bus = match cd.neo_bus_view() {
            Ok(view) => Some(view),
            Err(DebugError::Unavailable) => None,
            Err(error) => return Err(error.into()),
        };
        Ok((current, bus))
    })?;
    let mut result = snapshot(&current);
    result["history"] = history(bus.as_ref(), from, limit);
    Ok(result.into())
}

fn snapshot(state: &NgcdState) -> Value {
    let drive = state.drive;
    let status = match drive.state {
        NgcdDriveState::TrayOpen => "tray_open",
        NgcdDriveState::NoDisc => "no_disc",
        NgcdDriveState::Stopped => "stopped",
        NgcdDriveState::Playing => "playing",
        NgcdDriveState::Paused => "paused",
        NgcdDriveState::Toc => "toc",
        NgcdDriveState::End => "end",
        _ => "unknown",
    };
    let decoder = state.decoder;
    json!({
        "cut": state.cut.edge,
        "upload_area": state.upload_area,
        "sprite_bank": state.sprite_bank, "pcm_bank": state.pcm_bank,
        "bus_requests": {
            "sprite": state.requests & 1 != 0, "pcm": state.requests & 2 != 0,
            "z80": state.requests & 4 != 0, "fix": state.requests & 8 != 0,
        },
        "vector_source": if state.rom_vectors { "system_rom" } else { "program_ram" },
        "irq": {
            "cd_mask": state.cd_mask, "status": state.irq_status,
            "pending": state.irq_pending, "sources": neo_irq_names(state.irq_pending),
        },
        "drive": {
            "status": status, "tray_open": drive.state == NgcdDriveState::TrayOpen,
            "inserted": state.inserted, "track": drive.track, "lba": drive.lba, "audio": drive.audio,
        },
        "decoder": {
            "ar": decoder.ar, "ifctrl": decoder.ifctrl, "ifstat": decoder.ifstat,
            "ctrl0": decoder.ctrl0, "ctrl1": decoder.ctrl1, "deci": decoder.deci,
            "head": decoder.head, "pt": decoder.pt, "wa": decoder.wa,
            "transfer": {
                "dac": decoder.dac, "dbc": decoder.dbc,
                "armed": decoder.armed, "end": decoder.end,
            },
        },
        "dma": {
            "status": state.dma_status, "held": state.release_edge.is_some(),
            "release_edge": state.release_edge,
        },
    })
}

fn history(bus: Option<&NeoBusView>, from: usize, limit: usize) -> Value {
    let Some(bus) = bus else {
        return json!({"available": false, "records": [], "dropped_dma": null, "gaps": null});
    };
    let records: Vec<_> = bus
        .dma
        .iter()
        .rev()
        .skip(from)
        .take(limit)
        .map(record)
        .collect();
    let next = from.saturating_add(records.len());
    json!({
        "available": true, "epoch": bus.epoch, "gaps": bus.gaps, "dropped_dma": bus.dropped_dma,
        "retained": bus.dma.len(), "from": from, "next": (next < bus.dma.len()).then_some(next),
        "records": records,
    })
}

pub(crate) fn record(dma: &NeoDma) -> Value {
    let outcome = match dma.outcome {
        NeoDmaOutcome::Applied => "applied",
        NeoDmaOutcome::Unarmed => "unarmed",
        NeoDmaOutcome::Unsupported => "unsupported",
        NeoDmaOutcome::ZeroCount => "zero_count",
    };
    let mode = dma.mode.map(|mode| match mode {
        NeoDmaMode::Fill => "fill",
        NeoDmaMode::Copy => "copy",
        NeoDmaMode::Expand => "expand",
        NeoDmaMode::DecoderCopy => "decoder_copy",
        NeoDmaMode::DecoderExpand => "decoder_expand",
        NeoDmaMode::AddressWords => "address_words",
        NeoDmaMode::AddressBytes => "address_bytes",
        _ => "unknown",
    });
    let target = dma.target.map(target_name);
    let source = match dma.source {
        NeoDmaSource::Generated => json!({"kind": "generated"}),
        NeoDmaSource::Memory { address } => json!({"kind": "memory", "address": address}),
        NeoDmaSource::Decoder { dac, dbc } => json!({"kind": "decoder", "dac": dac, "dbc": dbc}),
    };
    json!({
        "seq": dma.seq, "at": dma.at.edge, "outcome": outcome, "mode": mode,
        "target": target, "source": source, "destination": dma.destination,
        "source_lba": dma.source_lba, "source_last_lba": dma.source_last_lba,
        "programmed": dma.programmed, "words": dma.words, "stored_words": dma.stored_words(),
        "release_edge": dma.release_edge, "hold_ticks": dma.hold_ticks, "parked_ticks": dma.parked_ticks,
    })
}

pub(crate) fn target_name(target: NeoDmaTarget) -> &'static str {
    match target {
        NeoDmaTarget::Program => "program",
        NeoDmaTarget::Palette => "palette",
        NeoDmaTarget::Sprite => "sprite",
        NeoDmaTarget::Pcm => "pcm",
        NeoDmaTarget::Fix => "fix",
        NeoDmaTarget::SoundRam => "sound_ram",
        _ => "unknown",
    }
}

pub(crate) const SEGMENT: crate::args::Param = crate::args::Param::new(
    "segment",
    crate::args::Kind::Text,
    "NGCD continuity segment from ngcd.overlays. Pair with generation.",
);
pub(crate) const GENERATION: crate::args::Param = crate::args::Param::new(
    "generation",
    crate::args::Kind::Text,
    "NGCD installation ordinal as a decimal string. Pair with segment.",
);

pub(crate) fn selection(args: &Args) -> Result<Option<top_host_api::evidence::OccurrenceId>> {
    use top_host_api::evidence::{ContinuitySegment, OccurrenceId};
    match (args.any("segment"), args.any("generation")) {
        (None, None) => Ok(None),
        (Some(segment), Some(ordinal)) => Ok(Some(OccurrenceId {
            segment: ContinuitySegment(crate::evidence::decimal(segment)?),
            ordinal: crate::evidence::decimal(ordinal)?,
        })),
        _ => Err(ToolError::new(
            "Select both segment and generation from ngcd.overlays.",
        )),
    }
}

fn range(span: top_host_api::evidence::PhysicalSpan) -> Value {
    json!({"store":span.store.0,"start":span.start.to_string(),"end":span.end.to_string()})
}

fn installation(image: &top_host_api::NgcdOverlay, lost: bool) -> Value {
    let id = image.generation.occurrence;
    let mut row = range(image.span);
    row["segment"] = id.segment.0.to_string().into();
    row["generation"] = id.ordinal.to_string().into();
    row["sha256"] = json!(image.generation.digest.map(|d| crate::inspect::hex(&d.0)));
    row["status"] = match image.active.as_slice() {
        [] if lost => "unknown",
        [] => "superseded",
        [piece] if *piece == image.span => "active",
        _ => "partial",
    }
    .into();
    row["active_ranges"] = image.active.iter().copied().map(range).collect();
    row["origin"] = json!({
        "kind":image.writer.map_or("sample",top_host_api::provenance::TransferKind::as_str),
        "producer":image.event.producer.0,"at":image.event.at.edge.to_string(),
        "ordinal":image.event.ordinal,"pc":image.pc,"source":image.source.map(range)
    });
    row["label"] = json!(image.label);
    row
}

pub(crate) fn overlays(server: &mut Server, args: &Args) -> Result<Output> {
    let from = usize::try_from(args.int("from").unwrap_or(0))
        .map_err(|_| ToolError::new("Overlay offset is too large."))?;
    let limit = usize::try_from(args.count("limit", 16, 64)?).unwrap_or(64);
    let store = args.int("store");
    if !matches!(store, None | Some(2 | 4..=8)) {
        return Err(ToolError::new("Select NGCD RAM store 2 or 4 through 8."));
    }
    let history = server.session()?.probe(|probe| {
        let cd = probe
            .ngcd_ext()
            .ok_or_else(|| ToolError::new("ngcd.overlays requires a Neo Geo CD session."))?;
        Ok(cd.ngcd_overlays()?)
    })?;
    let selected: Vec<_> = history
        .images
        .iter()
        .filter(|i| store.is_none_or(|s| s == u64::from(i.span.store.0)))
        .collect();
    let records: Vec<_> = selected
        .iter()
        .skip(from)
        .take(limit)
        .copied()
        .map(|image| installation(image, history.lost_continuity))
        .collect();
    let next = from.saturating_add(records.len());
    Ok(json!({
        "cut":history.cut.edge.to_string(),"segment":history.segment.0.to_string(),
        "retained":selected.len(),"from":from,"next":(next < selected.len()).then_some(next),
        "dropped":history.dropped.to_string(),"evicted":history.evicted.to_string(),
        "lost_continuity":history.lost_continuity,"records":records
    })
    .into())
}

pub(crate) fn listing(
    probe: &dyn top_host_api::Probe,
    source: top_host_api::SourceId,
    id: top_host_api::evidence::OccurrenceId,
    mut pc: u32,
    count: usize,
) -> Result<Vec<top_host_api::ListingLine>> {
    use top_probe::listing::{self, Cpu};
    let history = probe
        .ngcd_ext()
        .ok_or(DebugError::Unsupported)?
        .ngcd_overlays()?;
    let image = history
        .images
        .iter()
        .find(|i| i.generation.occurrence == id)
        .ok_or_else(|| ToolError::new("Unknown or evicted NGCD generation."))?;
    let cpu = match (source, image.span.store.0) {
        (top_session::M68K, 2) => Cpu::M68k,
        (top_session::Z80, 8) => Cpu::Z80,
        _ => {
            return Err(ToolError::new(
                "The selected CPU does not execute this overlay.",
            ));
        }
    };
    let offset = u64::from(pc)
        .checked_sub(image.span.start)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < image.bytes.len())
        .ok_or(DebugError::InvalidTarget)?;
    let mut bytes = &image.bytes[offset..];
    let mut lines = Vec::new();
    for _ in 0..count {
        let Some(row) = listing::decode(cpu, pc, bytes) else {
            break;
        };
        lines.push(top_host_api::ListingLine {
            pc,
            bytes: row.bytes.to_vec(),
            text: row.instruction,
            label: None,
            target: None,
        });
        let len = row.bytes.len();
        bytes = &bytes[len..];
        pc += u32::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
    }
    if lines.is_empty() {
        return Err(ToolError::new(
            "The retained extent has no complete instruction at this address.",
        ));
    }
    Ok(lines)
}
