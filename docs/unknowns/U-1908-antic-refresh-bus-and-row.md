---
system: a5200
component: "ANTIC refresh bus and row address"
question: "Measure refresh row phase and floating-bus behavior by board."
impact: low
impact_note: "virtual samples and diagnostic traces."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1908 — ANTIC refresh bus and row address

## Question

What refresh row width, reset phase and undriven data value apply to each 5200 board
revision?

## Why it matters

Virtual reads can coincide with refresh. Exposing physical refresh addresses
prematurely would bake a board assumption into traces.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 29–30 and 87–88, describes row counter variation and undriven data. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:130–138, 2645–2669` ,
`src/Altirra/source/simulator.cpp:4720–4725` and
`src/Altirra/source/constants.cpp:64–74` , models 5200 data as floating and does not
model observable refresh addresses (single-source).

## How it could be settled

Capture address, DRAM strobes and data bus through blank and saturated lines on each
5200 board. Include an extended sequence spanning a possible counter wrap.

## Current implementation choice

Model refresh ownership plus a board-supplied undriven byte. Use the existing
floating data value for 5200 and omit RAM decay and a public refresh address.
