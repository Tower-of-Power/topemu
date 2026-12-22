---
system: nes
component: "UA6527P DMA variant timing"
question: "How do distinguished UA6527P ÷15 lots schedule DMC load, reload and abort, and which exhibit the Ricoh split register decode and one-byte duplicate?"
impact: medium
impact_note: "The phase of a fetch can affect controller sampling and video port reads. A duplicate also changes the DMC bit stream."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1102 — UA6527P DMA variant timing

- System — `nes`
- Impact — medium
- Source keys and contract — [S-NES-SYS](../../crates/top-core/src/nes/mod.rs),
  #508, M-NES epic #353. Reference numbers below refer to that header.

## Question

How do distinguished UA6527P ÷15 lots schedule DMC load, reload and abort, and which exhibit the Ricoh split register decode and one-byte duplicate?

## Why it matters

The phase of a fetch can affect controller sampling and video port reads. A duplicate also changes the DMC bit stream.

## What the references say

NESdev [11] reports aborted and unexpected reloads on UA6527P-based clones, with an extra APU cycle before sample exhaustion. Mesen2 [5] uses the NTSC APU table and its non-PAL DMA arbitration for Dendy. ares [6] uses the same DMA logic across Famicom regions. Neither comparison resolves the chip-lot differences.

## How it could be settled

Log the package marking, measured divider and board. Capture fetch spacing, CPU read strobes and $4015/$4016/$4017 selection with phase-swept starts and stops and a varied DMA address.

## Current implementation choice

Use the non-PAL reference DMA model for the Dendy timing profile. Keep clone-specific behavior tied to measured chip and board data.
