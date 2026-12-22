---
system: a2600
component: "CDF family"
question: "Does $1FFB select bank 0 (Stella) or bank 7 (Gopher2600) on CDFJ+, and how many banks can the 6507 reach?"
impact: medium
impact_note: "a game that touches $1FFB lands in a different bank."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1490 — CDFJ+ $1FFB and the reachable banks

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

Does $1FFB select bank 0 (Stella) or bank 7 (Gopher2600) on CDFJ+, and how many banks can the 6507 reach?

## Why it matters

Stella selects bank 0 and keeps seven banks; Gopher2600 counts seven banks yet selects bank 7.

## What the references say

Stella d3b63f6 `CartCDF.cxx:332-361`; Gopher2600 ad4c8d5 `cdf.go:428-459`. Divergence.

## How it could be settled

Read the CDFJ+ driver source or run a probe on a board.

## Current implementation choice

Stella: bank 0.
