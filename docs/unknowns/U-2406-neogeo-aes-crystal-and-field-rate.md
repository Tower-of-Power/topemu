---
system: neogeo
component: "AES crystal and field rate"
question: "Is the AES crystal 24.167829 MHz on both NTSC and PAL consoles, does the AES count the same 1,536 clocks by 264 lines raster (59.599 Hz) or another raster, and what..."
impact: medium
filed_from: "[Neo Geo cartridge system spec](../../crates/top-neogeo/src/board.rs) (issue #836) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2406 — AES crystal and field rate

- System — `neogeo`
- Impact — medium
- Source keys and contract — the S-NG-SYS specification (`crates/top-neogeo/src/board.rs`), issue #836, M-NG plan

## Question

Is the AES crystal 24.167829 MHz on both NTSC and PAL consoles, does the AES count the same 1,536 clocks by 264 lines raster (59.599 Hz) or another raster, and what is the AES raster revision by name?

## Why it matters

The plan's time grid (D3) uses one unit per board family. A wrong AES crystal changes the field rate by about 0.7 percent, the audio pitch relative to the video, and every timer.

## What the references say

MAME lists the AES input clock as incorrect and gives 24.167829 MHz for NTSC with PAL possibly the same (`mame@7713cf71:src/mame/snk/neogeo.cpp:33`), and uses 24 MHz for the AES in practice (`mame@7713cf71:src/mame/snk/neogeo.h:32`). Geolith and FBNeo use the MVS numbers for the AES (`Geolith@b165a0df:src/geo.c:48-54`; `FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:86-87`). The Neo Geo CD contract has a provisional 24.168 MHz (ADR-0016, U-0703) which is a different rounded number. `single-source (MAME comment)` for the crystal; no reference gives an AES-specific raster.

## How it could be settled

A frequency measurement of the AES crystal and of its horizontal sync on a console of each region; a field-rate measurement with a capture device.

## Current implementation choice

The MVS grid is 24 MHz. The AES is a separate board profile that records the documented 24,167,829 Hz crystal and the same raster, flagged unqualified; no run-time use of the unqualified value until qualified.
