---
system: ngcd
component: "CD palette byte lanes and output arbitration"
question: "Which lanes commit on a CD palette byte write, and at which pixel does a palette read, write, or bank switch affect output on GRC or GRZ?"
impact: medium
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0734 — CD palette byte lanes and output arbitration

- **Question** — Which lanes commit on a CD palette byte write, and at which pixel does a palette read, write, or bank switch affect output on GRC or GRZ?
- **Why it matters** — Colour splits, horizontal reference colour and palette bus snow depend on these details.
- **What the references say** — [Palettes](https://wiki.neogeodev.org/index.php/Palettes) reports that byte writes reach both halves because the palette RAM /WE pins are tied, and active-display snow, on the shared Neo Geo design (NeoGeo Development Wiki). MAME's CD machine inherits a palette handler that ignores the byte mask, `ref: MAME@7713cf71:src/mame/snk/neogeo_v.cpp:95-98`. `NeoGeo_MiSTer` uses one unmasked write enable, `ref: NeoGeo_MiSTer@ffaab14c:neogeo.sv:2005-2011`. Geolith CD selects the byte-write lane by word parity and samples whole output lines from buffered sprite indices, `ref: Geolith@b165a0df:src/geo_lspc.c:383-439,885-887,947-987`. NeoCD uses the CPU address parity and resolves sprite colours ahead of their output line, `ref: neocd_libretro@b1e04c73:src/memory_paletteram.cpp:5-26`, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157` (single-source per model). Exact CD behaviour is unknown.
- **How it could be settled** — On an identified GRC and GRZ board, including a CDZ, fill an even and an odd entry with a known word, write a distinctive byte at each of the four byte addresses, refilling between writes, and read back both words. Both halves changed means replication. Only the half named by A0, or only the half named by A1, means separate enables. This part needs only a program that prints the words. For output arbitration, use a constant pen for sprite and fix colour bars and move a word write, read and bank strobe across HBlank and active pixels. Capture raw RGB and sync.
- **Current implementation choice** — A byte write is replicated into both halves (documented for the shared design, inferred for CD). This replaced [HACK-0025](../hacks/HACK-0025-ngcd-palette-byte-lane.md). Geolith line sampling. Retain the bank in buffered sprite indices and omit the transient DAC artefact. See §4 (`crates/top-lspc/src/lib.rs`).
