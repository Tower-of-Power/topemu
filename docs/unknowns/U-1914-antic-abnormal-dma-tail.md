---
system: a5200
component: "ANTIC residual DMA pulses at mode changes"
question: "Measure late ring capture after an already disrupted line."
impact: medium
impact_note: "abnormal DMA kernels."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1914 — ANTIC residual DMA pulses at mode changes

## Question

Which bits in the eight-stage DMA clock are retained at the next instruction when the
predecessor already had abnormal DMA?

## Why it matters

A different phase feeds extra playfield reads and can even corrupt the following
display-list opcode.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 74 and 81–86, describes latent ring bits and the scroll thresholds. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:459–485, 776–825, 2787–2893` , uses retained phases and
a compact tail based on the late nominal end of the old fetch window (single-source).

## How it could be settled

Cause extra pulses with a mid-line HSCROL write, change to a slow mode on the next
line, and record each request across c105 through the new c16.

## Current implementation choice

Carry the implemented phase set plus the Altirra late-tail approximation specified in
the header. Use the complete ordinary-width and scroll mapping on undisrupted lines.
