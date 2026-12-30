// SPDX-License-Identifier: MPL-2.0
//! Passive Neo Geo cartridge and CD tools. Each call decodes one owned snapshot.

mod history;

use std::ops::Range;

use serde_json::{Value, json};
use top_host_api::{
    DebugError, LSPC_FIX_COLUMNS, LSPC_FIX_ROWS, LSPC_LINE_LIMIT, LSPC_SPRITES, LspcColor,
    LspcFixBanking, LspcFixHit, LspcFixSource, LspcSpriteHit, LspcSpriteStore, LspcView,
};
use top_probe::lspc;

use crate::{
    Result, Server, ToolError,
    args::Args,
    inspect::{lspc_json, view_counters},
    server::Output,
};

fn snapshot(server: &mut Server) -> Result<LspcView> {
    server.session()?.probe(|probe| {
        probe
            .lspc()
            .ok_or_else(|| ToolError::from(DebugError::Unsupported))
    })
}

fn index(args: &Args, name: &str, default: usize, bounds: &Range<usize>) -> Result<usize> {
    let Some(value) = args.int(name) else {
        return Ok(default);
    };
    usize::try_from(value)
        .ok()
        .filter(|n| bounds.contains(n))
        .ok_or_else(|| {
            ToolError(format!(
                "`{name}` must be from {} to {}.",
                bounds.start,
                bounds.end - 1
            ))
        })
}

/// Clip only omitted dimensions at the edge. An explicit range must fit.
fn page(
    args: &Args,
    origin: &str,
    size: &str,
    bounds: &Range<usize>,
    default: usize,
    limit: usize,
) -> Result<Range<usize>> {
    let start = index(args, origin, bounds.start, bounds)?;
    let max = limit.min(bounds.end - start);
    let count = index(args, size, default.min(max), &(1..max + 1))?;
    Ok(start..start + count)
}

fn fix_source(source: LspcFixSource) -> &'static str {
    match source {
        LspcFixSource::Cartridge => "s",
        LspcFixSource::Board => "sfix",
        LspcFixSource::Cd => "cd",
    }
}

fn fix_banking(banking: LspcFixBanking) -> &'static str {
    match banking {
        LspcFixBanking::None => "none",
        LspcFixBanking::PerLine => "per_line",
        LspcFixBanking::PerTile => "per_tile",
    }
}

pub(crate) fn inspect(server: &mut Server, args: &Args) -> Result<Output> {
    let view = snapshot(server)?;
    let lines = lspc::visible_lines(view.mode_read);
    let line = index(args, "line", 0, &(0..lines.len()))?;
    let strips = lspc::strips(&view.vram);
    let logical_y = lines.start + line;
    let (kept, dropped) = lspc::line_strips(&strips, logical_y);
    let sprite_store = match view.sprite_store {
        LspcSpriteStore::Cartridge => "c",
        LspcSpriteStore::Cd => "cd",
    };
    Ok(json!({
        "counters": lspc_json(view_counters(&view)),
        "hsync": view.hsync, "vsync": view.vsync,
        "video_enabled": view.video_enabled, "sprites_disabled": view.sprites_disabled,
        "fix_disabled": view.fix_disabled, "shadow": view.shadow,
        "palette_bank": u8::from(view.palette_bank),
        "sprite_store": sprite_store, "sprite_tiles": view.sprite_tiles,
        "fix_source": fix_source(view.fix_source), "fix_banking": fix_banking(view.fix_banking),
        "fix_tiles": view.fix_tiles,
        "line_limit": LSPC_LINE_LIMIT, "line_counts": lspc::line_counts(&strips, view.mode_read),
        "line": line, "logical_y": logical_y, "kept": kept, "dropped": dropped,
    })
    .into())
}

