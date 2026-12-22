---
system: jaguar
component: "Guest-fault evidence"
question: "Which host GPU SRAM accesses fail, and what observation establishes unseeded USP at entry to user mode?"
impact: low
impact_note: "avoids ambiguous developer warnings."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2832 — Evidence for Jaguar guest-fault diagnostics

- System — `jaguar`
- Impact — low
- Source and contract — [Jaguar board notes 5 and 6](../../crates/top-core/src/jag/mod.rs), [JRISC notes 8, 12 and 13](../../crates/top-jrisc/src/lib.rs) and [OP notes 5–7](../../crates/top-tom/src/op.rs)

## Question

Which host accesses to running GPU SRAM actually fail, and what evidence can identify
an unseeded user stack when the 68000 enters user mode?

## Current implementation choice

The host can legally service a GPU mailbox while the GPU runs. GO and a host SRAM
transfer alone give no evidence of corruption. JRISC note 13 identifies a narrower
reverse write-order erratum; a bus address and word strobe alone cannot distinguish
that instruction sequence from ordinary host programming.

Board note 6 describes uninitialised USP at retail firmware handoff. The current
debugger sees the stack pointer value without write provenance. The same value
can come from a deliberate setup or a restored state. A warning needs a known
reset baseline and observation of explicit USP writes before the mode transition.

The DSP diagnostic covers the documented DMAEN restriction. A plain DRAM store
with DMAEN clear may be safe and the grant/release erratum remains U-2829.
A raster deadline can end an otherwise valid object path before STOP. Only the
model's internal malformed-list exit reports a missing STOP. EEPROM write
protection is observable at command completion. Select aborts and busy polling
are legal and the sequential-read difference remains U-2877.

## How it could be settled

Capture same-row and disjoint-row host reads and writes with the GPU running,
including aligned mailbox accesses and reverse-order 68000 long writes. For USP,
extend retained CPU observations with explicit stack-pointer setup and supervisor
transition events, and test coverage across resets and restored states.
