---
system: a2600
component: "ELF Arm cycle costs"
question: "What are the real Arm cycle costs of an instruction on the STM32F407 including flash wait states, the prefetch accelerator and bus contention, and what does a vcsLib call cost the program beyond its own instructions?"
impact: medium
impact_note: "when queued bytes are due."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3112 — ELF Arm cycle costs

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What are the real Arm cycle costs of an instruction on the STM32F407 including flash wait states, the prefetch accelerator and bus contention, and what does a vcsLib call cost the program beyond its own instructions?

## Why it matters

Arm time decides when a queued byte is due. If the model is slow, kernels that are fine on hardware lose the bus; if it is fast, the emulation hides real overruns. Division, `LDM`/`STM`, branches into flash and every vcsLib call (each is a spin on the address bus plus a few dozen instructions on hardware) shape it.

## What the references say

The model uses the Cortex-M4 counts of the technical reference manual as reported by a secondary excerpt (tables 3-1, 3-2, 7-1, section 3.3.3); `UDIV`/`SDIV` take 2 to 12 depending on the operands, a taken branch or a load into PC costs 1 to 3 extra cycles, `LDR` pipelines behind `LDR`. The primary manual was not opened. Stella charges one cycle per instruction and nothing for host calls. Gopher2600 uses a bus model of N, S and I cycles with a latency per region and a stall factor of 1.3 or 1.8 after consecutive non-sequential accesses (`arm/cycles_armv7_m.go`).

## How it could be settled

Cycle-accurate capture on a board; the manual's tables read from the primary document; a test program run under the board's cycle counter.

## Current implementation choice

`M4` profile with `P = 3`, a fixed 6-cycle divide, load pipelining as in the header, zero wait states and zero cost for a host call beyond its branch and return.
