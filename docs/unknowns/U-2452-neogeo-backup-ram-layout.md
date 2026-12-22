---
system: neogeo
component: "Backup RAM layout and BIOS migration"
question: "Is the backup RAM layout (signature, settings, per-slot records, soft DIPs, game blocks, bookkeeping) the same for every MVS BIOS revision, what lies above offs..."
impact: low
impact_note: "debugger views and stored-image migration only"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2452 — Backup RAM layout and BIOS migration

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-MVS `mvs.rs` quirks 7–9, issue #845, M-NG plan

## Question

Is the backup RAM layout (signature, settings, per-slot records, soft DIPs, game blocks, bookkeeping) the same for every MVS BIOS revision, what lies above offset A49F, and what does each BIOS do with an image written by another BIOS?

## Why it matters

The debugger shows soft DIPs and bookkeeping from this layout, and plan D9 needs a migration policy when the BIOS changes.

## What the references say

- The neogeodev wiki documents one layout (single-source); it does not say which BIOS revisions it covers and stops at A49F.
- MAME and Geolith start a new cabinet with all zeros and never interpret the contents (`mame@7713cf71:src/mame/snk/neogeo.cpp:1999`; `Geolith@b165a0df:src/geo.c:516`).
- FBNeo notes that watchdog-protected games usually write their flag at D00100 (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:42-55`).

## How it could be settled

Boot each catalogued MVS BIOS on a zeroed image under the oracle, dump the RAM after the first boot, after coin-up and after a game save, and diff; then boot each BIOS on another BIOS's image.

## Current implementation choice

The core never interprets the RAM. The layout is informational for tooling. A stored image records the BIOS that last ran on it; a BIOS change offers a fresh image or the old one and never edits bytes.

Implemented (I-NG-MVS1, #881): the RAM is the durable block `NCMV` key 1; the initial image is a boot input whose SHA-256 is sealed (`CabinetSeal`); writes follow latch Q6 and act on the addressed lanes; the range mirrors every 64 KiB. The current image is mutable state, never identity.
