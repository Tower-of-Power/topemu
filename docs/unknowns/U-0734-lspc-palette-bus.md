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
- **What the references say** — [Palettes](https://wiki.neogeodev.org/index.php/Palettes) reports byte replication and active-display snow on the shared Neo Geo design (single-source (NeoGeo Development Wiki)). Geolith CD selects the byte-write lane by word parity and samples whole output lines from buffered sprite indices, `ref: Geolith@b165a0df:src/geo_lspc.c:383-439,885-887,947-987`. NeoCD uses the CPU address parity and resolves sprite colours ahead of their output line, `ref: neocd_libretro@b1e04c73:src/memory_paletteram.cpp:5-26`, `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157` (single-source per model). Exact CD behaviour is unknown.
- **How it could be settled** — Write distinctive high/low bytes at both lanes of an even and an odd entry. Use a constant pen for sprite and fix colour bars and move a word write, read and bank strobe across HBlank and active pixels. Capture raw RGB and sync.
- **Current implementation choice** — Geolith lane selection and line sampling. Retain the bank in buffered sprite indices and omit the transient DAC artefact. See §4 (`crates/top-lspc/src/lib.rs`).
