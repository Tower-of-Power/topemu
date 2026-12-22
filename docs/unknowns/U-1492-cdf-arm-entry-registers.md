---
system: a2600
component: "CDF family"
question: "What stack pointer does custom code start with in CDF and CDFJ ($4000_1FFC in Stella, $4000_1FDC in Gopher2600), and what do the other registers hold?"
impact: medium
impact_note: "stack-heavy code may touch the 32 bytes between."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1492 — Entry registers of CDF and CDFJ

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

What stack pointer does custom code start with in CDF and CDFJ ($4000_1FFC in Stella, $4000_1FDC in Gopher2600), and what do the other registers hold?

## Why it matters

A difference of 0x20 bytes in the stack top decides whether code overwrites data at the top of SRAM.

## What the references say

Stella d3b63f6 `CartCDF.cxx:76-86`; Gopher2600 ad4c8d5 `cdf/version.go:132-134`. Divergence.

## How it could be settled

Read the driver's call sequence into the custom code.

## Current implementation choice

Stella.
