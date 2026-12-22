---
system: lynx
component: "Suzy bus ownership"
question: "At which safe process edge does a pending IRQ yield the bus, and what partially completed merge or fetch state survives re-entry?"
impact: high
impact_note: "IRQ wake, bus release and restart phase"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2241 — IRQ wake, bus release and restart phase

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

At which safe process edge does a pending IRQ yield the bus, and what partially completed merge or fetch state survives re-entry?

## Why it matters

CPU reads after early wake and repeated sleep rely on the same paused renderer state. Exact IRQ latency affects polling and raster code.

## What the references say

The period CPU/ROM section allows up to 40 ticks from request to grant. Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/gearlynx_core_inline.h:31–55, src/mikey_inline.h:1641–1655 and src/suzy_inline.h:1601–1621) stops advancement when the CPU wakes. Felix (f5a9cda3d056ac5484fc0a3600dae4d574c62dc9, libFelix/Core.cpp:282–360) stops issuing coroutine requests on interrupt and preserves the coroutine.

## How it could be settled

Sweep a known Timer 6 interrupt across header, data refill, collision RMW, ordinary write and depository. Capture request, grant, IRQ and the first CPU memory access. Resume and compare the remaining RAM effects.

## Current implementation choice

Use wake at the reference clock cut with no separate fixed release charge. Preserve the active operation and accumulated debt until the CPU sleeps with permission.