fn sprite(view: &LspcView, strip: &lspc::Strip) -> Value {
    let rows: Vec<_> = (0..lspc::SPRITE_ROWS)
        .map(|row| {
            let tile = lspc::sprite_row(
                &view.vram,
                strip.index,
                row,
                view.animation,
                view.substitution_disabled,
            );
            json!({
                "row": row, "scb1": tile.scb1, "programmed": tile.programmed, "fetched": tile.fetched,
                "palette": tile.palette, "horizontal_flip": tile.horizontal_flip(),
                "vertical_flip": tile.vertical_flip(), "eight_frame": tile.eight_frame(),
                "four_frame": tile.four_frame(),
            })
        })
        .collect();
    json!({
        "index": strip.index, "scb2": strip.scb2, "scb3": strip.scb3, "scb4": strip.scb4,
        "sticky": strip.sticky, "chain_from": strip.chain_from,
        "x": strip.x, "y": strip.y, "height": strip.height, "width": strip.width,
        "h_shrink": strip.h_shrink, "v_shrink": strip.v_shrink, "rows": rows,
    })
}

pub(crate) fn sprites(server: &mut Server, args: &Args) -> Result<Output> {
    let range = page(args, "start", "count", &(1..LSPC_SPRITES + 1), 1, 8)?;
    let view = snapshot(server)?;
    // A sticky strip can inherit from a head outside this page.
    let strips = lspc::strips(&view.vram);
    let page: Vec<_> = strips[range.start - 1..range.end - 1]
        .iter()
        .map(|strip| sprite(&view, strip))
        .collect();
    Ok(json!({
        "start": range.start, "count": range.len(), "total": LSPC_SPRITES,
        "animation": view.animation, "substitution_disabled": view.substitution_disabled,
        "strips": page,
    })
    .into())
}

pub(crate) fn fix(server: &mut Server, args: &Args) -> Result<Output> {
    let columns = page(
        args,
        "column",
        "width",
        &(0..LSPC_FIX_COLUMNS),
        8,
        LSPC_FIX_COLUMNS,
    )?;
    let rows = page(args, "row", "height", &(0..LSPC_FIX_ROWS), 4, LSPC_FIX_ROWS)?;
    let view = snapshot(server)?;
    let mut cells = Vec::with_capacity(columns.len() * rows.len());
    for row in rows.clone() {
        for column in columns.clone() {
            let cell = lspc::fix_cell(&view.vram, &view.fix_banks, column, row);
            cells.push(json!({
                "column": cell.column, "row": cell.row, "word": cell.word,
                "tile": cell.tile, "palette": cell.palette, "bank": cell.bank,
            }));
        }
    }
    Ok(json!({
        "column": columns.start, "row": rows.start, "width": columns.len(), "height": rows.len(),
        "fix_source": fix_source(view.fix_source), "fix_banking": fix_banking(view.fix_banking),
        "cells": cells,
    })
    .into())
}

pub(crate) fn palette(server: &mut Server, args: &Args) -> Result<Output> {
    let range = page(args, "start", "count", &(0..lspc::PALETTE_WORDS), 16, 256)?;
    let view = snapshot(server)?;
    let bank = index(args, "bank", usize::from(view.palette_bank), &(0..2))?;
    let entries: Vec<_> = range
        .clone()
        .map(|i| {
            let word = lspc::palette_word(&view.palette, bank != 0, i);
            json!({
                "index": i, "palette": i / 16, "pen": i % 16, "word": word,
                "dark": lspc::dark(word), "rgb5": lspc::rgb5(word),
                "rgb": lspc::present(word, view.shadow),
            })
        })
        .collect();
    Ok(json!({
        "bank": bank, "shadow": view.shadow, "start": range.start,
        "count": range.len(), "total": lspc::PALETTE_WORDS, "entries": entries,
    })
    .into())
}

fn hit_color(bank: u8, color: LspcColor) -> Value {
    json!({
        "bank": bank, "index": color.index, "palette": color.index / 16,
        "pen": color.pen(), "word": color.word, "dark": lspc::dark(color.word),
    })
}

