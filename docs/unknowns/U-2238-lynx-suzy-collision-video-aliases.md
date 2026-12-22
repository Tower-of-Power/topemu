---
system: lynx
component: "Suzy collision and video RAM"
question: "What is the real read/write order if collision, framebuffer and source memory alias, and when do individual nibbles become visible?"
impact: high
impact_note: "Collision/video alias ordering and nibble commit"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2238 — Collision/video alias ordering and nibble commit

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

What is the real read/write order if collision, framebuffer and source memory alias, and when do individual nibbles become visible?

## Why it matters

Overlapping RAM can feed a write back into decoding or cause DMA to sample a partially merged byte.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:3090–3335) updates collision before video per painted pixel. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/SuzyProcess.hpp:381–433) uses buffered collision and video requests with different grouping. The period sprite engine document describes interleaved merging.

## How it could be settled

Repeat a row with identical and partially overlapping bases, neighboring XOR and Boundary pens, and data within those destinations. Sample each byte with phased DMA and record DRAM address/data/write-enable.

## Current implementation choice

Preserve Gearlynx's collision-before-video order and its nibble effects at each observable cut. Keep read-after-write dependencies when collapsing runs.
