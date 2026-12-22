---
system: a5200
component: "ANTIC buffer when playfield DMA is disabled"
question: "Identify which mid-line width-zero writes preserve names or their attributes."
impact: medium
impact_note: "raster and buffer tricks."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1907 — ANTIC buffer when playfield DMA is disabled

## Question

Which bytes and attributes survive a width-zero interval after the first fetch pulse?

## Why it matters

Re-enabling the width on a bitmap repeat or a later text row can show old bytes or
CPU bus data.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 64–65 and 79–81, describes both floating-bus loads and retention of portions of
the old line. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:2808–2818` and `src/Altirra/h/antic.h:460–528` ,
schedules virtual loads after start (single-source).

## How it could be settled

Prime the buffer with distinctive names, drive a different byte on the bus during the
disabled window and re-enable on the next row. Observe the bitmap, glyph reads and
hires invert attribute separately.

## Current implementation choice

Use virtual bus samples for scheduled ordinary requests, keep the old bytes for
unscheduled positions, and suppress visible output while width is zero.
