---
system: n64
component: RDP
question: "When do the busy bits of `DP_STATUS` clear relative to the pixels a command writes, and how long does each command take?"
impact: medium
impact_note: "games poll the status bits; frame-buffer reads by the processor race with drawing"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5135 — RDP command timing

## What is known

The display processor reports command, pipeline and texture-memory activity in status bits and has free-running busy counters. The documentation's hazards section explains why sync commands exist; no source read gives durations.

## Current code path

`top-rdp` has the status bits and no timing.

## How to settle

Ticket R-SPEC-RDP-PIPE collects what is documented; the remainder follows the reference emulator and is confirmed by hardware tests later.
