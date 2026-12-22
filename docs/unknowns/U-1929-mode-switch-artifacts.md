---
system: a5200
component: "GTIA mode switching"
question: "What does real hardware output during the clocks after a `PRIOR` mode or fifth-player change?"
impact: low
impact_note: "a few colour clocks in effects that switch modes mid-line"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1929 — GTIA mode and fifth-player switching artifacts

- System — `a5200`
- Impact — low — a few colour clocks in effects that switch modes mid-line
- Source keys and contract — Altirra Hardware Reference Manual p. 157; Altirra 4.40 `gtiarenderer.cpp:105–540`; `crates/top-gtia/src/lib.rs` notes 23–24

## Question

What does real hardware output during the clocks after a `PRIOR` mode or fifth-player change?

## Why it matters

Demos that switch modes within a line show these clocks.

## What the references say

The manual describes artifacts that vary between machines and with temperature. Altirra models one fixed variant (single-source). No second implementation was found that models them.

## How it could be settled

Capture each mode transition on several consoles, cold and warm.

## Current implementation choice

The Altirra transition table of note 24. The table gives colour output only, so the implementation also chooses:

- in the clocks after an off to mode 10 change, collisions use the same transitional value as the colour;
- the mode 10 background test of note 22 applies to the code that supplied the low half of the value, also in those clocks;
- a second mode change during a transition starts over, with the mode just selected as the previous one;
- selecting a GTIA mode clears the high-resolution latch of note 15 at the clock where data decoding changes.
