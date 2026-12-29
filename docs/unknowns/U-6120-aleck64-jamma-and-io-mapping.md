---
system: arcade
component: "Aleck 64 JAMMA and Joybus I/O split"
question: "Which arcade controls and cabinet signals route through Joybus/PIF reports versus dedicated motherboard memory-mapped I/O registers?"
impact: high
impact_note: "blocks all arcade control, coin, service, and test input wiring"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6120 — Aleck 64 JAMMA and Joybus/PIF I/O mapping

## Question

On the Aleck 64 motherboard, which cabinet inputs (player directions, buttons,
Start, Coin 1/2, Service, Test, Tilt) arrive as synthesized Joybus controller
frames via `PIF-NUS`, and which are exposed through dedicated memory-mapped
motherboard latches?

## Why it matters

Implementing cabinet controls accurately requires routing each signal through
its real bus path (SI/PIF/Joybus timing vs synchronous CPU read) rather than
patching guest code or injecting values.

## What the references say

- **Arcade-Projects hardware threads** (`single-source`) document both a
  standard JAMMA edge connector and four dedicated 3-wire (VCC/GND/Data) serial
  controller connectors for official hybrid digital/analog panels.
- **MAME `aleck64.cpp` descriptions** (`single-source`) map standard arcade
  buttons, coins, service, test, and DIP switches across driver input ports.
- Exact schematic tracing showing which discrete IC converts JAMMA edges into
  Joybus responses or MMIO registers was not verified in this session.

## How it could be settled

Inspect E90/E92 motherboard traces between the JAMMA edge, the 4-port serial
headers, the `PIF-NUS`, and any CPLD/gate array. Trace guest input-polling code
in Aleck 64 titles alongside pinned `ares` and MAME `aleck64.cpp` sources.

## Current implementation choice

No driver yet. Plan provides both a Joybus device adapter (`top-joybus`) and
an optional external-region MMIO hook (`top-n64::board::ProcessorBus`) in
`top-arcade-aleck64`.
