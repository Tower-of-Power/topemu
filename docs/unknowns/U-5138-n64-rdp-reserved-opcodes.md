---
system: n64
component: RDP commands
question: "Do all RDP command opcodes without a name act as one-word no-operations?"
impact: low
impact_note: "a wrong length would desynchronise the rest of a command list; no retail microcode is known to emit them"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5138 — RDP reserved command opcodes

## What is known

The N64brew wiki page *Reality Display Processor/Commands* (read 2026-12-24,
community documentation) lists `0x00` to `0x07`, `0x10` to `0x23` and `0x31`
as no-operations of one clock. It marks the statement as one to verify more
extensively.

## Current code path

`top-rdp` decodes them as `Opcode::NoOp`, one word long.

## How to settle

A hardware test that puts each opcode between two rectangles and compares
the frame buffer and the clock counter.
