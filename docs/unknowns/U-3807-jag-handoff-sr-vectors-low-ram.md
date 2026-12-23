---
system: jag
component: "Firmware handoff"
question: "What are the 68000 status register, exception vectors and low DRAM contents when a retail boot ROM enters a cartridge?"
impact: medium
impact_note: "cartridges that rely on them would fail only under an open ROM"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3807 — Status register, vectors and low RAM at handoff

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

What are the 68000 status register, exception vectors and low DRAM contents when a retail boot ROM enters a cartridge?

## Why it matters

Software that enables interrupts or takes an exception before installing vectors behaves according to what the ROM left there.

## What the references say

Note 6 gives supervisor mode, SSP `$4000` and an uninitialized USP. It says that Series K does not build a complete vector table and that Model M uses another workspace layout. U-2803 covers revision differences and timing.

## How it could be settled

Record SR and `$000000–$003FFF` at the first cartridge instruction for each stock ROM. Publish only the values software can depend on, not firmware code.

## Current implementation choice

None. Stock firmware decides. The open ROM design masks interrupts and installs fault handlers.
