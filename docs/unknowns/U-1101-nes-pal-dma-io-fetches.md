---
system: nes
component: "RP2A07 DMA at I/O opcode fetches and stop edges"
question: "Which I/O strobes or split-decoded SoC reads occur during RP2A07 DMA when SYNC is asserted in I/O space, and which explicit or implicit DMC stop windows leave a halt or another fetch?"
impact: high
impact_note: "The SYNC gate prevents collisions on ordinary operand reads. Aged-cart diagnostics, illegal execution and DMC phase probes can still distinguish PAL bus behavior."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1101 — RP2A07 DMA at I/O opcode fetches and stop edges

- System — `nes`
- Impact — high
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

Which I/O strobes or split-decoded SoC reads occur during RP2A07 DMA when SYNC is asserted in I/O space, and which explicit or implicit DMC stop windows leave a halt or another fetch?

## Why it matters

The SYNC gate prevents collisions on ordinary operand reads. Aged-cart diagnostics, illegal execution and DMC phase probes can still distinguish PAL bus behavior.

## What the references say

Fiskbit and lidnariq's PAL traces [17] show opcode-fetch halts and φ2-gated /OE. NESdev [11] reports visible opcode data on OAM DMA from $4000 and no observed other-port clock in early tests. Mesen2 [5] waits for an opcode fetch and suppresses controller clocks on DMA gets in PAL mode. It otherwise retains the split address decode. ares [6] shares its DMA path across regions.

## How it could be settled

Trace both PAL CPU revisions. Fetch opcodes from I/O-qualified addresses under a controlled bus source, vary the DMA source low bits and compare /OE1, /OE2 and frame IRQ. Separately sweep DMC stop phase through both DMA classes.

## Current implementation choice

Require a read proposal with logical SYNC for initial halt. Keep halt-read visibility and the reference suppression of controller strobes on PAL DMA gets. Use the reference abort behavior pending a PAL-specific trace.
