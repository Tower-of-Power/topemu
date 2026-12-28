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
