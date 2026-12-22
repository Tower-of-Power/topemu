---
system: pce
component: "HuC6280 PSG LFO"
question: "With channel 1 in DDA mode, is channel 0 modulated by the DDA latch or by the waveform entry? When both counters expire on one tick, does channel 0 see the old or new value?"
impact: low
impact_note: "unusual LFO setups"
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1622 — HuC6280 PSG LFO source value in DDA and sampling order

- System — `pce`
- Impact — low — unusual LFO setups
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

With channel 1 in DDA mode, is channel 0 modulated by the DDA latch or by the
waveform entry? When both counters expire on one tick, does channel 0 see the
old or new value?

## Why it matters

Software can drive the LFO value directly from the CPU through DDA.

## What the references say

- Mesen2 and Mednafen use channel 1's current output, so the DDA value
  (consensus).
- Geargrafx and the MiSTer RTL use wave RAM.
- Mesen2 reloads channel 0 before channel 1 advances (single-source).

## How it could be settled

On hardware, set DDA on channel 1 with a non-centre value and measure channel
0's pitch.

## Current implementation choice

Channel 1's current value (DDA latch in DDA mode), sampled before channel 1
advances.
