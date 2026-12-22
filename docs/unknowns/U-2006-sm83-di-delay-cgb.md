---
system: gb
component: "DI timing"
question: "Is DI delayed by one instruction on CGB and AGB, as the author of Mooneye `di_timing-GS` states, or immediate on every model, as SameBoy states?"
impact: low
impact_note: "A handler or boot code that executes DI with an interrupt becoming pending in the same cycle runs..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2006 — DI delay on CGB and AGB and EI/DI edge sequences

- System — `gb`
- Impact — low
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

Is DI delayed by one instruction on CGB and AGB, as the author of Mooneye `di_timing-GS` states, or immediate on every model, as SameBoy states?

## Why it matters

A handler or boot code that executes DI with an interrupt becoming pending in the same cycle runs differently on CGB. Rare in games.

## What the references say

Mooneye marks `di_timing-GS` as passing on DMG, MGB, SGB and SGB2 and failing on CGB, AGB and AGS and its comment says DI is delayed on CGB and GBA. SameBoy says DI is never delayed and the test fails on CGB for a different reason (`Core/sm83_cpu.c:1345–1350`). ares, mGBA and Mesen2 model DI as immediate. A die write-up explains DI as extra decode logic that defers dispatch by one instruction (single-source).

## How it could be settled

A hardware ROM that makes an interrupt pending with DI in each cycle of the previous instruction on CGB and AGB; compare to `di_timing-GS` round 2.

## Current implementation choice

DI is immediate on every model (the SM83 spec §5, §3 item 5).
