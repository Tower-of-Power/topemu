---
system: lynx
component: "Suzy sprite timing"
question: "How much header, optional-field and control-record work overlaps on silicon for a first, linked or skipped SCB?"
impact: high
impact_note: "Per-SCB startup, link and setup costs"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2242 — Per-SCB startup, link and setup costs

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

How much header, optional-field and control-record work overlaps on silicon for a first, linked or skipped SCB?

## Why it matters

SCB batches should predict completion and IRQ/DMA interception across short sprites where setup dominates.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_defines.h:25–32 and src/suzy_inline.h:1629–1794,1843–1865,2255–2263) charges two ticks per header byte, eight for palette and 35 for subsequent active setup, with up to 48 ticks of control overlap. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/Core.cpp:310–319 and libFelix/SuzyProcess.hpp:221–302) charges five per SCB byte and two four-byte palette requests.

## How it could be settled

Capture lists of one to three SCBs, every reload depth, next-link terminators and interposed skips. Keep payload constant and move start phases relative to DMA and refresh.

## Current implementation choice

Use the exact reference field charges and 54-tick control stage with 48-tick overlap for a directly linked active block.
