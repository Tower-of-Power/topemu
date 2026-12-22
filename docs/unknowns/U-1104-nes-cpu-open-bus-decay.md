---
system: nes
component: "NES CPU bus retention and decay"
question: "How long do individual internal and external CPU data lines retain charge, and what drives their decay on each stock board with representative cartridge loads?"
impact: low
impact_note: "Long undriven stretches and partially driven reads may expose a bit history different from the digital last-byte model."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1104 — NES CPU bus retention and decay

- System — `nes`
- Impact — low
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

How long do individual internal and external CPU data lines retain charge, and what drives their decay on each stock board with representative cartridge loads?

## Why it matters

Long undriven stretches and partially driven reads may expose a bit history different from the digital last-byte model.

## What the references say

NESdev [7] describes capacitance and weak cartridge-dependent effects. Mesen2 [8] and ares [6] retain the bus byte digitally and preserve external state across ordinary $4015 reads. This is separate from known PPU port-latch behavior.

## How it could be settled

Precondition bus bits with alternating patterns, then vary the undriven interval and cartridge load. Log line voltage and the CPU's readback across cold and warm runs.

## Current implementation choice

Retain undriven bits digitally. Keep internal $4015 readback isolated from external history.
