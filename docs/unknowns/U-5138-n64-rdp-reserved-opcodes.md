---
system: n64
component: RDP commands
question: "What does the RDP do with command opcodes that have no documented command, and how many words do they consume?"
impact: low
impact_note: "a wrong length would desynchronise the rest of a command list; no retail microcode is known to emit them"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5138 — RDP reserved command opcodes

## What is known

The command list uses a 6-bit opcode. The documented commands are `0x00`,
`0x08` to `0x0F`, `0x24` to `0x30` and `0x32` to `0x3F`. The documentation
read while the skeleton was written does not say what the remaining opcodes
do or how long they are.

## Current code path

`top-rdp` decodes them as `Opcode::Rsvd` and `Opcode::words` returns one word
for them. Neither is asserted as hardware behaviour.

## How to settle

Ticket R-SPEC-RDP-CMD re-reads the command documentation; if it is silent,
the reference renderer's behaviour is taken through a research thread and a
hardware test is proposed.
