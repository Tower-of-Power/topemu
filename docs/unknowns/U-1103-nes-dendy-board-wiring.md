---
system: nes
component: "Dendy controller, reset and audio wiring"
question: "Which discrete UA6527P ÷15 / UA6538 Dendy boards expose which I/O lines, mic and detachable ports, and how do they route /OE, PPU reset and cartridge audio?"
impact: medium
impact_note: "A timing designation alone cannot identify the controller bit mask, valid emulated connector changes, clock edge count or expansion-audio path."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1103 — Dendy controller, reset and audio wiring

- System — `nes`
- Impact — medium
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

Which discrete UA6527P ÷15 / UA6538 Dendy boards expose which I/O lines, mic and detachable ports, and how do they route /OE, PPU reset and cartridge audio?

## Why it matters

A timing designation alone cannot identify the controller bit mask, valid emulated connector changes, clock edge count or expansion-audio path.

## What the references say

Dendy hardware and connector references [18] describe several models and connector styles. NESdev [10] lists common clone pinouts. Mesen2 separates regional timing from the I/O type [5][12], and ares [6] supplies regional timing with shared board services. Neither identifies all those routes per named PCB.

## How it could be settled

Survey named Steepler Classic and Junior board revisions. Record pad connector wiring and pin continuity through reset and the cartridge audio path. Capture controller /OE on consecutive reads.

## Current implementation choice

For a timing-only Dendy profile, use the reference's detachable 2A03 configuration without a microphone. Require board data to describe named PCB wiring.
