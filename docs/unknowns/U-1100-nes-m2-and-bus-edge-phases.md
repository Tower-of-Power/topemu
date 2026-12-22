---
system: nes
component: "NES M2 and subcycle bus edge phases"
question: "What are the M2 high/low lengths of identified UA6527P ÷15 parts, and where do board-visible data, select and interrupt sample edges fall relative to M2 and the CPU/PPU master clock?"
impact: high
impact_note: "Mapper enables and CPU/PPU register races depend on the ordering of those edges. An edge tied to a finer digital clock phase would affect the resolution selected in ADR #516."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1100 — NES M2 and subcycle bus edge phases

- System — `nes`
- Impact — high
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

What are the M2 high/low lengths of identified UA6527P ÷15 parts, and where do board-visible data, select and interrupt sample edges fall relative to M2 and the CPU/PPU master clock?

## Why it matters

Mapper enables and CPU/PPU register races depend on the ordering of those edges. An edge tied to a finer digital clock phase would affect the resolution selected in ADR #516.

## What the references say

NESdev's CPU pinout gives RP2A03G 15/24 and RP2A07 19/32 high on the half-master grid. Mesen2 [5] splits CPU accesses at whole-master-clock boundaries, and ares [6] schedules CPU service in whole CPU cycles. Neither records a UA6527P M2 waveform. The UA6527P marking is shared by divider variants [18].

## How it could be settled

Capture master clock, M2, R/W, /OE and PPU register select on identified chips. Sweep CPU/PPU alignment and interrupt edge placement with a phase-controlled input. Record the board, chip lot and divider independently of the printed part name.

## Current implementation choice

Use the known Nintendo M2 pulses and the half-master grid. Keep the clone pulse width unspecified. Apply the board's frozen receipt and sampling contract using the resolved model edges.
