---
system: n64
component: VR4300 CP0
question: "How many instructions after a move to CP0 does each register's new value take effect, as software observes it?"
impact: medium
impact_note: "interrupt enable and address-space changes one instruction early or late; optional test-ROM sets probe it"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5101 — CP0 write latency

## What is known

The pipeline writes CP0 registers in a late stage, and the manual (recalled) lists hazards between a CP0 write and instructions that depend on it. Plan decision D2 models the processor per instruction, so each hazard has to become an explicit rule.

## Current code path

`Cp0::write` takes effect at once.

## How to settle

Ticket R-SPEC-CPU re-reads the manual's hazard table. The optional CP0-hazard tests of the system test suite decide.
