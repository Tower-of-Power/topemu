---
system: pce
component: "HuC6280 PSG channels"
question: "When `ON` changes from 0 to 1, does the wave address advance, and is the frequency counter reloaded? Is the counter reloaded when `DDA` is cleared with `ON` still set?"
impact: low
impact_note: "sub-period phase"
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1617 — HuC6280 PSG counter and address at enable and DDA exit

- System — `pce`
- Impact — low — sub-period phase
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

When `ON` changes from 0 to 1, does the wave address advance, and is the
frequency counter reloaded? Is the counter reloaded when `DDA` is cleared with
`ON` still set?

## Why it matters

Affects the phase between channels that software starts together.

## What the references say

- Mesen2 reloads on enable, keeps the address, and keeps the counter on DDA
  exit (single-source, project reference).
- Mednafen and ares advance the address at enable. Mednafen and Geargrafx
  reload the counter on DDA exit (single-source each pair member for its own
  rule).
- The MiSTer RTL reloads the counter continuously while off and does not
  advance the address.
- The vendor manual is silent.

## How it could be settled

Capture two channels started with known writes on hardware and measure the
first entry of each.

## Current implementation choice

Reload on enable, no address advance, counter kept on DDA exit.
