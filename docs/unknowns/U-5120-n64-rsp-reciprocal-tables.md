---
system: n64
component: RSP vector unit
question: "What rule generates the two 512-entry ROM tables used by the reciprocal and inverse-square-root instructions?"
impact: high
impact_note: "every microcode that divides (perspective, lighting) reads these tables; one wrong entry changes geometry"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5120 — RSP reciprocal and inverse-square-root tables

## What is known

The reciprocal and inverse-square-root instructions index a ROM table with the normalised input. The tables are hardware constants, and community documentation describes how to generate them. That description was not re-read in the research session.

## Current code path

`top-rsp` contains no table and no implementation of the six instructions.

## How to settle

Ticket R-SPEC-RSP re-reads the documentation and writes the generating rule in the crate header; the RSP tests of the system test suite check every entry indirectly.
