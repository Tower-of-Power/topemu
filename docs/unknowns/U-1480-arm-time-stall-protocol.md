---
system: a2600
component: "Harmony time"
question: "Does the board stall the 6507 by feeding NOP opcodes and finishing with a JMP back, as Gopher2600 does, with which quantisation, and is any effect visible to the 6507 or the cartridge besides the duration?"
impact: high
impact_note: "it fixes the cycle count after every call."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1480 — How the board stalls the 6507 during ARM execution

- System — `a2600`
- Impact — high
- Source keys and contract — ARM specification (`crates/top-arm/src/harmony.rs`), M-A26 epic #317, issue #416

## Question

Does the board stall the 6507 by feeding NOP opcodes and finishing with a JMP back, as Gopher2600 does, with which quantisation, and is any effect visible to the 6507 or the cartridge besides the duration?

## Why it matters

Stella with player settings counts no ARM time at all; with developer settings it skips cycles. The three models differ by up to the NOP-pair and JMP quantisation (5 6507 cycles) and in the bus cycles observed.

## What the references say

Gopher2600 ad4c8d5 `arm/callfn/callfn.go:64-175`, `dpcplus.go:784-830`; Stella d3b63f6 `CartARM.cxx:38-85`, `CartDPCPlus.cxx:226-230`, comment "runs in zero 6507 cycles"; the AtariAge DPC+ notes cited by MAME c94e98d `harmony_melody.cpp:32-38` (not opened). Single-source (Gopher2600) for the NOP and JMP protocol.

## How it could be settled

Log the bus of a real Melody across a CALLFUNCTION with a logic analyser, or run a timing probe that counts 6507 cycles around the call.

## Current implementation choice

Model S, the NOP and JMP stream, default (`harmony.rs`).
