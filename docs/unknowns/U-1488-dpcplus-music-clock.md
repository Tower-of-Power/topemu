---
system: a2600
component: "DPC+"
question: "Is the DPC+ music counter advanced at an exact 20 kHz derived from the 6507 clock, or at every 59th 6507 cycle?"
impact: low
impact_note: "slight pitch error."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1488 — DPC+ music clock rounding

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

Is the DPC+ music counter advanced at an exact 20 kHz derived from the 6507 clock, or at every 59th 6507 cycle?

## Why it matters

Stella carries a fraction (20,000 x cycles / clock); Gopher2600 divides by the integer 59 at the NTSC clock and scales for other clocks by integer truncation.

## What the references say

Stella d3b63f6 `CartDPCPlus.cxx:167-182`; Gopher2600 ad4c8d5 `dpcplus.go:784-800`. Single-source each; ADR-0020 states the exact rule.

## How it could be settled

Compare the sound output frequency of a known note against a measurement.

## Current implementation choice

Exact rational advance (ADR-0020).
