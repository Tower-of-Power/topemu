---
system: a5200
component: "ANTIC power-on and reset state"
question: "Measure cold bias and warm retention for each board reset path."
impact: low
impact_note: "startup phase and diagnostic software."
filed_from: "[ANTIC specification](../../crates/top-antic/src/lib.rs) for #450"
---
# U-1916 — ANTIC power-on and reset state

## Question

What beam phase and which registers, pending strobes and buffer entries are retained
on each console reset path?

## Why it matters

A trace starting at reset depends on initial VCOUNT and persistent state. Programs
can poll for a first frame edge.

## What the references say

[Altirra Hardware Reference Manual, 2026-01-02](https://www.virtualdub.org/altirra.html)
, pp. 60–61, describes undefined or biased power-on states and a short list of
hardware reset bits. The
[Altirra 4.40 source release](https://www.virtualdub.org/altirra.html) ,
`src/Altirra/source/antic.cpp:81–187` , uses deterministic positions and cold
defaults and clears modeled WSYNC events on warm reset (single-source).

## How it could be settled

Sample initial VCOUNT and NMIST across repeated cold boots. On boards with externally
controllable reset, assert it at selected beam phases and inspect retained latches.

## Current implementation choice

Initialize to the Altirra cold defaults and use its warm-reset transaction model for
the applicable host reset path.
