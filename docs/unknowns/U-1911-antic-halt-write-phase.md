---
system: a5200
component: "ANTIC HALT and the physical CPU write phase"
question: "Resolve subcycle HALT behavior on offered CPU writes."
impact: medium
impact_note: "system arbitration."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1911 — ANTIC HALT and the physical CPU write phase

## Question

What electrical setup and hold ordering applies to ANTIC asserting HALT as SALLY is
about to write or enter an NMI sequence?

## Why it matters

A bus arbiter must preserve a deferred CPU write and keep the CPU and ANTIC from both
driving a modeled slot.

## What the references say

[Atari CX5200 Field Service Manual, FD100127 Rev. 4](https://retrotechwiki.com/Atari_CX5200_Field_Service_Manual)
, pp. 1-3–1-6, describes the bus roles (official). The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/simulator.cpp:3343–3353` and
`src/Altirra/h/antic.h:396–422, 460–478` , accounts for whole ANTIC-owned cycles and
samples virtual DMA after a granted CPU transfer (single-source).

## How it could be settled

Capture PHI2, HALT and R/W around store, RMW and interrupt-stack microcycles that
straddle the first playfield read.

## Current implementation choice

Real DMA takes whole slots. Retry the pending CPU microcycle when granted. Deliver
NMI at the ANTIC phase and leave recognition to the CPU profile.
