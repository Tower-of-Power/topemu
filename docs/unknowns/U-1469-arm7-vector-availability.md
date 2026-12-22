---
system: a2600
component: "ARM7TDMI conformance"
question: "Which public ARM7TDMI instruction vectors exist, do they include Thumb and the cycle kind of every bus cycle, and which instructions do they exclude?"
impact: medium
impact_note: "decides the conformance gate of I-ARM1 (#418)."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1469 — ARM7TDMI instruction vectors

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #416

## Question

Which public ARM7TDMI instruction vectors exist, do they include Thumb and the cycle kind of every bus cycle, and which instructions do they exclude?

## Why it matters

Without an independent expected value, the core can only be compared with itself or with Stella and Gopher2600, which run Thumb only.

## What the references say

M-GBA P0b (#461) and the 3DO issue #436 ask the same question; neither is answered when this header was written. Stella and Gopher2600 do not publish vectors. Confidence: none.

## Status (I-ARM1 #418, 2026-12-17)

The SingleStepTests ARM7TDMI set exists (`https://github.com/SingleStepTests/arm7tdmi`, generated from NanoBoyAdvance): 45 files of 50 000 cases covering every ARM class and every Thumb format, including coprocessor and undefined encodings. It records registers, banks, CPSR and SPSR, the two prefetched opcodes and the ordered bus transactions (kind, width, address, data, access flags), and no cycle counts or internal cycles. The ARM core passes all of it except the exclusions in U-1463 and U-1465. The cycle counts still rest on the specification table and the unit tests; the question stays open for those.

## How it could be settled

Resolve P0b #461 and read what the vectors cover. If they exclude coprocessor or unpredictable cases, add dedicated Thumb cartridge programs under `testroms/a2600/`.

## Current implementation choice

Cycle gate: the Thumb rows of the cycle table and a self-checking test program.
