---
system: snes
component: "NEC fixed-point multiplication endpoint"
question: "What pair does the physical multiplier produce for the two most negative signed inputs?"
impact: low
impact_note: "The positive mathematical result after doubling exceeds the signed 32-bit result range and is directly observable via M and N."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3017 — NEC fixed-point multiplication endpoint

- System — `snes`
- Impact — low
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

What pair does the physical multiplier produce for the two most negative signed inputs?

## Why it matters

The positive mathematical result after doubling exceeds the signed 32-bit result range and is directly observable via M and N.

## What the references say

**Consensus (emulator model)** latches $8000:$0000 for
−32768 × −32768 at the scaled output in Mesen2, ares, bsnes v115 and
MAME (`Core/SNES/Coprocessors/DSP/NecDsp.cpp:173–176`,
`ares/component/processor/upd96050/instructions.cpp:1–13`,
`bsnes/processor/upd96050/instructions.cpp:1–13` and
`src/devices/cpu/upd7725/upd7725.cpp:341–343`). NEC describes the 31-bit
product format. [nocash](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm)
lists the physical endpoint result as unknown.

## How it could be settled

Run an instruction sequence loading both factors to $8000,
then emit M and N through the ALU and host port. Use neighboring signed
products to check the word layout and pipeline.

## Current implementation choice

Use the wrapped pair $8000:$0000 in the reference profile.
