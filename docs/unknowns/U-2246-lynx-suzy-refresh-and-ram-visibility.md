---
system: lynx
component: "Suzy DRAM and frame cuts"
question: "When can refresh take the bus during source or destination activity, and when can display or CPU see a partially committed transaction?"
impact: high
impact_note: "Refresh arbitration and observable RAM commit phase"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2246 — Refresh arbitration and observable RAM commit phase

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

When can refresh take the bus during source or destination activity, and when can display or CPU see a partially committed transaction?

## Why it matters

Frame cuts and concurrent reads may observe a different buffer even when total render time agrees.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/mikey.h:285–286, src/mikey_inline.h:2033–2046, src/gearlynx_core_inline.h:31–55 and src/suzy_inline.h:1566–1621) charges four refresh ticks per 256 outside visible enabled DMA in the general clock path, without identifying a separate stolen Suzy interval. Its renderer applies memory effects by phase around debt accounting.

## How it could be settled

Capture refresh and read/write edges on both board models while a synthetic sprite writes alternating bytes at the display boundary. Sweep the starting phase and compare partial buffers, grant timing and wake samples.

## Current implementation choice

Keep refresh as a scheduling boundary with reference ordinary-clock credit and visible DMA coalescing. Keep ordered phase-entry memory effects and unspent debt at cuts.
