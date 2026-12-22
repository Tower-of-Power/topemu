---
system: nes
component: "VRC7"
question: "How do writes inside the recommended address/data waits resolve by operator phase, and which board revisions contain an oscillator and a connected mixer?"
impact: high
impact_note: "This sets legal strobe timing, clock identity and the result of mapper-85 board selection when audio is unavailable."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1153 — VRC7 write-busy and oscillator population

- System — `nes`
- Impact — high
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

How do writes inside the recommended address/data waits resolve by operator phase, and which board revisions contain an oscillator and a connected mixer?

## Why it matters

This sets legal strobe timing, clock identity and the result of mapper-85 board selection when audio is unavailable.

## What the references say

[NESdev VRC7](https://www.nesdev.org/wiki/VRC7) distinguishes the A3 and A4 boards and reports the missing resonator on the known A3 board. The nominal timing contract is `crates/top-ym2413/src/bus.rs:13-20` and `docs/adr/0029-nes-family.md:173-196`. Mesen2 merges address aliases (`Core/NES/Mappers/Konami/VRC7.h:83-110`).

## How it could be settled

Trace port strobes and MO against the resonator at clock boundaries, and verify oscillator and mixer population against board photographs.

## Current implementation choice

Use the resolved board gate, exact rational phase and 12/84 master-clock cooldown. Treat a premature write as ignored provisionally.
