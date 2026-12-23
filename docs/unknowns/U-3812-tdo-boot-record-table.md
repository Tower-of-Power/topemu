---
system: tdo
component: "Disc boot records"
question: "Where is the boot record table on a 3DO disc, and what are its record fields, component types and flags?"
impact: resolved
impact_note: "layout specified; a check on real discs remains"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3812 — Boot record table layout

- System — `tdo`
- Impact — resolved
- Source and contract — [3DO drive specification](../../crates/top-machine-tdo/src/drive.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Where is the boot record table on a 3DO disc, and what are its record fields, component types and flags?

## Why it matters

The firmware finds the bootstrap, the kernel and the other system components through this table.

## What the references say

Answered by §3 of the [boot specification](../specs/3do-open-firmware-boot.md): position, 32-byte record, terminator, types and lookup rule (`official (vendor source)`, and public disc documentation that agrees on position and terminator).

## How it could be settled

Only a check on discs identified by hash remains (survey T2 of the design note).

## Current implementation choice

Stock firmware reads the table. The emulator does not parse it.
