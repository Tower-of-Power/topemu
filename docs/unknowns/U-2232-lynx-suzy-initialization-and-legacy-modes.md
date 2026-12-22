---
system: lynx
component: "Suzy sprite modes"
question: "What do arbitrary SPRINIT values, the alternate SPRCTL1 sizing selector and the legacy two-bit display configuration do on production Suzy?"
impact: low
impact_note: "SPRINIT, alternate sizing and legacy display depth"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2232 — SPRINIT, alternate sizing and legacy display depth

- System — `lynx`
- Impact — low
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

What do arbitrary SPRINIT values, the alternate SPRCTL1 sizing selector and the legacy two-bit display configuration do on production Suzy?

## Why it matters

Uninitialized control bytes and unusual diagnostics could change scaling, FIFO behavior or framebuffer addressing.

## What the references say

The period Hardware Addresses appendix prescribes $F3 in SPRINIT and documents the alternate sizing setting as broken. The sprite guide limits its measurements to the four-bit display mode. Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:697–712,1886–1907,2288–2360,3165–3166) stores those controls and paints with the adder into the four-bit buffer.

## How it could be settled

Sweep individual SPRINIT bits after a cold start, then compare fixed source data under both sizing selections and both display depths. Record DRAM addresses and output CRCs.

## Current implementation choice

Store SPRINIT without timing effects. Use the adder and two 4-bit pixels per destination byte for all reference runs.
