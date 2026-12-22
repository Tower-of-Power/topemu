---
system: a2600
component: "ARM7TDMI faults"
question: "What does the real chip do on misaligned halfword loads, undefined instructions, SWI and unmapped accesses made by custom code (abort, trap, or a plain value), and does the driver install handlers?"
impact: low
impact_note: "only malformed homebrew reaches it."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1462 — Faults raised by cartridge code

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/armv4t.rs`), M-A26 epic #317, issue #416

## Question

What does the real chip do on misaligned halfword loads, undefined instructions, SWI and unmapped accesses made by custom code (abort, trap, or a plain value), and does the driver install handlers?

## Why it matters

The references diverge: Stella stops the program on a misaligned access or an undecodable opcode; Gopher2600 logs a memory fault and continues, or panics on an unimplemented instruction. A buggy cartridge may behave differently between emulators.

## What the references say

Stella d3b63f6 `Thumbulator.cxx:375-381,618-623,2873-2881`; Gopher2600 ad4c8d5 `memory_access.go:156-158`, `arm.go:848-856,1042-1048`. Single-source each. The architecture says the first two are unpredictable on ARMv4T and the last two raise exceptions (official, recalled).

## How it could be settled

Run a probe program on a Melody that performs each access and report the result through the TIA. Read the vector table the driver installs.

## Current implementation choice

Treat each as a program fault: stop the call, report a diagnostic, continue the 6507 (Stella's fatal path without the stop of the whole emulator).
