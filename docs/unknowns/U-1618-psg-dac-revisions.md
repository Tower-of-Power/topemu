---
system: pce
component: "HuC6280 / HuC6280A DAC"
question: "What are the DAC levels of the HuC6280 and HuC6280A for each sample value and attenuation, and which consoles carry which?"
impact: medium
impact_note: "DC level, pops and sample playback loudness"
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1618 — HuC6280 PSG DAC offsets and revision by console

- System — `pce`
- Impact — medium — DC level, pops and sample playback loudness
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

What are the DAC levels of the HuC6280 and HuC6280A for each sample value and
attenuation, and which consoles carry which?

## Why it matters

It sets the size of the pops heard when volumes change and the level of DDA
speech.

## What the references say

- Mesen2 uses offsets 0 and 16 and defaults to the A (single-source, project
  reference).
- Mednafen and Geargrafx use 0 and 15.5 (consensus on the half-step).
- The MiSTer RTL centres on 16 and holds a disabled channel at the centre.
- Mednafen and Geargrafx select the A for SuperGrafx images by default.

## How it could be settled

Measure the DC level of a disabled channel and of samples 0, 15, 16 and 31 on
both revisions.

## Current implementation choice

Offsets 0 and 16; a disabled channel adds 0; the board selects the revision.