fn controls(index: usize, words: [u16; 3]) -> Value {
    json!({
        "index": index,
        "scb2": {"address": 0x8000 + index, "word": words[0]},
        "scb3": {"address": 0x8200 + index, "word": words[1]},
        "scb4": {"address": 0x8400 + index, "word": words[2]},
    })
}

fn sprite_hit(s: &LspcSpriteHit, bank: u8, cd: bool) -> Value {
    let base = s.index * 64 + s.slot * 2;
    let attr = s.scb1[1];
    let physical = s.physical.map(|(tile_base, planes, bit)| {
        json!({
            "tile_base": tile_base, "tile_bytes": 128, "planes": planes, "bit": bit,
        })
    });
    json!({
        "layer": "sprite", "strip": s.index, "transparent": s.color.pen() == 0,
        "color": hit_color(bank, s.color),
        "controls": controls(s.index, s.controls),
        "chain_from": s.chain.map(|(i, words)| controls(i, words)),
        "x": s.x, "y": s.y, "width": s.width, "height": s.height,
        "h_shrink": s.width - 1, "v_shrink": s.zoom,
        "l0": {"table": s.zoom, "row": s.lookup, "offset": s.zoom * 256 + s.lookup,
            "value": s.value, "mirrored": s.mirrored},
        "slot": s.slot, "scb1": {"addresses": [base, base + 1], "words": s.scb1},
        "horizontal_flip": attr & 1 != 0, "vertical_flip": attr & 2 != 0,
        "four_frame": attr & 4 != 0, "eight_frame": attr & 8 != 0,
        "programmed": s.programmed, "fetched": s.fetched,
        "row": s.row, "column": s.column,
        "store": if cd { "sprite_ram" } else { "c" }, "physical": physical,
    })
}

fn fix_hit(f: &LspcFixHit, bank: u8, source: LspcFixSource, x: usize, y: usize) -> Value {
    let markers: Vec<_> = f
        .markers
        .iter()
        .map(|&(address, word)| json!({"address": address, "word": word}))
        .collect();
    let physical = f.physical.map(|(tile_base, byte, nibble)| {
        json!({
            "tile_base": tile_base, "tile_bytes": 32, "byte": byte, "nibble": nibble,
        })
    });
    json!({
        "layer": "fix", "transparent": f.color.pen() == 0, "color": hit_color(bank, f.color),
        "cell": {"column": x / 8, "row": y / 8, "address": 0x7000 + x / 8 * 32 + y / 8,
            "word": f.cell, "tile": f.cell & 0x0fff, "bank": f.bank},
        "markers": markers, "row": y % 8, "column": x % 8,
        "store": if source == LspcFixSource::Cd { "fix_ram" } else { fix_source(source) },
        "physical": physical,
    })
}

pub(crate) fn hit_test(server: &mut Server, args: &Args) -> Result<Output> {
    let historical = match args.text("mode").unwrap_or("snapshot") {
        "snapshot" => false,
        "historical" | "history" => true,
        _ => return Err(ToolError::new("Use snapshot, historical or history.")),
    };
    let x = index(args, "x", 0, &(0..320))?;
    let y = index(args, "y", 0, &(0..256))?;
    let session = server.session()?;
    let cut = session.machine.cut();
    if historical {
        return session
            .probe(move |probe| {
                let history = probe
                    .lspc_ext()
                    .ok_or(DebugError::Unsupported)?
                    .lspc_history(x, y)
                    .ok_or_else(|| ToolError::new("Pixel outside the native aperture."))?;
                Ok(history::describe(
                    &history,
                    x,
                    y,
                    cut,
                    probe.ngcd_ext().is_some(),
                ))
            })
            .map(Into::into);
    }
    let hit = session.probe(move |probe| {
        probe
            .lspc_ext()
            .ok_or(DebugError::Unsupported)?
            .lspc_hit_test(x, y)
            .ok_or_else(|| ToolError::new("Pixel outside the native aperture."))
    })?;
    let bank = hit.palette_bank;
    let mut candidates = vec![json!({
        "layer": "backdrop", "transparent": false, "color": hit_color(bank, hit.backdrop),
    })];
    let cd = hit.fix_source == LspcFixSource::Cd;
    candidates.extend(hit.sprites.iter().map(|s| sprite_hit(s, bank, cd)));
    if let Some(fix) = &hit.fix {
        candidates.push(fix_hit(fix, bank, hit.fix_source, x, hit.logical_y));
    }
    Ok(json!({
        "mode": "snapshot", "masterClock": cut.edge, "clock_domain": format!("{:?}", cut.domain),
        "x": x, "y": y, "logical_y": hit.logical_y, "counters": lspc_json(hit.counters),
        "video_enabled": hit.video_enabled, "shadow": hit.shadow,
        "sprites_disabled": hit.sprites_disabled, "fix_disabled": hit.fix.is_none(),
        "fix_source": fix_source(hit.fix_source), "fix_banking": fix_banking(hit.fix_banking),
        "winner_index": hit.winner, "winner": candidates[hit.winner]["layer"],
        "candidates": candidates,
    })
    .into())
}

