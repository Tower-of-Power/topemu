---
system: a2600
component: "LPC2103 map"
question: "Which flash and SRAM ranges can custom code access legally, and what does the chip do outside them?"
impact: low
impact_note: "only fault handling is affected."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1475 — Flash and driver area boundaries seen by custom code

- System — `a2600`
- Impact — low
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

Which flash and SRAM ranges can custom code access legally, and what does the chip do outside them?

## Why it matters

Stella forbids reads below 0x750 (CDF) or 0xC00 (DPC+); Gopher2600 faults below 0x751. The driver area is readable on hardware.

## What the references say

Stella d3b63f6 `Thumbulator.cxx:554-616`; Gopher2600 ad4c8d5 `architecture.go:188-194`. Single-source each.

## How it could be settled

Probe program on a Melody reading across the boundaries.

## Current implementation choice

Fault below the custom code base and outside the mapped windows; no write protection of the driver area.
