---
system: lynx
component: "Suzy sprite timing"
question: "Which FIFO fill, packet mix and byte-tail phases account for the per-row timing slopes, including withheld and irregular rows?"
impact: high
impact_note: "Source FIFO, packed readiness and literal tails"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2243 — Source FIFO, packed readiness and literal tails

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which FIFO fill, packet mix and byte-tail phases account for the per-row timing slopes, including withheld and irregular rows?

## Why it matters

Removing per-pixel stepping requires the same readiness and remaining timing at an interruption.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:888–1462,1991–2159) tracks overlapping readiness with source refills, format/depth-dependent output and packet costs, and traversal-dependent tails. The Lynx I/II sprite guide reports aggregate slopes and treats the model as approximate (b583dc43d532d3c41563a6fa35420614fbcead89, lynx-sprite-performance.md:12–43,421–432,812–824).

## How it could be settled

Compare one versus many copies, each depth, both traversal directions and all source/destination FIFO remainders. Change packet type and transparent positions while holding emitted geometry fixed.

## Current implementation choice

Use the guide/spec's counted reference readiness budgets and piecewise end stages. Preserve packet and FIFO phase across cuts.
