---
system: gb
component: "Cartridge open bus"
question: "How many cycles does the external data bus retain its prior value during undriven cartridge reads across DMG/MGB/SGB/CGB/AGB revisions, and does it always decay to `$FF`?"
impact: low
impact_note: "Homebrew probes and protection checks read disabled cartridge RAM."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2051 — External cartridge open-bus decay curve across models and boards

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy cartridge boundary (`crates/top-core/src/gb/cart/mod.rs`), R-CART #762, M-GB epic #742

## Question

How many cycles does the Game Boy external main data bus (`D0–D7`) retain its previously driven value during an undriven cartridge read (disabled/absent SRAM, unmapped RTC register), how does decay vary across DMG/MGB/SGB/CGB/AGB revisions and cartridge PCBs, and does it always decay uniformly to `$FF`?

## Why it matters

Homebrew probes and anti-piracy / protection checks occasionally read disabled cartridge RAM and inspect whether the bus returns `$FF` or the last fetched opcode/data byte.

## What the references say

SameBoy (`Core/gb.c:186`, `Core/memory.c:760-767,1786-1789`, `Core/timing.c:553-562`, single-source (SameBoy)) tracks the last byte on `GB_BUS_MAIN` (`addr < $FF00`) with a 12 half-T-cycle countdown (6 normal-speed T-cycles) before decaying to `$FF`, noting in source comments that the model is simplified and depends on cartridge capacitance. mGBA (`src/gb/mbc.c:366`, `src/gb/memory.c:309-310`) uses a PC-distance heuristic (`cartBusDecay`). Gambatte and ares return constant `$FF` (ares returns `$01` for disabled HuC3). `gb-ctr` (`appendix/external-bus.typ`) confirms the external bus floats when undriven but gives no universal decay constant.

## How it could be settled

A hardware test ROM running back-to-back reads from disabled SRAM at controlled M-cycle offsets after known external-bus reads/writes on DMG, MGB, CGB-0..E and AGB with multiple licensed cartridge PCBs.

## Current implementation choice

Follow SameBoy's deterministic model: retain the last byte driven on the main external bus (`addr < $FF00`) for 12 8 MHz half-cycles (24 ticks in the 2^24 Hz time base), then decay to `$FF`.
