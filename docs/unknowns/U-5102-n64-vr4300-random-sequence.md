---
system: n64
component: VR4300 CP0
question: "How does the `Random` register advance relative to instruction and pipeline timing, and what does it read after a write to `Wired`?"
impact: low
impact_note: "software that uses `Random` as a noise source; random translation-buffer replacement"
filed_from: "[VR4300 specification](../../crates/top-vr4300/src/lib.rs) (family plan, ticket S0-CPU)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5102 — `Random` register sequence

## What is known

The manual (recalled) says `Random` decrements once per instruction between 31 and the value of `Wired`, and that a write to `Wired` sets it to 31. Whether stalled or multi-clock instructions decrement it once or per clock was not read.

## Current code path

`Cp0` stores `Random` and resets it on a `Wired` write; nothing decrements it yet.

## How to settle

Ticket R-SPEC-CPU re-reads the manual; the system test suite and the reference emulator decide the stall cases.
