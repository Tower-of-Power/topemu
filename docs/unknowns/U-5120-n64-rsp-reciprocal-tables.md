---
system: n64
component: RSP vector unit
question: "What rule generates the two 512-entry tables of the RSP's reciprocal and inverse-square-root instructions? (answered)"
impact: resolved
impact_note: "only a run of the test suite on the finished system remains"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5120 — RSP reciprocal and inverse-square-root tables

## What is known

Settled. n64-systemtest (commit `196f5421173220eb2f63a7a99c64795dc0ea0698`,
`src/tests/rsp/op_vmov_vrcp.rs`) checks every entry of both tables and the
results for all 16-bit inputs on a console. Confidence: hardware-verified, by
that suite's author. The rule, in our own words, is in the header of
`crates/top-rsp/src/reciprocal.rs`.

## Current code path

`top-rsp` computes both tables at build time from that rule. Unit tests pin
the results the suite states as literals.

## How to settle

Nothing is open. The suite itself runs when the machine can boot it.
