// SPDX-License-Identifier: MPL-2.0
//! Historical results describe just the published winner. A snapshot of
//! today's candidates cannot explain a line retained from an older field.

use super::{fix_hit, hit_color, writer};
use crate::{provenance::record_json, trace::mapping_json};
use serde_json::{Value, json};
use top_host_api::{
    LspcCdByte, LspcCdHistory, LspcColor, LspcHistory, LspcLayer, LspcPublication, LspcWord, Time,
};

fn word(sample: &LspcWord, cd: bool, dropped: u64) -> Value {
    let mut missing = 3;
    let writers: Vec<_> = sample
        .writers
        .iter()
        .map(|w| {
            missing &= !w.lanes;
            let mut row = writer(&w.write);
            row["contributing_lanes"] = json!(w.lanes);
            row["instruction_edge"] = json!(w.write.instruction_edge);
            if cd {
                // The video ring's CD fetch window proves a physical address
                // only. Its local mapping key is not an overlay occurrence.
                if let Some(context) = row["producer_context"].as_object_mut() {
                    context.remove("segment");
                    context.remove("ordinal");
                }
                row["opcode"] = json!(w.opcode.map(mapping_json));
            }
            let physical = w.write.producer.and_then(|pc| {
                pc.mapping?
                    .scope
                    .at(u64::from(pc.pc))
                    .map(top_host_api::evidence::QualifiedLocation::physical_offset)
            });
            row["producer_known"] = json!(w.write.producer.is_some());
            row["producer_offset"] = json!(physical);
            row
        })
        .collect();
    let status = if missing == 0 {
        "recorded"
    } else if dropped > 0 {
        "truncated_or_pre_capture"
    } else {
        "pre_capture_or_unwritten"
    };
    let role = match (sample.bank, sample.index) {
        (Some(_), _) => "palette",
        (_, 0x8000..=0x81ff) => "scb2",
        (_, 0x8200..=0x83ff) => "scb3",
        (_, 0x8400..=0x85ff) => "scb4",
        (_, 0x7000..=0x74ff) => "fix_map",
        (_, 0x7500..=0x75ff) => "fix_bank",
        (_, index) if index & 1 == 0 => "scb1_tile",
        _ => "scb1_attr",
    };
    json!({"role":role, "index":sample.index, "bank":sample.bank, "word":sample.word,
        "writers":writers, "missing_lanes":missing, "status":status})
}

fn cd_byte(byte: &LspcCdByte) -> Value {
    let generation = byte
        .generation
        .map(|id| json!({"segment":id.segment.0.to_string(), "ordinal":id.ordinal.to_string()}));
    json!({"store":byte.store.0,"offset":byte.offset,"generation":generation,
        "transfer":byte.transfer.as_ref().map(record_json),"opcode":byte.opcode.map(mapping_json),
        "generation_known":generation.is_some(),"transfer_known":byte.transfer.is_some()})
}

fn overlays(cd: &LspcCdHistory) -> Value {
    let counters = cd
        .provenance
        .map(|c| json!({"evicted":c.evicted,"dropped":c.dropped,"gaps":c.gaps}));
    json!({"provenance":counters,"overlay_evicted":cd.overlay_evicted,
        "overlay_dropped":cd.overlay_dropped,"lost_continuity":cd.lost_continuity,
        "graphics":cd.graphics.iter().map(cd_byte).collect::<Vec<_>>(),
        "palette":cd.palette.iter().map(cd_byte).collect::<Vec<_>>()})
}

fn winner(pixel: &LspcPublication, x: usize, cd: bool, bank: u8) -> Value {
    let color = hit_color(
        bank,
        LspcColor {
            index: pixel.palette.index,
            word: pixel.palette.word,
        },
    );
    match &pixel.layer {
        LspcLayer::Backdrop => json!({"layer":"backdrop","color":color}),
        LspcLayer::Unknown => json!({"layer":null,"color":color}),
        LspcLayer::Fix(source, fix) => fix_hit(fix, bank, *source, x, pixel.logical_y),
        LspcLayer::Sprite(s) => json!({
            "layer":"sprite", "color":color, "strip":s.strip, "slot":s.slot,
            "scb1":s.scb1, "programmed":s.programmed, "fetched":s.fetched,
            "row":s.row, "column":s.column, "store":if cd {"sprite_ram"} else {"c"},
            "physical":{"tile_base":s.tile_base,"tile_bytes":128,"planes":s.planes,"bit":s.bit}
        }),
    }
}

pub(super) fn describe(history: &LspcHistory, x: usize, y: usize, cut: Time, cd: bool) -> Value {
    let mut out = json!({
        "mode":"historical", "x":x, "y":y, "masterClock":cut.edge, "clock_domain":format!("{:?}",cut.domain),
        "tracking":history.tracking,"covered_from":history.from.map(|t|t.edge),"dropped":history.dropped,
        "winner":null,"pixel":null,
    });
    let Some(pixel) = &history.pixel else {
        out["status"] = json!(if history.tracking {
            "no_retained_publication"
        } else {
            "capture_off"
        });
        return out;
    };
    let Some(bank) = pixel.palette.bank else {
        out["status"] = json!("missing_palette_bank");
        return out;
    };
    let layer = winner(pixel, x, cd, bank);
    out["winner"] = layer["layer"].clone();
    out["pixel"] = layer;
    out["status"] = json!(if matches!(pixel.layer, LspcLayer::Unknown) {
        "missing_preparation"
    } else {
        "published"
    });
    out["logical_y"] = json!(pixel.logical_y);
    out["shadow"] = json!(pixel.shadow);
    out["cartridge_slot"] = json!(pixel.cartridge);
    out["preparation"] = json!(pixel.preparation.map(|t| t.edge));
    out["prepared_y"] = json!(pixel.prepared_y);
    out["publication"] = json!(pixel.published.edge);
    out["vram"] = Value::Array(
        pixel
            .vram
            .iter()
            .map(|w| word(w, cd, history.dropped))
            .collect(),
    );
    out["palette"] = word(&pixel.palette, cd, history.dropped);
    if cd {
        out["cd"] = json!(history.cd.as_ref().map(overlays));
        out["overlay_capture"] = json!(history.cd.is_some());
        out["provenance_capture"] =
            json!(history.cd.as_ref().is_some_and(|c| c.provenance.is_some()));
    }
    out
}
