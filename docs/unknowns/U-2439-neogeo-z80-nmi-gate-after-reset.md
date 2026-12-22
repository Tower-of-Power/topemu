---
system: neogeo
component: "Z80 NMI gate after a reset"
question: "Is the Z80 command NMI disabled after a hardware, watchdog and soft reset of each board, and does the Neo Geo CD reset the gate as the cartridge boards do?"
impact: low
impact_note: "guest-fault detector only; the gate is unknown from capture start and after a reset"
filed_from: "Neo Geo guest-fault detectors ([`neo_analysis.rs`](../../crates/top-session/src/debug/neo_analysis.rs), issue #946) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2439 — Z80 NMI gate after a reset

- System — `neogeo`
- Impact — low
- Source keys and contract — S-NG-SYS quirk 10 (`crates/top-neogeo/src/board.rs`), the Neo Geo CD board module (`crates/top-core/src/ngcd/board.rs`), the guest-fault detectors of `crates/top-session/src/debug/neo_analysis.rs`, issue #946 (T-NEO-DBG7), M-NG epic

## Question

Is the Z80 command NMI disabled after a hardware reset, a watchdog reset and a soft reset of each board, and does the Neo Geo CD reset the gate the way the cartridge boards do?

## Why it matters

A detector that reports a command posted while the NMI is disabled needs to know the gate. After a reset a program that posts a command before it ever writes the gate would be reported or missed depending on the answer.

## What the references say

The cartridge specification records that the NMI enable is cleared at reset (consensus in intent: MAME acknowledges the pending command, Geolith and FBNeo zero the values). The Neo Geo CD board module does not state what its reset does to the gate, and no pinned source traces it.

## How it could be settled

A test ROM or a Z80 trace on each board that reads back the gate after each kind of reset, and a trace of the BIOS's first command after reset.

## Current implementation choice

The detector treats the gate as unknown from the start of a capture and after every reset, and reports nothing while it is unknown. A closed gate is known only after the Z80 writes port `$18`.
