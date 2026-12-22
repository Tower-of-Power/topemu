---
system: 3do
component: "ARM60 trap timing"
question: "Does Undefined / absent-coprocessor trap cost `2S+1N+1I` (datasheet Table 21) or `2S+1N` (Table 23 and Opera)?"
impact: low
impact_note: exact cycle trace on undefined and emulated coprocessor traps
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1018 — Undefined instruction and absent-coprocessor trap cycle count

- System — `3do`
- Impact — low
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` note 5), M-3DO epic #422, issue #436

## Question

Does an Undefined Instruction or absent-coprocessor trap (`CPA = CPB = HIGH`) on ARM60 take `2S + 1N + 1I` (4 cycles) as shown in ARM60 Data Sheet Table 21, or `2S + 1N` (3 cycles) as listed in Table 23 and charged by Opera?

## Why it matters

Determines exact cycle accounting and bus trace length for undefined opcodes and any software-emulated coprocessor traps (e.g. FPA emulation via `UND` handler).

## What the references say

- Zarlink ARM60 Data Sheet (`DS3553` Issue 4.2): §7.15 Table 21 (p.87) shows 4 explicit cycles (`1S` fetch with `nCPI = 0`, `1I` internal with `nCPI = 1`, `1N` fetch at `0x04`, `1S` fetch at `0x08` = `2S + 1N + 1I`), whereas §7.17 Table 23 (p.88) groups `SWI, trap` under `2S + 1N`. Confidence: `official` (internal datasheet discrepancy).
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:1787-1797, 1923-1931`): charges `1S` fetch + `1N` + `1S` (`2S + 1N`, 3 cycles) for both explicit Undefined and coprocessor traps. Confidence: `single-source (Opera)`.

## How it could be settled

Time a tight loop of undefined/coprocessor traps (returning immediately via `MOVS PC, R14_und`) against a CLIO hardware timer on a real FZ-1 and FZ-10, and compare against an identical `SWI` loop; a logic-analyser trace on `nMREQ`/`SEQ`/`nCPI` on FZ-1 settles the `I` cycle directly.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The specification adopts Table 21's explicit cycle-by-cycle sequence (`2S + 1N + 1I`) for Undefined / absent-coprocessor traps, noting the Table 23 and Opera `2S + 1N` divergence.
