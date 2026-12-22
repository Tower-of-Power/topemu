---
system: lynx
component: "Suzy sprite depository"
question: "Which in-window outputs qualify EVERON on silicon, and how long do the depository store and optional bit update occupy the bus?"
impact: medium
impact_note: "Depository and EVERON eligibility and write cost"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2239 — Depository and EVERON eligibility and write cost

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which in-window outputs qualify EVERON on silicon, and how long do the depository store and optional bit update occupy the bus?

## Why it matters

The byte can be used for visibility tests, can overlap a link and may delay a stop or completion edge.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:2213–2252,3090–3108) writes the maximum overlap byte then replaces bit 7 with the offscreen flag. It gives these operations no extra ticks. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyProcess.hpp:449–468 and libFelix/Core.cpp:321–325) sets its visible bit and charges a five-tick store. The period Other Hardware Features section describes offscreen polarity.

## How it could be settled

Cross transparent, clipped, skipped, non-colliding and active types with EVERON and two distinct sentinel values. Isolate the byte's write strobes and compare otherwise identical DMA-off lists.

## Current implementation choice

Use the reference's offscreen bit, including qualification by a generated transparent in-window output. Apply the maximum byte first and charge zero incremental ticks.
