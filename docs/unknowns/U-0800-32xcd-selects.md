---
system: 32xcd
component: external selects
question: "Do the empty adapter and Mode 1 cart preserve the expected CD selects for every initiator across ADEN and RV changes?"
impact: high
impact_note: "vector and DMA routing"
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0800 — 32X CD external selects

- System — `32xcd`
- Impact — high — vector and DMA routing
- Source keys and contract — [composition §2](../../crates/top-core/src/x32cd/mod.rs (register map, notes 1-5))

## Question

Do the empty adapter and Mode 1 cart preserve the expected CD selects for every initiator across ADEN and RV changes?

## Why it matters

A wrong responder can redirect H-INT or silently source a stream from the wrong bank.

## What the references say

H pp. 5–8, 58 and R pp. 15–16 (`official`) describe the separate
windows. A `bus/inline.hpp:3–32`, `cartridge/board/mega-32x.cpp:22–50`
(`single-source`) select boot quadrant first. M `../shared/mega32x.cpp:605–647,1151–1163`
(`single-source`) installs a low overlay and reports a cartridge.
Combined electrical priority and transition cycles are `unknown`.

## How it could be settled

Boot an authored disc and then a cartridge with differing signatures at
both vector locations. Log /CE0, /TIME, strobes, bus grants and data
through all ADEN/RV states. Compare CPU, banked Z80 and MD DMA at the
same offsets, including a select change between two words.

## Current implementation choice

Use A for composition and retain CD vector policy from [U-0222](U-0222-mcd-hint-vector-bytes-and-high-word.md). This is an M6 specification decision. No new hack.
