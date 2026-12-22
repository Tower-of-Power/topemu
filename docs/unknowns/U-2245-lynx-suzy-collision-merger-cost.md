---
system: lynx
component: "Suzy collision timing"
question: "Which physical micro-operations cause the 10/18-tick collision budgets, and when can video or XOR work overlap them?"
impact: high
impact_note: "Collision group budgets and XOR/merger overlap"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2245 — Collision group budgets and XOR/merger overlap

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which physical micro-operations cause the 10/18-tick collision budgets, and when can video or XOR work overlap them?

## Why it matters

Clipped and transparent pixels can still cost reads. Per-pixel fixed costs mispredict mixed-pen workloads.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:1030–1069,1336–1462,2023–2154,3154–3318) uses read and write group budgets, partial groups and XOR-specific readiness. Public Lynx I matched tests show distinct aggregate operation times (b583dc43d532d3c41563a6fa35420614fbcead89, lynx-sprite-performance.md:421–499,587–600). Felix charges a four-byte collision read/write (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/Core.cpp:326–358).

## How it could be settled

Vary alignment at both byte and eight-output boundaries. Compare all operation types, single E/F pens and repeated transparent or collision spans with identical width.

## Current implementation choice

Use the reference's position and pipeline groups, 10/18 budgets, complementary cost of 8 and format-dependent overlap and tails.
