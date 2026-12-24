---
system: n64
component: RSP
question: "Which RSP pipeline effects can the main processor observe: the delay of halt and single step, reads of the program counter while running, and DMA started while the core runs?"
impact: medium
impact_note: "synchronisation between the two processors in the Exact profile"
filed_from: "[RSP specification](../../crates/top-rsp/src/lib.rs) (family plan, ticket S0-RSP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5122 — RSP timing visible to the main processor

## What is known

The RSP has a short pipeline, and the documentation has a section on it. Its contents were not re-read.

## Current code path

`top-rsp` executes one instruction per `Core::step` and models no time.

## How to settle

Ticket R-SPEC-RSP re-reads the pipeline section; plan ticket RSP-14 implements the result.
