---
system: pcfx
component: "VDC ports and DMA"
question: "Which dots admit a CPU or DMA memory beat, including across a dot-clock change?"
impact: medium
impact_note: "VRAM visibility and completion IRQ timing."
filed_from: "VDC port and DMA service phase (#682)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1722 — PC-FX VDC port and DMA service phase

- System — `pcfx`
- Impact — medium
- Sources — [PC-FX board](../../crates/top-core/src/pcfx/board.rs), [shared VDC](../../crates/top-huc6270/src/lib.rs) and [ADR-0037](../adr/0037-pc-fx-family.md)

## Question

Which VDC dots admit a waiting CPU access or a DMA memory beat at each dot rate? Which state survives a dot-clock change during a pending transfer?

## Current implementation

Each chip services its shared VDC memory sequencer on its own dot edge, before the encoder's sync edges and before CPU effects. The fixed board wait is charged at grant. A busy port retains that grant and retries on subsequent CPU clocks.

## How to measure

Sweep a data-port access across successive dots with display disabled, display enabled, and VRAM or SATB DMA active. Repeat at both dot rates and include a divider change during transfer. Time the CPU access and record the affected VRAM word and IRQ edge.
