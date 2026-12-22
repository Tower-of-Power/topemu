---
system: nes
component: "FDS disk capacity & hidden blocks"
question: "What is the real Quick Disk track capacity, gap tolerance around `28,300`/`976` bits, and normalization rule for hidden/non-standard trailing blocks?"
impact: medium
impact_note: "end-of-side saves, copy protection, and delta-sidecar geometry"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1164 — Physical Quick Disk maximum track capacity, gap-length tolerances, and hidden-file trailing blocks

- System — `nes`
- Impact — medium
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

What is the true maximum usable spiral byte capacity of retail Mitsumi Quick Disk media (including lead-in pre-gap, inter-block gaps, start marks, and 2-byte CRCs), how tightly must synthesized pre-gap and inter-block gap lengths match `28,300` and `976` bits, and how should `.fds` / `.qd` normalizers handle hidden files beyond Block 2's file count or non-standard copy-protection trailing blocks?

## Why it matters

Games that append new save files near the end of a disk side, titles with hidden files (beyond Block 2's declared count) or copy-protection blocks with intentionally non-standard block type IDs, and delta-sidecar rebuilds depend on consistent normalized track geometry and capacity bounds.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Loaders/FdsLoader.cpp:28-91,184-186`) synthesizes a `3,537`-byte pre-gap (`28,300 / 8` bits) and `122`-byte inter-block gaps (`976 / 8` bits), pads sides to at least `65,500` B (`.fds`) or `65,536` B (`.qd`), and passes any unexpected trailing block type through raw after a `$80` mark. ares (`f14ca405`: `mia/medium/famicom-disk-system.cpp:110-141`) synthesizes a `3,584`-byte pre-gap (`0xE00`) and `128`-byte inter-block gaps (`0x80`), stops parsing on non-standard blocks, and clamps every normalized side to exactly `73,728` bytes (`0x12000`), noting in a comment that actual maximum Quick Disk capacity is unknown. NESdev Wiki documents nominal `28,300`-bit pre-gaps and `976`-bit inter-block gaps while noting physical motor-speed tolerance varies total track bits across drives.

## How it could be settled

Measure full-track write capacity across multiple retail Nintendo/Mitsumi Quick Disks and drives, and audit known commercial/unlicensed `.fds` and `.qd` copy-protection layouts (e.g., hidden files past Block 2 count and raw trailing blocks) against normalized track lengths.

## Current implementation choice

Follow Mesen2 (`b9fa69dd`) gap lengths (`3,537` B pre-gap, `122` B inter-block gap), minimum side padding (`65,500` / `65,536` B), and raw trailing-block passthrough when non-zero non-`{1..4}` bytes occur, while synthesizing valid `CRC-16/KERMIT` trailers for `.fds` and preserving `.qd` CRCs verbatim.
