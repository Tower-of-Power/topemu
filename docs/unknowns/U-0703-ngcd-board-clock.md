---
system: ngcd
component: "Neo Geo CD board crystal and clock distribution"
question: "Which crystal, dividers and raster totals are wired on each board and regional variant, including the YM2610 input?"
impact: high
impact_note: field rate and all chip timing
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0703 — Neo Geo CD board crystal and clock distribution

- **Question** — Which crystal, dividers and raster totals are wired on each board and regional variant, including the YM2610 input?
- **Why it matters** — Air-tight integer ratios are required for an exact scheduler, audio output and reproducible trace timings.
- **What the references say** — Geolith reports 59.599484 Hz with 405,504 ticks per field. NeoCD uses 24.168 MHz and reports a stopwatch observation near 59.5983 Hz without an identified PCB. MAME inherits 24 MHz and gives 59.185606060… Hz, matching FBNeo raster timing. The [clock wiki](https://wiki.neogeodev.org/index.php/Clock) gives the approximately 24.167829 MHz AES value and a CDM3-2 board photograph, without a verified CD divider table. These are single-source models or reports, with consensus on total pixels and two CPU ratios. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Read the master crystal marking and measure the master, 68000, Z80, YM2610, pixel and VSYNC clocks on named front, early/late top and CDZ boards, including an export top.
- **Current implementation choice** — Use 24.168 MHz with divisors 2, 6, 3 and 4 and 405,504 master ticks per field. ADR-0016 decides the exact conversion for events sourced by the CD subsystem.
