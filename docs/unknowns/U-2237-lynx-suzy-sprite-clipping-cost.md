---
system: lynx
component: "Suzy sprite timing"
question: "Which source bytes are still fetched after outgoing clipping, and which super-clipped rows consume transform and timing work?"
impact: high
impact_note: "Clipped prefix, suffix and skipped-row timing"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2237 — Clipped prefix, suffix and skipped-row timing

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which source bytes are still fetched after outgoing clipping, and which super-clipped rows consume transform and timing work?

## Why it matters

An incorrect skip cost shifts CPU wake and gives display DMA the wrong intermediate buffer contents.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:1871–1957,2288–2359,2383–2457) charges the first outgoing clipped output and can continue decoding with no buffer work. The sprite guide describes ending processing at the clip and reports about 46.5 ticks for horizontal rejection (b583dc43d532d3c41563a6fa35420614fbcead89, lynx-sprite-performance.md:604–632).

## How it could be settled

Move the same row across each edge while changing only a long hidden suffix or prefix. Capture distinct source-address strobes, with transformed and untransformed vertical rejects and zero-copy records.

## Current implementation choice

Use the reference's counted incoming prefix, outgoing clipped output plus decode-only suffix, 46-tick per-row reject, offset-only vertical-away path and 18-tick zero-copy stage.
