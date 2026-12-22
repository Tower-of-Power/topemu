---
system: pce
component: "HuC6280 PSG noise"
question: "What is the LFSR step period when the noise data is `$1F`, and where is the noise counter after reset?"
impact: low
impact_note: one noise pitch
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1620 — HuC6280 PSG noise period at data 31 and counter phase

- System — `pce`
- Impact — low — one noise pitch
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

What is the LFSR step period when the noise data is `$1F`, and where is the
noise counter after reset?

## Why it matters

Some drivers use the highest noise pitch for hi-hats.

## What the references say

- The vendor manual (PB-9): undefined.
- Mesen2, Mednafen, Geargrafx and the MiSTer RTL step every 32 ticks
  (consensus).
- MAME steps every output sample and ares uses another formula with random
  data.

## How it could be settled

Record channel 4 at data `$1F` and compare the step rate with data `$1E`.

## Current implementation choice

32 ticks; the first tick after power-on steps.
