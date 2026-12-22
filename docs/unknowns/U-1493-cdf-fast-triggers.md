---
system: a2600
component: "CDF family"
question: "How do CDFJ+ drivers enable `LDX #`, `LDY #` and a stream offset, and is a `JMP $0000` pattern read during a phantom read a real trigger?"
impact: medium
impact_note: "misfires change a data stream's position."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1493 — CDF fast fetch and fast jump trigger rules

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

How do CDFJ+ drivers enable `LDX #`, `LDY #` and a stream offset, and is a `JMP $0000` pattern read during a phantom read a real trigger?

## Why it matters

Both emulators detect the extra modes by scanning the driver. Gopher2600 documents a phantom-read misfire; Stella's operand-address check may also avoid it.

## What the references say

Stella d3b63f6 `CartCDF.cxx:236-263,749-817`; Gopher2600 ad4c8d5 `cdf.go:216-258`, `cdf/version.go:176-186`. Single-source each.

## How it could be settled

Disassemble CDFJ+ drivers for the trigger; probe with a branch to a `4C 00 00` byte pattern.

## Current implementation choice

Operand must be the next bus cycle; jump streams on exact consecutive operand reads.
