---
system: lynx
component: "Cold-start state"
question: "Which undocumented reset defaults and CPU/timer phases are stable across cold cycles?"
impact: medium
impact_note: startup and deterministic replay
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2265 — Cold DRAM, register reset defaults and Mikey phase

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Which undocumented bytes or status bits have stable cold-power defaults, and what CPU/timer phase relationships persist across different power cycles?

## Why it matters

A cartridge that reads bytes left untouched by the boot ROM or samples the first timer event can observe initial state. Replay requires the same start state for the same durable seed.

## What the references say

Epyx Handy §§14.1–14.2 and the hardware appendix specify the ROM overlay and selected reset bits, and mark palette and several display fields unchanged. The stock-ROM initialization described by Programming Atari Lynx clears much of visible RAM in software. Gearlynx initializes DRAM, CPU A/X/Y/S and unspecified status from its seed, starts the shared timer phase in 1..7 and initializes palette entries to `$FFF` (`src/memory.cpp:87–102`, `src/m6502.cpp:147–166`, `src/mikey.cpp:623–669,825–829`, pin 29d44b8).

## How it could be settled

Capture RESET, first vector bus cycles, boot RAM writes and early timer events. Use controlled early register samples and repeat cold cycles with a known off interval. Identify board, ROM and probe by revision or hash.

## Current implementation choice

Use the documented resets and actual firmware writes. Derive undefined DRAM/CPU/phase inputs from the durable seed using the reference state classes. Retain the reference's fixed provisional device-latch defaults until measured.
