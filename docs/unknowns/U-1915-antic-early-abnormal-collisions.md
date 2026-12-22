---
system: a5200
component: "ANTIC abnormal DMA in special slots"
question: "Map early abnormal read collisions and hidden cursor effects."
impact: medium
impact_note: "corrupted list control flow."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1915 — ANTIC abnormal DMA in special slots

## Question

Which early playfield requests alter the shared address or receive data, in
particular during c0, c7 and with width zero?

## Why it matters

Bus conflicts can corrupt a missile, an IR, an LMS address or the next row’s data.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 82 and 85–86, describes AND-address conflicts, but gives inconsistent bounds
for end-of-line blocking. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:241–259, 545–640, 2896–2924` and
`src/Altirra/h/antic.h:530–619` , treats c0 as virtual for playfield, suppresses
stores in early special slots and permits the c7 reference asymmetry (single-source).

## How it could be settled

Arrange distinct address masks and data bytes for early name, glyph and special
accesses. Capture the address bus, HALT and GTIA data through the line boundary.

## Current implementation choice

Use Altirra’s early-slot behavior and AND normal overlapping real reads. Count the c7
case as one occupied slot. Preserve the distinct operand and playfield effects
described in the header.
