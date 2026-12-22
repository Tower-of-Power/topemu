---
system: snes
component: "NEC high pointer bits and control flow"
question: "How do pointer register reads, DP page updates and unassigned JP encodings behave on each silicon revision?"
impact: medium
impact_note: "The µPD96050 has RAM above the low 256 words. A nibble operation can change whether firmware reaches those pages."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3014 — NEC high pointer bits and control flow

- System — `snes`
- Impact — medium
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

How do pointer register reads, DP page updates and unassigned JP encodings behave on each silicon revision?

## Why it matters

The µPD96050 has RAM above the low 256 words. A nibble operation can change whether firmware reaches those pages.

## What the references say

**Consensus** covers physical word addressing, but Mesen2 stores
full-width pointer values and masks on memory access
(`Core/SNES/Coprocessors/DSP/NecDsp.cpp:146–205,405–449,452–517,528–592`).
ares/bsnes size the registers by revision
(`ares/component/processor/upd96050/upd96050.cpp:11–22`).
The models clear upper DP bank bits for low-nibble increment, decrement
or clear. The official µPD77C25 manual covers its narrower pointers.
[nocash's JP description](https://patrickjohnston.org/ASM/ROM%20data/snestek.htm)
also reserves high-half and SO jump encodings on the smaller part that
Mesen2 accepts.

## How it could be settled

Read back high-bit loads to DP and RP, then probe separately the
page before and after each DP low-nibble action. Trace the instruction
target of the disputed encodings on each chip, including stack wrap.

## Current implementation choice

Use Mesen2 register readback, low-nibble update behavior and
instruction fetch address masking. Use its four- and eight-entry stacks
and its reference JP behavior for the disputed selectors.
