---
system: a5200
component: "ANTIC refresh after a live slot-map change"
question: "Measure pending refresh retention across live writes."
impact: low
impact_note: "highly contended mid-line writes."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1912 — ANTIC refresh after a live slot-map change

## Question

If DMACTL or HSCROL changes while a refresh request is outstanding, which pending
refresh survives?

## Why it matters

A later raster write can execute a cycle earlier or later, with another visible
change cascading from it.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, p. 87, describes one deferrable request. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:2645–2669, 2672–2940` and
`src/Altirra/h/antic_sse2.inl:52–80` , derives refresh offsets from rebuilt slot
occupancy (single-source).

## How it could be settled

Change width or delay just before and after c25…57, and before the trailing gap on a
dense text line. Distinguish refresh strobes from display reads.

## Current implementation choice

Use the rebuilt future suffix as in Altirra. Account for already executed refresh
slots only once.
