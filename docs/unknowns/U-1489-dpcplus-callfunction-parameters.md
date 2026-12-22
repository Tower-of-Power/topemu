---
system: a2600
component: "DPC+"
question: "How long is the parameter queue (Stella 8, Gopher2600 exactly 4 for functions 1 and 2), and are out-of-range copies clipped, wrapped or ignored?"
impact: low
impact_note: "only malformed calls."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1489 — DPC+ parameter queue and copy bounds

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

How long is the parameter queue (Stella 8, Gopher2600 exactly 4 for functions 1 and 2), and are out-of-range copies clipped, wrapped or ignored?

## Why it matters

A wrong length drops or accepts parameters differently; bounds decide what a bad copy damages.

## What the references say

Stella d3b63f6 `CartDPCPlus.cxx:185-232,502-503`; Gopher2600 ad4c8d5 `dpcplus.go:510-548`. Single-source each.

## How it could be settled

Probe call sequence with 3, 4, 5 and 9 parameters.

## Current implementation choice

Queue of 8, bounds as Stella.
