---
system: pce
component: "HuC6280 PSG mixer"
question: "Do writes to `$1`, `$4` volume and `$5` take effect at once, or when an internal sequencer next visits the channel?"
impact: low
impact_note: "sub-millisecond envelope timing"
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1621 — HuC6280 PSG latency of volume changes

- System — `pce`
- Impact — low — sub-millisecond envelope timing
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

Do writes to `$1`, `$4` volume and `$5` take effect at once, or when an
internal sequencer next visits the channel?

## Why it matters

A sequencer would delay envelopes and matter to volume-modulated sample
playback.

## What the references say

- Mednafen models a sequential update of one channel side every 256 of its
  time units (single-source).
- Mesen2, Geargrafx, ares and MAME apply volumes at once. The vendor manual is
  silent.

## How it could be settled

Toggle a volume at a known time during a DDA constant level and measure the
delay on hardware.

## Current implementation choice

Immediate.
