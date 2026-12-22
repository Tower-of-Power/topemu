---
system: lynx
component: "Suzy palette reload"
question: "Does the six-byte $xxFA palette load have a distinct timing or pointer outcome, and are other page-edge starts affected?"
impact: medium
impact_note: "Palette page break and fetch timing"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2233 — Palette page break and fetch timing

- System — `lynx`
- Impact — medium
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Does the six-byte $xxFA palette load have a distinct timing or pointer outcome, and are other page-edge starts affected?

## Why it matters

Reused pens can change transparency and collision. A short fetch can shift an IRQ or DMA handoff.

## What the references say

The period hardware pitfalls document says a palette beginning at $xxFA leaves indices C–F unchanged. Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:1778–1794) fetches six bytes but charges eight ticks; Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyProcess.hpp:275–302) performs two four-byte reads.

## How it could be settled

Sweep the palette base from $xxF7 through $xxFF using distinct old/new entries. Capture RAS/CAS and the consumed bytes, and sample the cursor during a grant.

## Current implementation choice

Apply the $xxFA exception, advancing the cursor by six and charging eight ticks. Otherwise load all eight bytes of the table.
