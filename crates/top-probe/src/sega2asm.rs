// SPDX-License-Identifier: MPL-2.0
//! Mega Drive starter projects for `sega2asm` (RE-MD-36).
//!
//! A project names the split, sets platform and paths in `options`, and lists
//! named `segments` with a type and half-open physical byte bounds. The first
//! 512 bytes form one `header`. Only aligned code runs become `m68k`. Their
//! `code` hints use segment-relative offsets, byte lengths and safe labels.
//! Everything else stays `bin`: a table candidate does not prove a pointer
//! width or base, and VDP table membership does not prove a graphics encoding.
//! Comments preserve competing claims and original names outside that schema.
//!
//! References (single-source, high confidence in the file format):
//! - `hansbonini/sega2asm@78f37b0d`, `README.md:133-204,269-300` and
//!   `types/config.go:11-66,79-109` (schema and path resolution).
//! - `crates/top-cart/src/image.rs:18-30,439-473` (normalized cartridge header).
//! - `crates/top-host-api/src/debug/family/md.rs:53-124` (DMA byte provenance).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::fmt::Write;
use top_core::cartridge::{Header, Territories};
use top_host_api::{
    CdlFlags, DmaDestSpace, DmaKind, MdDmaProvenance, MdVdpAsset,
    evidence::{EvidenceImage, ProducerId},
};

use crate::analyze::{AnalysisResult, Evidence, RegionKind, XrefKind};

const HEADER_END: u64 = 0x200;

/// One immutable cartridge occurrence and its matching main CPU evidence.
pub struct Project<'a> {
    pub image: &'a EvidenceImage,
    pub cpu: ProducerId,
    pub analysis: Option<&'a AnalysisResult>,
    pub dma: Option<&'a MdDmaProvenance>,
}

// Keep even comment text on one ASCII line. YAML readers differ on whether
// NEL and Unicode paragraph and line separators terminate a comment.
fn quoted(text: &str) -> String {
    let mut result = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            ' '..='~' => result.push(ch),
            _ => {
                let code = u32::from(ch);
                if code <= 0xffff {
                    let _ = write!(result, "\\u{code:04x}");
                } else {
                    let _ = write!(result, "\\U{code:08x}");
                }
            }
        }
    }
    result.push('"');
    result
}

fn preamble(header: Header<'_>) -> String {
    let mut out = String::from("name: cartridge\noptions:\n  platform: genesis\n");
    let region = match header.territories() {
        Some(t) if !t.contains(Territories::EXPORT_NTSC) && !t.contains(Territories::JAPAN) => {
            "pal"
        }
        Some(t)
            if !t.contains(Territories::EXPORT_PAL) && !t.contains(Territories::DOMESTIC_PAL) =>
        {
            "ntsc"
        }
        _ => "ntsc  # Mixed or unknown territory. Check before splitting.",
    };
    let _ = writeln!(out, "  region: {region}");
    out.push_str("  basename: cartridge\n  base_path: ./out\n  target_path: ./cartridge.bin\n  header_output: true\n\n");
    for (field, bytes) in [
        ("system", header.system()),
        ("domestic", &header.bytes()[0x120..0x150]),
        ("overseas", &header.bytes()[0x150..0x180]),
        ("product", header.product()),
        ("territory", header.territory()),
    ] {
        let value = String::from_utf8_lossy(bytes);
        let _ = writeln!(
            out,
            "# {field}: {}",
            quoted(value.trim_end_matches([' ', '\0']))
        );
    }
    let (first, last) = header.rom_range();
    let _ = writeln!(
        out,
        "# declared ROM: 0x{first:08x}..=0x{last:08x}, checksum: 0x{:04x}",
        header.stored_checksum()
    );
    out.push_str("# Vector values are bus addresses, not physical file offsets.\n");
    for (slot, word) in header.bytes()[..0x100].chunks_exact(4).enumerate() {
        let value = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        let kind = match slot {
            0 => "initial_ssp",
            1 => "reset_pc",
            _ if value == 0 => continue,
            _ => "vector",
        };
        let _ = writeln!(out, "# 0x{:06x} {kind}: 0x{value:08x}", slot * 4);
    }
    out
}

