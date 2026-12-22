---
system: pce
component: "HuC6280 PSG channels 4 and 5"
question: "Do channel 4's and 5's frequency counter and wave address keep running while `NE` is set?"
impact: low
impact_note: phase of a wave after noise
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1616 — HuC6280 PSG waveform address while noise is enabled

- System — `pce`
- Impact — low — phase of a wave after noise
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

Do channel 4's and 5's frequency counter and wave address keep running while
`NE` is set?

## Why it matters

It decides which wave entry is heard first when noise is turned off, and where
a later data write lands.

## What the references say

- Mesen2 freezes the counter (single-source, project reference).
- Mednafen, Geargrafx and the MiSTer RTL keep advancing it (consensus).
- The vendor manual (PB-6) says only that noise is enabled and sound is
  disabled.

## How it could be settled

On hardware, play a ramp, enable noise for a known number of ticks, disable it
and capture the first samples.

## Current implementation choice

Frozen, following the reference.
