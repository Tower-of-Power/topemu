---
system: lynx
component: "Suzy sprite geometry"
question: "Which adders retain a ninth integer bit, and do transformed position and tilt fraction survive a quadrant change or rejected row?"
impact: medium
impact_note: "Accumulator carry and transform updates across clipping"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2236 — Accumulator carry and transform updates across clipping

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which adders retain a ninth integer bit, and do transformed position and tilt fraction survive a quadrant change or rejected row?

## Why it matters

Signed stretch and tilt accumulate over the list and may pull a clipped sprite into view.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:1464–1483,1871–1881,1923–1931,2173–2206,2353–2359) keeps full horizontal carry, wraps the vertical accumulator and advances transforms for generated rows. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyProcess.hpp:320–339,377–379,435–443) resets tilt per quadrant and uses an 8-bit output count.

## How it could be settled

Probe size near $FFFF with nonzero fractions. Sweep both signs of STRETCH/TILT with vertical zero-copy, horizontal reject, vertical reject and quadrant transition. Snapshot geometry on an IRQ.

## Current implementation choice

Keep Gearlynx's accumulator widths, per-output-row horizontal transform, working X carry across quadrants and VSTRETCH at record end.
