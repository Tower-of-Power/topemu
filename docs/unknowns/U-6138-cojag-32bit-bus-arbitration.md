---
system: arcade
component: "CoJag 32-bit TOM/JERRY bus arbitration"
question: "How do 32-bit host bus masters (MEMCON1.CPU32=1) arbitrate with TOM/JERRY and access GPU/DSP local space?"
impact: high
impact_note: "host/GPU/DSP synchronization and frame timing"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6138 — 32-bit host bus arbitration, wait states, and GPU/DSP access rules

## Question

With `MEMCON1.CPU32 = 1` and a 32-bit external host (`MC68EC020` over `JXBUS` or `IDT 79R3041` over Altera `EPM7128`), what are the bus synchronization latencies, wait states, narrow (8/16-bit) access rules to GPU/DSP local RAM and control registers, and shared-bus arbitration priorities relative to retail Jaguar's 16-bit 68000 bus?

## Why it matters

CoJag host CPUs issue 32-bit transfers to DRAM, GPU control/RAM (including the `+0x8000` alias), DSP control/RAM, and `VT83C461` IDE registers while the OP, Blitter, GPU, and DSP contend for TOM's 64-bit DRAM bus. Unmodelled contention or wrong byte-lane rules break mailbox handshakes and Exact-mode timing.

## What the references say

J (`official` for retail Jaguar) documents `MEMCON1.CPU32` (bit 14), TOM's priority table, DRAM page/miss timings, and 16-bit vs 32-bit host windows, but retail consoles always strap `CPU32 = 0` for the 16-bit 68000. M1 24–29, 1121–1182 (`single-source (MAME)`) maps direct 32-bit GPU/DSP handlers on CoJag with zero bus-contention or wait-state modelling, and relies on per-game synchronization timers (`gpu_sync`, `gpu_jump_w`) to avoid race conditions.

## How it could be settled

Review Atari's TOM `CPU32` interface timing in the Jaguar Technical Reference Manual alongside the `EC20X32` (`XC7354`) / `A055451` (`EPM7128`) bus-bridge schematics, and measure 68EC020/R3041 DRAM and GPU-RAM loop timings under OP/blitter load on hardware.

## Current implementation choice

No driver yet. Plan reuses `top-jrisc`'s native 32-bit `read_local`/`write_local` and TOM's documented priority rank table (`top-core/src/jag/bus.rs` notes 4–6), leaving exact `JXBUS`/`EPM7128` synchronization cycles to be calibrated.