#[derive(Default)]
struct Plan<'a> {
    // False ends an interval before true starts another at the same offset.
    events: Vec<(u64, bool, &'static str)>,
    symbols: BTreeSet<(u64, &'a str)>,
    functions: BTreeSet<(u64, Evidence)>,
    starts: BTreeSet<u64>,
}

impl<'a> Plan<'a> {
    fn mark(&mut self, start: u64, end: u64, role: &'static str) {
        self.events
            .extend([(start, true, role), (end, false, role)]);
    }

    fn graph(&mut self, project: &Project<'_>, graph: &'a AnalysisResult, out: &mut String) {
        let image = project.image;
        let mut targets = BTreeMap::new();
        for row in &graph.regions {
            let at = &row.location;
            if at.producer != project.cpu
                || at.store != image.store
                || at.generation != image.generation
                || at.start >= at.end
                || at.end > image.bytes.len() as u64
            {
                continue;
            }
            if let Some(name) = &row.label {
                self.symbols.insert((at.start, name));
            }
            let role = match row.kind {
                RegionKind::Code => {
                    targets.insert(row.id, at.start);
                    if row.evidence != Evidence::Observed {
                        self.starts.insert(at.start);
                    }
                    match row.evidence {
                        Evidence::Observed => "code",
                        Evidence::User => "user_code",
                        _ => "inferred_code",
                    }
                }
                RegionKind::Table => "jump_table_candidate",
                RegionKind::Data if row.evidence == Evidence::Observed => "data",
                RegionKind::Data => "inferred_data",
                RegionKind::Unknown => continue,
            };
            self.mark(at.start, at.end, role);
        }
        for link in &graph.xrefs {
            if !matches!(link.kind, XrefKind::Call | XrefKind::Callback)
                || link.to.generation != image.generation
            {
                continue;
            }
            if let Some(&offset) = targets.get(&link.to.region) {
                self.functions.insert((offset, link.evidence));
                self.starts.insert(offset);
            }
        }
        for ((reason, unit), count) in &graph.losses {
            let _ = writeln!(
                out,
                "# analysis loss: {} {} {count}",
                reason.as_str(),
                unit.as_str()
            );
        }
        if graph.stats.overlapping_instructions != 0 {
            let _ = writeln!(
                out,
                "# overlapping instructions: {}",
                graph.stats.overlapping_instructions
            );
        }
    }

    fn assets(&mut self, image: &EvidenceImage, dma: &MdDmaProvenance, out: &mut String) {
        let mut transfers = BTreeSet::new();
        let mut staged = 0;
        let mut omitted = 0;
        for row in &dma.records {
            if row.staging.is_some() {
                staged += 1;
                continue;
            }
            let Some(source) = row.transfer.source.filter(|s| {
                row.kind == DmaKind::Bus
                    && s.span.store == image.store
                    && s.len() == 1
                    && s.span.end <= image.bytes.len() as u64
                    && s.generation
                        .is_none_or(|g| g.ordinal == image.generation && g.segment == dma.segment)
            }) else {
                omitted += 1;
                continue;
            };
            let space = match row.target {
                DmaDestSpace::Cram => "cram",
                DmaDestSpace::Vsram => "vsram",
                DmaDestSpace::Vram => "vram",
            };
            transfers.insert((
                source.span.start,
                space,
                row.transfer.destination.span.start,
            ));
            let mut add = |role| self.mark(source.span.start, source.span.end, role);
            match row.asset {
                MdVdpAsset::Palette { .. } => add("palette"),
                MdVdpAsset::VerticalScroll { .. } => add("vscroll"),
                MdVdpAsset::Unclassified => add("vdp_unclassified"),
                MdVdpAsset::Vram {
                    plane_a,
                    plane_b,
                    window,
                    sprite,
                    hscroll_word,
                    tile,
                    ..
                } => {
                    let mut classified = false;
                    for (index, role) in [
                        (plane_a, "plane_a"),
                        (plane_b, "plane_b"),
                        (window, "window"),
                        (sprite, "sprite"),
                        (hscroll_word, "hscroll"),
                        (tile, "tile_candidate"),
                    ] {
                        if index.is_some() {
                            classified = true;
                            add(role);
                        }
                    }
                    if !classified {
                        add("vdp_unclassified");
                    }
                }
            }
        }
        for (src, space, dest) in transfers {
            let _ = writeln!(out, "# DMA 0x{src:06x} -> {space} 0x{dest:06x}");
        }
        let counts = dma.counters;
        let _ = writeln!(
            out,
            "# DMA omitted: work_ram_staged={staged} other={omitted}"
        );
        let _ = writeln!(
            out,
            "# DMA history: evicted={} dropped={} gaps={}",
            counts.evicted, counts.dropped, counts.gaps
        );
        out.push_str(
            "# VDP roles are inferred from destinations. Tile candidates may overlap tables.\n",
        );
    }
}

struct Run {
    start: u64,
    end: u64,
    roles: Vec<&'static str>,
}

impl Run {
    fn kind(&self) -> &'static str {
        if self.start < HEADER_END {
            "header"
        } else if self
            .roles
            .iter()
            .any(|r| matches!(*r, "code" | "user_code" | "inferred_code"))
        {
            "m68k"
        } else {
            "bin"
        }
    }
}

