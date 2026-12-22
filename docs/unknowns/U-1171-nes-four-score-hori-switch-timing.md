---
system: nes
component: "Four Score / Hori"
question: "What controls turbo phase and what happens during a mid-report mode switch?"
impact: medium
impact_note: live switch and turbo timing
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1171 — Four Score turbo and live adapter switch timing

- System — `nes`
- Impact — low for conventional strobed reads, medium for live mode changes
- Spec — [S-NES-PERIPH](../../crates/top-io/src/nes.rs), #849, M-NES epic #353

## Question

What starts or gates the Four Score's turbo oscillator, and what happens to
the two read positions if a Four Score or Hori changes mode mid-report?

## Why it matters

A turboed bit near an oscillator transition or a signature read while the
mode is changing can affect controller detection and replay.

## What the references say

The [NESdev adapter page](https://www.nesdev.org/wiki/Four_player_adapters)
reports about two frames between turbo toggles and recurring masks every
32 bits in 2P mode. It describes established 2P and 4P protocols. Pinned
Mesen2 distinguishes adapter types and models their reports, with no live
switch or shared turbo oscillator in the adapter itself (spec notes 4–5).

## How it could be settled

Capture OUT0, both /OE signals and both returned streams against power-on,
turbo changes and mode changes at each report position. Cross-check PAL and
NTSC Four Score revisions and the Hori.

## Current implementation choice

Use the deterministic turbo phase in note 4. Apply an accepted mode change
at the normal configuration cut, restarting both positions at the next
high OUT0. Preserve the current report mode and read positions until then.
