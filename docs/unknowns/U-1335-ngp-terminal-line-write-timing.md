---
system: ngp
component: "Terminal line"
question: "Which mode can change the raster terminal line, when does the write take effect and what happens below line 152?"
impact: medium
impact_note: refresh and raster edges
---
# U-1335 — Terminal line

## Question

Which mode can change the raster terminal line, when does the write take effect and what happens below line 152?

## Why it matters

An early wrap changes vertical events, IRQs and host frame cadence. The first-boot trace does not cover every BIOS branch.

## What the references say

SNK K2GE §4-7 marks the frame-rate register privileged. ares `kge/memory.cpp:115–117` accepts $8006 writes, clamps to 152 and uses the comparator at the next line boundary (`kge/kge.cpp:61–77`). Mednafen `gfx.cpp:112,171,256` stores the byte without a floor and uses an equality wrap. MAME `k1ge.cpp:466` writes $C6 at $8007 on reset and runs fixed geometry in `ngp.cpp:865`. Headless cold-boot traces for all four unique No-Intro BIOSes never wrote either byte through initial setup. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

On both models change the suspected register before/after the compare and VBlank, with and without the privilege sequence. Time HBlank, VBlank and raster counter wrap for values around $98, $C6 and $FF. Extend BIOS traces through setup confirmation, cart entry and resume.

## Current implementation choice

Use the ares $8006 inclusive/clamped terminal line and $C6 reset in the reference implementation.

See also [U-1338](U-1338-ngp-kge-ref-writes.md).
