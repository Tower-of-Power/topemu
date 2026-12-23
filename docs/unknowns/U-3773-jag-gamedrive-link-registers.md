---
system: jag
component: "GameDrive link registers"
question: "What do the undocumented bits of $F16002 and $F16004 return, what are their reset values, do byte writes and mirrors work, and which byte of a word write is sent?"
impact: medium
impact_note: "programs that use the link without the published code"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3773 — GameDrive link register details

- **Question** — What do the undocumented bits of $F16002 and $F16004 return, what are their reset values, do byte writes and mirrors work, and which byte of a word write is sent?
- **Why it matters** — The published code uses a few access patterns only. Another pattern would show the difference.
- **What the references say** — The published bindings name bits 0, 3, 4 and 5, and test bit 15 for busy. They write words and read the received byte at `$F16005` (`official`).
- **How it could be settled** — Read and write patterns on a real board from the 68000, the GPU and the DSP.
- **Current implementation choice** — In `gamedrive`: unknown bits read 0, the low byte of a word write is sent, and only the two documented words answer.
