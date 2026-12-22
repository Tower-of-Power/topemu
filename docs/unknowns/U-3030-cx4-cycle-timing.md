---
system: snes
component: "Cx4 instruction, bus and DMA cycle timing"
question: "How many oscillator cycles do instructions, refills, DMA and delayed external byte accesses take?"
impact: high
impact_note: "controls result visibility and latency."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3030 — Cx4 instruction, bus and DMA cycle timing

- System — `snes`
- Impact — high
- Source keys and contract — [Cx4 specification](../../crates/top-core/src/snes/chips/cx4.rs), behaviour 6, S-SNES-CX4 #913, M-SNES epic #651

## Question

What are the measured Cx4 cycle costs and bus transition edges at each wait setting?

## Why it matters

The S-CPU polls status and consumes results after DMA and DSP work. Differences in refill, delayed byte I/O and branch timing change when data and IRQ become visible.

## What the references say

Mesen2 charges one cycle per instruction, explicit control-flow penalties and one configured wait per cache byte (`Cx4.Instructions.cpp:11–99,234–288`, `Cx4.cpp:108–130,189–247,251–263`). ares and bsnes v115 charge cache wait per word (`hg51b.cpp:73–93` and `hg51b.cpp:72–92` respectively). They also place the base opcode cycle before instruction effects. Fullsnes reports unknown opcode and DMA timings and advises an instruction between multiply and use of its result.

## How it could be settled

Run warm-cache loops containing one instruction family at a time from a Cx4 probe cartridge. Timestamp completion via IRQ and capture bus strobes for cold fills, delayed loads and DMA while sweeping both wait fields. Check when the product becomes readable after multiply.

## Current implementation choice

Use the pinned Mesen2 timing model in specification notes 2 and 6. Preserve elapsed oscillator phase and pending transfers across scheduler cuts. Exact silicon timing remains unknown.
