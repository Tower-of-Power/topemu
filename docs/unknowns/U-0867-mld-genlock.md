---
system: mld
component: "Genlock and parity"
question: "What locks the PAC raster to playback, and which field is selected during lock changes?"
impact: high
impact_note: field drift can misalign the sight or switch programs
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0867 — Mega LD Genlock and parity

- System — `mld`
- Impact — high
- Source keys and contract — [video](../../crates/top-core/src/mld/video.rs) and [audio](../../crates/top-core/src/mld/audio.rs) and P0

## Question

What locks the PAC raster to playback, and which field is selected during lock
changes?

## Why it matters

A small frequency difference can move a sight relative to video or switch
between two field programs.

## What the references say

Pioneer ARP2779 p. 4 and ARP2757 pp. 91, 106 (official) show sync paths.
R:1969–1994,2730–2741,3121–3171 (single-source, ares) describes roll and field
choice but models stable alignment. S:278–320 bypasses normal interlace
processing on overridden rows. The hardware result is `unknown`.

## How it could be settled

Measure VDP clock, H/V sync, playback and reference sync plus composite markers
over long runs, seek and lock loss. Sweep I0C.0/.1/.3/.5 under H32/H40,
progressive and both VDP interlace modes. Compare phase and drift by field.

## Current implementation choice

Use stable alignment and one current VDP field per raster. Keep LD phase,
explicit field selection and VDP parity independent. R1 is a spec only. No hack
added.