fn writer(row: &top_host_api::NeoGeoVideoWrite) -> Value {
    let mut value = json!({
        "region": if row.bank.is_some() { "palette" } else { "vram" },
        "bank": row.bank, "index": row.index,
        "byte_offset": u32::from(row.index) * 2 + u32::from(row.bank.unwrap_or(0)) * 8192 + u32::from(row.lanes == 1),
        "lanes": row.lanes, "value": row.value,
        "bus_time": row.at.edge,
        "writer": if row.dma_beat.is_some() { "cd_dma" } else { "m68k" },
        "dma_beat": row.dma_beat,
    });
    crate::neo_debug::producer(&mut value, row.producer);
    value
}

pub(crate) fn writes(server: &mut Server, args: &Args) -> Result<Output> {
    use top_host_api::{NeoGeoVideoQuery, NeoGeoVideoRegion};

    let bank = args
        .int("bank")
        .map(|n| {
            u8::try_from(n)
                .ok()
                .filter(|b| *b <= 1)
                .ok_or_else(|| ToolError::new("Palette bank must be 0 or 1."))
        })
        .transpose()?;
    let region = match args.text("region") {
        Some("vram") if bank.is_none() => Some(NeoGeoVideoRegion::Vram),
        Some("palette") => Some(NeoGeoVideoRegion::Palette),
        None => bank.map(|_| NeoGeoVideoRegion::Palette),
        _ => {
            return Err(ToolError::new(
                "Use vram or palette. Only palette accepts a bank.",
            ));
        }
    };
    let end = if region == Some(NeoGeoVideoRegion::Palette) {
        4096
    } else {
        0x8800
    };
    let range = page(args, "start", "count", &(0..end), end, end)?;
    let query = NeoGeoVideoQuery {
        region,
        bank,
        indices: u16::try_from(range.start).unwrap()..u16::try_from(range.end).unwrap(),
        offset: usize::try_from(args.int("offset").unwrap_or(0))
            .map_err(|_| ToolError::new("Invalid offset."))?,
        limit: index(args, "limit", 128, &(1..257))?,
    };
    server
        .session()?
        .probe(move |probe| {
            let family = probe.neogeo_ext().ok_or(DebugError::Unsupported)?;
            if probe.last_writer_tracking() != Some(true) {
                return Err(ToolError::new("Call memory.track_writers, then run."));
            }
            let page = family.lspc_writes(&query)?;
            let next = query.offset.saturating_add(page.writes.len());
            Ok(json!({
                "cut": page.cut.edge, "clock_domain": format!("{:?}", page.cut.domain),
                "covered_from": page.from.edge, "dropped": page.dropped,
                "matched": page.matched, "offset": query.offset,
                "next_offset": (next < page.matched).then_some(next),
                "writes": page.writes.iter().map(writer).collect::<Vec<_>>(),
            }))
        })
        .map(Into::into)
}
