---
system: arcade
component: "Cubo CD32 JAMMA to CD32 port mapping"
question: "How are JAMMA directions, buttons, Start, Coin, Service, Test, and Tilt wired to DE-9 ports, CIA-A, Paula POTGO, or expansion registers?"
impact: high
impact_note: "blocks all playable arcade controls and coin registration in P2"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6280 — Cubo CD32 JAMMA to CD32 port mapping

## Question

What is the exact electrical mapping from each 56-pin JAMMA input (Player 1/2
directions, buttons 1–N, Start 1/2, Coin 1/2, Service, Test, Tilt) to the
retail CD32's DE-9 controller ports (`JOY0DAT`/`JOY1DAT`, `POTGO`/`POT0DAT`/
`POT1DAT`, CD32 7-button shift register), CIA-A lines, or expansion registers
across Cubo CD32 revisions?

## Why it matters

`top-cd32/src/port.rs` models the retail DE-9 electrical wiring (`pad`,
`joystick`, `mouse`). An inaccurate JAMMA adapter bridge either drops coin/
button presses or misreports buttons when games read `lowlevel.library` or
custom registers directly.

## What the references say

- **C1, C3** (`consensus`): The JAMMA adapter board bridges standard cabinet
  controls and coin chutes onto the retail CD32 inputs.
- **C8** (`single-source`): Public summary of `cubo.cpp` notes CIA-A port
  mirroring (`CIA0PORTA`, `CIA0PORTB`) and CD32 pad select-line mirroring
  (`cd32_sel_mirror_input`) to expose arcade controls and coins. Exact pin/bit
  tables were not inspected in this session.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Continuity-test a Cubo CD32 JAMMA harness/adapter PCB to the DE-9 and 182-pin
connectors, and compare with the pinned `cubo.cpp` and WinUAE Cubo input
routing code.

## Current implementation choice

No driver yet. Do not invent button/coin bit assignments; keep the `Expansion`
port-override hook unpopulated until settled.
