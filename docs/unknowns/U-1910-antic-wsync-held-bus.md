---
system: a5200
component: "ANTIC WSYNC held read and DMA"
question: "Identify WSYNC held-read phase and side effects around DMA."
impact: medium
impact_note: "exact raster and side-effectful reads."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1910 — ANTIC WSYNC held read and DMA

## Question

Does the held CPU read drive its value or repeat side effects during each WSYNC
cycle, and which value survives adjacent real DMA?

## Why it matters

Cartridge or I/O reads can have side effects and phantom or virtual DMA can see the
held data.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 77–78, describes repeated reads with RDY held. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:701–708, 1846–1855, 3087–3117` , retains a sampled
value and acknowledges that DMA can make the sample premature (single-source).

## How it could be settled

Trace PHI2, RDY, HALT and data on stores/RMW writes near c103/104 with the CPU about
to read a side-effectful device. Vary the late refresh slot independently.

## Current implementation choice

Follow Altirra’s grace slot and release timing. Maintain a held read value for
virtual sampling, with no synthetic repeated side-effectful CPU transactions.
