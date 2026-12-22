---
system: a2600
component: "Harmony time"
question: "Does anything observable depend on running the whole program at the strobe, such as a second CALLFUNCTION during a stall, 6507 writes to cartridge registers during a stall, or the instruction budget?"
impact: medium
impact_note: "a frame that overruns its time may start a second call."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1482 — Run-to-completion, nested calls and 6507 activity during a stall

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/harmony.rs`), M-A26 epic #317, issue #416

## Question

Does anything observable depend on running the whole program at the strobe, such as a second CALLFUNCTION during a stall, 6507 writes to cartridge registers during a stall, or the instruction budget?

## Why it matters

The references ignore register writes and bank hotspots during a Gopher2600 stall and run a second call at once in Stella. The budget differs (500,000 instructions or 1,400,000 cycles).

## What the references say

Gopher2600 ad4c8d5 `dpcplus.go:358-363`, `cdf.go:328-333`, `arm.go:52-55`; Stella d3b63f6 `Thumbulator.cxx:186-187`. Single-source each.

## How it could be settled

Probe program that writes a second CALLFUNCTION while the first runs; read the registers afterwards.

## Current implementation choice

Ignore writes and hotspots during a stall; one instruction budget with a fault on exhaustion.
