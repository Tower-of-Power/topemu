---
system: a2600
component: "CDF family"
question: "How are SETMODE values other than $00 and $FF decoded (Stella: nibble equals zero; Gopher2600: nibble differs from $F)?"
impact: medium
impact_note: "a program that writes $01 gets a different mode."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1491 — SETMODE decoding

- System — `a2600`
- Impact — medium
- Source keys and contract — ARM specification (`crates/top-arm/src/drivers.rs`), M-A26 epic #317, issue #416

## Question

How are SETMODE values other than $00 and $FF decoded (Stella: nibble equals zero; Gopher2600: nibble differs from $F)?

## Why it matters

Fast fetch and digital audio switch on different sets of values.

## What the references say

Stella d3b63f6 `CartCDF.cxx:32-33,419-421`; Gopher2600 ad4c8d5 `cdf.go:371-379`. Divergence.

## How it could be settled

Read the driver's SETMODE handler or probe each value on a board.

## Current implementation choice

Stella.
