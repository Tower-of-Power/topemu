---
system: lynx
component: "Suzy display arbitration"
question: "Which request, safe grant and release cycles depend on FIFO occupancy and which internal sprite work can advance while Mikey owns RAM?"
impact: high
impact_note: "Display DMA overlap and bus grant placement"
filed_from: "[Atari Lynx Suzy spec](../../crates/top-suzy/src/lib.rs) (issue #382) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2247 — Display DMA overlap and bus grant placement

- System — `lynx`
- Impact — high
- Source keys and contract — Suzy specification (`crates/top-suzy/src/lib.rs`), S-LYNX-SUZY #382, M-LYNX epic #370

## Question

Which request, safe grant and release cycles depend on FIFO occupancy and which internal sprite work can advance while Mikey owns RAM?

## Why it matters

A constant DMA penalty distorts the final sprite time and visible image, especially in scaled or partly clipped rows.

## What the references say

Gearlynx (29d44b8045c45575d1b587188a3d3d2b8dc56ea9, src/suzy_inline.h:85–209 and src/lcd_screen_inline.h:28–108,147–189) uses 28-tick grants and state-dependent overlap. Published Lynx II DSLogic captures and the video guide establish LCD cadence (b583dc43d532d3c41563a6fa35420614fbcead89, lynx-video-timing.md:41–83), without per-Suzy request/grant/IRQ or write-enable probes.

## How it could be settled

Sweep each display fetch over cold, warm, packed-literal and expanded cases with and without collision, while capturing request, grant, RAS/CAS and write enable.

## Current implementation choice

Use pending LCD grants with Gearlynx's ordinary, merger and expansion windows and its independent display fetch point.
