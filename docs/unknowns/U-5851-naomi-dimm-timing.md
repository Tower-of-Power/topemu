---
system: arcade
component: "NAOMI DIMM local clocks"
question: "How are DIMM CPU, option-board controller and PCI transfers clocked and arbitrated during concurrent reads?"
impact: high
impact_note: "Media readiness, timeouts and visibility of partial transfers"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5851 — NAOMI DIMM local clocks

## Question

How are DIMM CPU, option-board controller and PCI transfers clocked and
arbitrated during concurrent reads?

## Why it matters

An incorrect bridge grant can expose a partial sector to the host or push a
valid response beyond the firmware timeout.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[D 14–49,1066–1096] identifies the bridge and controller but explicitly
questions the CPU and PIC frequencies. No grant schedule is given.

## How it could be settled

On identified GD and NetDIMM revisions measure local clock inputs, PCI
request/grant and IDE completion for synthetic sectors while the host reads a
separate test range. Compare 256 and 512 MiB modules. Record timing only.

## Current implementation choice

No NAOMI driver exists at filing. Keep the reference clock inputs provisional.
Budget daughterboard and motherboard independently and save each outstanding
bridge transfer.
