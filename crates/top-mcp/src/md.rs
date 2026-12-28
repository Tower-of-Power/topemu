// SPDX-License-Identifier: MPL-2.0
//! Passive Mega Drive inspection. Only the requested bytes cross the probe boundary.

use std::ops::Range;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::DebugError;
use top_probe::listing::{self, Cpu};

use crate::{
    Result, Server, ToolError,
    args::{Args, parse_number},
    inspect::{hex, write_file},
    server::Output,
};

const RAM_LEN: usize = 0x2000;

fn selection(args: &Args) -> Result<Range<usize>> {
    let start = usize::try_from(args.int("offset").unwrap_or(0))
        .ok()
        .filter(|&offset| offset < RAM_LEN)
        .ok_or_else(|| ToolError::new("Sound RAM offset must be below 0x2000."))?;
    let remaining = (RAM_LEN - start) as u64;
    let length = args.count("length", remaining, remaining)?;
    Ok(start..start + usize::try_from(length).expect("at most 8 KiB"))
}

fn entry_points(args: &Args, range: &Range<usize>) -> Result<Vec<usize>> {
    let Some(value) = args.any("entry_points") else {
        return Ok(vec![range.start]);
    };
    let entries = value
        .as_array()
        .filter(|entries| !entries.is_empty() && entries.len() <= range.len())
        .ok_or_else(|| {
            ToolError::new("Expected a nonempty array with at most one entry per byte.")
        })?;
    let mut points = Vec::with_capacity(entries.len());
    for entry in entries {
        let number = entry
            .as_u64()
            .or_else(|| parse_number(entry.as_str()?))
            .ok_or_else(|| ToolError::new("Each entry point must be a non-negative integer."))?;
        let point = usize::try_from(number)
            .ok()
            .filter(|n| range.contains(n))
            .ok_or_else(|| ToolError::new("Entry point outside the selected Sound RAM range."))?;
        points.push(point);
    }
    points.sort_unstable();
    points.dedup();
    if points.len() != entries.len() {
        return Err(ToolError::new("Duplicate Sound RAM entry point."));
    }
    Ok(points)
}

// A boundary can split even a prefix train. Give the decoder only the
// current span so it cannot consume a later entry or wrap into the mirror.
fn listing(start: usize, bytes: &[u8], points: &[usize]) -> (Vec<Value>, Vec<Value>) {
    let mut rows = Vec::new();
    let mut gaps = Vec::new();
    let mut pc = points[0];
    if pc > start {
        gaps.push(json!({
            "offset": start, "length": pc - start, "hex": hex(&bytes[..pc - start]),
            "reason": "before_first_entry",
        }));
    }
    for end in points[1..].iter().copied().chain([start + bytes.len()]) {
        while pc < end {
            let span = &bytes[pc - start..end - start];
            let address = u32::try_from(pc).expect("physical Sound RAM offset");
            let Some(row) = listing::decode(Cpu::Z80, address, span) else {
                gaps.push(json!({
                    "offset": pc, "length": span.len(), "hex": hex(span), "reason": "truncated",
                }));
                pc = end;
                break;
            };
            rows.push(json!({
                "pc": row.pc, "hex": hex(row.bytes), "instruction": row.instruction,
            }));
            pc += row.bytes.len();
        }
    }
    (rows, gaps)
}

pub(crate) fn dump_z80_driver(server: &mut Server, args: &Args) -> Result<Output> {
    let range = selection(args)?;
    let points = entry_points(args, &range)?;
    let start = range.start;
    let end = range.end;
    let (cut, bytes) = server.session()?.probe(move |probe| {
        let (cut, ram) = probe
            .md_ext()
            .ok_or(DebugError::Unsupported)?
            .md_sound_ram()?;
        if ram.len() != RAM_LEN {
            return Err(DebugError::Unavailable.into());
        }
        Ok((cut, ram[range].to_vec()))
    })?;
    let (rows, gaps) = listing(start, &bytes, &points);
    let mut result = json!({
        "cut": {"domain": format!("{:?}", cut.domain), "edge": cut.edge},
        "valid_range": {"start": start, "end_exclusive": end},
        "sha256": hex(&Sha256::digest(&bytes)),
        "entry_points": points, "rows": rows, "gaps": gaps,
    });
    if let Some(path) = args.text("path") {
        write_file(path, &bytes)?;
        result["path"] = path.into();
    }
    Ok(result.into())
}
