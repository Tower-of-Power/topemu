---
system: arcade
component: "CoJag IDE IRQ to Jerry EINT0 and GPU"
question: "What are the exact edge/level latching and acknowledge semantics of VT83C461 IRQ through Jerry EINT0 to GPU IRQ1 and TOM INT1?"
impact: high
impact_note: "HDD boot and GPU-driven IDE streaming"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6139 — IDE IRQ propagation through Jerry EINT0 to GPU IRQ1 and TOM INT1

## Question

How does the `VT83C461` IDE interrupt line propagate through Jerry `EINT0` (`JINTCTRL` bit 0) and `DINT` to TOM GPU IRQ1 and TOM `INT1` bit 4 (level vs rising-edge latching, gating by `JINTCTRL` enables, and clear ordering when the GPU reads ATA Status and writes `JINTCTRL`/`G_FLAGS`)?

## Why it matters

CoJag's HDD boot and streaming engine rely on the TOM GPU waking on IRQ1 when `VT83C461` signals sector readiness. Missing an edge or leaving `DINT` re-triggering causes immediate boot hangs or interrupt storms during HDD reads.

## What the references say

J (`official` for Jerry) specifies `EINT[0]` as rising-edge detected into `JINTCTRL` bit 0 and `DINT` feeding both GPU IRQ1 and TOM `INT1` bit 4 (see shared `U-2850`, `U-2853`). M4 148–178 (`single-source (MAME)`) tracks `external_int` as a level bit in `m_dsp_irq_state` bit 0, asserts GPU line 1 specifically when `m_is_cojag` and `m_dsp_irq_state & BIT(JINTCTRL, 0)` is nonzero (noting *Area 51* requires this for HDD boot), and also calls `trigger_host_cpu_irq(4)` when TOM `INT1` bit 4 is enabled.

## How it could be settled

Check the IDE `INTRQ` polarity/inverter into Jerry `EINT0` on the `A053538` schematic and trace `JINTCTRL`, `G_FLAGS`, and ATA Status accesses during *Area 51* HDD boot.

## Current implementation choice

No driver yet. Plan wires `top-ata` IRQ to `top-jerry` `EINT0` and routes Jerry `DINT` to both GPU IRQ1 and TOM `INT1` bit 4, testing both edge and level re-assertion cases in synthetic M0 tests.
