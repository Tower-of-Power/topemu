---
system: ngcd
component: "Neo Geo CD address decoding and undriven lanes"
question: "Which addresses acknowledge a 68000 access on each PCB, and what drives the undefined reads, mirror bits and byte-write lanes?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0701 — Neo Geo CD address decoding and undriven lanes

- **Question** — Which addresses acknowledge a 68000 access on each PCB, and what drives the undefined reads, mirror bits and byte-write lanes?
- **Why it matters** — Startup tests, accidental width changes and unsupported probes can alter control flow or corrupt state.
- **What the references say** — Geolith decodes the CD page by nine low bits across $F00000–$FFFFFF, models $D00000 SRAM and chooses the palette byte-write lane with A1. NeoCD notes bus errors outside narrower palette/card/register ranges and writes palette bytes by A0. MAME uses narrower CD and card windows, mirrored inherited I/O and a prefetch-derived value on several misses. The [Wiki register notes](https://wiki.neogeodev.org/index.php/Memory_mapped_registers) also record auxiliary setup accesses with unclear effects. These are single-source per emulator or report. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Probe each aperture and its neighboring regions in byte/word/longword cycles, under controlled prefetch contents. Capture DTACK, BERR and data strobes. Compare palette read/write results at four consecutive byte addresses.
- **Current implementation choice** — Use the Geolith decode and fill values in §1. Palette byte writes are replicated into both halves, see [U-0734](U-0734-lspc-palette-bus.md). Keep no-op setup slots inert pending traces.
