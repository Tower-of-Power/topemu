---
system: a2600
component: "DPC+"
question: "What does the 6507 read at $1028-$107F, and does a phantom read between $A9 and its operand cancel fast fetch?"
impact: medium
impact_note: "a misfire corrupts display data fetches."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1487 — DPC+ fast fetch window and the registers' read-back

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

What does the 6507 read at $1028-$107F, and does a phantom read between $A9 and its operand cancel fast fetch?

## Why it matters

Stella returns the bank's ROM bytes for reads of $1028-$107F; Gopher2600 returns zero. Stella clears the pending flag at every read, Gopher2600 only on the matching read.

## What the references say

Stella d3b63f6 `CartDPCPlus.cxx:266-272,430-438`; Gopher2600 ad4c8d5 `dpcplus.go:201-232,267-355`. Single-source each.

## How it could be settled

Probe program on a real board reading the whole register window; branch phantom-read test.

## Current implementation choice

Stella's behaviour.
