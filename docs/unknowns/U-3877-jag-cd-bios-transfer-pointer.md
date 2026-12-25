---
system: jag
component: "Jaguar CD BIOS"
question: "Which fields behind the pointer at `$3074` do discs read, and does it hold for every init call?"
impact: medium
impact_note: "an open CD BIOS must reproduce the fields that discs read"
filed_from: "[Jaguar CD boot specification](../specs/jag/cd-boot.md) (issue #791)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3877 — CD BIOS transfer data behind `$3074`

## Question

Which fields behind the pointer at `$3074` do discs read, and does it hold for every init call?

## Why it matters

Discs that bypass `CD_ptr` and read the BIOS's own transfer data fail under a replacement that keeps its
data elsewhere.

## What the references say

Atari documents nothing between the jump table and `$3E00`. Virtual Jaguar's BIOS replacement says that some boot
code loads the long at `$3074`, follows it into GPU RAM and uses the first long there as the write position
(single-source, `src/cd/jagcd_hle.c:1683,1716,1829`). It stores the block that the title passed to the init call.

The installed code of revision 4.05 answers the second half: all three init calls store the address of the title's block at `$3074`. The [module](../../crates/top-core/src/jag/cd_bios.rs) lists the fields of that block. Which of them discs read directly is still open.

## How it could be settled

On stock boots of discs identified by hash, log reads of `$3072–$3077` and of the GPU RAM block passed to
`CD_init`, `CD_initf` or `CD_initm` by code outside the BIOS.

## Current implementation choice

None. The stock CD BIOS decides.
