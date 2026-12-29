---
system: arcade
component: "Aleck 64 15 kHz RGB video output"
question: "Which RGB DAC/encoder, sync polarity, and analog filtering stage drive the JAMMA 15 kHz RGB video output?"
impact: low
impact_note: "analog output fidelity and sync timing relative to retail N64 VI"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6112 — Aleck 64 15 kHz RGB video output and DAC

## Question

Which video DAC or RGB encoder converts the `RCP-NUS` digital pixel bus to
15 kHz RGB on the JAMMA edge connector, what sync polarity/mixing is used, and
does the board introduce any blanking or analog filter delta versus retail
NTSC `NUS-001`?

## Why it matters

Core digital scan-out (AA, divot, de-dither, gamma) happens inside the RCP VI
and is modeled in `top-n64/src/scan.rs`. Analog scaling, clamping, or sync
differences would matter for exact CRT-level fidelity or colour accuracy.

## What the references say

- **Arcade-Projects threads and `ares` / MAME descriptions** (`consensus`) state
  that Aleck 64 outputs standard arcade 15 kHz RGB with composite sync on the
  JAMMA edge connector.
- Specific DAC part numbers, attenuation networks, and exact active-area
  cropping on E90/E92 were not verified in reviewed sources.

## How it could be settled

Inspect E90/E92 PCB photos around the video output connector and capture
analog RGB/sync waveforms against known VI register settings.

## Current implementation choice

No driver yet. Reuse `top-n64/src/scan.rs` digital RGB888 output directly.