// Sweep only observed boundaries, even for large sparse cartridge images.
// Multiplicity matters when two overlapping claims end at different offsets.
fn runs(events: &mut [(u64, bool, &'static str)]) -> Vec<Run> {
    events.sort_unstable();
    let mut active = BTreeMap::<&'static str, usize>::new();
    let mut result = Vec::<Run>::new();
    let mut start = 0;
    for &(end, begin, role) in events.iter() {
        if start < end {
            let roles = active.keys().copied().collect::<Vec<_>>();
            if let Some(last) = result.last_mut().filter(|last| last.roles == roles) {
                last.end = end;
            } else {
                result.push(Run { start, end, roles });
            }
            start = end;
        }
        if begin {
            *active.entry(role).or_default() += 1;
        } else if let Some(count) = active.get_mut(role) {
            *count -= 1;
            if *count == 0 {
                active.remove(role);
            }
        }
    }
    result
}

fn segment(out: &mut String, group: &[Run], hints: &BTreeMap<u64, String>) {
    let first = &group[0];
    let start = first.start;
    let end = group[group.len() - 1].end;
    let mut kind = first.kind();
    if kind == "m68k" && (start | end) & 1 != 0 {
        out.push_str("  # Unaligned code extent retained as binary.\n");
        kind = "bin";
    }
    for run in group {
        if !run.roles.is_empty() {
            let overlap = if run.roles.len() > 1 { "overlap: " } else { "" };
            let _ = writeln!(
                out,
                "  # 0x{:06x}..0x{:06x} {overlap}{}",
                run.start,
                run.end,
                run.roles.join(", ")
            );
        }
    }
    let name = match kind {
        "header" => String::from("header"),
        "m68k" => format!("code_{start:06x}"),
        _ => format!("{}_{start:06x}", first.roles.first().unwrap_or(&"raw")),
    };
    let _ = writeln!(
        out,
        "  - name: {name}\n    type: {kind}\n    start: 0x{start:06x}\n    end: 0x{end:06x}"
    );
    if kind == "m68k" {
        let mut labels = hints.range(start..end).peekable();
        if labels.peek().is_some() {
            out.push_str("    hints:\n");
        }
        while let Some((&at, label)) = labels.next() {
            let next = labels.peek().map_or(end, |item| *item.0);
            let _ = writeln!(
                out,
                "      - offset: 0x{:06x}\n        type: code\n        length: {}\n        label: {label}",
                at - start,
                next - at
            );
        }
    }
}

impl Plan<'_> {
    fn render(&mut self, out: &mut String) {
        let mut hints = BTreeMap::new();
        for &(at, name) in &self.symbols {
            let _ = writeln!(out, "# symbol 0x{at:06x}: {}", quoted(name));
            if at & 1 == 0 && self.starts.contains(&at) {
                let safe: String = name
                    .chars()
                    .take(48)
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                hints
                    .entry(at)
                    .or_insert_with(|| format!("loc_{at:06x}_{safe}"));
            }
        }
        for &(at, evidence) in &self.functions {
            let _ = writeln!(
                out,
                "# function candidate 0x{at:06x}: {}",
                evidence.as_str()
            );
            if at & 1 == 0 {
                hints.entry(at).or_insert_with(|| format!("sub_{at:06x}"));
            }
        }
        out.push_str(
            "# Physical offsets. Header takes precedence, then code, then binary.\nsegments:\n",
        );
        let spans = runs(&mut self.events);
        // Keep contiguous code intact across changes of evidence or data roles.
        for group in spans.chunk_by(|a, b| a.kind() == b.kind() && a.kind() != "bin") {
            segment(out, group, &hints);
        }
    }
}

impl Project<'_> {
    /// Render a complete YAML file. Supply physical byte flags for the selected
    /// CPU, store and generation only. Input order and repeated claims are immaterial.
    ///
    /// # Errors
    /// Requires a read-only, normalized image with room for the vector and
    /// metadata blocks and an exclusive end representable by the consumer.
    pub fn yaml(
        &self,
        claims: impl IntoIterator<Item = (u64, CdlFlags)>,
    ) -> Result<String, &'static str> {
        let len = self.image.bytes.len() as u64;
        if self.image.writable || len > u64::from(u32::MAX) {
            return Err("Expected a read-only Mega Drive cartridge with 32-bit file offsets.");
        }
        let bytes = self
            .image
            .bytes
            .first_chunk::<0x200>()
            .ok_or("Incomplete Mega Drive cartridge header.")?;
        let mut out = preamble(Header::new(bytes));
        let mut plan = Plan::default();
        plan.mark(0, HEADER_END, "header");
        // End sentinel ensures even an entirely unobserved suffix survives.
        plan.events.push((len, false, "end"));
        for (at, flags) in claims {
            if at >= len {
                return Err("Cartridge claim outside the frozen image.");
            }
            if flags.intersects(CdlFlags::CODE) {
                plan.starts.insert(at);
            }
            if flags.intersects(CdlFlags::CODE | CdlFlags::OPERAND) {
                plan.mark(at, at + 1, "code");
            }
            if flags.intersects(CdlFlags::DATA_READ | CdlFlags::DATA_WRITE) {
                plan.mark(at, at + 1, "data");
            }
        }
        for (at, name) in self.image.labels.iter() {
            if *at < len {
                plan.symbols.insert((*at, name));
            }
        }
        if let Some(graph) = self.analysis {
            plan.graph(self, graph, &mut out);
        }
        if let Some(dma) = self.dma {
            plan.assets(self.image, dma, &mut out);
        } else {
            out.push_str("# DMA history unavailable at this cut.\n");
        }
        plan.render(&mut out);
        Ok(out)
    }
}
