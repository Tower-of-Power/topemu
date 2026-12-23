---
system: tdo
component: "Disc boot records"
question: "Where is the boot record table on a 3DO disc, and what are its record fields, component types and flags?"
impact: high
impact_note: "no loader can be written without it"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3812 — Boot record table layout

- System — `tdo`
- Impact — high
- Source and contract — [3DO drive specification](../../crates/top-core/src/tdo/drive.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Where is the boot record table on a 3DO disc, and what are its record fields, component types and flags?

## Why it matters

The firmware finds the bootstrap, the kernel and the other system components through this table.

## What the references say

Drive note 11 says that the records give component locations, lengths and versions. The [OperaFS specification](../../crates/top-content/src/disc/operafs.rs) gives the volume label and directory layout but does not mention the table.

## How it could be settled

Write the layout from the archived vendor source under the research role, then check it on discs identified by hash.

## Current implementation choice

Stock firmware reads the table. The emulator does not parse it.
