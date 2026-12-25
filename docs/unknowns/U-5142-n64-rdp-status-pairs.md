---
system: n64
component: RDP
question: "What does a write to DP_STATUS with both the clear and the set bit of one flag do?"
impact: low
impact_note: "a program has no reason to write both"
filed_from: "[RDP specification](../../crates/top-rdp/src/dp.rs) (ticket R-SPEC-RDP-CMD)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5142 — RDP status written with both bits of a pair

## What is known

The N64brew wiki states for `SP_STATUS` and for the MIPS interface that a write
with both bits of a pair leaves the flag as it was (community documentation,
read 2026-12-24). It says nothing about `DP_STATUS`. In ares the set bit wins
there.

## Current code path

`Dp::write_status` in `crates/top-rdp/src/dp.rs` leaves the flag as it was, by
analogy with the other two registers.

## How to settle

A program on the console that writes both bits of the freeze, flush and XBUS
pairs from both states of the flag and reads the register back.
