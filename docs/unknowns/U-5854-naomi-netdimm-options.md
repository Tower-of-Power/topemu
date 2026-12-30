---
system: arcade
component: "NAOMI NetDIMM options"
question: "Which PCI access modes, interrupt routes and CF task-file sequences do stock NetDIMM options use?"
impact: high
impact_note: "Network and CF firmware discovery, interrupt delivery and retry"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5854 — NAOMI NetDIMM options

## Question

Which BARs, register widths, descriptor styles and interrupt lines does the
network option use? Which ATA modes and status transitions does the CF
option expose to firmware 4.01?

## Why it matters

A driver can miss a completion or reject the target before reading any data.

## What the references say

The [survey](../research/naomi/README.md#5-gd-rom-dimm-and-netdimm)
cites D 14–49, 77–86 and 1109–1122 for the Ethernet chip, straps and
firmware history (single-source). A chip register specification cannot
settle the board routing. The service comparison in NET 318–405 observes
application transactions above the PCI interface.

## How it could be settled

Record PCI setup, interrupt pins and task-file accesses on identified
3.01 and 4.01 stacks with an isolated Ethernet peer and a synthetic card.
Compare stop, disconnect and software reset during transfers. Keep only
addresses, control fields and relative timing.

## Current implementation choice

Exercise word ports, style 2 rings with one buffer per frame and an
observable NIC interrupt output. Leave its SH-4 pin unassigned. Use
FLEX task-file spacing and IRL2 for the LBA28 PIO comparison, with ready
edges at command and sector boundaries.
