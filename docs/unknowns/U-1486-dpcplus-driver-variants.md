---
system: a2600
component: "DPC+"
question: "Beyond the four known driver digests, which DPC+ drivers clear the fractional counter on FRACLOW writes, and how should an unknown driver behave?"
impact: medium
impact_note: "playfield stability of bB games depends on it."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1486 — DPC+ driver variants

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

Beyond the four known driver digests, which DPC+ drivers clear the fractional counter on FRACLOW writes, and how should an unknown driver behave?

## Why it matters

The first 3 KiB driver differs per release. Stella and Gopher2600 agree on which of four digests are "stable" and ignore the rest.

## What the references say

Stella d3b63f6 `CartDPCPlus.cxx:62-77`; Gopher2600 ad4c8d5 `dpcplus/state.go:81-100`. Consensus on the four digests.

## How it could be settled

Collect the digests of released titles and disassemble the FRACLOW handler of each driver.

## Current implementation choice

Stella's default (jitter) for an unknown digest.
