---
system: arcade
component: "System E cabinet harness"
question: "What are the exact connector pinouts, PCB assembly numbers, and Z80 input/DIP/coin/service/test port addresses across System E revisions?"
impact: high
impact_note: "blocks digital controls, coinage, and DIP configuration"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6223 — Harness pinouts, PCB revisions, and digital I/O map

## Question

What are the exact Sega `171-` / `834-` mainboard PCB part numbers, pre-JAMMA connector vs JAMMA adapter pinouts, active polarities, coin-meter/lockout outputs (if any), and Z80 I/O port addresses for Player 1/2 digital inputs, Coin 1/2, Service, Test, and DIP banks 1 and 2?

## Why it matters

Early System E cabinets (*Hang-On Jr.* etc.) predate strict JAMMA edge connectors, and every game polls its buttons, coins, test switch, and DIP banks through these exact Z80 I/O ports.

## What the references say

- **N** (Nicole Express): reports early System E uses Sega multi-pin connectors rather than standard JAMMA (`single-source`).
- **M** (secondary summary of `segae.cpp`): confirms two DIP banks and standard arcade switches, without pinned `io_map` / `PORT_START` lines inspected here (`unknown` for exact ports and polarities).

## How it could be settled

Inspect pinned `mamedev/mame` `src/mame/sega/segae.cpp` input port definitions and Sega System E cabinet manuals / wiring diagrams.

## Current implementation choice

No driver yet. Resolve in Stage 0 before implementing `crates/top-arcade-systeme`.
