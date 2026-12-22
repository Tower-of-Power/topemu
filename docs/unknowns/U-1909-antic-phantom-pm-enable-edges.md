---
system: a5200
component: "ANTIC player/missile enable and phantom sampling"
question: "Measure late enables and phantom player sample cycles."
impact: medium
impact_note: "P/M raster edge effects."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1909 — ANTIC player/missile enable and phantom sampling

## Question

Can any late enable as well as late disable affect the c0 missile read, and which
live control transitions retime GTIA’s player sampling?

## Why it matters

Late DMACTL changes can turn a list byte or a CPU opcode into sprite graphics.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 86–87 and 147–149, describes a two-cycle lead and a shifted phantom player
sequence. The [Altirra 4.40 source release](https://www.virtualdub.org/altirra.html)
, `src/Altirra/source/antic.cpp:262–287, 346–357, 526–563, 830–835, 1752–1757` ,
preserves one extra c0 read on a c113 disable and accepts a c113 enable in its c0
test (single-source). Atari800 c85992c782f0ba04133e437e7d676b9f409c9936 approximates
phantom players with PC-relative reads in `src/antic.c:2903–2915` .

## How it could be settled

Toggle each P/M bit before the boundary and through c5, drive distinct values each
cycle, and capture HALT and visible player data for both resolutions.

## Current implementation choice

Use Altirra’s slot-wise player enables, c0 missile late-disable carry, and the
selected prior-bus samples for GTIA.
