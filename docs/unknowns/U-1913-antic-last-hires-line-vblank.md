---
system: a5200
component: "ANTIC hires on line 247"
question: "Measure sync and collision output when line 247 is hires."
impact: low
impact_note: "oversize and deliberately extended lists."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1913 — ANTIC hires on line 247

## Question

Which GTIA output and sync intervals escape blanking on each board when the last
visible line is hires?

## Why it matters

Some displays or collision latches can respond differently even though the
scheduler’s field boundary is fixed.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 69 and 138–139, documents the hires blanking and sync effect. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:668–690, 745–769, 848–859, 1745–1747` , separates
presentation and beam timing from the bugged GTIA blanking state (single-source).

## How it could be settled

Use modes 2, 3 and F on line 247, sweep DMACTL widths during VBLANK and capture sync
plus GTIA collisions on NTSC consoles.

## Current implementation choice

Keep the fixed cut at (248,0), no real visible-region DMA thereafter, and represent
bugged blanking as a distinct output condition for GTIA.
