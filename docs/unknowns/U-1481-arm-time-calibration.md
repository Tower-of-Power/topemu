---
system: a2600
component: "Harmony time"
question: "What calibration (Stella's 1.05 and 1.10 factors, Gopher2600's 1.0, helper-call costs) reproduces measured ARM durations on a real Harmony or Melody?"
impact: high
impact_note: "scale error moves every cartridge frame budget."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1481 — Calibration of ARM cost

- System — `a2600`
- Impact — high
- Source keys and contract — ARM specification (`crates/top-arm/src/harmony.rs`), M-A26 epic #317, issue #416

## Question

What calibration (Stella's 1.05 and 1.10 factors, Gopher2600's 1.0, helper-call costs) reproduces measured ARM durations on a real Harmony or Melody?

## Why it matters

The references disagree on the scale (1.05 against 1.0), on a 10 percent surcharge for audio calls, and on the cost of the four CDF helper calls (13, 16, 16, 31 in Gopher2600; 19, 25, 25, 45 in Stella developer mode at FC = 4).

## What the references say

Stella d3b63f6 `Thumbulator.hxx:300`, `Settings.cxx:351-354`, `Thumbulator.cxx:186-198,1757-1790`; Gopher2600 ad4c8d5 `arm.go:513-514,1050`, `cdf.go:604-690`. Single-source each. Stella's source mentions a measured start-up sequence for a related experiment, without values that can be reused.

## How it could be settled

Measure the call duration of a known routine on a Melody (timer around CALLFUNCTION) and fit the factors.

## Current implementation choice

Factor 1.0 and Stella's helper formulas for all CDF versions.
