---
system: a2600
component: "Harmony audio"
question: "What does a call with function 254 or $FE do to the TIA volume register during the ARM run, and how many writes does it make?"
impact: medium
impact_note: "audio on titles that run long ARM kernels."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1483 — IRQ-driven audio calls

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/harmony.rs`), M-A26 epic #317, issue #416

## Question

What does a call with function 254 or $FE do to the TIA volume register during the ARM run, and how many writes does it make?

## Why it matters

The driver can update the audio output from an interrupt while the ARM runs. Stella adds 10 percent to the cost; Gopher2600 treats the call like the plain one. Neither models the TIA writes.

## What the references say

Stella d3b63f6 `Thumbulator.cxx:190-196`, `CartDPCPlus.cxx:226-230`; Gopher2600 ad4c8d5 `dpcplus.go:546-548`, `cdf.go:381-388`. Single-source each.

## How it could be settled

Capture the TIA bus during a 254 call on a real board.

## Current implementation choice

Cost of the plain call, no interrupt-driven audio writes.
