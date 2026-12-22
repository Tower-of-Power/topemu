---
system: neogeo
component: "Chipset revision differences at the system level"
question: "What differs in the system registers, interrupt timing, raster and card behaviour between the LSPC-A0 / PRO-B0 / PRO-C0 boards, the LSPC2-A2 / NEO-B1 boards and the..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2411 — Chipset revision differences at the system level

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

What differs in the system registers, interrupt timing, raster and card behaviour between the LSPC-A0 / PRO-B0 / PRO-C0 boards, the LSPC2-A2 / NEO-B1 boards and the NEO-MGA, NEO-GRC, NEO-GRC2 and NEO-GRZ boards?

## Why it matters

The plan models revisions as board profiles; without the list the profiles cannot be qualified.

## What the references say

MAME's board table groups the boards by video chipset and features (`mame@7713cf71:src/mame/snk/neogeo.cpp:60-135`) but models one set of timings for all of them, and says the PAL flag exists on LSPC2 only (`mame@7713cf71:src/mame/snk/neogeo_v.cpp:176-215`). No reference gives a different interrupt, timer or latch behaviour for the older chip set.

## How it could be settled

Per-revision register reads and timer measurements on at least one board of each generation; die-level notes.

## Current implementation choice

One behaviour for every row; the revision is a board-profile label until a difference is shown.
