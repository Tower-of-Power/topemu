---
system: a5200
component: "ANTIC playfield edge deadlines"
question: "Measure width/scroll comparator phase and missed-edge fallback."
impact: high
impact_note: "common raster effects."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1906 — ANTIC playfield edge deadlines

## Question

Which edge has already latched when DMACTL or HSCROL changes near the beginning or
end of the playfield?

## Why it matters

Off-by-one comparisons change both CPU time and the next line’s memory-scan start
address.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 80–84 and 97, lists first-safe stop writes as 88/96/104 plus scroll delay, and
describes a wide stop fallback. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:2950–3079` , captures the old virtual stop at 89/97/105
plus delay, allows an early start update through at least c10, and rebuilds the
suffix from the computed edges (single-source).

## How it could be settled

Sweep CPU stores on both sides of each comparator on a mode E line and a character
line. Trace HALT, the scan counter’s next address and the first symbol at both
widths.

## Current implementation choice

Latch crossed old edges before applying the register write, then calculate future
slots using the new unlatched positions as in the header.
