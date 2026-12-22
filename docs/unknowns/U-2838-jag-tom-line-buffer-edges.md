---
system: jaguar
component: "Tom line buffers"
question: "When do buffer aliases, 32-bit writes and BGEN clear take effect around HDB?"
impact: medium
impact_note: "write tagged words around each swap and capture fixed aliases and scanout."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2838 — Tom line-buffer alias and clear edges

- System — `jaguar`
- Impact — medium
- Source and contract — [Tom OP and video](../../crates/top-tom/src/op.rs)

## Question

Which physical write lanes and aliases are visible near HDB, and when does BGEN overwrite the scanned bank?

## What the references say

The OP spec documents two physical banks and the current write alias. Its reference baseline reuses a working buffer and can clear earlier than the hardware description.

## Current implementation choice

Switch bank and revoke the earlier OP pass at HDB before tied writes. Use the fixed physical aliases and clear the consumed bank at segment end in 16-bit modes.

## How it could be settled

Write marked words through fixed, selected and longword aliases around both HDB compares, then capture digital RGB and read back both banks.
