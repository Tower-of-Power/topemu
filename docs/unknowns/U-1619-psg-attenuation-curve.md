---
system: pce
component: "HuC6280 PSG attenuation"
question: "What is the measured gain for each attenuation sum, where does it fall silent, and how do the 4-bit balance values map to 1.5 dB units?"
impact: medium
impact_note: envelope tails and relative loudness
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1619 — HuC6280 PSG attenuation curve and cut-off

- System — `pce`
- Impact — medium — envelope tails and relative loudness
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

What is the measured gain for each attenuation sum, where does it fall silent,
and how do the 4-bit balance values map to 1.5 dB units?

## Why it matters

Quiet tails of envelopes are audible or silent depending on the cut-off.

## What the references say

- The vendor manual (PB-10): 3 dB and 1.5 dB steps, silent from 45 dB ("there
  may be a little leak output") (official). Mesen2 agrees and scales by 255
  with truncation.
- Mednafen, Geargrafx, ares and MAME map a balance nibble to 0, 3, 5, …, 31
  units, clamp the sum at 31 and reach about 46.5 dB (consensus, contradicts
  the manual's 45 dB).
- The MiSTer RTL uses doubled nibbles with a finer table of about 1.4 dB per
  unit and no cut at 30 units.

## How it could be settled

Record a full-scale square wave at every attenuation sum on hardware.

## Current implementation choice

Doubled nibbles, floor(255 × 10^(−1.5 × units / 20)), silent from 30 units.
