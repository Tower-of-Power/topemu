---
system: arcade
component: "Super Famicom Box coin box and INT0"
question: "How did the PSS-003 coin box (or hotel billing unit) interface with INT0 and connectors CN3/CN8/TM1?"
impact: medium
impact_note: "Determines whether pay-for-play timers trigger via an external coin pulse on INT0 or solely via hardware variants."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6204 — Super Famicom Box coin box and INT0

## Question

How does the `PSS-003` Coin Box (or hotel room billing interface) connect to
the `PSS-001` main unit, which pin drives `HD64180` `/INT0` (`$81.R.0`,
reportedly requiring 44–80 ms low pulse), and what are the unpopulated or
unused `CN3` (3-pin), `CN8` (6-pin) and `TM1` (8-pin) connectors?

## Why it matters

`sfcbox.cpp` describes a coin-operated 100-yen / 5-minute hotel machine,
while `fullsnes.htm` found no coin slot or external coin/network cable on the
inspected chassis. Without settling the `PSS-003` wiring, coin-deposit input
mapping remains speculative.

## What the references say

- `single-source` (MAME `sfcbox.cpp:10–12,72`): states the unit used an
  installed `PSS-003` Coin Box giving 5 minutes of play per 100 yen coin;
  neither coin input nor `/INT0` is wired in the driver.
- `single-source` (`fullsnes.htm:24100–24105,24224,24365,24982–24991,25040`):
  reports no coin slot or network cable on the inspected unit, yet documents
  `INT0` / `$81.R.0` polling for a 44–80 ms low pulse (78–140 `timer0` ticks)
  and lists unused `CN3`, `CN8` and unpopulated `TM1`.

## How it could be settled

Inspect a physical `PSS-003` Coin Box harness and continuity-trace `CN3`,
`CN8` and `TM1` back to `IC30` `/INT0` and `ASCI` pins on `MAIN 0871-100A` /
`PU 0871-101`.

## Current implementation choice

No SFC Box driver yet. Expose an optional coin pulse line wired to `/INT0`
and `$81.R.0` (active-low, default idle high) without inventing a network
protocol or automatic credit injection.
