---
system: lynx
component: "Suzy DRAM timing"
question: "What are the first and successive RAS/CAS cycle prices per Suzy operation, and does MAPCTL sequential disable affect them or only CPU fetch?"
impact: high
impact_note: "DRAM page-mode and turnaround per Suzy transaction"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2244 — DRAM page-mode and turnaround per Suzy transaction

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

What are the first and successive RAS/CAS cycle prices per Suzy operation, and does MAPCTL sequential disable affect them or only CPU fetch?

## Why it matters

Page crossings in a sprite batch could expose additional waits and move display sampling or CPU wake.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_defines.h:23–57 and src/suzy_inline.h:1225–1238,1778–1794,3120–3335) groups Suzy operations with no general page surcharge. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/Core.cpp:310–358,775–781) uses a five-tick first operation and 4/5-tick follow-on accesses in its requests. The published Lynx II page-mode trace concerns CPU traffic.

## How it could be settled

Move each SCB, palette, payload, framebuffer, collision and depository independently across page and address wrap while toggling MAPCTL bit 7. Record RAS/CAS, address and data/write-enable.

## Current implementation choice

Use Gearlynx's SCB and burst costs independently of MAPCTL bit 7 and boundary crossings, with the $xxFA palette behavior preserved.
